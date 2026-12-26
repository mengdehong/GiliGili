#!/usr/bin/env python3
"""Private, allowlisted Android measurements for GiliGili."""
import argparse
import csv
import datetime as dt
import hashlib
import http.server
import io
import json
import math
import os
from pathlib import Path
import re
import selectors
import shutil
import signal
import statistics
import subprocess
import sys
import tempfile
import threading
import time
import urllib.parse
import uuid

PACKAGE = "io.github.giligili"
ACTIVITY = PACKAGE + "/com.longbridge.nsh.MainActivity"
ROOT = Path(__file__).resolve().parents[2]
AVDS = {"GiliGiliTablet", "GiliGiliPhone", "GiliGiliTV"}
MAX_OUTPUT = 4 * 1024 * 1024
PERF_SCENES = ("package", "startup", "idle", "1080p", "4k", "opening")
SANCTIONED_HOSTS = frozenset({
    "bilibili.com", "www.bilibili.com", "m.bilibili.com", "t.bilibili.com",
    "space.bilibili.com", "live.bilibili.com", "b23.tv",
    "bili22.cn", "bili23.cn", "bili33.cn", "bili2233.cn",
})
PROFILE_RE = re.compile(r"^(?!\.)(?!.*\.\.)[A-Za-z0-9._-]{1,64}$")
VIDEO_SIZES = {"1080p": "1920x1080", "4k": "3840x2160", "opening": "1920x1080"}
DEFAULT_PERF_RUNS = {"package": 1, "startup": 5, "idle": 3, "1080p": 3, "4k": 3, "opening": 5}
DEFAULT_WARMUP_S = {"idle": 10.0, "1080p": 5.0, "4k": 5.0}
DEFAULT_SAMPLE_S = {"idle": 20.0, "1080p": 15.0, "4k": 15.0}


class BenchError(Exception):
    pass


def number(value):
    try:
        result = float(str(value).replace(",", ""))
        return result if math.isfinite(result) else None
    except (ValueError, TypeError):
        return None


def percentile(values, percent):
    if not values:
        return None
    ordered = sorted(values)
    index = (len(ordered) - 1) * percent / 100
    low, high = math.floor(index), math.ceil(index)
    return ordered[low] + (ordered[high] - ordered[low]) * (index - low)


def distribution(values):
    values = [v for v in values if v is not None and math.isfinite(v)]
    return {"count": len(values), "median": statistics.median(values) if values else None,
            "p95": percentile(values, 95), "maximum": max(values) if values else None}


def parse_start(text):
    result = {"status": "unknown", "launch_state": "unknown", "activity_ms": None,
              "total_ms": None, "wait_ms": None}
    for key, value in re.findall(r"^([A-Za-z]+):\s*([^\r\n]+)", text, re.M):
        value = value.strip()
        if key == "Status" and value in {"ok", "timeout"}:
            result["status"] = value
        elif key == "LaunchState" and value in {"COLD", "WARM", "HOT"}:
            result["launch_state"] = value.lower()
        elif key in {"ThisTime", "TotalTime", "WaitTime"} and value.isdecimal():
            result[{"ThisTime": "activity_ms", "TotalTime": "total_ms", "WaitTime": "wait_ms"}[key]] = int(value)
    return result


def uptime_ms(text):
    # Android /proc/uptime is boot time including suspend, truncated to 10 ms.
    match = re.fullmatch(r"([0-9]{1,12})\.([0-9]{2}) +[0-9]+\.[0-9]{2}", text.strip())
    return int(match[1]) * 1000 + int(match[2]) * 10 if match else None


def parse_home(text, before, after, cold):
    """Accept one launch from this am start window, even on PID reuse."""
    if before is None or after is None or before > after:
        return None
    matches = []
    for line in text.splitlines():
        row = re.fullmatch(r"home boot=([0-9]{1,15}) source=(snapshot|stale|load) prior=([0-9]{1,15}) "
                           r"setup=([0-9]{1,8}) ready=([0-9]{1,8}) submitted=([0-9]{1,8})", line)
        if not row or not before <= int(row[1]) < after + 10:
            continue
        prior, setup, ready, submitted = map(int, row.group(3, 4, 5, 6))
        if not 0 <= setup <= ready <= submitted:
            continue
        matches.append({"source": row[2], "activity_setup_ms": setup, "viewable_ms": ready,
                        "submitted_ms": submitted, "since_process_ms": prior + submitted if cold else None})
    return matches[0] if len(matches) == 1 else None


def parse_proc(text):
    end = text.rfind(")")
    if end < 0:
        return None
    fields = text[end + 1:].split()
    try:
        # Fields 14, 15 and 22, relative to state (field 3).
        ticks, started = int(fields[11]) + int(fields[12]), int(fields[19])
        return (ticks, started) if ticks >= 0 and started >= 0 else None
    except (IndexError, ValueError):
        return None


def parse_top(text, pid):
    cpu_index = pid_index = None
    for line in text.splitlines():
        fields = line.split()
        if "PID" in fields:
            pid_index = fields.index("PID")
            cpu_index = next((i for i, field in enumerate(fields) if field in {"%CPU", "CPU%"}), None)
            continue
        if cpu_index is not None and pid_index is not None and len(fields) > max(cpu_index, pid_index):
            if fields[pid_index] == str(pid):
                value = number(fields[cpu_index].rstrip("%"))
                return value if value is not None and 0 <= value <= 25600 else None
    return None


def parse_cpuinfo(text, pid):
    match = re.search(r"^\s*([\d.]+)%\s+" + re.escape(str(pid)) + r"/[^\r\n:]+:", text, re.M)
    value = number(match[1]) if match else None
    return value if value is not None and 0 <= value <= 25600 else None


def parse_memory(text):
    result = {"pss_kib": None, "rss_kib": None, "swap_pss_kib": None,
              "native_heap_pss_kib": None, "java_heap_pss_kib": None, "graphics_pss_kib": None,
              "activities": None, "view_roots": None, "views": None, "app_contexts": None}
    for label, key in [("TOTAL PSS", "pss_kib"), ("TOTAL RSS", "rss_kib"), ("TOTAL SWAP PSS", "swap_pss_kib"),
                       ("Native Heap", "native_heap_pss_kib"), ("Java Heap", "java_heap_pss_kib"), ("Graphics", "graphics_pss_kib"),
                       ("Views", "views"), ("Activities", "activities"), ("AppContexts", "app_contexts"), ("ViewRootImpl", "view_roots")]:
        match = re.search(r"\b" + re.escape(label) + r":[ \t]*([0-9][0-9,]{0,19})(?![0-9,])", text)
        if match:
            result[key] = int(match[1].replace(",", ""))
    if result["pss_kib"] is None:
        match = re.search(r"^\s*TOTAL\s+(\d+)\s+(\d+)\s+(\d+)\s+(\d+)", text, re.M)
        if match:
            result["pss_kib"] = int(match[1])
    return result


def parse_thermal(text):
    status = re.search(r"Thermal Status\s*[:=]\s*([0-6])\b", text, re.I)
    temperatures = {}
    # Temperature.mType is Android's public Temperature.TYPE_*; retain only sensor classes.
    classes = {0: "cpu", 1: "gpu", 2: "battery", 3: "skin"}
    for value, kind in re.findall(r"Temperature\{mValue=([-\d.]+),\s*mType=(\d+),[^}]*\}", text):
        value = number(value)
        key = classes.get(int(kind))
        if key and value is not None and -40 <= value <= 200:
            temperatures.setdefault(key, []).append(value)
    return {"status": int(status[1]) if status else None,
            "temperature_c_max": {key: max(values) for key, values in temperatures.items()}}


def parse_refresh(sf, display=""):
    first = sf.strip().splitlines()
    if first and first[0].strip().isdecimal():
        period = int(first[0].strip())
        if 1_000_000 <= period <= 100_000_000:
            return {"hz": 1_000_000_000 / period, "source": "surfaceflinger_period"}
    for expression in [r"mActive(?:Sf)?DisplayMode[^\n]*refreshRate[=:]\s*([\d.]+)",
                       r"mActiveMode[^\n]*refreshRate[=:]\s*([\d.]+)",
                       r"renderFrameRate[=: ]+([\d.]+)"]:
        match = re.search(expression, display)
        value = number(match[1]) if match else None
        if value is not None and 10 <= value <= 1000:
            return {"hz": value, "source": "display_render_rate" if "renderFrameRate" in expression else "display_active_mode"}
    return {"hz": None, "source": "unavailable"}


def parse_state(power, activity, exists):
    screen = None
    match = re.search(r"Display Power:\s*state=(ON|OFF|DOZE|DOZE_SUSPEND|VR)\b", power)
    if match:
        screen = match[1].lower()
    else:
        match = re.search(r"mWakefulness=(Awake|Asleep|Dozing|Dreaming)\b", power)
        if match:
            screen = {"Awake": "on", "Asleep": "off", "Dozing": "doze", "Dreaming": "dreaming"}[match[1]]
    resumed = [line for line in activity.splitlines() if re.search(r"(?:mResumedActivity|topResumedActivity)\s*[:=]", line)]
    app = "absent" if not exists else "unknown"
    if exists and resumed:
        app = "foreground" if any(re.search(r"\b" + re.escape(PACKAGE) + r"/", line) for line in resumed) else "background"
    return {"screen": screen, "app": app}


def graphics_resources(text):
    def integer(pattern):
        match = re.search(pattern, text, re.M)
        return int(match[1]) if match else None

    return {"gpu_bytes": integer(r"^Total GPU memory usage:\s+([0-9]{1,16}) bytes,"),
            "cpu_bytes": integer(r"^Total CPU memory usage:\s+([0-9]{1,16}) bytes,"),
            "attached_views": integer(r"^Total attached Views *: *([0-9]{1,9})\s*$")}


def gpu_histogram(text):
    """Read only the process section. Window sections repeat these frames."""
    process = text.partition("Profile data in ms:")[0]
    since = re.findall(r"^Stats since: ([0-9]{1,20})ns\s*$", process, re.M)
    hist = re.findall(r"^GPU HISTOGRAM: *([^\r\n]*)", process, re.M)
    if len(since) != 1 or len(hist) != 1:
        return None
    # HWUI maps integer ms 0..24 to labels 1..25, and >=25 to label 4950.
    labels = [*range(1, 26), 4950]
    values = hist[0].split()
    if len(values) != len(labels):
        return None
    bins = []
    for label, item in zip(labels, values):
        match = re.fullmatch(rf"{label}ms=([0-9]{{1,12}})", item)
        if not match:
            return None
        bins.append(int(match[1]))
    return since[0], bins


def gpu_summary(rows):
    deltas = [row["ui"]["gpu_delta"] for row in rows
              if not row.get("state_changed") and row["ui"].get("gpu_delta") is not None]
    if not deltas:
        return None
    counts = list(map(sum, zip(*deltas)))
    total = sum(counts)

    def upper_bound(percent):
        seen = 0
        for i, n in enumerate(counts[:-1]):
            seen += n
            if total and seen * 100 >= total * percent:
                return i + 1
        return None

    return {"intervals": len(deltas), "samples": total, "at_least_25ms": counts[-1],
            "p50_below_ms": upper_bound(50), "p95_below_ms": upper_bound(95)}


class Frames:
    def __init__(self):
        self.seen = set()
        self.latest = None
        self.gpu = None

    def consume(self, text, refresh_hz=None, baseline=False):
        prior = self.gpu
        self.gpu = gpu_histogram(text)
        delta = None
        if not baseline and prior and self.gpu and prior[0] == self.gpu[0]:
            changes = [new - old for old, new in zip(prior[1], self.gpu[1])]
            if all(change >= 0 for change in changes):
                delta = changes
        fresh = []
        missed = 0
        classified = 0
        valid = 0
        earliest = latest = None
        header = None
        for row in csv.reader(io.StringIO(text)):
            row = [part.strip() for part in row]
            if "Flags" in row and "IntendedVsync" in row and "FrameCompleted" in row:
                header = {key: i for i, key in enumerate(row) if key}
                continue
            if not header:
                continue
            try:
                def field(name):
                    return int(row[header[name]])
                start, end = field("IntendedVsync"), field("FrameCompleted")
                if field("Flags") != 0 or not 0 < start < end < 9_000_000_000_000_000_000:
                    continue
                key = (start, end)
                valid += 1
                earliest = start if earliest is None else min(earliest, start)
                latest = start if latest is None else max(latest, start)
                if key in self.seen:
                    continue
                self.seen.add(key)
                if baseline:
                    continue
                fresh.append((end - start) / 1_000_000)
                deadline = field("FrameDeadline") if "FrameDeadline" in header else 0
                interval = field("FrameInterval") if "FrameInterval" in header else 0
                if start < deadline < 9_000_000_000_000_000_000:
                    missed += end > deadline
                    classified += 1
                elif interval > 0:
                    missed += end - start > interval
                    classified += 1
                elif refresh_hz:
                    missed += end - start > 1_000_000_000 / refresh_hz
                    classified += 1
            except (KeyError, ValueError, IndexError):
                continue
        if len(self.seen) > 4096:
            self.seen = set(sorted(self.seen)[-2048:])
        disjoint = self.latest is not None and earliest is not None and earliest > self.latest
        if latest is not None:
            self.latest = latest
        return {"new_frames": len(fresh) if header else None,
                "disjoint_ring_windows": disjoint, "frame_duration_ms": distribution(fresh),
                "gpu_delta": delta, "hwui": graphics_resources(text),
                "missed_deadline_frames": missed if classified else None,
                "deadline_classified_frames": classified, "ring_rows_available": valid}


# Capture only numeric counters and known enums from the two existing application log tags.
LOG_LINE = re.compile(r"^\s*(\d+\.\d+)\s+\d+\s+\d+\s+[VDIWEF]\s+(nsh|GiliGiliMedia)\s*:\s*(.*)$")
PHASES = "loading|ready|buffering|ended|error"


def parse_log_line(line):
    match = LOG_LINE.match(line)
    if not match:
        return None
    timestamp, tag, message = match.groups()
    if tag == "nsh":
        # The framework prepends the Rust target, never preserve that arbitrary string.
        prefix = re.match(r"ui_nsh(?:::[A-Za-z_][A-Za-z_0-9]*)*:\s+", message)
        if not prefix:
            return None
        message = message[prefix.end():]
    if tag == "GiliGiliMedia":
        release = re.fullmatch(
            r"release (?:mpv droppedFrames=(?P<mpv_drops>\d+)"
            r"|exo renderedFrames=(?P<exo_frames>\d+) audioBuffers=(?P<exo_audio>\d+) droppedFrames=(?P<exo_drops>\d+)"
            r"|renderedFrames=(?P<frames>\d+) droppedFrames=(?P<drops>\d+) audioBuffers=(?P<audio>\d+))"
            r" firstFrameMs=(?P<first>-?\d+) retries=(?P<retries>\d+) videoDecoder=[A-Za-z0-9_.-]* audioDecoder=[A-Za-z0-9_.-]*",
            message,
        )
        if release:
            engine = "mpv" if release["mpv_drops"] else "exo"
            values = {
                "engine": engine,
                "first_frame_ms": int(release["first"]),
                "retries": int(release["retries"]),
                "dropped_frames": int(release["mpv_drops"] or release["exo_drops"] or release["drops"]),
                "rendered_frames": None if engine == "mpv" else int(release["exo_frames"] or release["frames"]),
                "audio_buffers": None if engine == "mpv" else int(release["exo_audio"] or release["audio"]),
            }
            if values["first_frame_ms"] < 0:
                values["first_frame_ms"] = None
            return float(timestamp), {"kind": "release", "counter_scope": "source_cumulative", **values}
        error = re.fullmatch(r"error category=(invalid_source|initialization|http|io|format|decoder|audio_output|drm|playback|memory_pressure)(?: code=(\d+) retry=(true|false))?(?: at=[A-Za-z0-9_.]+)?", message)
        if error:
            return float(timestamp), {"kind": "error", "category": error[1],
                                      "code": int(error[2]) if error[2] else None,
                                      "retry": error[3] == "true" if error[3] else None}
    first = re.fullmatch(r"first frame id=\d+ ms=(-?\d+) size=(\d+)x(\d+) decoder=[A-Za-z0-9_.-]* candidate=(\d+)", message)
    if first:
        return float(timestamp), {"kind": "first_frame", "latency_ms": max(0, int(first[1])),
                                  "width": int(first[2]), "height": int(first[3]), "candidate": int(first[4])}
    state = re.fullmatch(r"media id=\d+ (" + PHASES + r") playing=(true|false) position=-?\d+ duration=-?\d+ dropped=(\d+) released=(true|false)", message)
    if state:
        return float(timestamp), {"kind": "media_state", "phase": state[1], "playing": state[2] == "true",
                                  "dropped_frames": int(state[3]), "released": state[4] == "true"}
    return None


class Logs:
    def __init__(self):
        self.cursor = 0.0
        self.at_cursor = set()
        self.started = None
        self.state = {"phase": None, "playing": None, "released": None}

    def consume(self, text, baseline=False):
        records = []
        for line in text.splitlines():
            raw = LOG_LINE.match(line)
            if not raw:
                continue
            timestamp = float(raw[1])
            parsed = parse_log_line(line)
            if parsed is None:
                continue
            _, data = parsed
            identity = json.dumps(data, sort_keys=True)
            if timestamp < self.cursor or (timestamp == self.cursor and identity in self.at_cursor):
                continue
            if timestamp > self.cursor:
                self.cursor, self.at_cursor = timestamp, set()
            self.at_cursor.add(identity)
            if self.started is None:
                self.started = timestamp
            if data["kind"] == "media_state":
                self.state = {key: data[key] for key in ("phase", "playing", "released")}
            if not baseline:
                records.append({"relative_log_s": round(timestamp - self.started, 6), **data})
        return records


def valid_reverse_port(spec):
    match = re.fullmatch(r"tcp:([0-9]{4,5})", spec)
    return bool(match and 1024 <= int(match[1]) <= 65535)


def sanctioned_playback_url(url):
    if not isinstance(url, str) or not 1 <= len(url) <= 2048:
        return False
    if not re.fullmatch(r"https://[A-Za-z0-9.-]+(?:/[A-Za-z0-9._~/%-]*)?", url):
        return False
    parsed = urllib.parse.urlsplit(url)
    return (
        parsed.scheme == "https"
        and parsed.hostname in SANCTIONED_HOSTS
        and parsed.username is None
        and parsed.password is None
        and parsed.port is None
    )


def command_allowed(args):
    if args in [["get-state"], ["emu", "avd", "name"]]:
        return True
    if len(args) == 3 and args[0] == "reverse":
        if valid_reverse_port(args[1]) and valid_reverse_port(args[2]):
            return True
        if args[1] == "--remove" and valid_reverse_port(args[2]):
            return True
        return False
    if args[:1] == ["logcat"]:
        return any(re.fullmatch(pattern, " ".join(args)) for pattern in (
            r"logcat -d -b main -v epoch --pid \d+ -t 500 GiliGiliMedia:I nsh:I \*:S",
            r"logcat -d -b main -v raw --pid \d+ -t 2000 GiliGiliLaunch:I \*:S",
        ))
    if args[:1] != ["shell"]:
        return False
    shell = args[1:]
    if (
        len(shell) == 9
        and shell[:8] == ["am", "start", "-W", "-n", ACTIVITY, "-a", "android.intent.action.VIEW", "-d"]
        and sanctioned_playback_url(shell[8])
    ):
        return True
    fixed = [["getprop", "ro.product.model"], ["getprop", "ro.build.version.sdk"],
             ["getconf", "CLK_TCK"], ["getconf", "_NPROCESSORS_ONLN"], ["pidof", PACKAGE], ["cat", "/proc/uptime"],
             ["dumpsys", "gfxinfo", PACKAGE, "framestats"], ["dumpsys", "meminfo", PACKAGE],
             ["dumpsys", "meminfo", "--local", PACKAGE],
             ["dumpsys", "cpuinfo"], ["dumpsys", "thermalservice"],
             ["dumpsys", "SurfaceFlinger", "--latency"], ["dumpsys", "display"],
             ["dumpsys", "power"], ["dumpsys", "activity", "activities", PACKAGE],
             ["dumpsys", "package", PACKAGE], ["am", "force-stop", PACKAGE],
             ["am", "start", "-W", "-n", ACTIVITY],
             ["am", "start", "-W", "-n", ACTIVITY, "-f", "0x10008000"]]
    if shell in fixed:
        return True
    return bool(re.fullmatch(r"cat /proc/\d+/stat|top -b -n 1 -p \d+", " ".join(shell)))


def command_environment(command):
    env = dict(os.environ)
    env.pop("ADB_SERVER_SOCKET", None)
    if len(command) >= 5 and Path(command[0]).name == "adb" and command[3] == "-s" and command[4].startswith("emulator-"):
        env["HOME"] = str(ROOT / ".mobile/runtime/home")
        env["ANDROID_USER_HOME"] = str(ROOT / ".mobile/runtime/android")
    return env


def capture(command, timeout=15):
    env = command_environment(command)
    process = None
    start = time.monotonic()
    try:
        process = subprocess.Popen(command, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, env=env)
        output = bytearray()
        with selectors.DefaultSelector() as selector:
            selector.register(process.stdout, selectors.EVENT_READ)
            while selector.get_map():
                if time.monotonic() - start > timeout:
                    process.kill()
                    return None, "timeout"
                for key, _ in selector.select(0.1):
                    data = os.read(key.fileobj.fileno(), 65536)
                    if not data:
                        selector.unregister(key.fileobj)
                    else:
                        output.extend(data)
                        if len(output) > MAX_OUTPUT:
                            process.kill()
                            return None, "output_limit"
        result = process.wait(timeout=max(0.1, timeout - (time.monotonic() - start)))
        return (output.decode("utf-8", errors="replace"), "ok") if result == 0 else (None, "denied_or_unavailable")
    except (OSError, subprocess.TimeoutExpired):
        return None, "command_failed"
    finally:
        if process is not None:
            if process.poll() is None:
                process.kill()
            process.wait()
            if process.stdout:
                process.stdout.close()


class Device:
    def __init__(self, serial=None, ace3=False, port=None, runner=capture):
        if ace3 == bool(serial) or (serial and not re.fullmatch(r"emulator-[0-9]+", serial)):
            raise BenchError("invalid_target")
        adb = "adb"
        if runner is capture:
            binary = ROOT / ".mobile/toolchains/sdk/platform-tools/adb"
            adb = str(binary) if binary.is_file() else shutil.which("adb")
            if not adb:
                raise BenchError("adb_unavailable")
        port = port if port is not None else int(os.environ.get("GILIGILI_ADB_PORT", "5037" if ace3 else "5097"))
        if not 1 <= port <= 65535:
            raise BenchError("invalid_adb_port")
        self.prefix = [adb, "-P", str(port)] + (["-d"] if ace3 else ["-s", serial])
        self.runner, self.ace3 = runner, ace3
        self.label = None
        self.calls = 0
        self.command_seconds = 0.0
        self.failures = {}

    def run(self, *args, required=False):
        args = list(args)
        if not command_allowed(args):
            raise BenchError("command_rejected")
        before = time.monotonic()
        text, status = self.runner(self.prefix + args)
        self.calls += 1
        self.command_seconds += time.monotonic() - before
        if status != "ok":
            self.failures[status] = self.failures.get(status, 0) + 1
            if required:
                raise BenchError("device_command_failed")
        return text or ""

    def verify(self):
        if self.run("get-state", required=True).strip() != "device":
            raise BenchError("device_not_ready")
        if self.ace3:
            if self.run("shell", "getprop", "ro.product.model", required=True).strip() != "PJE110":
                raise BenchError("unexpected_physical_model")
            label = "PJE110"
        else:
            lines = self.run("emu", "avd", "name", required=True).splitlines()
            label = lines[0].strip() if lines else ""
            if label not in AVDS or any(line.strip() not in {"", "OK"} for line in lines[1:]):
                raise BenchError("unexpected_avd")
        if self.label is not None and self.label != label:
            raise BenchError("target_changed")
        self.label = label
        return label

    def pid(self):
        values = self.run("shell", "pidof", PACKAGE).split()
        return int(values[0]) if len(values) == 1 and values[0].isdecimal() else None

    def start(self, recreate=False):
        self.verify()
        args = ["shell", "am", "start", "-W", "-n", ACTIVITY]
        if recreate:
            args += ["-f", "0x10008000"]
        return parse_start(self.run(*args, required=True))

    def start_url(self, url):
        if not sanctioned_playback_url(url):
            raise BenchError("invalid_playback_url")
        self.verify()
        return parse_start(
            self.run("shell", "am", "start", "-W", "-n", ACTIVITY,
                     "-a", "android.intent.action.VIEW", "-d", url, required=True)
        )

    def reverse(self, port):
        if not isinstance(port, int) or not 1024 <= port <= 65535:
            raise BenchError("invalid_reverse_port")
        self.verify()
        self.run("reverse", f"tcp:{port}", f"tcp:{port}", required=True)

    def unreverse(self, port):
        if not isinstance(port, int) or not 1024 <= port <= 65535:
            return
        self.run("reverse", "--remove", f"tcp:{port}")

    def stop(self):
        self.verify()
        self.run("shell", "am", "force-stop", PACKAGE, required=True)

    def logs(self, pid):
        return self.run("logcat", "-d", "-b", "main", "-v", "epoch", "--pid", str(pid),
                        "-t", "500", "GiliGiliMedia:I", "nsh:I", "*:S")


class Sampler:
    def __init__(self, device, profile="window"):
        self.device = device
        self.profile = profile
        self.frames, self.logs = Frames(), Logs()
        self.previous_proc = None
        self.previous_pid = None
        self.process_generation = 0
        hz = device.run("shell", "getconf", "CLK_TCK").strip()
        self.tick_hz = int(hz) if hz.isdecimal() and int(hz) > 0 else None

    def sample(self, baseline=False):
        d = self.device
        before = time.monotonic()
        calls = d.calls
        d.verify()
        pid = d.pid()
        changed = pid != self.previous_pid
        if changed:
            self.process_generation += 1
            self.previous_pid = pid
            self.previous_proc = None
            self.frames, self.logs = Frames(), Logs()
        power = d.run("shell", "dumpsys", "power")
        activity = d.run("shell", "dumpsys", "activity", "activities", PACKAGE)
        state = parse_state(power, activity, pid is not None)
        sf = d.run("shell", "dumpsys", "SurfaceFlinger", "--latency")
        refresh = parse_refresh(sf)
        if refresh["hz"] is None:
            refresh = parse_refresh(sf, d.run("shell", "dumpsys", "display"))
        cpu = {"single_core_percent": None, "source": "unavailable", "window_s": None}
        gfx = None
        memory = parse_memory("")
        events = []
        log_limit = False
        if pid is not None:
            proc = parse_proc(d.run("shell", "cat", f"/proc/{pid}/stat")) if self.tick_hz else None
            observed = time.monotonic()
            if proc is not None and self.previous_proc is not None and proc[1] != self.previous_proc[1]:
                changed = True
                self.process_generation += 1
                self.previous_proc = None
                self.frames, self.logs = Frames(), Logs()
            if proc is not None and self.previous_proc is not None:
                ticks, started = proc
                old_ticks, old_start, old_time = self.previous_proc
                window = observed - old_time
                if started == old_start and ticks >= old_ticks and window > 0:
                    cpu = {"single_core_percent": (ticks - old_ticks) / self.tick_hz / window * 100,
                           "source": "proc", "window_s": window}
            self.previous_proc = (*proc, observed) if proc else None
            if cpu["single_core_percent"] is None and not (proc is not None and baseline):
                top = parse_top(d.run("shell", "top", "-b", "-n", "1", "-p", str(pid)), pid)
                if top is not None:
                    cpu = {"single_core_percent": top, "source": "top_estimate", "window_s": None}
                else:
                    value = parse_cpuinfo(d.run("shell", "dumpsys", "cpuinfo"), pid)
                    if value is not None:
                        cpu = {"single_core_percent": value, "source": "cpuinfo_estimate", "window_s": None}
            # The default remote meminfo path runs GC inside ActivityThread.
            # Only request that when counting Java objects is the actual goal.
            flags = [] if self.profile == "objects" else ["--local"]
            memory = parse_memory(d.run("shell", "dumpsys", "meminfo", *flags, PACKAGE))
            if self.profile != "passive":
                gfx = self.frames.consume(d.run("shell", "dumpsys", "gfxinfo", PACKAGE, "framestats"),
                                          refresh["hz"], baseline=baseline or changed)
            raw_logs = d.logs(pid)
            log_limit = len(raw_logs.splitlines()) >= 500
            events = self.logs.consume(raw_logs, baseline=baseline or changed)
        if gfx is None:
            gfx = self.frames.consume("", refresh["hz"])
        thermal = parse_thermal(d.run("shell", "dumpsys", "thermalservice"))
        return {"process_generation": self.process_generation, "process_changed": changed,
                "state": {**state, **self.logs.state}, "cpu": cpu, "memory": memory, "ui": gfx,
                "refresh": refresh, "thermal": thermal, "media_events": events,
                "log_window_limit_reached": log_limit,
                "collection": {"wall_ms": (time.monotonic() - before) * 1000, "adb_calls": d.calls - calls}}


def collect(sampler, duration, interval, samples, checkpoint=None):
    start = time.monotonic()
    baseline = sampler.sample(baseline=True)
    baseline["time_s"] = 0.0
    baseline["baseline"] = True
    samples.append(baseline)
    if checkpoint:
        checkpoint(baseline)
    previous = baseline["state"]
    deadline = start + duration
    next_sample = time.monotonic() + min(interval, max(0, deadline - time.monotonic()))
    while time.monotonic() < deadline:
        time.sleep(max(0, min(next_sample, deadline) - time.monotonic()))
        sample = sampler.sample()
        sample["time_s"] = time.monotonic() - start
        sample["baseline"] = False
        samples.append(sample)
        sample["state_changed"] = sample["state"] != previous
        if checkpoint:
            checkpoint(sample)
        if any(sample["state"][key] != previous[key] for key in ("app", "screen")):
            print("Measurement state changed; app=" + sample["state"]["app"] + ", screen=" + str(sample["state"]["screen"]) + ".", flush=True)
        previous = sample["state"]
        next_sample += interval
        if next_sample < time.monotonic():
            next_sample = time.monotonic() + interval


def startup(device, args, rows):
    expected = "hot" if args.kind == "warm" and args.warm_mode == "resume" else args.kind
    if args.kind == "warm" and device.pid() is None:
        device.start()
        time.sleep(args.settle)
    for index in range(args.runs):
        if args.kind == "cold":
            device.stop()
            if device.pid() is not None:
                raise BenchError("force_stop_did_not_stop_app")
        before_pid = device.pid()
        before_proc = parse_proc(device.run("shell", "cat", f"/proc/{before_pid}/stat")) if before_pid else None
        prior_state = parse_state(device.run("shell", "dumpsys", "power"),
                                  device.run("shell", "dumpsys", "activity", "activities", PACKAGE),
                                  before_pid is not None)
        boot_before = uptime_ms(device.run("shell", "cat", "/proc/uptime"))
        before = time.monotonic()
        result = device.start(recreate=args.kind == "warm" and args.warm_mode == "recreate")
        elapsed = time.monotonic() - before
        boot_after = uptime_ms(device.run("shell", "cat", "/proc/uptime"))
        after_pid = device.pid()
        after_proc = parse_proc(device.run("shell", "cat", f"/proc/{after_pid}/stat")) if after_pid else None
        screen_after = parse_state(device.run("shell", "dumpsys", "power"), "", after_pid is not None)["screen"]
        identity_known = before_proc is not None and after_proc is not None
        same_process = before_pid is not None and before_pid == after_pid
        if identity_known:
            same_process = same_process and before_proc[1] == after_proc[1]
        result.update({"round": index + 1, "command_wall_ms": elapsed * 1000,
                       "same_process": same_process,
                       "screen_before": prior_state["screen"], "screen_after": screen_after,
                       "process_identity_check": "pid_and_start_ticks" if identity_known else "pid_only",
                       "activity_transition": {"cold": "process_started", "warm": "activity_created", "hot": "activity_reused"}.get(result["launch_state"], "unknown"),
                       "foreground_before": prior_state["app"] == "foreground"})
        result["valid_for_requested_kind"] = bool(
            result["status"] == "ok" and result["launch_state"] == expected
            and prior_state["screen"] == screen_after == "on"
            and after_pid is not None and (before_pid is None if expected == "cold" else same_process)
        )
        result["home"] = None
        rows.append(result)
        time.sleep(args.settle)
        if result["valid_for_requested_kind"] and expected != "hot":
            log = device.run("logcat", "-d", "-b", "main", "-v", "raw", "--pid", str(after_pid),
                             "-t", "2000", "GiliGiliLaunch:I", "*:S")
            result["home"] = parse_home(log, boot_before, boot_after, expected == "cold")


def summarize(samples, starts):
    groups = []
    for sample in samples:
        if sample.get("baseline"):
            continue
        state = sample["state"]
        key = (state["app"], state["screen"], state["phase"], state["playing"], state["released"], sample["process_generation"])
        if not groups or groups[-1]["key"] != key:
            groups.append({"key": key, "start_s": sample["time_s"], "end_s": sample["time_s"], "samples": []})
        groups[-1]["end_s"] = sample["time_s"]
        groups[-1]["samples"].append(sample)
    segments = []
    for group in groups:
        rows = group["samples"]
        stable = [row for row in rows if not row.get("state_changed")]
        sources = sorted({row["cpu"]["source"] for row in stable})
        rates = [hz for row in stable if (hz := row.get("refresh", {}).get("hz")) is not None]
        deadlines = [row["ui"] for row in stable if row["ui"].get("deadline_classified_frames")]
        observed = [row["ui"]["new_frames"] for row in rows if row["ui"]["new_frames"] is not None]
        segments.append({"app": group["key"][0], "screen": group["key"][1], "phase": group["key"][2], "playing": group["key"][3],
                         "released": group["key"][4], "process_generation": group["key"][5],
                         "start_s": group["start_s"], "end_s": group["end_s"], "sample_count": len(rows),
                         "cpu_single_core_percent": {source: distribution([row["cpu"]["single_core_percent"] for row in stable if row["cpu"]["source"] == source]) for source in sources},
                         "cpu_intervals_excluded_at_transition": len(rows) - len(stable),
                         "pss_kib": distribution([row["memory"]["pss_kib"] for row in rows]),
                         "rss_kib": distribution([row["memory"]["rss_kib"] for row in rows]),
                         "hwui_gpu": gpu_summary(rows),
                         "hwui_gpu_bytes": distribution([row["ui"].get("hwui", {}).get("gpu_bytes") for row in rows]),
                         "attached_views": distribution([row["ui"].get("hwui", {}).get("attached_views") for row in rows]),
                         "collection_ms": distribution([row["collection"]["wall_ms"] for row in rows]),
                         "refresh_hz_range": [min(rates), max(rates)] if rates else None,
                         "ui_deadline_classified_frames": sum(ui["deadline_classified_frames"] for ui in deadlines),
                         "ui_missed_deadline_frames": sum(ui["missed_deadline_frames"] for ui in deadlines) if deadlines else None,
                         "ui_frames_observed": sum(observed) if observed else None})
    valid = [row for row in starts if row["valid_for_requested_kind"]]
    pages = [row["home"] for row in valid if row.get("home")]
    home = {}
    for source in sorted({row["source"] for row in pages}):
        home[source] = {key: distribution([row[key] for row in pages if row["source"] == source])
                        for key in ("activity_setup_ms", "viewable_ms", "submitted_ms", "since_process_ms")}
    return {"segments": segments, "startup_total_ms": distribution([row["total_ms"] for row in valid]),
            "startup_activity_ms": distribution([row["activity_ms"] for row in valid]),
            "startup_excluded": len(starts) - len(valid), "home_by_source": home}


def measurement_root(root):
    base = root / ".mobile" / "tmp" / "measurements"
    if any(path.is_symlink() for path in (root / ".mobile", base.parent, base)):
        raise BenchError("unsafe_output_directory")
    base.mkdir(parents=True, exist_ok=True, mode=0o700)
    os.chmod(base, 0o700)
    return base


def report_directory(report):
    if not re.fullmatch(r"[0-9]{8}T[0-9]{6}Z-[0-9a-f]{8}", report["id"]):
        raise BenchError("invalid_report_identifier")
    directory = measurement_root(ROOT) / report["id"]
    directory.mkdir(mode=0o700)
    return directory


class Journal:
    """Keep complete sample lines if the host stops a long measurement."""

    def __init__(self, report):
        self.directory = report_directory(report)
        self.path = self.directory / "partial.jsonl"
        fd = os.open(self.path, os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o600)
        self.file = os.fdopen(fd, "w", encoding="utf-8", buffering=1)
        self.append({**report, "result": "in_progress"})

    def append(self, row):
        self.file.write(json.dumps(row, ensure_ascii=False, separators=(",", ":"), allow_nan=False) + "\n")

    def close(self):
        self.file.close()


def private_report(report, journal=None):
    directory = journal.directory if journal else report_directory(report)
    fd = os.open(directory / "report.json", os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o600)
    with os.fdopen(fd, "w", encoding="utf-8") as output:
        json.dump(report, output, ensure_ascii=False, indent=2, allow_nan=False)
        output.write("\n")
    if journal:
        journal.path.unlink()


def sha256_file(path):
    digest = hashlib.sha256()
    with Path(path).open("rb") as handle:
        while chunk := handle.read(65536):
            digest.update(chunk)
    return digest.hexdigest()


def ensure_test_video(directory, size):
    if size not in {"1920x1080", "3840x2160"}:
        raise BenchError("invalid_video_size")
    directory = Path(directory)
    directory.mkdir(parents=True, exist_ok=True)
    video = directory / f"{size}.mp4"
    if not video.is_file() or video.stat().st_size == 0:
        ffmpeg = shutil.which("ffmpeg")
        if not ffmpeg:
            raise BenchError("ffmpeg_unavailable")
        with tempfile.TemporaryDirectory(dir=directory) as temp_dir:
            clip = Path(temp_dir) / "clip.mp4"
            output = Path(temp_dir) / "video.mp4"
            first = subprocess.run(
                [ffmpeg, "-nostdin", "-loglevel", "error",
                 "-f", "lavfi", "-i", f"testsrc2=size={size}:rate=30",
                 "-t", "2", "-c:v", "libx264", "-preset", "veryfast",
                 "-threads", "4", "-g", "60", str(clip)],
                stdout=subprocess.DEVNULL, stderr=subprocess.PIPE, text=True,
            )
            if first.returncode != 0:
                raise BenchError("ffmpeg_encode_failed")
            second = subprocess.run(
                [ffmpeg, "-nostdin", "-loglevel", "error",
                 "-stream_loop", "14", "-i", str(clip),
                 "-f", "lavfi", "-i", "anullsrc=r=48000:cl=stereo",
                 "-t", "30", "-c:v", "copy", "-c:a", "aac",
                 "-movflags", "+faststart", str(output)],
                stdout=subprocess.DEVNULL, stderr=subprocess.PIPE, text=True,
            )
            if second.returncode != 0:
                raise BenchError("ffmpeg_mux_failed")
            os.replace(output, video)
    return video, sha256_file(video)


class LocalVideoServer:
    def __init__(self, video_path):
        self.video_path = Path(video_path)
        self.server = None
        self.thread = None
        self.port = None

    @property
    def url(self):
        return f"http://127.0.0.1:{self.port}/video.mp4"

    def __enter__(self):
        video_path = self.video_path

        class Handler(http.server.BaseHTTPRequestHandler):
            protocol_version = "HTTP/1.1"

            def log_message(self, _format, *_args):
                return

            def _serve(self, send_body):
                if self.path != "/video.mp4":
                    self.send_response(404)
                    self.send_header("Content-Length", "0")
                    self.send_header("Connection", "close")
                    self.end_headers()
                    return
                size = video_path.stat().st_size
                range_header = self.headers.get("Range")
                start = 0
                end = size - 1
                partial = False
                if range_header and range_header.lower().startswith("bytes="):
                    spec = range_header[6:].split(",", 1)[0].strip()
                    low, _, high = spec.partition("-")
                    if low.isdecimal():
                        start = int(low)
                        if high.isdecimal():
                            end = min(size - 1, int(high))
                        partial = True
                if start >= size or start > end:
                    self.send_response(416)
                    self.send_header("Content-Range", f"bytes */{size}")
                    self.send_header("Content-Length", "0")
                    self.send_header("Connection", "close")
                    self.end_headers()
                    return
                length = end - start + 1
                self.send_response(206 if partial else 200)
                if partial:
                    self.send_header("Content-Range", f"bytes {start}-{end}/{size}")
                self.send_header("Content-Type", "video/mp4")
                self.send_header("Accept-Ranges", "bytes")
                self.send_header("Content-Length", str(length))
                self.send_header("Connection", "close")
                self.end_headers()
                if not send_body:
                    return
                with video_path.open("rb") as handle:
                    handle.seek(start)
                    remaining = length
                    while remaining > 0:
                        chunk = handle.read(min(65536, remaining))
                        if not chunk:
                            break
                        self.wfile.write(chunk)
                        remaining -= len(chunk)

            def do_GET(self):
                self._serve(True)

            def do_HEAD(self):
                self._serve(False)

        self.server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Handler)
        self.port = self.server.server_address[1]
        self.thread = threading.Thread(target=self.server.serve_forever, daemon=True)
        self.thread.start()
        return self

    def __exit__(self, _exc_type, _exc, _tb):
        if self.server is not None:
            self.server.shutdown()
            self.server.server_close()
            self.server = None
        if self.thread is not None:
            self.thread.join(timeout=2)
            self.thread = None


def decimal_mb(byte_count):
    return float(byte_count) / 1_000_000.0


def kib_to_decimal_mb(kib):
    return float(kib) * 1024.0 / 1_000_000.0


def workspace_version(root=ROOT):
    cargo = Path(root) / "Cargo.toml"
    if not cargo.is_file():
        return "unknown"
    in_pkg = False
    for line in cargo.read_text(encoding="utf-8", errors="replace").splitlines():
        stripped = line.strip()
        if stripped.startswith("["):
            in_pkg = stripped == "[workspace.package]"
            continue
        if in_pkg:
            match = re.match(r'version\s*=\s*"([^"]+)"', stripped)
            if match:
                return match[1]
    return "unknown"


def git_commit(root=ROOT):
    head = subprocess.run(
        ["git", "-C", str(root), "rev-parse", "HEAD"],
        capture_output=True, text=True,
    )
    if head.returncode != 0 or not head.stdout.strip():
        return "unknown"
    commit = head.stdout.strip()
    status = subprocess.run(
        ["git", "-C", str(root), "status", "--porcelain"],
        capture_output=True, text=True,
    )
    if status.returncode == 0 and status.stdout.strip():
        commit += "-dirty"
    return commit


def perf_timestamp():
    return dt.datetime.now().strftime("%Y-%m-%d-%H%M%S")


def default_android_profile(label, ace3, engine):
    if ace3 or label == "PJE110":
        target = "ace3"
    else:
        mapping = {
            "GiliGiliPhone": "avd-phone",
            "GiliGiliTablet": "avd-tablet",
            "GiliGiliTV": "avd-tv",
        }
        target = mapping.get(label, re.sub(r"[^a-z0-9]+", "-", str(label).lower()).strip("-") or "device")
    return f"android-{target}-{engine}"


def resolve_apk(apk_arg, root=ROOT):
    if apk_arg:
        path = Path(apk_arg)
        if not path.is_file() or path.stat().st_size <= 0:
            raise BenchError("apk_not_found")
        return path
    for name in (
        "GiliGili-release-arm64-v8a.apk",
        "GiliGili-release-universal.apk",
        "GiliGili-debug-arm64-v8a.apk",
        "GiliGili-debug-x86_64.apk",
    ):
        candidate = Path(root) / "dist" / name
        if candidate.is_file() and candidate.stat().st_size > 0:
            return candidate
    return None


def check_thermal_gate(device, max_thermal, wait_seconds=60.0, poll_interval=2.0):
    deadline = time.monotonic() + max(0.0, wait_seconds)
    while True:
        thermal = parse_thermal(device.run("shell", "dumpsys", "thermalservice"))
        status = thermal["status"]
        if status is None or status <= max_thermal:
            return status
        remaining = deadline - time.monotonic()
        if remaining <= 0:
            raise BenchError("thermal_gate_exceeded")
        time.sleep(min(poll_interval, remaining))


def aggregate_perf_samples(samples):
    rows = [row for row in samples if not row.get("baseline")]
    stable = [row for row in rows if not row.get("state_changed")] or rows
    proc_cpu = [
        row["cpu"]["single_core_percent"]
        for row in stable
        if row["cpu"]["source"] == "proc" and row["cpu"]["single_core_percent"] is not None
    ]
    cpu_values = proc_cpu or [
        row["cpu"]["single_core_percent"]
        for row in stable
        if row["cpu"]["single_core_percent"] is not None
    ]
    mem_values = [
        kib_to_decimal_mb(row["memory"]["pss_kib"])
        for row in rows
        if row["memory"]["pss_kib"] is not None
    ]
    if not cpu_values or not mem_values:
        raise BenchError("insufficient_samples")
    return {
        "CPU %": round(float(statistics.median(cpu_values)), 4),
        "Memory MB": round(float(statistics.median(mem_values)), 4),
    }


def perf_package_round(apk_path):
    size = Path(apk_path).stat().st_size
    if size <= 0:
        raise BenchError("apk_not_found")
    return {"values": {"Installer MB": round(decimal_mb(size), 6)}}


def perf_startup_round(device, settle):
    rows = []
    run_args = argparse.Namespace(kind="cold", warm_mode="recreate", runs=1, settle=settle)
    startup(device, run_args, rows)
    if not rows or not rows[0]["valid_for_requested_kind"]:
        raise BenchError("startup_measurement_failed")
    row = rows[0]
    home = row.get("home")
    ms = home["submitted_ms"] if home and home.get("submitted_ms") is not None else row.get("total_ms")
    if ms is None or not math.isfinite(float(ms)):
        raise BenchError("startup_measurement_failed")
    return {"values": {"Window ms": float(ms)}}


def perf_idle_round(device, warmup, sample_seconds, interval):
    device.stop()
    if device.pid() is not None:
        raise BenchError("force_stop_did_not_stop_app")
    device.start()
    if warmup > 0:
        time.sleep(warmup)
    samples = []
    collect(Sampler(device, "passive"), sample_seconds, interval, samples)
    return {"values": aggregate_perf_samples(samples)}


def wait_for_playback(device, logs, timeout, poll_interval=0.5, want_first_frame=False):
    deadline = time.monotonic() + max(0.0, timeout)
    while True:
        pid = device.pid()
        if pid is not None:
            events = logs.consume(device.logs(pid))
            if want_first_frame:
                for event in events:
                    if event["kind"] == "first_frame" and event.get("latency_ms") is not None:
                        return float(event["latency_ms"])
                    if event["kind"] == "release" and event.get("first_frame_ms") is not None:
                        return float(event["first_frame_ms"])
            else:
                if logs.state.get("playing") is True and logs.state.get("phase") == "ready":
                    return True
                if any(event["kind"] == "first_frame" for event in events) and logs.state.get("playing") is not False:
                    return True
        remaining = deadline - time.monotonic()
        if remaining <= 0:
            raise BenchError("playback_timeout")
        time.sleep(min(poll_interval, remaining))


def perf_playback_round(device, video_url, warmup, sample_seconds, interval, wait_timeout, playback_url=None):
    logs = Logs()
    if playback_url:
        device.start_url(playback_url)
    else:
        pid = device.pid()
        if pid is None:
            device.start()
            pid = device.pid()
        if pid is not None:
            logs.consume(device.logs(pid), baseline=True)
        print(f"Waiting for playback ({video_url})...", file=sys.stderr, flush=True)
    wait_for_playback(device, logs, wait_timeout, want_first_frame=False)
    if warmup > 0:
        time.sleep(warmup)
    samples = []
    collect(Sampler(device, "passive"), sample_seconds, interval, samples)
    return {"values": aggregate_perf_samples(samples)}


def perf_opening_round(device, video_url, wait_timeout, playback_url=None):
    logs = Logs()
    if playback_url:
        device.stop()
        if device.pid() is not None:
            raise BenchError("force_stop_did_not_stop_app")
        device.start_url(playback_url)
    else:
        pid = device.pid()
        if pid is None:
            device.start()
            pid = device.pid()
        if pid is not None:
            logs.consume(device.logs(pid), baseline=True)
        print(f"Trigger playback for opening measurement ({video_url})...", file=sys.stderr, flush=True)
    latency_ms = wait_for_playback(device, logs, wait_timeout, want_first_frame=True)
    return {"values": {"Media to frame ms": float(latency_ms)}}


def write_perf_report(report, out_path):
    payload = json.dumps(report, ensure_ascii=False, indent=2, allow_nan=False) + "\n"
    if str(out_path) == "-":
        sys.stdout.write(payload)
        sys.stdout.flush()
        return None
    target = Path(out_path)
    target.parent.mkdir(parents=True, exist_ok=True)
    fd, temp_name = tempfile.mkstemp(dir=target.parent, prefix=".perf-", suffix=".tmp")
    try:
        with os.fdopen(fd, "w", encoding="utf-8") as handle:
            handle.write(payload)
        os.replace(temp_name, target)
    except Exception:
        if os.path.exists(temp_name):
            os.unlink(temp_name)
        raise
    return target


def parse_perf_scenes(only_arg):
    if not only_arg:
        return list(PERF_SCENES)
    scenes = []
    for item in str(only_arg).split(","):
        name = item.strip()
        if name not in PERF_SCENES:
            raise BenchError("invalid_perf_scene")
        if name not in scenes:
            scenes.append(name)
    if not scenes:
        raise BenchError("invalid_perf_scene")
    return scenes


def run_perf(device, args, *, video_builder=ensure_test_video, video_server_factory=LocalVideoServer, root=ROOT):
    label = device.verify()
    sdk_raw = device.run("shell", "getprop", "ro.build.version.sdk").strip()
    cores_raw = device.run("shell", "getconf", "_NPROCESSORS_ONLN").strip()
    pkg_text = device.run("shell", "dumpsys", "package", PACKAGE)
    ver_match = re.search(r"\bversionName=(\d+(?:\.\d+){1,3}(?:-dev)?)\s", pkg_text)
    version = ver_match[1] if ver_match else workspace_version(root)
    sf = device.run("shell", "dumpsys", "SurfaceFlinger", "--latency")
    refresh = parse_refresh(sf)
    if refresh["hz"] is None:
        refresh = parse_refresh(sf, device.run("shell", "dumpsys", "display"))
    refresh_hz = round(refresh["hz"], 1) if refresh["hz"] is not None else None
    profile = args.profile or default_android_profile(label, args.ace3, args.engine)
    commit = git_commit(root)
    timestamp = perf_timestamp()
    base_conditions = {
        "target": label,
        "sdk": int(sdk_raw) if sdk_raw.isdecimal() else None,
        "cpu_count": int(cores_raw) if cores_raw.isdecimal() else None,
        "engine": args.engine,
        "refresh_hz": refresh_hz,
        "memory_metric": "pss_mb",
        "thermal_gate": args.max_thermal,
    }
    scenes = parse_perf_scenes(args.only)
    if args.only is None and resolve_apk(args.apk, root) is None:
        scenes = [scene for scene in scenes if scene != "package"]
    perf_dir = Path(root) / "outputs" / "perf"
    report = {}
    for scene in scenes:
        conditions = dict(base_conditions)
        rounds = []
        if scene == "package":
            apk = resolve_apk(args.apk, root)
            if apk is None:
                raise BenchError("apk_not_found")
            rounds.append(perf_package_round(apk))
        else:
            count = args.runs if args.runs is not None else DEFAULT_PERF_RUNS[scene]
            if scene in VIDEO_SIZES:
                size = VIDEO_SIZES[scene]
                video_path, video_sha = video_builder(perf_dir, size)
                conditions["video"] = f"{size} 30fps AVC"
                conditions["sha256"] = video_sha
                if scene in DEFAULT_WARMUP_S:
                    warmup = args.warmup if args.warmup is not None else DEFAULT_WARMUP_S[scene]
                    sample_s = args.sample_seconds if args.sample_seconds is not None else DEFAULT_SAMPLE_S[scene]
                    conditions["warmup_s"] = warmup
                    conditions["sample_s"] = sample_s
                else:
                    warmup = sample_s = None
                with video_server_factory(video_path) as server:
                    device.reverse(server.port)
                    try:
                        for index in range(count):
                            if index > 0 and args.cooldown > 0:
                                time.sleep(args.cooldown)
                            check_thermal_gate(device, args.max_thermal, args.thermal_wait)
                            if scene == "opening":
                                rounds.append(
                                    perf_opening_round(device, server.url, args.wait_playback, args.playback_url)
                                )
                            else:
                                rounds.append(
                                    perf_playback_round(
                                        device, server.url, warmup, sample_s,
                                        args.interval, args.wait_playback, args.playback_url,
                                    )
                                )
                    finally:
                        device.unreverse(server.port)
            elif scene == "startup":
                for index in range(count):
                    if index > 0 and args.cooldown > 0:
                        time.sleep(args.cooldown)
                    check_thermal_gate(device, args.max_thermal, args.thermal_wait)
                    rounds.append(perf_startup_round(device, args.settle))
            elif scene == "idle":
                warmup = args.warmup if args.warmup is not None else DEFAULT_WARMUP_S["idle"]
                sample_s = args.sample_seconds if args.sample_seconds is not None else DEFAULT_SAMPLE_S["idle"]
                conditions["warmup_s"] = warmup
                conditions["sample_s"] = sample_s
                for index in range(count):
                    if index > 0 and args.cooldown > 0:
                        time.sleep(args.cooldown)
                    check_thermal_gate(device, args.max_thermal, args.thermal_wait)
                    rounds.append(perf_idle_round(device, warmup, sample_s, args.interval))
        report[scene] = {
            "version": version,
            "commit": commit,
            "time": timestamp,
            "conditions": conditions,
            "rounds": rounds,
        }
    out_path = args.out if args.out is not None else str(perf_dir / "latest" / f"{profile}.json")
    saved = write_perf_report(report, out_path)
    return profile, report, saved


class Parser(argparse.ArgumentParser):
    def error(self, message):
        self.exit(2, "Invalid measurement arguments. Use --help.\n")


def parse_args(argv=None):
    parser = Parser(description=__doc__)
    parser.add_argument("mode", choices=["startup", "sample", "monitor", "perf"])
    target = parser.add_mutually_exclusive_group(required=True)
    target.add_argument("--serial", metavar="GILIGILI_EMULATOR")
    target.add_argument("--ace3", action="store_true")
    parser.add_argument("--adb-port", type=int)
    parser.add_argument("--kind", choices=["cold", "warm"], default="cold")
    parser.add_argument("--warm-mode", choices=["recreate", "resume"], default="recreate")
    parser.add_argument("--runs", type=int)
    parser.add_argument("--settle", type=float, default=3)
    parser.add_argument("--duration", type=float)
    parser.add_argument("--interval", type=float)
    parser.add_argument("--profile")
    parser.add_argument("--scenario", choices=["unspecified", "idle", "playback", "browse"], default="unspecified")
    parser.add_argument("--only")
    parser.add_argument("--engine", choices=["exo", "mpv"], default="exo")
    parser.add_argument("--apk")
    parser.add_argument("--out")
    parser.add_argument("--max-thermal", type=int, default=0)
    parser.add_argument("--cooldown", type=float, default=5.0)
    parser.add_argument("--warmup", type=float)
    parser.add_argument("--sample-seconds", type=float)
    parser.add_argument("--wait-playback", type=float, default=60.0)
    parser.add_argument("--thermal-wait", type=float, default=60.0)
    parser.add_argument("--playback-url")
    args = parser.parse_args(argv)
    if args.mode == "perf":
        if args.profile is not None and not PROFILE_RE.fullmatch(args.profile):
            raise BenchError("invalid_profile_name")
        if args.only is not None:
            parse_perf_scenes(args.only)
        if args.playback_url is not None and not sanctioned_playback_url(args.playback_url):
            raise BenchError("invalid_playback_url")
        if args.runs is not None and not 1 <= args.runs <= 1000:
            raise BenchError("invalid_measurement_range")
        if not 0 <= args.max_thermal <= 6:
            raise BenchError("invalid_thermal_gate")
        args.interval = args.interval if args.interval is not None else 1.0
        args.duration = args.duration if args.duration is not None else 30.0
        for value in (args.cooldown, args.wait_playback, args.thermal_wait):
            if not (math.isfinite(value) and value >= 0):
                raise BenchError("invalid_measurement_range")
        if args.warmup is not None and not (math.isfinite(args.warmup) and args.warmup >= 0):
            raise BenchError("invalid_measurement_range")
        if args.sample_seconds is not None and not (math.isfinite(args.sample_seconds) and args.sample_seconds > 0):
            raise BenchError("invalid_measurement_range")
    else:
        if args.profile is None:
            args.profile = "window"
        elif args.profile not in {"passive", "window", "objects"}:
            parser.error("invalid profile")
        args.runs = args.runs if args.runs is not None else 5
        args.interval = args.interval if args.interval is not None else (5 if args.mode == "monitor" else 1)
        args.duration = args.duration if args.duration is not None else (3600 if args.mode == "monitor" else 30)
        if not 1 <= args.runs <= 1000:
            raise BenchError("invalid_measurement_range")
    if not (math.isfinite(args.duration) and args.duration > 0
            and math.isfinite(args.interval) and args.interval > 0 and math.isfinite(args.settle) and args.settle >= 0):
        raise BenchError("invalid_measurement_range")
    return args


def main(argv=None):
    report = None
    journal = None
    digest = hashlib.sha256(Path(__file__).read_bytes()).hexdigest()
    device = None
    try:
        args = parse_args(argv)
        device = Device(args.serial, args.ace3, args.adb_port)
        if args.mode == "perf":
            profile, _perf_report, saved = run_perf(device, args)
            if saved is not None:
                print(f"Saved perf report for {profile} to {saved}.")
            return 0
        label = device.verify()
        identifier = dt.datetime.now(dt.timezone.utc).strftime("%Y%m%dT%H%M%SZ") + "-" + uuid.uuid4().hex[:8]
        sdk = device.run("shell", "getprop", "ro.build.version.sdk").strip()
        cores = device.run("shell", "getconf", "_NPROCESSORS_ONLN").strip()
        package = device.run("shell", "dumpsys", "package", PACKAGE)
        version = re.search(r"\bversionName=(\d+(?:\.\d+){1,3}(?:-dev)?)\s", package)
        code = re.search(r"\bversionCode=(\d+)\b", package)
        report = {"schema": 1, "id": identifier, "started_utc": dt.datetime.now(dt.timezone.utc).isoformat(),
                  "mode": args.mode, "scenario": args.scenario,
                  "target": {"kind": "ace3" if args.ace3 else "avd", "model": label,
                             "sdk": int(sdk) if sdk.isdecimal() else None, "cpu_count": int(cores) if cores.isdecimal() else None},
                  "app": {"version": version[1] if version else None, "version_code": int(code[1]) if code else None},
                  "conditions": {"requested_start": args.kind if args.mode == "startup" else None,
                                 "profile": args.profile if args.mode != "startup" else None,
                                 "warm_mode": args.warm_mode if args.mode == "startup" and args.kind == "warm" else None,
                                 "requested_runs": args.runs if args.mode == "startup" else None,
                                 "duration_s": args.duration if args.mode != "startup" else None,
                                 "interval_s": args.interval if args.mode != "startup" else None,
                                 "settle_s": args.settle, "screen_modified": False, "navigation_performed": False},
                  "samples": [], "startup": [], "result": "complete"}
        if args.mode == "startup":
            startup(device, args, report["startup"])
        else:
            if args.mode == "monitor":
                report["collector"] = {"script_sha256": digest}
                journal = Journal(report)
                print("Recording private measurement " + identifier + ".", flush=True)
            collect(Sampler(device, args.profile), args.duration, args.interval, report["samples"],
                    journal.append if journal else None)
    except KeyboardInterrupt:
        if report is None:
            print("Measurement interrupted before collection.", file=sys.stderr)
            return 130
        report["result"] = "interrupted"
    except (BenchError, OSError, ValueError):
        if report is None:
            print("Measurement refused or target unavailable.", file=sys.stderr)
            return 2
        report["result"] = "collector_failed"
    finally:
        if journal:
            journal.close()
    if report is None:
        return 2
    report["summary"] = summarize(report["samples"], report["startup"])
    report["collector"] = {"adb_calls": device.calls, "adb_command_seconds": device.command_seconds,
                           "failures": device.failures, "output_limit_bytes": MAX_OUTPUT,
                           "script_sha256": digest}
    try:
        private_report(report, journal)
    except (OSError, BenchError, ValueError):
        print("Could not write private measurement report.", file=sys.stderr)
        return 2
    print("Saved private measurement " + report["id"] + ".")
    return 0 if report["result"] == "complete" else 130 if report["result"] == "interrupted" else 2


def interrupted(_signum, _frame):
    raise KeyboardInterrupt


if __name__ == "__main__":
    signal.signal(signal.SIGTERM, interrupted)
    sys.exit(main())
