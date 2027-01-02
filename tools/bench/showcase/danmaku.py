import json
import plistlib
import shutil
import subprocess
import sys
from dataclasses import dataclass
from pathlib import Path
from tempfile import TemporaryDirectory
from time import monotonic

from ..core import TargetName, Video, app_version, json_value
from ..core.metrics import median
from ..core.process import sleep
from ..platform.macos.commands import check_background, probe
from ..report import Dimensions, decode, ensure
from ..report.showcase import Usage
from .macos import HOST, run_rounds, sample, wait_for_window_matching

VIDEO = "BV1yt4y1Q7SS"
START = 56
SECONDS = 15
PREROLL = 26
RESOLUTION = (1920, 816)


def settings(enabled):
    return {
        "auto_check_updates": False,
        "watch_sync_enabled": False,
        "media": {
            "volume": {"level": 0, "limit": 100},
            "video_quality": {"fixed": "P1080"},
            "codecs": ["Avc", "Hevc", "Av1"],
        },
        "danmaku": {
            "enabled": enabled,
            "area": 100,
            "opacity": 100,
            "font_size": 21,
            "line_height": 10,
            "massive": True,
            "fixed_to_scroll": True,
            "fixed_speed": True,
            "scroll_duration": 200,
            "fixed_duration": 200,
            "merge": False,
            "cloud_level": 0,
            "blocked": [],
            "rules": [],
            "avoid_subjects": True,
        },
    }


@dataclass
class Frame:
    position: float
    enabled: bool
    resolution: Dimensions
    codec: str
    cues: int
    interval_cues: int
    fps: float | None
    window: list[float]

    def verify(self, enabled):
        ensure(
            tuple(self.resolution) == RESOLUTION and self.codec == "h264",
            f"要求 1080P H.264，实际 {self.resolution} {self.codec}",
        )
        ensure(self.enabled == enabled, "弹幕开关与预设不符")
        active = (
            0 < self.interval_cues <= self.cues
            and self.fps is not None
            and self.fps > 0
        )
        ensure(
            active if enabled else self.fps is None,
            f"弹幕重绘状态与预设不符，弹幕数 {self.cues}，帧率 {self.fps}",
        )


@dataclass
class Reading:
    round: int
    enabled: bool
    before: Frame
    after: Frame
    usage: Usage


def latest(path):
    for line in reversed(path.read_bytes().split(b"\n")[:-1]):
        if line.startswith(b"danmaku "):
            try:
                frame = decode(Frame, json.loads(line[8:]))
                ensure(len(frame.window) == 2, "invalid window")
                return frame
            except (ValueError, TypeError, OverflowError) as e:
                raise ValueError("读取播放状态") from e


def measure(session, home, video, iteration, enabled, foreground):
    support = Path("Library/Application Support/giligili")
    config = home / support
    config.mkdir(parents=True)
    (config / "settings.json").write_bytes(json.dumps(settings(enabled)).encode())
    path = home / "events"
    start = monotonic()
    path.touch()
    cmd = ["/usr/bin/open"]
    if not foreground:
        cmd.append("-g")
    cmd.append("-n")
    for entry in (
        f"GILIGILI_PERF_WORKER={'foreground' if foreground else '1'}",
        f"HOME={home}",
        f"GILIGILI_PERF_DANMAKU={video.web_url()}?t={START - PREROLL}",
        f"GILIGILI_PERF_ACCOUNTS={Path.home() / support}",
        f"GILIGILI_PERF_INTERVAL={START}-{START + SECONDS}",
    ):
        cmd.extend(["--env", entry])
    session.launcher = subprocess.Popen([*cmd, "--stdout", path, session.target.path])

    def matches(members):
        ensure(
            b"account-error" not in path.read_bytes(), "请确认已选择播放账号且登录有效"
        )
        if foreground:
            return HOST.has_main_window(members)
        for member in members:
            check_background(member.pid)
        return HOST.has_perf_window(members)

    root = wait_for_window_matching(session, start, matches)

    def check_focus():
        if foreground:
            ensure(
                not probe("check-background", pid=root.pid),
                "测试窗口已离开前台，停止采样",
            )
        else:
            check_background(root.pid)

    while True:
        check_focus()
        before = latest(path)
        if before and before.position >= START:
            break
        ensure(monotonic() - start < PREROLL + 30, "等待播放超时")
        sleep(0.05)
    ensure(b"account-verified" in path.read_bytes().splitlines(), "未验证播放账号")
    before.verify(enabled)
    ensure(before.position < START + 0.6, f"错过采样起点 {before.position}")
    last = before.position

    def check(_):
        nonlocal last
        check_focus()
        frame = latest(path)
        ensure(frame, "未读取到播放状态")
        ensure(
            frame.position > last and frame.window == before.window,
            "播放中断或窗口改变",
        )
        last = frame.position
        frame.verify(enabled)

    usage = sample(session, root, SECONDS, check)
    check_focus()
    after = latest(path)
    ensure(after, "未读取到结束进度")
    after.verify(enabled)
    ensure(
        before.window == after.window
        and abs(after.position - before.position - SECONDS) < 1,
        f"采样进度或窗口异常 {before.position}–{after.position}",
    )
    return Reading(iteration, enabled, before, after, usage)


def worker_target(directory, foreground):
    from ..perf.desktop import build_worker

    worker, _ = build_worker()
    bundle = directory / "DanmakuBench.app"
    contents = bundle / "Contents"
    frameworks = HOST.resolve(TargetName.Giligili).path / "Contents/Frameworks"
    ensure((frameworks / "libmpv.2.dylib").is_file(), "已安装的 GiliGili 缺少 libmpv")
    (contents / "MacOS").mkdir(parents=True)
    (contents / "Frameworks").symlink_to(frameworks, target_is_directory=True)
    shutil.copy(worker, contents / "MacOS/perf-worker")
    plist = {
        "CFBundleIdentifier": "io.github.wenmou.giligili.danmaku-bench",
        "CFBundleExecutable": "perf-worker",
        "CFBundlePackageType": "APPL",
    }
    if not foreground:
        plist["LSUIElement"] = True
    (contents / "Info.plist").write_bytes(plistlib.dumps(plist))
    return HOST.inspect_target(TargetName.Giligili, bundle)


def run(args):
    video = Video.from_bvid(VIDEO)
    out = Path(args.out)
    readings = []
    version = app_version()
    with TemporaryDirectory() as tmp:
        target = worker_target(Path(tmp), args.foreground)
        out.mkdir(parents=True, exist_ok=True)
        with (out / "readings.jsonl").open("w", encoding="utf-8") as samples:

            def collect(session):
                with TemporaryDirectory() as home:
                    row = measure(
                        session, Path(home), video, i, enabled, args.foreground
                    )
                print(
                    json.dumps(json_value(row), allow_nan=False),
                    file=samples,
                    flush=True,
                )
                readings.append(row)
                return (
                    f"弹幕{state}    {row.usage}    区间 {row.after.interval_cues} 条"
                )

            for i in range(1, args.runs + 1):
                for enabled in (i % 2 == 0, i % 2 == 1):
                    state = "开" if enabled else "关"
                    print(
                        f"{VIDEO} 第 {i}/{args.runs} 轮 · 弹幕{state} · 1080P · {START}–{START + SECONDS} s",
                        file=sys.stderr,
                    )
                    run_rounds([target], 1, None, collect)

    def summary(enabled):
        rows = [r.usage for r in readings if r.enabled == enabled]
        return Usage(median(r.cpu for r in rows), median(r.memory_mb for r in rows))

    off, on = summary(False), summary(True)
    cpu = on.cpu - off.cpu
    memory = on.memory_mb - off.memory_mb
    count = median(r.after.interval_cues for r in readings if r.enabled)
    print(f"已验证播放账号 · {START}–{START + SECONDS} 秒弹幕中位数 {count:g} 条")
    path = out / "result.json"
    result = {
        "account": "verified_playback",
        "interval_cues_median": count,
        "video": VIDEO,
        "quality": "1080P",
        "codec": "H.264",
        "version": version,
        "environment": HOST.snapshot(),
        "profile": "release foreground worker"
        if args.foreground
        else "release passive worker",
        "start_s": START,
        "seconds": SECONDS,
        "settings": settings(True),
        "readings": readings,
        "median": {"off": off, "on": on},
        "delta": {"cpu_percentage_points": cpu, "memory_mb": memory},
    }
    path.write_text(
        json.dumps(json_value(result), indent=2, ensure_ascii=False, allow_nan=False),
        encoding="utf-8",
    )
    print(
        f"关闭 {off}\n开启 {on}\n变化 CPU {cpu:+.2f} 个百分点，内存 {memory:+.2f} MB\n{path}"
    )
