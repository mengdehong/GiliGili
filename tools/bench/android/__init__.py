import re
import sys
import time
from dataclasses import dataclass

from ..core.metrics import median
from ..core.process import sleep
from ..platform import install_interrupt_handler
from ..report import ensure
from ..report.perf import Round
from . import adb, flow, frames, home_scroll, inspect, journey, parse, sample, trace
from .adb import ACTIVITY, PACKAGE, Device, Target, valid_serial
from .inspect import allocate, private_file
from .parse import (
    Logs,
    distribution,
    parse_bitmap_memory,
    parse_display_size,
    parse_gpu_image_bytes,
    parse_log_line,
    parse_memory,
    parse_proc,
    parse_refresh,
    parse_thermal,
)

PLAYBACK_PROMPT = "请在测试设备上开始播放 "


def focused(raw):
    return any(
        re.fullmatch(
            r"mCurrentFocus=Window\{[^{}]*\s" + re.escape(ACTIVITY) + r"\}", s.strip()
        )
        for s in raw.splitlines()
    )


@dataclass
class Info:
    label: str
    sdk: int | None
    cores: int | None
    version: str | None
    code: int | None

    @classmethod
    def read(cls, device):
        return cls(
            device.verify(),
            parse.uint(
                device.read(["shell", "getprop", "ro.build.version.sdk"]).strip(), 32
            ),
            parse.uint(
                device.read(["shell", "getconf", "_NPROCESSORS_ONLN"]).strip(), 32
            ),
            *parse.version(device.read(["shell", "dumpsys", "package", PACKAGE])),
        )

    def profile(self, engine):
        target = {
            "GiliGiliPhone": "avd-phone",
            "GiliGiliTablet": "avd-tablet",
            "GiliGiliTV": "avd-tv",
        }.get(self.label, "ace3")
        return f"android-{target}-{engine}"


def aggregate(rows):
    measured = [r for r in rows if not r.get("baseline")]
    stable = [r for r in measured if not r.get("state_changed")] or measured

    def usage(proc):
        return median(
            c["single_core_percent"]
            for r in stable
            if (c := r.get("cpu", {})).get("single_core_percent") is not None
            and (not proc or c.get("source") == "proc")
        )

    cpu = usage(True)
    if cpu is None:
        cpu = usage(False)
    ensure(cpu is not None, "缺少 CPU 样本")
    memory = median(
        n * 1024 / 1e6
        for r in measured
        if (n := r.get("memory", {}).get("pss_kib")) is not None
    )
    ensure(memory is not None, "缺少内存样本")
    result = Round()
    result.add("CPU %", round(cpu * 1e4) / 1e4)
    result.add("Memory MB", round(memory * 1e4) / 1e4)
    return result


def cool_down(device, limit, timeout):
    start = time.monotonic()
    while (device.thermal()["status"] or 0) > limit:
        remaining = timeout - (time.monotonic() - start)
        ensure(remaining > 0, "设备热状态仍超过允许值")
        sleep(min(remaining, 2))


def playback(d, playback_url, prompt_stderr, wait_playback, url, opening):
    logs = Logs()
    if pid := d.pid():
        logs.advance(d.logs(pid))
    d.stop()
    if playback_url is not None:
        d.start_url(playback_url)
    else:
        d.start(False)
        print(
            PLAYBACK_PROMPT + url,
            file=sys.stderr if prompt_stderr else sys.stdout,
            flush=True,
        )
    start = time.monotonic()
    while True:
        if pid := d.pid():
            events = logs.consume(d.logs(pid), False)
            if opening:
                for event in events:
                    for key in ("latency_ms", "first_frame_ms"):
                        if event.get(key) is not None:
                            return float(event[key])
            elif (logs.state.get("phase") == "ready" and logs.state.get("playing")) or (
                logs.state.get("playing") is not False
                and any(e["kind"] == "first_frame" for e in events)
            ):
                return None
        remaining = wait_playback - (time.monotonic() - start)
        ensure(remaining > 0, "等待播放超时")
        sleep(min(remaining, 0.5))


def run(args):
    install_interrupt_handler()
    action = args.android_action
    if action in ("sample", "monitor", "inspect"):
        return inspect.sample(args, action == "monitor")
    if action == "startup":
        return inspect.startup(args)
    actions = {
        "home-scroll": home_scroll,
        "flow": flow,
        "journey": journey,
        "trace": trace,
    }
    ensure(action in actions, "未知 Android 子命令")
    return actions[action].run(args)


__all__ = [
    "ACTIVITY",
    "PACKAGE",
    "Device",
    "Info",
    "Logs",
    "Target",
    "adb",
    "aggregate",
    "allocate",
    "cool_down",
    "distribution",
    "flow",
    "focused",
    "frames",
    "home_scroll",
    "inspect",
    "journey",
    "parse",
    "parse_bitmap_memory",
    "parse_display_size",
    "parse_gpu_image_bytes",
    "parse_log_line",
    "parse_memory",
    "parse_proc",
    "parse_refresh",
    "parse_thermal",
    "playback",
    "private_file",
    "run",
    "sample",
    "trace",
    "valid_serial",
]
