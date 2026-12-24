#!/usr/bin/env python3
"""Replay one opt-in, muted, private player sample. Never persist UI trees or raw logs."""
import argparse
import datetime as dt
import math
import re
import sys
import time
import uuid
import xml.etree.ElementTree as ET

import bench


class Interrupted(bench.BenchError):
    """A prerequisite changed. Leave the other app or system UI alone."""


def controls(raw):
    """Keep only known IDs and bounds. Android may concatenate a status line."""
    start, end = raw.find("<hierarchy"), raw.find("</hierarchy>")
    if not 0 <= start < end:
        raise Interrupted("ui_missing")
    try:
        tree = ET.fromstring(raw[start:end + len("</hierarchy>")])
    except ET.ParseError:
        raise Interrupted("ui_unreadable") from None
    result = {}
    for node in tree.iter("node"):
        if node.get("package") != bench.PACKAGE or node.get("enabled") != "true":
            continue
        name = node.get("resource-id", "")
        if not re.fullmatch(r"nav-mine|mine-history|rail-account|history-heading|video-card-0|player-(?:play|unmute)|player|videos|rail-home", name):
            continue
        rect = re.fullmatch(r"\[(\d+),(\d+)]\[(\d+),(\d+)]", node.get("bounds", ""))
        if not rect:
            continue
        x1, y1, x2, y2 = map(int, rect.groups())
        if x1 < x2 <= 16384 and y1 < y2 <= 16384:
            if name in result:
                raise Interrupted("ambiguous_control")
            result[name] = (x1, y1, x2, y2)
    return result


def media_state(logs):
    result, frame = None, None
    overlay = []
    for line in logs.splitlines():
        parsed = bench.parse_log_line(line)
        if parsed:
            at, data = parsed
            if data["kind"] == "first_frame":
                frame = data
            if data["kind"] == "media_state":
                timing = re.search(r" position=(\d+) duration=(\d+) ", line)
                if timing:
                    result = (at, data, int(timing[1]), int(timing[2]))
        else:
            count = re.search(r"ui_nsh::features::player::layers: overlay id=\d+ count=(\d+)(?: captions=\d+)?$", line)
            if count:
                overlay.append(int(count[1]))
    return result, frame, overlay


def cpu(previous, current, tick_hz):
    """Do not mix processes or infer unavailable CPU as zero."""
    before, ticks, started = previous
    after, final_ticks, final_start = current
    if (started != final_start or ticks > final_ticks or before >= after or tick_hz <= 0
            or not all(math.isfinite(t) for t in (before, after))):
        raise Interrupted("process_or_clock_changed")
    return (final_ticks - ticks) * 100 / tick_hz / (after - before)


def focused(raw):
    return bool(re.search(r"(?m)^\s*mCurrentFocus=Window\{[^{}\n]*\s"
                          + re.escape(bench.ACTIVITY) + r"\}\s*$", raw))


class Journey:
    def __init__(self, device):
        self.d = device
        self.target = device.verify()
        self.pid = None
        self.tick_hz = bench.Sampler(device).tick_hz
        if not self.tick_hz:
            raise Interrupted("tick_frequency_missing")

    def _capture(self, *args):
        output, status = self.d.runner(self.d.prefix + list(args))
        if status != "ok":
            raise Interrupted("device_command_failed")
        return output

    def guard(self):
        self.d.verify()
        if self.pid is None or self.d.pid() != self.pid:
            raise Interrupted("process_changed")
        if not focused(self._capture("shell", "dumpsys window | grep -F mCurrentFocus=")):
            raise Interrupted("foreground_changed")

    def wake_and_launch(self):
        self.d.stop()
        self.d.verify()
        self._capture("shell", "input", "keyevent", "224")
        started = self.d.start()
        self.pid = self.d.pid()
        self.guard()
        return started

    def keys(self, key, count=1):
        if key not in {4, 21, 126, 127} or not 1 <= count <= 30:
            raise Interrupted("unavailable_key")
        self.guard()
        self._capture("shell", "input", "keyevent", *([str(key)] * count))

    def visible(self, *required):
        self.guard()
        parsed = controls(self._capture("exec-out", "uiautomator", "dump", "/dev/tty"))
        self.guard()
        if not all(item in parsed for item in required):
            raise Interrupted("unexpected_controls")
        return parsed

    def activate(self, name, *required):
        if name not in {"nav-mine", "mine-history", "rail-account", "video-card-0"}:
            raise Interrupted("unavailable_control")
        x1, y1, x2, y2 = self.visible(name, *required)[name]
        self._capture("shell", "input", "tap", str((x1 + x2) // 2), str((y1 + y2) // 2))

    def ready(self, playing=False, at_start=False):
        deadline = time.monotonic() + 18
        while time.monotonic() < deadline:
            self.guard()
            state, frame, overlay = media_state(self.d.logs(self.pid))
            if state is not None:
                _, data, position, duration = state
                if data["phase"] == "error":
                    raise Interrupted("media_error")
                if duration and data["phase"] == "ready" and not data["released"]:
                    if not playing and data["playing"]:
                        raise Interrupted("autoplay_enabled")
                    if data["playing"] == playing and (not at_start or position <= 500):
                        return state, frame, overlay
            time.sleep(.2)
        raise Interrupted("unexpected_media_state")

    def history(self, expected_ms, width, height):
        started = self.wake_and_launch()
        time.sleep(.9)
        if self.target in {"GiliGiliTV", "GiliGiliTablet"}:
            self.activate("rail-account", "rail-home")
            self.activate("mine-history", "rail-account")
        else:
            self.activate("nav-mine", "rail-home")
            self.activate("mine-history", "nav-mine")
        time.sleep(.55)
        self.activate("video-card-0", "history-heading")
        state, frame, _ = self.ready()
        self.visible("player", "player-unmute", "player-play")
        if state[3] != expected_ms or not frame or (frame["width"], frame["height"]) != (width, height):
            raise Interrupted("different_sample_or_resolution")
        if state[2]:
            # The tested profile uses the 10 s skip interval. Recheck the
            # reported position instead of trusting a count of key presses.
            self.keys(21, min(30, max(1, math.ceil(state[2] / 10_000))))
            time.sleep(.6)
        state, _, overlay = self.ready(at_start=True)
        return {"startup": started, "frame": frame, "at_start_ms": state[2],
                "overlay_start_count": overlay[-1] if overlay else None}

    def snapshot(self):
        self.guard()
        return {
            "memory": bench.parse_memory(self.d.run("shell", "dumpsys", "meminfo", bench.PACKAGE)),
            "thermal": bench.parse_thermal(self.d.run("shell", "dumpsys", "thermalservice")),
            "refresh": self.refresh(),
        }

    def refresh(self):
        return bench.parse_refresh(self.d.run("shell", "dumpsys", "SurfaceFlinger", "--latency"))

    def clock(self):
        if not isinstance(self.pid, int) or self.pid <= 0:
            raise Interrupted("missing_process")
        raw = self._capture("shell", f"read now idle < /proc/uptime && echo $now && cat /proc/{self.pid}/stat")
        stamp, _, proc = raw.partition("\n")
        measurement = bench.parse_proc(proc)
        at = bench.number(stamp)
        if at is None or measurement is None:
            raise Interrupted("process_stats_unavailable")
        return (at, *measurement)

    def sample(self, duration):
        before = self.snapshot()
        history = bench.Logs()
        history.consume(self.d.logs(self.pid), baseline=True)
        self.keys(126)
        state, frame, _ = self.ready(playing=True)
        if state[2] > 1000:
            raise Interrupted("unexpected_start")
        self.guard()
        active_at = state[0]
        records = []
        origin = time.monotonic()
        previous = first = self.clock()
        for index in range(1, duration + 1):
            time.sleep(max(0, origin + index - time.monotonic()))
            current = self.clock()
            hz = None
            if index % 5 == 0:
                self.guard()
                hz = self.refresh()["hz"]
            records.append({"s": round(current[0] - first[0], 3), "sf_hz": hz,
                            "cpu_percent_single_core": cpu(previous, current, self.tick_hz)})
            previous = current
        self.keys(127)
        time.sleep(.35)
        paused = self.d.logs(self.pid)
        transitions = history.consume(paused)
        last, _, overlay = media_state(paused)
        if not last or last[1]["playing"] or last[1]["phase"] != "ready":
            raise Interrupted("pause_not_observed")
        after = self.snapshot()
        self.keys(4)
        time.sleep(.6)
        transitions += history.consume(self.d.logs(self.pid))
        buffering = any(e.get("phase") == "buffering" for e in transitions)
        errors = any(e["kind"] == "error" for e in transitions)
        release = next((e for e in reversed(transitions) if e["kind"] == "release"), None)
        elapsed = last[0] - active_at
        advanced = (last[2] - state[2]) / 1000
        faithful = abs(advanced - elapsed) < max(.4, .015 * duration) and abs(elapsed - duration) < 1.5
        return {"before": before, "after": after, "frames": release, "media_events": transitions,
                "ticks_per_s": self.tick_hz, "clock_duration_s": current[0] - first[0],
                "media_advanced_s": advanced, "overlay_windows": overlay, "buffering": buffering,
                "continuous_1x": faithful and not buffering and not errors and release is not None,
                "mean_cpu": cpu(first, current, self.tick_hz),
                "per_second_cpu": bench.distribution([row["cpu_percent_single_core"] for row in records]),
                "refresh_hz": bench.distribution([row["sf_hz"] for row in records]),
                "observations": records}

    def pause_if_active(self):
        try:
            self.guard()
            last, _, _ = media_state(self.d.logs(self.pid))
            if last and last[1]["playing"]:
                self.keys(127)
        except bench.BenchError:
            pass


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    target = parser.add_mutually_exclusive_group(required=True)
    target.add_argument("--serial")
    target.add_argument("--ace3", action="store_true")
    parser.add_argument("--adb-port", type=int)
    parser.add_argument("--history-first-ms", type=int, required=True,
                        help="expected exact duration in ms of the first app history video")
    parser.add_argument("--width", type=int, default=1920)
    parser.add_argument("--height", type=int, default=1080)
    parser.add_argument("--seconds", type=int, default=50)
    args = parser.parse_args()
    if not 10 <= args.seconds <= 600 or not 1 <= args.history_first_ms <= 86_400_000:
        parser.error("invalid sample or duration")
    journey = None
    try:
        journey = Journey(bench.Device(args.serial, args.ace3, args.adb_port))
        identifier = dt.datetime.now(dt.timezone.utc).strftime("%Y%m%dT%H%M%SZ") + "-" + uuid.uuid4().hex[:8]
        report = {"schema": 1, "id": identifier, "mode": "history", "device": journey.target}
        report["preparation"] = journey.history(args.history_first_ms, args.width, args.height)
        print(f"Playback sample {identifier} prepared.", flush=True)
        report["playback"] = playback = journey.sample(args.seconds)
        bench.private_report(report)
        print(f"Saved {identifier} continuous={playback['continuous_1x']} mean_cpu={playback['mean_cpu']:.2f}")
    except (bench.BenchError, KeyboardInterrupt) as error:
        if journey:
            journey.pause_if_active()
        print("Stopped", str(error) or "interrupted", file=sys.stderr)
        return 2
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
