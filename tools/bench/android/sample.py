import json
import sys
import time

from ..core.process import sleep
from ..platform import check_interrupted
from . import parse
from .adb import PACKAGE
from .frames import Frames


def cpu(d, pid, previous, current, hz, baseline):
    if previous and current and hz:
        old, start, at = previous
        ticks, identity, now = current
        if start == identity and ticks >= old and now > at:
            return {
                "single_core_percent": (ticks - old) / hz / (now - at) * 100,
                "source": "proc",
                "window_s": now - at,
            }
    if pid and (not baseline or not current):
        estimate = d.top(pid)
        if estimate is not None:
            return {
                "single_core_percent": estimate,
                "source": "top_estimate",
                "window_s": None,
            }
        estimate = parse.cpuinfo(d.read(["shell", "dumpsys", "cpuinfo"]), pid)
        if estimate is not None:
            return {
                "single_core_percent": estimate,
                "source": "cpuinfo_estimate",
                "window_s": None,
            }
    return {"single_core_percent": None, "source": "unavailable", "window_s": None}


class Sampler:
    def __init__(self):
        self.frames = Frames()
        self.logs = parse.Logs()
        self.pid = self.previous = None
        self.generation = 0

    def sample(self, d, profile, hz, baseline):
        before = time.monotonic()
        calls = d.collector()["adb_calls"]
        d.verify()
        pid = d.pid()
        state = d.state(pid is not None)
        refresh = d.refresh()
        proc = d.process(pid) if pid and hz else None
        current = (*proc, time.monotonic()) if proc else None
        changed = pid != self.pid or bool(
            current and self.previous and current[1] != self.previous[1]
        )
        if changed:
            self.pid = pid
            self.generation += 1
            self.frames = Frames()
            self.logs = parse.Logs()
            self.previous = None
        reset = baseline or changed
        memory = gfx = logs = ""
        events = []
        usage = cpu(d, pid, self.previous, current, hz, baseline)
        self.previous = current
        if pid:
            memory = d.read(
                [
                    "shell",
                    "dumpsys",
                    "meminfo",
                    *([] if profile == "objects" else ["--local"]),
                    PACKAGE,
                ]
            )
            if profile != "passive":
                gfx = d.read(["shell", "dumpsys", "gfxinfo", PACKAGE, "framestats"])
            logs = d.logs(pid)
            events = self.logs.consume(logs, reset)
        ui = self.frames.consume(gfx, refresh["hz"], reset)
        thermal = d.thermal()
        state.update(
            {k: self.logs.state.get(k) for k in ("phase", "playing", "released")}
        )
        check_interrupted()
        return {
            "process_generation": self.generation,
            "process_changed": changed,
            "state": state,
            "cpu": usage,
            "memory": parse.parse_memory(memory),
            "ui": ui,
            "refresh": refresh,
            "thermal": thermal,
            "media_events": events,
            "log_window_limit_reached": len(logs.splitlines()) >= 500,
            "collection": {
                "wall_ms": (time.monotonic() - before) * 1000,
                "adb_calls": d.collector()["adb_calls"] - calls,
            },
        }


def collect(d, profile, duration, interval, rows=None, checkpoint=None):
    if rows is None:
        rows = []
    hz = d.tick_hz()
    sampler = Sampler()
    origin = time.monotonic()
    due = 0
    while True:
        baseline = not rows
        if not baseline:
            sleep(max(0, min(due, duration) - (time.monotonic() - origin)))
        row = sampler.sample(d, profile, hz, baseline)
        row.update(
            baseline=baseline, time_s=0.0 if baseline else time.monotonic() - origin
        )
        if rows:
            state = row["state"]
            old = rows[-1]["state"]
            row["state_changed"] = state != old
            if any(state[k] != old[k] for k in ("app", "screen")):
                print(
                    f"测量状态变化，应用 {json.dumps(state['app'])}，屏幕 {json.dumps(state['screen'])}",
                    file=sys.stderr,
                )
        if checkpoint:
            checkpoint(row)
        rows.append(row)
        now = time.monotonic() - origin
        if now >= duration:
            return rows
        due += interval
        if baseline or due < now:
            due = now + interval


def startup(d, kind, warm_mode, runs, settle, rows=None):
    if rows is None:
        rows = []
    cold = kind == "cold"
    expected = "hot" if not cold and warm_mode == "resume" else kind
    if not cold and not d.pid():
        d.start(False)
        sleep(settle)

    def uptime():
        return parse.uptime(d.read(["shell", "cat", "/proc/uptime"]))

    for i in range(1, runs + 1):
        if cold:
            d.stop()
        pid = d.pid()
        proc = d.process(pid) if pid else None
        state = d.state(bool(pid))
        before = uptime()
        start = time.monotonic()
        row = d.start(expected == "warm")
        wall = (time.monotonic() - start) * 1000
        end = uptime()
        after = d.pid()
        new = d.process(after) if after else None
        identity = bool(proc and new)
        same = pid is not None and pid == after and (not identity or proc[1] == new[1])
        screen = parse.state(d.read(["shell", "dumpsys", "power"]), "", bool(after))[
            "screen"
        ]
        valid = (
            row["status"] == "ok"
            and row["launch_state"] == expected
            and state["screen"] == screen == "on"
            and after is not None
            and (pid is None if cold else same)
        )
        row.update(
            round=i,
            command_wall_ms=wall,
            same_process=same,
            screen_before=state["screen"],
            screen_after=screen,
            process_identity_check="pid_and_start_ticks" if identity else "pid_only",
            activity_transition={
                "cold": "process_started",
                "warm": "activity_created",
                "hot": "activity_reused",
            }.get(row["launch_state"], "unknown"),
            foreground_before=state["app"] == "foreground",
            valid_for_requested_kind=valid,
            home=None,
        )
        rows.append(row)
        sleep(settle)
        if valid and expected != "hot":
            row["home"] = parse.home(d.launch_log(after), before, end, cold)
    return rows
