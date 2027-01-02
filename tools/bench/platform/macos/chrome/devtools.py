import json
import os
import socket
import subprocess
import sys
import threading
import time
from contextlib import AbstractContextManager, suppress
from dataclasses import dataclass
from urllib.parse import parse_qsl, urlsplit

from ....core import DanmakuState
from ... import check_interrupted, interrupted
from ..commands import host_clock_ns

HOME_PAGE = "https://www.bilibili.com/"
IO_TIMEOUT = 0.2
REQUEST_TIMEOUT = 5
NAVIGATION_TIMEOUT = 30
MAX_MESSAGE_BYTES = 1024 * 1024


class Page(str):
    pass


@dataclass
class VideoState:
    time: float
    paused: bool
    width: int
    height: int
    seeking: bool = False


def matches_page(observed, expected):
    if observed == expected:
        return True

    def origin(u):
        return (
            u.scheme,
            u.hostname,
            u.port if u.port is not None else {"http": 80, "https": 443}.get(u.scheme),
        )

    try:
        a, b = urlsplit(observed), urlsplit(expected)
        return bool(
            a.hostname
            and a.scheme
            and origin(a) == origin(b)
            and a.path.rstrip("/") == b.path.rstrip("/")
            and set(parse_qsl(b.query, keep_blank_values=True))
            <= set(parse_qsl(a.query, keep_blank_values=True))
        )
    except ValueError:
        return False


def pause(deadline, delay, error):
    if time.monotonic() >= deadline:
        raise TimeoutError(error)
    time.sleep(delay)


class Browser(AbstractContextManager):
    @classmethod
    def prepare(cls):
        return cls()

    def __init__(self):
        self.channel, self.child = socket.socketpair()
        self.channel.settimeout(IO_TIMEOUT)
        self.sequence = 0
        self.media_page = self.video_codec = None
        self.buffer = bytearray()

    def spawn(self, cmd, **kwargs):
        import fcntl

        fd = fcntl.fcntl(self.child, fcntl.F_DUPFD_CLOEXEC, 5)

        def connect():
            os.dup2(fd, 3)
            os.dup2(fd, 4)
            os.close(fd)

        try:
            if threading.active_count() == 1:
                kwargs.update(pass_fds=(3, 4, fd), preexec_fn=connect)
            else:
                kwargs["pass_fds"] = (fd,)
                setup = "import os,sys;fd=int(sys.argv[1]);os.dup2(fd,3);os.dup2(fd,4);os.close(fd);os.execvp(sys.argv[2],sys.argv[2:])"
                cmd = [sys.executable, "-I", "-B", "-c", setup, str(fd), *cmd]
            return subprocess.Popen(cmd, **kwargs)
        finally:
            os.close(fd)
            self.child.close()

    def close(self):
        self.channel.close()
        self.child.close()

    def __exit__(self, *args):
        self.close()

    def send(self, page, method, params):
        self.sequence += 1
        message = {"id": self.sequence, "method": method, "params": params}
        if page is not None:
            message["sessionId"] = page
        data = (
            json.dumps(message, separators=(",", ":"), ensure_ascii=False).encode()
            + b"\0"
        )
        sent = host_clock_ns()
        try:
            self.channel.sendall(data)
        except OSError as e:
            raise OSError(f"send Chrome {method}") from e
        return self.sequence, sent

    def request_close(self):
        self.send(None, "Browser.close", {})

    def request(self, page, method, params):
        seq, _ = self.send(page, method, params)
        return self.receive(seq, method, REQUEST_TIMEOUT)

    def receive(self, seq, method, timeout):
        deadline = time.monotonic() + timeout
        cleaning = method == "Runtime.evaluate" and interrupted()
        while True:
            if not cleaning:
                check_interrupted()
            if time.monotonic() >= deadline:
                raise TimeoutError(f"Chrome {method} timed out")
            end = self.buffer.find(0)
            if (len(self.buffer) if end < 0 else end) > MAX_MESSAGE_BYTES:
                raise RuntimeError("Chrome response is too large")
            if end < 0:
                try:
                    chunk = self.channel.recv(65536)
                except (InterruptedError, TimeoutError, BlockingIOError):
                    continue
                except OSError as e:
                    raise OSError(f"read Chrome {method}") from e
                if not chunk:
                    raise RuntimeError(f"Chrome DevTools pipe closed during {method}")
                self.buffer.extend(chunk)
                continue
            frame = self.buffer[:end]
            del self.buffer[: end + 1]
            try:
                response = json.loads(frame)
            except ValueError as e:
                raise RuntimeError("decode Chrome response") from e
            if not isinstance(response, dict):
                continue
            self.observe_tracks(response)
            if response.get("id") == seq:
                if response.get("error") is not None:
                    raise RuntimeError(
                        f"Chrome {method} rejected ({response['error'].get('code', 0)})"
                    )
                return response.get("result")

    def observe_tracks(self, event):
        if (
            event.get("method") != "Media.playerPropertiesChanged"
            or self.media_page is None
            or event.get("sessionId") != self.media_page
        ):
            return
        for prop in event.get("params", {}).get("properties", []):
            if prop.get("name") == "kVideoTracks":
                self.video_codec = None
                with suppress(
                    ValueError, IndexError, KeyError, TypeError, AttributeError
                ):
                    self.video_codec = json.loads(prop["value"])[0]["codec"].lower()

    def watch_codec(self, page):
        self.media_page = page
        self.video_codec = None
        self.request(page, "Media.enable", {})

    def targets(self, kind="DevTools"):
        result = self.request(None, "Target.getTargets", {}).get("targetInfos")
        if not isinstance(result, list) or not all(
            isinstance(t, dict)
            and all(isinstance(t.get(k), str) for k in ("type", "url", "targetId"))
            for t in result
        ):
            raise RuntimeError(f"invalid {kind} target list")
        return result

    def attach(self, target):
        session = self.request(
            None, "Target.attachToTarget", {"targetId": target, "flatten": True}
        ).get("sessionId")
        if not isinstance(session, str):
            raise TypeError("missing DevTools page session")
        return Page(session)

    def page(self, initial_url):
        deadline = time.monotonic() + REQUEST_TIMEOUT
        while True:
            for t in self.targets("Chrome"):
                if t["type"] == "page" and matches_page(t["url"], initial_url):
                    return self.attach(t["targetId"])
            pause(deadline, 0.05, "Chrome did not open the expected initial page")

    def evaluate(self, page, expression, gesture=False, await_promise=False):
        answer = self.request(
            page,
            "Runtime.evaluate",
            {
                "expression": expression,
                "returnByValue": True,
                "userGesture": gesture,
                "awaitPromise": await_promise,
            },
        )
        if answer.get("exceptionDetails") is not None:
            raise RuntimeError("Chrome page observation failed")
        return answer.get("result", {}).get("value")

    def navigate(self, page, url):
        seq, sent = self.send(page, "Page.navigate", {"url": url})
        answer = self.receive(seq, "Page.navigate", NAVIGATION_TIMEOUT)
        if answer.get("errorText") is not None or answer.get("isDownload") is True:
            raise RuntimeError("Chrome navigation failed")
        return sent

    def home_timings(self, launched):
        first = self.page(HOME_PAGE)
        self.wait_for_home_shell(first)
        cold = time.monotonic() - launched
        self.navigate(first, "about:blank")
        self.page("about:blank")
        started = time.monotonic()
        target = self.request(None, "Target.createTarget", {"url": HOME_PAGE}).get(
            "targetId"
        )
        if not isinstance(target, str):
            raise TypeError("Chrome 未返回新标签页")
        self.wait_for_home_shell(self.attach(target))
        return cold, time.monotonic() - started

    def wait_for_home_shell(self, page):
        deadline = time.monotonic() + NAVIGATION_TIMEOUT
        while self.evaluate(page, HOME_SHELL) is not True:
            pause(deadline, 0.01, "等待 B 站首页框架显示超时")

    def active_player_page(self):
        deadline = time.monotonic() + NAVIGATION_TIMEOUT
        candidates = {}
        while True:
            targets = self.targets()
            ids = {t["targetId"] for t in targets}
            candidates = {k: v for k, v in candidates.items() if k in ids}
            for t in targets:
                key = t["targetId"]
                if t["type"] in ("page", "webview") and key not in candidates:
                    with suppress(OSError, RuntimeError, TypeError):
                        candidates[key] = self.attach(key)
            for page in candidates.values():
                with suppress(OSError, RuntimeError, TypeError):
                    if (
                        self.evaluate(
                            page,
                            "Boolean(document.querySelector('.bpx-player-ctrl-quality') && [...document.querySelectorAll('video')].some(v => v.videoWidth && v.videoHeight))",
                        )
                        is True
                    ):
                        return page
            pause(deadline, 0.2, "official client did not expose its video page")

    def open_desktop_video(self, bvid, title):
        params = {"bvid": json.dumps(bvid), "title": json.dumps(title)}
        for target in self.targets():
            if target["type"] != "page":
                continue
            try:
                page = self.attach(target["targetId"])
            except (OSError, RuntimeError, TypeError):
                continue
            if self.evaluate(page, SEARCH.format(**params), True) is True:
                break
        else:
            raise RuntimeError("official client search control did not appear")
        time.sleep(0.22)
        for kind in ("keyDown", "keyUp"):
            self.request(
                page,
                "Input.dispatchKeyEvent",
                {
                    "type": kind,
                    "key": "Enter",
                    "code": "Enter",
                    "windowsVirtualKeyCode": 13,
                },
            )
        deadline = time.monotonic() + 8
        while self.evaluate(page, PICK.format(**params), True) is not True:
            pause(
                deadline,
                0.2,
                "official client search did not expose the exact BV result",
            )

    def video_state(self, page, attempt_play=False):
        action = "if (v.paused) v.play().catch(() => {});" if attempt_play else ""
        data = self.evaluate(page, VIDEO_STATE.format(action=action), attempt_play)
        if data is None:
            return None
        if (
            not isinstance(data, dict)
            or type(data.get("time")) not in (float, int)
            or type(data.get("paused")) is not bool
            or type(data.get("seeking", False)) is not bool
            or not all(
                type(data.get(k)) is int and 0 <= data[k] < 2**32
                for k in ("width", "height")
            )
        ):
            raise RuntimeError("invalid Chrome playback observation")
        return VideoState(
            data["time"],
            data["paused"],
            data["width"],
            data["height"],
            data.get("seeking", False),
        )

    def enter_fullscreen(self, page):
        if self.evaluate(page, ENTER_FULL, True) is not True:
            raise RuntimeError("无法点击播放器全屏按钮")
        self.request(
            page, "Input.dispatchMouseEvent", {"type": "mouseMoved", "x": 240, "y": 200}
        )

    def fullscreen_ready(self, page):
        return self.evaluate(page, FULL_READY) is True

    def reveal_quality_menu(self, page):
        point = self.evaluate(page, MENU)
        if not valid_point(point):
            return False
        self.request(
            page,
            "Input.dispatchMouseEvent",
            {"type": "mouseMoved", "x": point[0], "y": point[1]},
        )
        return True

    def danmaku(self, page, desired=None):
        value = self.evaluate(
            page, f"{DANMAKU}({json.dumps(desired)})", desired is not None, True
        )
        try:
            return DanmakuState(value)
        except ValueError as e:
            raise RuntimeError("无法确认播放器弹幕状态") from e

    def select_quality(self, page, code):
        self.reveal_quality_menu(page)
        option = json.dumps(f'.bpx-player-ctrl-quality-menu-item[data-value="{code}"]')
        for _ in range(6):
            point = self.evaluate(page, LOCATE.format(option=option))
            if valid_point(point):
                for kind in ("mousePressed", "mouseReleased"):
                    self.request(
                        page,
                        "Input.dispatchMouseEvent",
                        {
                            "type": kind,
                            "x": point[0],
                            "y": point[1],
                            "button": "left",
                            "clickCount": 1,
                        },
                    )
                return True
            time.sleep(0.08)
        for _ in range(8):
            if self.evaluate(page, SELECT.format(option=option), True) is True:
                return True
            time.sleep(0.09)
        return False

    def page_ready(self, page):
        return (
            self.evaluate(
                page,
                "document.readyState !== 'loading' && document.body !== null && location.protocol === 'https:'",
            )
            is True
        )

    def web_logged_in(self, page):
        state = self.evaluate(page, LOGIN, False, True)
        if state is not None and type(state) is not bool:
            raise RuntimeError("invalid Chrome login observation")
        return state


def valid_point(value):
    return (
        isinstance(value, list)
        and len(value) == 2
        and all(type(n) in (float, int) for n in value)
    )


HOME_SHELL = r"""(() => {
                if (location.origin !== 'https://www.bilibili.com' || location.pathname !== '/' ||
                    document.visibilityState !== 'visible' ||
                    !performance.getEntriesByName('first-contentful-paint').length) return false;
                return [...document.querySelectorAll('header, #biliMainHeader, .bili-header, .bili-header__bar, .bili-feed4-layout')].some(node => {
                    const rect = node.getBoundingClientRect();
                    return rect.width > 0 && rect.height > 0 && rect.bottom > 0 && rect.top < innerHeight;
                });
            })()"""

SEARCH = r"""(() => {{
            const options = Array.from(document.querySelectorAll('input'));
            const input = options.find(i => i.getClientRects().length && (i.closest('.header_search--input, .header_search--ipt, .page_searchbox--input') || /搜索|search/i.test(i.placeholder)));
            if (!input) return false;
            input.focus();
            Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set.call(input, {bvid});
            input.dispatchEvent(new Event('input', {{ bubbles: true }}));
            return true;
        }})()"""

PICK = r"""(() => {{
            const normalize = text => text?.replace(/\s+/g, ' ').trim();
            const title = normalize({title});
            const body = document.querySelector('.app_search--content, .search-page-wrapper') || document.body;
            const all = Array.from(body.querySelectorAll('a[href], [title], h2, h3, h4, p, span'));
            const visible = el => el.getClientRects().length && el.getBoundingClientRect().width > 0;
            const exact = all.find(el => visible(el) && el.matches('a[href]') && el.getAttribute('href')?.includes({bvid}));
            const titled = all.find(el => visible(el) && (normalize(el.title) === title || normalize(el.textContent) === title));
            const node = exact || (titled && (titled.closest('a, button, [role=button], .app_video--rec-card') || titled));
            if (!node) return false;
            node.click();
            return true;
        }})()"""

VIDEO_STATE = r"""(() => {{
            const videos = Array.from(document.querySelectorAll('#bilibili-player video, .bpx-player-video-wrap video'));
            const area = v => v.getClientRects().length ? v.clientWidth * v.clientHeight : 0;
            const v = videos.sort((a, b) => area(b) - area(a) || Number(a.paused) - Number(b.paused))[0] || document.querySelector('video');
            if (!v) return null;
            {action}
            if (!v.videoWidth || !v.videoHeight) return null;
            return {{ time: v.currentTime, paused: v.paused, seeking: v.seeking, width: v.videoWidth, height: v.videoHeight }};
        }})()"""

ENTER_FULL = r"""(() => {
            const button = document.querySelector('.bpx-player-ctrl-full');
            if (!button || document.fullscreenElement) return false;
            button.click();
            return true;
        })()"""

FULL_READY = r"""(() => {
            const v = [...document.querySelectorAll('.bpx-player-video-wrap video, #bilibili-player video')]
                .find(v => !v.paused && v.videoWidth && v.clientWidth);
            const player = v?.closest('.bpx-player-container');
            const controls = player?.querySelector('.bpx-player-ctrl-full');
            if (!controls || document.hidden ||
                !(document.fullscreenElement?.contains(v) || player.dataset.screen === 'full')) return false;
            const r = v.getBoundingClientRect();
            const fit = Math.min(innerWidth / v.videoWidth, innerHeight / v.videoHeight);
            if (r.width < v.videoWidth * fit - 2 || r.height < v.videoHeight * fit - 2 ||
                Math.abs(r.left + r.right - innerWidth) > 4 ||
                Math.abs(r.top + r.bottom - innerHeight) > 4) return false;
            for (let node = controls; node; node = node.parentElement) {
                const css = getComputedStyle(node);
                if (css.display === 'none' || css.visibility === 'hidden' || +css.opacity === 0) return true;
            }
            return controls.getBoundingClientRect().top >= innerHeight;
        })()"""

MENU = r"""(() => {
            const rect = document.querySelector('.bpx-player-ctrl-quality')?.getBoundingClientRect();
            if (!rect || rect.width < 1 || rect.height < 1) return null;
            return [rect.x + rect.width / 2, rect.y + rect.height / 2];
        })()"""

DANMAKU = r"""(async desired => {
            const input = () => document.querySelector('.bpx-player-dm-switch .bui-danmaku-switch-input');
            const read = () => {
                const el = input();
                if (!el || el.disabled) return null;
                const state = el.indeterminate ? 'mixed' : String(el.checked);
                return el.getAttribute('aria-checked') === state ? state : null;
            };
            let state = read();
            for (let i = 0; desired && state && state !== desired && i < 2; i++) {
                input().click();
                await new Promise(resolve => setTimeout(resolve, 400));
                const next = read();
                if (next === state) break;
                state = next;
            }
            return state;
        })"""

LOCATE = r"""(() => {{
            const option = document.querySelector({option});
            if (!option || option.matches('[aria-disabled=true], .bpx-state-disabled') ||
                option.querySelector('.bpx-player-ctrl-quality-badge-needlogin')) return null;
            const r = option.getBoundingClientRect();
            const x = r.x + r.width / 2, y = r.y + r.height / 2;
            return r.width > 0 && r.height > 0 && option.contains(document.elementFromPoint(x, y)) ? [x, y] : null;
        }})()"""

SELECT = r"""(() => {{
            const option = document.querySelector({option});
            if (!option || option.matches('[aria-disabled=true], .bpx-state-disabled') ||
                option.querySelector('.bpx-player-ctrl-quality-badge-needlogin')) return false;
            if (option.classList.contains('bpx-state-active')) return true;
            option.click();
            return true;
        }})()"""

LOGIN = r"""(async () => {
            if (location.origin !== 'https://www.bilibili.com') return null;
            try {
                const response = await fetch('https://api.bilibili.com/x/web-interface/nav', {
                    credentials: 'include', cache: 'no-store', signal: AbortSignal.timeout(2500)
                });
                const answer = await response.json();
                if (typeof answer?.data?.isLogin === 'boolean') {
                    return answer.data.isLogin;
                }
                if (answer?.code === -101) return false;
            } catch {}
            if (document.querySelector('.header-login-entry, .login-entry')) return false;
            return null;
        })()"""
