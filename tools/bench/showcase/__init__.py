import json
import sys
from datetime import UTC, datetime
from enum import StrEnum
from pathlib import Path

from ..core import TargetName, Video, json_value
from ..core.metrics import sample_usage
from ..core.process import sleep
from ..platform import install_interrupt_handler
from ..report import ensure
from ..report.showcase import (
    DESKTOP_CLIENTS,
    HOME_SAMPLE_SECS,
    PLAY_SAMPLE_SECS,
    PLAY_SETTLE_SECS,
    Benchmark,
    Client,
    PlaybackTiming,
    Usage,
    render_single_markdown,
)


class Load(StrEnum):
    Daily = "1080p"
    FourK = "4K"
    Dense = "密集弹幕（人工确认）"

    def label(self):
        return self.value

    def matches(self, width, height):
        short, long = sorted((width, height))
        if self == Load.Dense:
            return short > 0
        if self == Load.Daily:
            return short == 1080 and long <= 1920
        return short == 2160 and long <= 4096

    def validate(self, width, height, *, guided=False):
        suffix = "，请用 --guided 手动选择画质" if guided else ""
        ensure(
            self.matches(width, height),
            f"要求 {self}，实际解码 {width}×{height}{suffix}",
        )


def run_options_targets(args):
    if getattr(args, "all_targets", False) or getattr(args, "all", False):
        return [c[0] for c in DESKTOP_CLIENTS]
    return [TargetName.Giligili]


def settle(warmup, seconds):
    print(f"等待 {warmup} 秒后采样 {seconds} 秒…", file=sys.stderr)
    sleep(warmup)


def sample(session, root, seconds, check):
    cpu, memory, _ = sample_usage(session, root, seconds, check)
    return Usage(cpu, memory)


def client(name, version, seconds, package_id=None, package_mb=None, scroll=False):
    return Client(
        name=name,
        version=version,
        package_id=package_id,
        package_mb=package_mb,
        cold_s=[],
        home=[],
        playback_timing=PlaybackTiming(PLAY_SETTLE_SECS, seconds),
        four_k_version=None,
        four_k_window_px=None,
        danmaku=None,
        daily=[],
        four_k=[],
        scroll=[] if scroll else None,
    )


def environment(env, *labels):
    parts = [
        env.chip,
        f"{env.memory_bytes >> 30} GB" if env.memory_bytes else None,
        *labels,
    ]
    return " · ".join(p for p in parts if p)


def benchmark(
    args,
    platform,
    clients,
    environment,
    memory_metric,
    *,
    commit=None,
    size=None,
    fullscreen=None,
    codec="H.264（AVC）",
):
    return Benchmark(
        platform,
        commit,
        size,
        fullscreen,
        memory_metric,
        environment,
        datetime.now(UTC).astimezone().date().isoformat(),
        args.daily,
        args.four_k,
        codec,
        None,
        args.seconds or HOME_SAMPLE_SECS,
        clients,
    )


def save(result, out):
    out = Path(out)
    single = result.platform == "linux"
    if single:
        result.validate_giligili()
    else:
        result.validate()
    out.mkdir(parents=True, exist_ok=True)
    path = out / "benchmark.json"
    path.write_text(
        json.dumps(json_value(result), ensure_ascii=False, indent=2, allow_nan=False),
        encoding="utf-8",
    )
    print(path)
    if single:
        md = out / "BENCHMARK.md"
        md.write_text(render_single_markdown(result), encoding="utf-8")
        print(md)
    else:
        result.write(out)


def scenarios(args, command):
    if command == "run":
        daily = Video.from_bvid(args.daily)
        four_k = Video.from_bvid(args.four_k)
        return [
            ("cold-start", None, None, 0),
            ("home", None, None, args.seconds or HOME_SAMPLE_SECS),
            ("daily", daily, Load.Daily, args.seconds or PLAY_SAMPLE_SECS),
            ("four_k", four_k, Load.FourK, args.seconds or PLAY_SAMPLE_SECS),
        ]
    if command in ("cold-start", "home", "scroll"):
        return [
            (command, None, None, getattr(args, "seconds", None) or HOME_SAMPLE_SECS)
        ]
    ensure(command in ("online-1080p", "stress", "4k"), f"未知场景 {command}")
    load = Load.Daily if command == "online-1080p" else Load.FourK
    if command in ("stress", "4k") and getattr(args, "dense_danmaku", False):
        load = Load.Dense
    return [
        (command, Video.from_bvid(args.bvid), load, args.seconds or PLAY_SAMPLE_SECS)
    ]


def run(args):
    if args.showcase_command == "android":
        from . import android as backend
    elif sys.platform == "linux":
        from . import linux as backend
    elif sys.platform == "darwin":
        from . import macos as backend
    else:
        raise ValueError("桌面 showcase 仅支持 Linux 和 macOS")
    install_interrupt_handler()
    return backend.run(args)
