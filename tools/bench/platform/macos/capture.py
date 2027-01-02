import json
import os
import re
import select
import subprocess
import sys
import time
from contextlib import AbstractContextManager, suppress
from dataclasses import dataclass

from ...core import TargetName, json_value
from .. import check_interrupted, wait_until
from .commands import probe, probe_binary
from .geometry import WindowBounds
from .windows import screen_capture_access, visible_windows


def require(value, error):
    if value is None:
        raise RuntimeError(error)
    return value


def wait(check, error):
    deadline = time.monotonic() + 5
    while True:
        result = check()
        if result is not None:
            return result
        if time.monotonic() >= deadline:
            raise RuntimeError(error)
        time.sleep(0.045)


def point(rect, x=0.5, y=0.5):
    return rect.x_pt + x * rect.width_pt, rect.y_pt + y * rect.height_pt


def mid_y(rect):
    return rect.y_pt + rect.height_pt / 2


def near(a, b):
    return all(
        abs(getattr(a, k) - getattr(b, k)) <= 1
        for k in ("x_pt", "y_pt", "width_pt", "height_pt")
    )


def matches(rect, bounds, fullscreen):
    return (
        fullscreen
        and abs(rect.x_pt - bounds.x_pt) < 0.5
        and abs(rect.y_pt - bounds.y_pt) <= 1
        and abs(rect.width_pt - bounds.width_pt) < 0.5
        and abs(rect.y_pt + rect.height_pt - bounds.y_pt - bounds.height_pt) < 0.5
    )


def capture_scale(width, small, native):
    return 320 / width if small else native


def seconds(text):
    parts = text.strip().split(":")
    if len(parts) not in (2, 3) or not re.fullmatch("[0-9]{1,3}", parts[0]):
        return None
    total = float(parts[0])
    for part in parts[1:]:
        if not re.fullmatch("[0-5][0-9]", part):
            return None
        total = total * 60 + int(part)
    return total


PAIR = re.compile(
    r"(?:^|[^0-9:])([0-9]{1,3}(?::[0-9]{2}){1,2})\s*/\s*([0-9]{1,3}(?::[0-9]{2}){1,2})(?:$|[^0-9:])"
)


def clock(rows, visual=False):
    single = []
    for rect, text in rows:
        if not visual and len(text) >= 28:
            continue
        pair = PAIR.search(text) if visual else text.split("/", 1)
        if pair and (visual or len(pair) == 2):
            now, end = map(seconds, pair.groups() if visual else pair)
            if now is not None and end and now <= end:
                return now
        if (value := seconds(text)) is not None:
            single.append((rect, value))
    dy, left, right = (0.008, -0.004, 0.035) if visual else (6, -3, 40)
    for r, now in single:
        if visual and r.x_pt >= 0.45:
            continue
        if any(
            abs(mid_y(r) - mid_y(s)) <= dy
            and left <= s.x_pt - (r.x_pt + r.width_pt) <= right
            and end > 0
            and now <= end
            for s, end in single
        ):
            return now


def piliplus_clock(labels):
    now = end = None
    for label in labels:
        for line in map(str.strip, label.splitlines()):
            if line.startswith("position:"):
                now = seconds(line[9:])
            if line.startswith("duration:"):
                end = seconds(line[9:])
    if end and now is not None and now <= end:
        return now


def size(text):
    if m := re.search(
        r"(?:^|[^0-9])([0-9]{3,4})\s*[×xX]\s*([0-9]{3,4})(?:$|[^0-9])", text
    ):
        w, h = map(int, m.groups())
        if 256 <= w <= 8192 and 144 <= h <= 8192:
            return w, h


def same_row(a, b):
    return abs(mid_y(a) - mid_y(b)) <= max(a.height_pt, b.height_pt) * 0.55


def labeled_row(rows, label):
    for r, text in rows:
        if label not in text:
            continue
        if size(text):
            return r, [text]
        values = [
            v
            for s, v in rows
            if same_row(r, s)
            and -r.height_pt * 0.3 <= s.x_pt - (r.x_pt + r.width_pt) < r.height_pt * 12
        ]
        if any(map(size, values)):
            return r, values


def labeled_size(rows, label):
    if found := labeled_row(rows, label):
        return next(filter(None, map(size, found[1])))


@dataclass(frozen=True)
class StreamProbe:
    width: int
    height: int
    text: str | None = None


def video_stream(rows, require_avc):
    if found := labeled_row(rows, "视频流"):
        label, values = found
        w, h = next(filter(None, map(size, values)))
        if not require_avc or any(
            same_row(r, label) and re.search(r"H\.?264|AVC", text.upper())
            for r, text in rows
        ):
            return StreamProbe(w, h)
        return StreamProbe(w, h, " ".join(values))


class Node:
    def __init__(self, row):
        self.index = row["index"]
        self.rect = WindowBounds(**row["bounds"]) if row["bounds"] else None
        self.role = row.get("AXRole")
        self.subrole = row.get("AXSubrole")
        self.path = row.get("AXURL", "")
        self.value = row.get("AXValue")
        self.focused = row.get("AXFocused", False)
        self.labels = [
            row[k]
            for k in ("AXTitle", "AXDescription", "AXValue", "AXHelp")
            if isinstance(row.get(k), str)
        ]
        self.names = {
            line.strip() for text in self.labels for line in text.splitlines()
        }

    def named(self, *names):
        return not self.names.isdisjoint(names)

    def visible(self, b):
        r = self.rect
        return (
            b
            and r
            and r.width_pt > 1
            and r.height_pt > 1
            and r.x_pt < b.x_pt + b.width_pt
            and b.x_pt < r.x_pt + r.width_pt
            and r.y_pt < b.y_pt + b.height_pt
            and b.y_pt < r.y_pt + r.height_pt
        )


def rows(nodes, height=float("inf")):
    return [
        (n.rect, text)
        for n in nodes
        if n.rect and n.rect.width_pt > 0 and 0 < n.rect.height_pt < height
        for text in n.labels
    ]


class App(AbstractContextManager):
    def __init__(self, pid, timeout=12):
        self.pid = pid
        self.child = subprocess.Popen(
            [probe_binary()],
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
        )
        self.deadline = time.monotonic() + timeout
        self.bounds = None
        self.fullscreen = False
        self.exists = False

    def __exit__(self, *args):
        with suppress(BrokenPipeError):
            self.child.stdin.close()
        try:
            self.child.wait(timeout=0.3)
        except subprocess.TimeoutExpired:
            self.child.kill()
            self.child.wait()
        self.child.stdout.close()
        self.child.stderr.close()

    def call(self, op, **args):
        data = {"command": "window-probe", "pid": self.pid, "op": op, **args}
        try:
            self.child.stdin.write(json.dumps(data).encode() + b"\n")
            self.child.stdin.flush()
        except BrokenPipeError as e:
            raise RuntimeError(
                "window probe: "
                + self.child.stderr.read().decode(errors="replace").strip()
            ) from e
        frame = bytearray()
        while not frame.endswith(b"\n"):
            if not select.select(
                [self.child.stdout], [], [], max(0, self.deadline - time.monotonic())
            )[0]:
                raise TimeoutError("window probe timed out")
            part = os.read(self.child.stdout.fileno(), 65536)
            if not part:
                raise RuntimeError(
                    "window probe: "
                    + self.child.stderr.read().decode(errors="replace").strip()
                )
            frame.extend(part)
        try:
            return json.loads(frame)
        except ValueError as e:
            raise RuntimeError("invalid window probe response") from e

    def tree(self, visible=False, walk=True, **kwargs):
        tree = self.call("tree", walk=walk, **kwargs)
        self.bounds = WindowBounds(**tree["bounds"]) if tree["bounds"] else None
        self.fullscreen = tree["fullscreen"]
        self.exists = tree["exists"]
        nodes = map(Node, tree["nodes"])
        return [n for n in nodes if not visible or n.visible(self.bounds)]

    def frame(self, **args):
        self.tree(walk=False, **args)
        return self.bounds

    def focus(self, pili=False):
        self.call("focus", enhanced=pili)

    def action(self, n, action="AXPress"):
        return self.call("action", index=n.index, action=action)

    def click(self, n):
        if self.action(n):
            return True
        if not n.rect or min(n.rect.width_pt, n.rect.height_pt) <= 0:
            return False
        self.call("click", point=point(n.rect))
        return True

    def hover(self, b, x, y, warp=False):
        self.call("hover", point=point(b, x, y), warp=warp)

    def reveal(self, warp):
        if b := self.frame():
            for x, y in ((0.31, 0.28), (0.36, 0.31)):
                self.hover(b, x, y, warp)
                time.sleep(0.05)
            return b

    def scale(self, window, small):
        info = self.call("capture-info", window=window)
        if info and info["width"] > 0:
            return capture_scale(info["width"], small, info["native"])

    def ocr(self, window, **args):
        scale = self.scale(window, False)
        if scale is None:
            return []
        return [
            (WindowBounds(**r["bounds"]), r["text"])
            for r in self.call("ocr", window=window, scale=scale, **args)
        ]

    def missing_dimensions(self):
        if not self.call("vision-available"):
            raise RuntimeError(
                "无法读取解码分辨率，屏幕文字识别需要 macOS 14 或更高版本"
            )
        if not screen_capture_access():
            raise RuntimeError(
                "无法从辅助功能读取解码分辨率，备用文字识别需要屏幕录制权限"
            )
        raise RuntimeError("无法读取实际解码分辨率")


def resize(app, b):
    def main_window():
        app.frame(standard=True)
        if app.exists:
            return True

    wait(main_window, "no AX main window")

    def candidates():
        return visible_windows(lambda p: p == app.pid)

    def match():
        entries = candidates()
        if len(entries) == 1:
            return entries[0][1]
        if rect := app.frame(standard=True):
            return next((i for _, i, r in entries if near(rect, r)), None)

    window = wait(match, "cannot match main window to CGWindowList")

    def settle(test):
        previous = None
        stable = 0

        def current():
            nonlocal previous, stable
            rect = next((r for _, i, r in candidates() if i == window), None)
            if not rect:
                return None
            stable = stable + 1 if previous == rect else 0
            previous = rect
            if test(rect) or stable >= 8:
                return rect

        return wait(current, "window geometry did not settle")

    app.call("resize", point=[b.width_pt, b.height_pt])
    settle(lambda r: (r.width_pt, r.height_pt) == (b.width_pt, b.height_pt))
    app.call("reposition", point=[b.x_pt, b.y_pt])
    return window, settle(lambda r: (r.x_pt, r.y_pt) == (b.x_pt, b.y_pt))


def align(pid, requested):
    for _ in range(3):
        with App(pid) as app:
            window, actual = resize(app, requested)
        if (
            actual.width_pt == requested.width_pt
            and actual.height_pt == requested.height_pt
        ):
            return window
        time.sleep(0.25)
    raise RuntimeError("window did not match requested dimensions")


def open_bvid(pid, bvid, title):
    with App(pid, 25) as app:
        app.focus()

        def search():
            fields = [n for n in app.tree() if n.role in ("AXTextField", "AXComboBox")]
            for n in fields:
                if any("搜索" in s or "search" in s.lower() for s in n.labels):
                    return n
            return next(
                (
                    n
                    for n in fields
                    if n.rect and app.bounds and n.rect.y_pt < app.bounds.y_pt + 135
                ),
                None,
            )

        field = wait(search, "Bilibili search field is not accessible")
        if field.rect:
            app.call("click", point=point(field.rect))
        time.sleep(0.2)

        def accepted():
            if any(n.role == "AXTextField" and n.value == bvid for n in app.tree()):
                return True

        if not app.call("edit", index=field.index, text=bvid) and not accepted():
            app.call("replace", text=bvid)
            wait(accepted, "Bilibili search rejected BV")
        time.sleep(0.2)
        app.call("enter")

        def result():
            fallback = None
            for n in app.tree(all=True):
                if n.rect and n.rect.width_pt > 0:
                    if bvid in n.path.split("/"):
                        return n
                    if title in n.labels and fallback is None:
                        fallback = n
            return fallback

        if not app.click(
            wait(result, "Bilibili search did not expose the exact video result")
        ):
            raise RuntimeError("could not select video")


def open_piliplus(pid, url):
    with App(pid) as app:
        app.focus(True)

        def editor():
            return next((n for n in app.tree(True) if n.role == "AXTextField"), None)

        if not editor():

            def search():
                return max(
                    (n for n in app.tree(True) if n.named("搜索")),
                    key=lambda n: n.role == "AXButton",
                    default=None,
                )

            app.click(
                wait(search, "PiliPlus search control is not visible; use --guided")
            )
        field = wait(editor, "PiliPlus search field did not open; use --guided")
        if not field.focused:
            app.click(field)
            app.call("focus-field", index=field.index)
        app.call("replace", text=url)
        wait(
            lambda: True if (n := editor()) and n.value == url else None,
            "PiliPlus rejected the video URL; use --guided",
        )
        app.call("enter")


def position(pid, window, target, duration=None):
    with App(pid) as app:
        if target == TargetName.Piliplus:
            app.focus(True)
            if app.reveal(True):
                time.sleep(0.18)
                for n in app.tree(True):
                    if (v := piliplus_clock(n.labels)) is not None:
                        return v
        elif b := app.frame():
            if duration is not None:
                app.hover(b, 0.35, 0.42)
                time.sleep(0.22)
                slider = next(
                    (
                        n
                        for n in app.tree()
                        if n.role == "AXSlider" and n.named("播放进度")
                    ),
                    None,
                )
                if slider:
                    with suppress(TypeError, ValueError):
                        fraction = float(slider.value)
                        if 0 <= fraction <= 1:
                            return fraction * duration
            app.hover(b, 0.32, 0.4)
            time.sleep(0.04)
            app.hover(b, 0.35, 0.42)
            time.sleep(0.2)
            if (v := clock(rows(app.tree()))) is not None:
                return v
        return clock(app.ocr(window, clock=True), True)


def moving(pid, window):
    with App(pid) as app:
        if not (b := app.frame()):
            return False
        app.hover(b, 0.38, 0.4)
        time.sleep(0.24)
        nodes = app.tree()
        if not all(
            any(n.named(label) for n in nodes) for label in ("暂停", "播放进度")
        ):
            return False
        scale = app.scale(window, True)
        return scale is not None and app.call("motion", window=window, scale=scale)


def start_playback(pid, target):
    with App(pid) as app:
        pili = target == TargetName.Piliplus
        app.focus(pili)
        nodes = app.tree(pili)
        b = app.bounds
        if pili and b:
            for n in nodes:
                if n.role == "AXButton" and n.named("播放", "立即播放", "继续播放"):
                    return app.click(n)
            x, y = point(b, 0.2, 0.2)
            for n in nodes:
                r = n.rect
                if (
                    n.role == "AXImage"
                    and n.named("播放")
                    and r.x_pt < x
                    and r.y_pt < y
                    and r.width_pt >= b.width_pt * 0.5
                    and r.height_pt >= b.height_pt * 0.3
                ):
                    if not app.action(n):
                        app.call("click", point=point(b, 0.33, 0.29))
                    return True
            return False
        for n in nodes:
            if n.role == "AXButton" and any(
                s in ("播放", "播放视频", "Play", "Play video")
                or s.startswith("继续播放")
                for s in n.labels
            ):
                return app.click(n)
        if (
            target == TargetName.Giligili
            and b
            and not any(
                s in ("暂停", "无法播放", "需要登录", "游客不可播放")
                for n in nodes
                for s in n.labels
            )
        ):
            app.call("click", point=point(b, 0.43, 0.43))
            return True
        return False


def header_button(nodes, b, settings, fullscreen):
    labels = ("更多设置",) if settings else ("开启弹幕", "关闭弹幕")
    if node := next((n for n in nodes if n.named(*labels)), None):
        return node
    header = sorted(
        (
            n
            for n in nodes
            if n.role == "AXButton"
            and 39 <= n.rect.width_pt <= 45
            and 31 <= n.rect.height_pt <= 37
            and mid_y(n.rect) < b.y_pt + 100
        ),
        key=lambda n: n.rect.x_pt,
        reverse=True,
    )
    if not header or header[-1].rect.x_pt >= b.x_pt + 60:
        return None
    header = [n for n in header if abs(mid_y(n.rect) - mid_y(header[-1].rect)) <= 6]
    if len(header) >= 4:
        return header[0 if settings else 2 if fullscreen else 3]


def reveal_button(app, settings):
    for attempt in range(4):
        if b := app.reveal(attempt > 0):
            time.sleep(0.35)
            if n := header_button(app.tree(True), b, settings, app.fullscreen):
                return n


def pili_button(app, window):
    button = require(reveal_button(app, False), "找不到 PiliPlus 弹幕开关")
    b = require(app.bounds, "无法定位 PiliPlus 窗口")
    x, y = point(require(button.rect, "无法定位 PiliPlus 弹幕开关"))
    app.call("hover", point=[x, y], warp=True)
    time.sleep(0.8)
    states = {"开启弹幕": False, "关闭弹幕": True}
    if app.fullscreen:
        for _, label in app.ocr(window, crop=[x - b.x_pt, y - b.y_pt, b.width_pt]):
            if label.strip() in states:
                return button, states[label.strip()]
    for r, label in app.ocr(window):
        u, v = point(r)
        a, c = point(b, u, 1 - v)
        if abs(a - x) <= 30 and 0 <= c - y < 80 and label.strip() in states:
            return button, states[label.strip()]
    raise RuntimeError("无法确认 PiliPlus 弹幕开关提示")


def danmaku(pid, window, target, enabled=None):
    if target not in (TargetName.Piliplus, TargetName.Giligili):
        raise ValueError(f"不支持的弹幕控制目标 {target}")
    with App(pid) as app:
        if target == TargetName.Piliplus:
            app.focus(True)
            button, state = pili_button(app, window)
            if enabled is not None and enabled != state:
                if not app.click(button):
                    raise RuntimeError("无法切换 PiliPlus 弹幕")
                time.sleep(0.3)
                return pili_button(app, window)[1]
            return state
        if enabled is not None:
            app.focus()
        b = app.frame()
        if not app.exists:
            raise RuntimeError("找不到 GiliGili 播放窗口")
        require(b, "无法定位 GiliGili 播放器")
        app.hover(b, 0.32, 0.4)
        time.sleep(0.05)
        app.hover(b, 0.35, 0.42)

        def toggle():
            for n in app.tree():
                if n.named("关闭弹幕", "开启弹幕"):
                    return n, n.named("关闭弹幕")

        button, state = wait(toggle, "找不到 GiliGili 弹幕开关")
        if enabled is not None and enabled != state:
            if not app.click(button):
                raise RuntimeError("无法切换 GiliGili 弹幕")
            return wait(
                lambda: enabled if (t := toggle()) and t[1] == enabled else None,
                "GiliGili 弹幕开关未响应",
            )
        return state


def pili_details(app):
    for _ in range(5):
        nodes = app.tree()
        if not app.exists:
            raise RuntimeError("PiliPlus player missing")
        b = require(app.bounds, "PiliPlus window bounds missing")
        if info := next(
            (n for n in nodes if n.role == "AXButton" and n.named("播放信息")), None
        ):
            if info.rect and info.rect.height_pt > 1:
                app.click(info)
            else:
                app.action(info)
            time.sleep(0.42)
            nodes = app.tree(True)
            if any(n.named("Resolution", "确定") for n in nodes):
                return nodes
        pane = next(
            (
                n
                for n in app.tree(True)
                if n.rect.x_pt >= point(b)[0]
                and n.rect.height_pt > b.height_pt / 2
                and n.role in ("AXScrollArea", "AXList")
            ),
            None,
        )
        if not pane or not app.action(pane, "AXScrollDownByPage"):
            app.call("scroll", point=point(b, 0.81, 0.5), warp=True)
        time.sleep(0.24)
    raise RuntimeError("PiliPlus playback information is not accessible")


def pili_dimensions(app, window, require_avc):
    app.focus(True)
    button = require(
        reveal_button(app, True), "PiliPlus player settings button is not visible"
    )
    if not app.click(button):
        raise RuntimeError("cannot click PiliPlus settings")
    time.sleep(0.42)
    wait(
        lambda: next(
            (
                n
                for n in app.tree(True)
                if n.named("选择画质", "播放顺序", "加载字幕", "CDN 设置", "播放信息")
            ),
            None,
        ),
        "PiliPlus settings did not open",
    )
    try:
        if require_avc and not any(n.named("当前解码格式 AVC") for n in app.tree(True)):
            raise RuntimeError("请在 PiliPlus 选择对应画质和 AVC 解码格式")
        nodes = pili_details(app)
        label = next((n for n in nodes if n.named("Resolution")), None)
        result = next(filter(None, map(size, label.labels)), None) if label else None
        result = (
            result
            or labeled_size(rows(nodes, 100), "Resolution")
            or labeled_size(app.ocr(window), "Resolution")
        )
        ok = next((n for n in nodes if n.named("确定")), None)
        if not ok or not app.click(ok):
            raise RuntimeError("PiliPlus playback information could not be dismissed")
    except RuntimeError:
        app.call("escape")
        raise
    time.sleep(0.42)
    if any(n.named("播放信息", "播放顺序") for n in app.tree(True)):
        app.call("escape")
        time.sleep(0.45)
    return result or app.missing_dimensions()


def dimensions(pid, window, target, require_avc=False):
    with App(pid) as app:
        if target == TargetName.Piliplus:
            return pili_dimensions(app, window, require_avc)
        app.focus()
        app.hover(require(app.frame(), "player window missing"), 0.36, 0.39)
        time.sleep(0.18)
        app.call("toggle-info")
        non_avc = None
        started = time.monotonic()
        try:
            for attempt in range(6):
                time.sleep(0.15)
                stream = video_stream(rows(app.tree(), 60), require_avc)
                if (not stream or stream.text is not None) and attempt >= 2:
                    stream = video_stream(app.ocr(window), require_avc) or stream
                if stream:
                    if stream.text is None:
                        return stream.width, stream.height
                    non_avc = stream
                if time.monotonic() - started >= 4:
                    break
        finally:
            app.call("toggle-info")
        if non_avc:
            raise RuntimeError(
                f"检测到 GiliGili 视频流为「{non_avc.text}」（{non_avc.width}×{non_avc.height}），不是 H.264（AVC）；请在设置中将 AVC 设为优先并避免自动切到 HDR/HEVC"
            )
        if require_avc:
            raise RuntimeError(
                "请确认 GiliGili 视频流为 H.264（AVC），并启用播放统计读取权限"
            )
        app.missing_dimensions()


def enter_native(pid, target):
    with App(pid) as app:
        app.focus()
        b = app.frame()
        if not app.exists:
            raise RuntimeError("无法定位播放窗口")
        if app.fullscreen:
            raise RuntimeError("请从窗口模式开始 4K 测试")
        if target == TargetName.Piliplus:
            app.focus(True)
            nodes = app.tree(True)
            if (
                any(n.named("Github") for n in nodes)
                and any(n.named("不再提醒") for n in nodes)
                and (cancel := next((n for n in nodes if n.named("取消")), None))
            ):
                if not app.click(cancel):
                    raise RuntimeError("无法关闭 PiliPlus 更新提示")
                time.sleep(0.6)
            b = require(app.reveal(True), "无法显示 PiliPlus 播放控件")

            def locate():
                nodes = app.tree(True)
                right = header_button(nodes, b, True, app.fullscreen)
                bottom = next((n for n in nodes if n.named("暂停")), None)
                if right and bottom:
                    x, y = point(right.rect)
                    u, v = point(bottom.rect)
                    if x > u and v > y:
                        return x, v

            pos = wait(locate, "无法定位 PiliPlus 正在播放的视频")
            app.call("hover", point=pos, warp=True)
            time.sleep(0.75)
            app.call("click", point=pos)
            return
        app.hover(require(b, "无法定位播放器"), 0.35, 0.42)

        def find():
            return next(
                (
                    n
                    for n in app.tree()
                    if n.role == "AXButton"
                    and n.named("全屏", "进入全屏", "Fullscreen", "Enter Full Screen")
                    and n.rect
                    and min(n.rect.width_pt, n.rect.height_pt) > 0
                    and n.subrole != "AXFullScreenButton"
                ),
                None,
            )

        if not app.click(wait(find, f"找不到 {target} 播放器全屏按钮")):
            raise RuntimeError(f"无法点击 {target} 播放器全屏按钮")


def hidden(pid, target):
    with App(pid) as app:
        pili = target == TargetName.Piliplus
        nodes = app.tree(pili)
        if not app.exists:
            raise RuntimeError("播放器窗口已关闭")
        if not app.fullscreen:
            raise RuntimeError("播放器未进入系统全屏")
        if pili:
            return any(piliplus_clock(n.labels) is not None for n in nodes) and not any(
                n.named("暂停", "更多设置") for n in nodes
            )
        return not any(n.named("播放进度", "退出全屏") for n in nodes)


@dataclass(frozen=True)
class Viewport:
    window: int
    pixels: list[int]

    def check(self, pid, display):
        d = require(probe("primary-display"), "无法读取主屏")
        if (
            d["id"] != display.id
            or d["width_px"] != display.backing_px.width
            or d["height_px"] != display.backing_px.height
            or d.get("refresh_hz") not in (None, display.refresh_hz)
            or d["scale"] != display.scale
        ):
            raise RuntimeError("4K 播放期间主屏、分辨率、缩放或刷新率变化")
        if viewport(pid, display) != self:
            raise RuntimeError("4K 播放期间播放器退出全屏或窗口变化")


def viewport(pid, display):
    windows = visible_windows(lambda p: p == pid)
    with App(pid) as app:
        if b := app.frame():
            for _, window, r in windows:
                if near(r, b) and any(
                    area and matches(r, area, app.fullscreen)
                    for area in (display.bounds_pt, display.fullscreen_safe_area_pt)
                ):
                    return Viewport(
                        window,
                        [
                            int(v * display.scale + 0.5)
                            for v in (r.width_pt, r.height_pt)
                        ],
                    )


def wait_for_window(pid, display):
    since = time.monotonic()
    deadline = since + 8
    previous = None
    while True:
        check_interrupted()
        current = viewport(pid, display)
        if current != previous:
            previous = current
            since = time.monotonic()
        elif current and time.monotonic() - since >= 0.85:
            return current
        if time.monotonic() >= deadline:
            raise TimeoutError("播放器未在主屏稳定全屏")
        wait_until(time.monotonic() + 0.08)


def leave(pid, display):
    if not viewport(pid, display):
        return
    with App(pid) as app:
        app.focus()
        app.call("escape")
        start = since = time.monotonic()
        fallback = False

        def left():
            nonlocal fallback, since
            if not fallback and time.monotonic() - start >= 2:
                fallback = True
                if app.frame() and app.fullscreen:
                    app.call("unfullscreen")
            if viewport(pid, display) or not visible_windows(lambda p: p == pid):
                since = time.monotonic()
            if time.monotonic() - since >= 0.4:
                return True

        wait(left, "退出播放器全屏超时")


def window_request(pid, request):
    match request:
        case {"Resize": bounds}:
            with App(pid) as app:
                return resize(app, WindowBounds(**bounds))
        case {"EnterFullscreen": target}:
            return enter_native(pid, TargetName(target))
        case "LeaveFullscreen":
            with App(pid) as app:
                app.focus()
                app.call("escape")
        case {"ControlsHidden": target}:
            return hidden(pid, TargetName(target))
        case {"OpenBvid": {"bvid": bvid, "title": title}}:
            return open_bvid(pid, bvid, title)
        case {"OpenPiliPlus": url}:
            return open_piliplus(pid, url)
        case {"Position": {"window": window, "piliplus": pili} as args}:
            return position(
                pid,
                window,
                TargetName.Piliplus if pili else TargetName.Giligili,
                args.get("duration"),
            )
        case {"Danmaku": {"window": window, "target": target} as args}:
            return danmaku(pid, window, TargetName(target), args.get("enabled"))
        case {"Motion": window}:
            return moving(pid, window)
        case {"Play": target}:
            return start_playback(pid, TargetName(target))
        case {"Dimensions": {"window": window, "piliplus": pili, "require_avc": avc}}:
            return dimensions(
                pid, window, TargetName.Piliplus if pili else TargetName.Giligili, avc
            )
        case _:
            raise ValueError("invalid window probe request")


def run(pid, request):
    result = window_request(pid, json.loads(request))
    sys.stdout.write(
        json.dumps(json_value(result), separators=(",", ":"), ensure_ascii=False)
    )
