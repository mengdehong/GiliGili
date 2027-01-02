import json
import sys
from dataclasses import dataclass
from http.client import HTTPException
from time import monotonic
from urllib.parse import urlencode
from urllib.request import urlopen

from ..core import DanmakuState, TargetName, Video
from ..core.process import sleep
from ..platform import check_interrupted
from ..report import ensure
from ..report.showcase import DESKTOP_CLIENTS
from . import Load


def validate_options(targets):
    ensure(
        set(targets) <= {c[0] for c in DESKTOP_CLIENTS},
        "在线播放测试支持 Chrome、GiliGili、哔哩哔哩和 PiliPlus",
    )


@dataclass
class PublicVideo:
    title: str
    duration: float


@dataclass
class Reply:
    code: int
    data: dict | None = None

    def select(self, part):
        ensure(
            type(self.code) is int and -(2**63) <= self.code < 2**63,
            "invalid public video response",
        )
        ensure(self.code == 0, f"public video request failed (code {self.code})")
        ensure(isinstance(self.data, dict), "missing public video data")
        title = self.data.get("title")
        ensure(isinstance(title, str) and title.strip(), "empty public video title")
        duration = self.data.get("duration")
        ensure(type(duration) in (int, float), "invalid public video duration")
        pages = self.data.get("pages")
        if pages is None:
            pages = []
        ensure(
            isinstance(pages, list)
            and all(
                isinstance(p, dict)
                and type(p.get("page")) is int
                and 0 <= p["page"] < 2**32
                and type(p.get("duration")) in (int, float)
                for p in pages
            ),
            "invalid public video response",
        )
        ensure(type(part) is int and 1 <= part < 2**32, "missing requested video part")
        if pages or part != 1:
            page = next((p for p in pages if p["page"] == part), None)
            ensure(page is not None, "missing requested video part")
            duration = page["duration"]
        ensure(
            0 < duration <= sys.float_info.max,
            "invalid public video duration",
        )
        return PublicVideo(title, float(duration))


def public_video(video):
    query = urlencode({"bvid": video.bvid})
    with urlopen(
        "https://api.bilibili.com/x/web-interface/view?" + query, timeout=7
    ) as response:
        data = json.load(response)
    ensure(isinstance(data, dict), "invalid public video response")
    return Reply(data.get("code"), data.get("data")).select(video.part_number())


@dataclass
class Progress:
    position: float
    at: float

    def verify(self, end):
        elapsed = end.at - self.at
        advanced = end.position - self.position
        ensure(
            advanced > 0 and elapsed * 0.85 - 1 <= advanced <= elapsed * 1.15 + 1,
            f"采样期间播放进度异常（{elapsed:.1f} 秒内前进 {advanced:.1f} 秒）",
        )


def wait_for_playback(browser, page, automatic, timeout=45):
    deadline = monotonic() + timeout
    previous = None
    while True:
        check_interrupted()
        video = browser.video_state(page, automatic)
        if video:
            if (
                not video.paused
                and previous is not None
                and video.time - previous >= 0.45
            ):
                return video
            if video.paused or previous is None or video.time < previous:
                previous = video.time
        ensure(
            monotonic() < deadline, f"no sustained player playback within {timeout}s"
        )
        sleep(0.25)


@dataclass
class Playback:
    video: Video
    load: Load
    guided: bool
    require_avc: bool

    def prepare(self, session, pid):
        from ..platform.macos import capture
        from ..platform.macos.geometry import WindowSize
        from ..platform.macos.observation import confirm

        target = session.target.name
        browser = session.devtools
        url = self.video.web_url()
        duration = None
        if target == TargetName.Giligili:
            try:
                duration = public_video(self.video).duration
            except (OSError, HTTPException, ValueError):
                check_interrupted()
        if self.guided:
            mode = (
                "请保持窗口播放，测试会自动进入播放器全屏。"
                if self.load == Load.FourK
                else ""
            )
            codec = " H.264（AVC）" if self.require_avc else ""
            print(
                f"请在 {target} 播放 {url}，确认 {self.load}{codec} 正在播放后按回车。{mode}",
                file=sys.stderr,
            )
            confirm()
        elif target == TargetName.Bilibili:
            title = public_video(self.video).title
            ensure(browser, "无法连接官方播放器")
            try:
                browser.open_desktop_video(self.video.bvid, title)
            except (OSError, RuntimeError, ValueError, TypeError):
                check_interrupted()
                capture.open_bvid(pid, self.video.bvid, title)
        elif target == TargetName.Piliplus:
            capture.open_piliplus(pid, url)
        page = None
        if browser:
            page = (
                browser.page(url)
                if target == TargetName.Chrome
                else browser.active_player_page()
            )
            if self.require_avc:
                browser.watch_codec(page)
            state = wait_for_playback(browser, page, not self.guided)
            if not self.guided and (
                not self.load.matches(state.width, state.height)
                or (
                    self.load == Load.FourK
                    and self.require_avc
                    and browser.video_codec != "h264"
                )
            ):
                ensure(self.load != Load.Dense, "请确认密集弹幕")
                ensure(
                    browser.select_quality(
                        page, 80 if self.load == Load.Daily else 120
                    ),
                    f"无法选择 {self.load}，请检查登录状态或用 --guided 手动选择",
                )
        window = capture.align(pid, WindowSize.DEFAULT.bounds())
        player = Player(session, self, pid, window, page, duration)
        if page is None:
            player.wait_native()
        return player


@dataclass
class Player:
    session: object
    play: Playback
    pid: int
    window: int
    page: object
    duration: float | None
    viewport: object = None
    display: object = None

    @property
    def target(self):
        return self.session.target.name

    @property
    def browser(self):
        ensure(self.session.devtools, "播放器连接已断开")
        return self.session.devtools

    def position(self):
        from ..platform.macos import capture

        return capture.position(self.pid, self.window, self.target, self.duration)

    def wait_native(self):
        from ..platform.macos import capture

        start = monotonic()
        previous = None
        attempted = False
        while True:
            check_interrupted()
            position = self.position()
            now = monotonic()
            if position is not None:
                if (
                    previous
                    and position > previous.position
                    and (
                        self.target != TargetName.Piliplus
                        or position - previous.position <= now - previous.at + 1
                    )
                ):
                    return
                previous = Progress(position, now)
            if (
                self.target == TargetName.Giligili
                and (self.duration is None or now - start >= 4)
                and capture.moving(self.pid, self.window)
            ):
                return
            if not self.play.guided and not attempted and now - start >= 3:
                attempted = capture.start_playback(self.pid, self.target)
            ensure(
                now - start < 45,
                "no advancing native player clock within 45s; use --guided if playback needs interaction",
            )
            sleep(0.5)

    def danmaku(self, desired=None):
        from ..platform.macos import capture

        if self.page is not None:
            state = self.browser.danmaku(self.page, desired)
        else:
            enabled = None if desired is None else desired == DanmakuState.On
            state = (
                DanmakuState.On
                if capture.danmaku(self.pid, self.window, self.target, enabled)
                else DanmakuState.Off
            )
        ensure(desired is None or state == desired, "弹幕开关未切换到指定状态")
        return state

    def with_danmaku_off(self, measure):
        if self.play.load == Load.Dense:
            return measure()
        initial = self.danmaku()
        if initial == DanmakuState.Off:
            return measure()
        try:
            self.danmaku(DanmakuState.Off)
            return measure()
        finally:
            try:
                self.danmaku(initial)
            except (OSError, ValueError, RuntimeError) as e:
                raise RuntimeError(f"恢复 {self.target} 弹幕开关失败，{e}") from e

    def measure(self, display, measure):
        from ..platform.macos import capture

        if self.play.load != Load.FourK:
            return self.with_danmaku_off(measure), None
        ensure(display, "缺少 4K 主屏信息")
        try:
            if self.page is not None:
                self.browser.enter_fullscreen(self.page)
            else:
                capture.enter_native(self.pid, self.target)
            self.viewport = capture.wait_for_window(self.pid, display)
            self.display = display
            self.window = self.viewport.window
            w, h = self.viewport.pixels
            print(f"播放器全屏 {w}×{h} px", file=sys.stderr)
            return self.with_danmaku_off(measure), self.viewport.pixels
        finally:
            capture.leave(self.pid, display)

    def controls_hidden(self):
        from ..platform.macos import capture

        if self.page is not None:
            return self.browser.fullscreen_ready(self.page)
        return capture.hidden(self.pid, self.target)

    def wait_for_controls(self):
        deadline = monotonic() + 10
        while not self.controls_hidden():
            ensure(monotonic() < deadline, "播放器未保持全屏或控制栏未隐藏")
            sleep(0.25)

    def web(self):
        video = self.browser.video_state(self.page, False)
        ensure(video, "未检测到播放器")
        ensure(not video.paused and not video.seeking, "播放暂停或正在跳转")
        self.play.load.validate(video.width, video.height, guided=True)
        if self.play.require_avc:
            codec = self.browser.video_codec
            ensure(codec, "无法读取播放器视频编码")
            ensure(codec == "h264", f"实际编码为 {codec}，请将播放策略调整为 AVC")
        return video

    def check(self, session):
        if self.viewport:
            self.viewport.check(self.pid, self.display)
            if self.page is not None:
                ensure(self.controls_hidden(), "播放器已退出全屏或控制栏可见")
        if self.page is not None:
            self.web()

    def progress(self):
        from ..platform.macos import capture

        if self.play.load != Load.Dense:
            ensure(self.danmaku() == DanmakuState.Off, "播放期间弹幕未关闭")
        if self.page is not None:
            return Progress(self.web().time, monotonic())
        size = capture.dimensions(
            self.pid, self.window, self.target, self.play.require_avc
        )
        self.play.load.validate(*size, guided=True)
        deadline = monotonic() + 3
        while monotonic() < deadline:
            check_interrupted()
            if (position := self.position()) is not None:
                return Progress(position, monotonic())
            sleep(0.25)
        raise RuntimeError("native playback clock disappeared during sampling")
