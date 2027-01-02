import math
import re
import time
from contextlib import suppress
from dataclasses import dataclass, field

from ..core.process import sleep
from ..report import ensure
from . import parse
from .adb import DUMP, FOCUS, PACKAGE, Device
from .flow import visible_nodes
from .inspect import allocate, save_private


def controls(raw):
    result = {}
    for key, rect in visible_nodes(raw):
        if key in {
            "nav-mine",
            "mine-history",
            "rail-account",
            "history-heading",
            "video-card-0",
            "player-play",
            "player-unmute",
            "player",
            "videos",
            "rail-home",
        }:
            ensure(key not in result, "ambiguous_control")
            result[key] = rect.center()
    return result


@dataclass
class State:
    time: float
    position: int
    duration: int
    data: dict


@dataclass
class Playback:
    state: State | None = None
    frame: dict | None = None
    overlays: list = field(default_factory=list)


def playback(logs):
    result = Playback()
    for line in logs.splitlines():
        if event := parse.parse_log_line(line):
            t, data = event
            if data["kind"] == "first_frame":
                result.frame = data
            elif (
                data["kind"] == "media_state"
                and (m := re.search(r" position=([0-9]+) duration=([0-9]+) ", line))
                and None not in (parse.uint(m[1]), parse.uint(m[2]))
            ):
                result.state = State(t, int(m[1]), int(m[2]), data)
        elif (
            m := re.search(
                r"ui_nsh::features::player::layers: overlay id=([0-9]+) count=([0-9]+)(?: captions=([0-9]+))?$",
                line,
            )
        ) and all(parse.uint(n) is not None for n in m.groups("0")):
            result.overlays.append(int(m[2]))
    return result


@dataclass
class Clock:
    uptime: float
    ticks: int
    start: int

    @classmethod
    def read(cls, d, pid):
        raw = d.capture(
            [
                "shell",
                f"read now idle < /proc/uptime && echo $now && cat /proc/{pid}/stat",
            ]
        )
        at, _, stat = raw.partition("\n")
        proc = parse.parse_proc(stat)
        ensure(proc, "process_stats_unavailable")
        return cls(float(at), *proc)

    def cpu(self, next, hz):
        ensure(
            self.start == next.start
            and self.ticks <= next.ticks
            and math.isfinite(self.uptime)
            and math.isfinite(next.uptime)
            and self.uptime < next.uptime
            and hz > 0,
            "process_or_clock_changed",
        )
        return (next.ticks - self.ticks) * 100 / hz / (next.uptime - self.uptime)

    cpu_percent = cpu


@dataclass
class Journey:
    device: Device
    pid: int
    hz: int

    def guard(self):
        from . import focused

        self.device.verify()
        ensure(self.device.pid() == self.pid, "process_changed")
        ensure(focused(self.device.capture(FOCUS)), "foreground_changed")

    def keys(self, key, count=1):
        ensure(key in ("4", "21", "126", "127") and 1 <= count <= 30, "unavailable_key")
        self.guard()
        self.device.capture(["shell", "input", "keyevent"] + [key] * count)

    def visible(self, *names):
        self.guard()
        nodes = controls(self.device.capture(DUMP))
        self.guard()
        ensure(all(n in nodes for n in names), "unexpected_controls")
        return nodes[names[0]]

    def activate(self, name, other):
        x, y = self.visible(name, other)
        self.device.capture(["shell", "input", "tap", str(x), str(y)])

    def ready(self, playing, at_start=False):
        deadline = time.monotonic() + 18
        while time.monotonic() < deadline:
            self.guard()
            p = playback(self.device.logs(self.pid))
            if s := p.state:
                ensure(s.data["phase"] != "error", "media_error")
                if s.duration and s.data["phase"] == "ready" and not s.data["released"]:
                    ensure(playing or not s.data["playing"], "autoplay_enabled")
                    if s.data["playing"] == playing and (
                        not at_start or s.position <= 500
                    ):
                        return s, p.frame, p.overlays
            sleep(0.2)
        raise ValueError("unexpected_media_state")

    def prepare(self, label, args, startup):
        self.guard()
        sleep(0.9)
        account = (
            "rail-account" if label in ("GiliGiliTV", "GiliGiliTablet") else "nav-mine"
        )
        self.activate(account, "rail-home")
        self.activate("mine-history", account)
        sleep(0.55)
        self.activate("video-card-0", "history-heading")
        state, frame, _ = self.ready(False)
        self.visible("player", "player-unmute", "player-play")
        ensure(
            state.duration == args.history_first_ms
            and frame
            and frame["width"] == args.width
            and frame["height"] == args.height,
            "different_sample_or_resolution",
        )
        if state.position:
            self.keys("21", min(30, (state.position + 9999) // 10000))
            sleep(0.6)
        state, _, overlay = self.ready(False, True)
        return {
            "startup": startup,
            "frame": frame,
            "at_start_ms": state.position,
            "overlay_start_count": overlay[-1] if overlay else None,
        }

    def refresh(self):
        return parse.parse_refresh(
            self.device.read(["shell", "dumpsys", "SurfaceFlinger", "--latency"]), ""
        )

    def snapshot(self):
        self.guard()
        return {
            "memory": parse.parse_memory(
                self.device.read(["shell", "dumpsys", "meminfo", PACKAGE])
            ),
            "thermal": self.device.thermal(),
            "refresh": self.refresh(),
        }

    def sample(self, duration):
        before = self.snapshot()
        history = parse.Logs()
        history.consume(self.device.logs(self.pid), True)
        self.keys("126")
        active, _, _ = self.ready(True)
        ensure(active.position <= 1000, "unexpected_start")
        self.guard()
        origin = time.monotonic()
        previous = first = Clock.read(self.device, self.pid)
        rows = []
        for i in range(1, duration + 1):
            sleep(max(0, i - (time.monotonic() - origin)))
            now = Clock.read(self.device, self.pid)
            rate = None
            if i % 5 == 0:
                self.guard()
                rate = self.refresh()["hz"]
            rows.append(
                {
                    "s": int((now.uptime - first.uptime) * 1000 + 0.5) / 1000,
                    "sf_hz": rate,
                    "cpu_percent_single_core": previous.cpu(now, self.hz),
                }
            )
            previous = now
        self.keys("127")
        sleep(0.35)
        logs = self.device.logs(self.pid)
        events = history.consume(logs, False)
        paused = playback(logs)
        last = paused.state
        ensure(
            last and not last.data["playing"] and last.data["phase"] == "ready",
            "pause_not_observed",
        )
        after = self.snapshot()
        self.keys("4")
        sleep(0.6)
        events.extend(history.consume(self.device.logs(self.pid), False))
        buffering = any(e.get("phase") == "buffering" for e in events)
        errors = any(e["kind"] == "error" for e in events)
        release = next((e for e in reversed(events) if e["kind"] == "release"), None)
        elapsed = last.time - active.time
        advanced = (last.position - active.position) / 1000
        faithful = (
            abs(advanced - elapsed) < max(0.4, 0.015 * duration)
            and abs(elapsed - duration) < 1.5
        )
        return {
            "before": before,
            "after": after,
            "frames": release,
            "media_events": events,
            "ticks_per_s": self.hz,
            "clock_duration_s": previous.uptime - first.uptime,
            "media_advanced_s": advanced,
            "overlay_windows": paused.overlays,
            "buffering": buffering,
            "continuous_1x": faithful
            and not buffering
            and not errors
            and release is not None,
            "mean_cpu": first.cpu(previous, self.hz),
            "per_second_cpu": parse.distribution(
                r["cpu_percent_single_core"] for r in rows
            ),
            "refresh_hz": parse.distribution(r["sf_hz"] for r in rows),
            "observations": rows,
        }

    def pause_if_active(self):
        self.device.cleanup_mode()
        with suppress(ValueError, RuntimeError, OSError):
            self.guard()
            state = playback(self.device.logs(self.pid)).state
            if state and state.data["playing"]:
                self.keys("127")


def run(args):
    d = Device(args)
    label = d.verify()
    hz = d.tick_hz()
    ensure(hz, "tick_frequency_missing")
    d.stop()
    d.verify()
    d.wake_screen()
    startup = d.start(False)
    pid = d.pid()
    ensure(pid, "missing_process")
    journey = Journey(d, pid, hz)
    try:
        prep = journey.prepare(label, args, startup)
        result = journey.sample(args.seconds)
        id, folder = allocate()
        save_private(
            folder / "report.json",
            {
                "schema": 1,
                "id": id,
                "mode": "history",
                "device": label,
                "preparation": prep,
                "playback": result,
            },
        )
        print(
            f"已保存 {id} · continuous={str(result['continuous_1x']).lower()} mean_cpu={result['mean_cpu']:.2f}"
        )
    except BaseException:
        journey.pause_if_active()
        raise
