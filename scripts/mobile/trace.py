#!/usr/bin/env python3
"""Private GiliGili AVD Perfetto capture and offline numeric aggregation."""
import argparse
import csv
import datetime as dt
import hashlib
import io
import json
import math
import os
from pathlib import Path
import re
import selectors
import subprocess
import sys
import time
import uuid

sys.path.insert(0, str(Path(__file__).resolve().parent))
import bench

ROOT = Path(__file__).resolve().parents[2]
PACKAGE = bench.PACKAGE
MAX_TRACE = 128 * 1024 * 1024
FRAME_CLASSES = {"main_window_candidate", "video_surface_candidate", "other_app_surface"}
CPU_CLASSES = {"main", "render_thread", "nsh_images", "other_app_threads"}


def config(duration):
    if not math.isfinite(duration) or not 1 <= duration <= 120:
        raise bench.BenchError("invalid_duration")
    return f'''duration_ms: {round(duration * 1000)}
buffers {{ size_kb: 32768 fill_policy: RING_BUFFER }}
data_sources {{ config {{ name: "android.surfaceflinger.frametimeline" }} }}
data_sources {{ config {{ name: "linux.ftrace" ftrace_config {{
  compact_sched {{ enabled: true }}
  ftrace_events: "sched/sched_switch"
  ftrace_events: "sched/sched_process_exit"
  ftrace_events: "sched/sched_process_free"
  ftrace_events: "task/task_newtask"
  ftrace_events: "task/task_rename"
}} }} }}
data_sources {{ config {{ name: "linux.process_stats" process_stats_config {{ scan_all_processes_on_start: true }} }} }}
'''


def queries(offset=0, window=None):
    if not math.isfinite(offset) or offset < 0 or (window is not None and (not math.isfinite(window) or window <= 0)):
        raise bench.BenchError("invalid_window")
    begin = f"start_ts + {round(offset * 1e9)}"
    end = "end_ts" if window is None else f"MIN(end_ts, {begin} + {round(window * 1e9)})"
    base = f"""WITH bounds AS (SELECT {begin} AS lo, {end} AS hi FROM trace_bounds),
app AS (SELECT upid, pid FROM process WHERE name = '{PACKAGE}')"""
    # Join only the display frames linked to this app. App slice ends are NOT display present times.
    frames = base + """,
expected AS (
 SELECT upid, surface_frame_token, layer_name, MAX(ts+dur) AS deadline, COUNT(*) AS matches
 FROM expected_frame_timeline_slice WHERE dur >= 0 AND upid IN (SELECT upid FROM app)
 GROUP BY upid, surface_frame_token, layer_name
), display AS (
 SELECT display_frame_token, MIN(ts+dur) AS presented, COUNT(DISTINCT ts+dur) AS endpoints
 FROM actual_frame_timeline_slice WHERE dur >= 0 AND (surface_frame_token IS NULL OR surface_frame_token = 0)
 AND upid IN (SELECT upid FROM process WHERE name IN ('/system/bin/surfaceflinger', 'surfaceflinger'))
 GROUP BY display_frame_token
), frames AS (
 SELECT a.upid, a.layer_name, a.surface_frame_token, a.ts, a.dur, a.on_time_finish, a.jank_type, a.present_type,
 CASE WHEN INSTR(a.layer_name, 'io.github.giligili/com.longbridge.nsh.MainActivity') > 0
           AND INSTR(a.layer_name, 'SurfaceView') > 0 THEN 'video_surface_candidate'
      WHEN INSTR(a.layer_name, 'io.github.giligili/com.longbridge.nsh.MainActivity') > 0
           AND INSTR(a.layer_name, 'SurfaceView') = 0 THEN 'main_window_candidate'
      ELSE 'other_app_surface' END AS class,
 CASE WHEN e.matches = 1 THEN e.deadline END AS deadline,
 CASE WHEN d.endpoints = 1 AND d.presented >= b.lo AND d.presented < b.hi
           AND a.present_type IN ('On-time Present', 'Late Present', 'Early Present') THEN d.presented END AS presented
 FROM actual_frame_timeline_slice a JOIN app USING(upid) CROSS JOIN bounds b
 LEFT JOIN expected e ON e.upid=a.upid AND e.surface_frame_token=a.surface_frame_token AND e.layer_name IS a.layer_name
 LEFT JOIN display d ON d.display_frame_token=a.display_frame_token
 WHERE a.surface_frame_token > 0 AND a.dur >= 0 AND a.ts >= b.lo AND a.ts+a.dur <= b.hi
), unique_presents AS (
 SELECT DISTINCT class, upid, layer_name, presented FROM frames WHERE presented IS NOT NULL
), intervals AS (
 SELECT class, presented - LAG(presented) OVER (PARTITION BY upid, layer_name ORDER BY presented) AS delta
 FROM unique_presents
), interval_stats AS (
 SELECT class, COUNT(delta) AS interval_count, AVG(delta)/1e6 AS present_interval_avg_ms,
 MIN(delta)/1e6 AS present_interval_min_ms, MAX(delta)/1e6 AS present_interval_max_ms
 FROM intervals WHERE delta > 0 GROUP BY class
)
SELECT f.class, COUNT(*) AS frame_rows, COUNT(DISTINCT f.upid) AS process_count,
 COUNT(DISTINCT f.layer_name) AS layer_count,
 SUM(f.deadline IS NOT NULL) AS expected_matched_frames,
 SUM(CASE WHEN f.deadline IS NOT NULL AND f.ts+f.dur > f.deadline THEN 1 ELSE 0 END) AS deadline_exceeded_frames,
 SUM(CASE WHEN f.on_time_finish = 0 THEN 1 ELSE 0 END) AS finish_late_frames,
 SUM(f.on_time_finish IN (0,1)) AS finish_classified_frames,
 SUM(CASE WHEN f.jank_type IS NOT NULL AND f.jank_type != '' AND f.jank_type != 'None' THEN 1 ELSE 0 END) AS jank_frames,
 SUM(f.jank_type IS NOT NULL AND f.jank_type != '') AS jank_classified_frames,
 SUM(INSTR(f.jank_type,'App Deadline Missed')>0) AS app_deadline_jank_frames,
 SUM(INSTR(f.jank_type,'SurfaceFlinger CPU Deadline Missed')>0) AS sf_cpu_deadline_jank_frames,
 SUM(INSTR(f.jank_type,'SurfaceFlinger GPU Deadline Missed')>0) AS sf_gpu_deadline_jank_frames,
 SUM(INSTR(f.jank_type,'Buffer Stuffing')>0) AS buffer_stuffing_frames,
 SUM(INSTR(f.jank_type,'Prediction Error')>0) AS prediction_error_frames,
 SUM(f.present_type='Late Present') AS late_present_frames,
 SUM(CASE WHEN f.present_type = 'Dropped Frame' THEN 1 ELSE 0 END) AS dropped_frames,
 SUM(f.presented IS NOT NULL) AS display_linked_frames,
 COALESCE(i.interval_count,0) AS interval_count,
 i.present_interval_avg_ms, i.present_interval_min_ms, i.present_interval_max_ms
FROM frames f LEFT JOIN interval_stats i USING(class) GROUP BY f.class ORDER BY f.class;
"""
    cpu = base + """,
runs AS (
 SELECT s.utid, MAX(s.ts,b.lo) AS lo, MIN(s.ts+s.dur,b.hi) AS hi,
 CASE WHEN t.tid=a.pid THEN 'main' WHEN t.name='RenderThread' THEN 'render_thread'
      WHEN t.name='nsh-images' OR t.name GLOB 'nsh-images-[0-9]*' THEN 'nsh_images'
      ELSE 'other_app_threads' END AS class
 FROM sched s JOIN thread t USING(utid) JOIN app a USING(upid) CROSS JOIN bounds b
 WHERE s.dur > 0 AND s.ts < b.hi AND s.ts+s.dur > b.lo
)
SELECT class, COUNT(DISTINCT utid) AS thread_count, COUNT(*) AS sched_slices,
 SUM(hi-lo)/1e6 AS cpu_ms FROM runs WHERE hi>lo GROUP BY class ORDER BY class;
"""
    coverage = base + """
SELECT MAX(0,hi-lo)/1e9 AS window_s, (SELECT COUNT(*) FROM app) AS process_count,
 (SELECT COUNT(*) FROM sched s CROSS JOIN bounds b WHERE s.ts < b.hi AND s.ts+s.dur > b.lo AND s.dur>0) > 0 AS sched_present
FROM bounds;
"""
    quality = """SELECT
 COALESCE(SUM(CASE WHEN severity='data_loss' AND value>0 THEN 1 ELSE 0 END),0) AS data_loss_stat_count,
 COALESCE(SUM(CASE WHEN severity='error' AND value>0 THEN 1 ELSE 0 END),0) AS error_stat_count
FROM stats;"""
    return {"coverage": coverage, "frames": frames, "cpu": cpu, "quality": quality}


FRAME_INTS = {"frame_rows", "process_count", "layer_count", "expected_matched_frames", "deadline_exceeded_frames",
              "finish_late_frames", "finish_classified_frames", "jank_frames", "jank_classified_frames", "dropped_frames", "display_linked_frames", "interval_count"}
FRAME_INTS |= {"app_deadline_jank_frames", "sf_cpu_deadline_jank_frames", "sf_gpu_deadline_jank_frames",
               "buffer_stuffing_frames", "prediction_error_frames", "late_present_frames"}
FRAME_FLOATS = {"present_interval_avg_ms", "present_interval_min_ms", "present_interval_max_ms"}
SCHEMAS = {"frames": (FRAME_INTS, FRAME_FLOATS, FRAME_CLASSES),
           "cpu": ({"thread_count", "sched_slices"}, {"cpu_ms"}, CPU_CLASSES),
           "coverage": ({"process_count", "sched_present"}, {"window_s"}, None),
           "quality": ({"data_loss_stat_count", "error_stat_count"}, set(), None)}


def parse_result(text, kind):
    ints, floats, classes = SCHEMAS[kind]
    fields = ints | floats | ({"class"} if classes else set())
    reader = csv.DictReader(io.StringIO(text.strip()))
    if set(reader.fieldnames or []) != fields:
        raise bench.BenchError("unexpected_query_output")
    rows = []
    for row in reader:
        if len(rows) >= (len(classes) if classes else 1) or None in row:
            raise bench.BenchError("unexpected_query_output")
        parsed = {}
        for key, value in row.items():
            if key == "class":
                if value not in classes or any(prior["class"] == value for prior in rows):
                    raise bench.BenchError("unexpected_query_output")
                parsed[key] = value
            elif value in {"[NULL]", "NULL", "", None}:
                parsed[key] = None
            elif key in ints:
                if not re.fullmatch(r"[0-9]+", value):
                    raise bench.BenchError("unexpected_query_output")
                parsed[key] = int(value)
            else:
                number = bench.number(value)
                if number is None or number < 0:
                    raise bench.BenchError("unexpected_query_output")
                parsed[key] = number
        rows.append(parsed)
    return rows


def native_tool(path):
    path = Path(path).expanduser().resolve(strict=True)
    with path.open("rb") as source:
        magic = source.read(4)
    if not path.is_file() or not os.access(path, os.X_OK) or magic not in {b"\x7fELF", b"\xcf\xfa\xed\xfe", b"\xfe\xed\xfa\xcf", b"\xca\xfe\xba\xbe"}:
        raise bench.BenchError("native_processor_required")
    return path


def digest(path):
    result = hashlib.sha256()
    with Path(path).open("rb") as source:
        for chunk in iter(lambda: source.read(65536), b""):
            result.update(chunk)
    return result.hexdigest()


def analyze(raw, tool, offset, window, runner=bench.capture):
    raw = Path(raw).expanduser().resolve(strict=True)
    if not raw.is_file() or not 0 < raw.stat().st_size <= MAX_TRACE:
        raise bench.BenchError("invalid_trace_file")
    output = {"gpu": {"status": "unavailable", "reason": "gpu_execution_not_collected"}}
    for kind, sql in queries(offset, window).items():
        text, status = runner([str(tool), "--no-ftrace-raw", "-Q", sql, str(raw)], timeout=120)
        if status != "ok":
            output[kind] = {"status": "unavailable", "reason": "query_failed_or_schema_unsupported"}
            continue
        try:
            rows = parse_result(text, kind)
        except bench.BenchError:
            output[kind] = {"status": "unavailable", "reason": "unexpected_query_output"}
            continue
        output[kind] = {"status": "available" if rows else "no_rows", "rows": rows}
        if kind in {"frames", "cpu"}:
            classes = FRAME_CLASSES if kind == "frames" else CPU_CLASSES
            output[kind]["unobserved_classes"] = sorted(classes - {row["class"] for row in rows})
        if kind == "frames":
            output[kind]["classification"] = "layer_name_heuristic_candidates_only"
    return output


def stream_capture(command, text_config, raw, timeout, limit=MAX_TRACE):
    """Bound stdout directly to an exclusive private file; never retain binary output in memory."""
    process = None
    count = 0
    env = bench.command_environment(command)
    deadline = time.monotonic() + timeout
    try:
        fd = os.open(raw, os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o600)
        with os.fdopen(fd, "wb") as output:
            process = subprocess.Popen(command, stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                                       stderr=subprocess.DEVNULL, env=env)
            process.stdin.write(text_config.encode())
            process.stdin.close()
            with selectors.DefaultSelector() as selector:
                selector.register(process.stdout, selectors.EVENT_READ)
                while selector.get_map():
                    remaining = deadline - time.monotonic()
                    if remaining <= 0:
                        raise bench.BenchError("capture_timeout")
                    for key, _ in selector.select(min(0.2, remaining)):
                        chunk = os.read(key.fileobj.fileno(), 65536)
                        if not chunk:
                            selector.unregister(key.fileobj)
                            continue
                        if count + len(chunk) > limit:
                            raise bench.BenchError("trace_output_limit")
                        output.write(chunk)
                        count += len(chunk)
            result = process.wait(timeout=max(0.01, deadline - time.monotonic()))
            if result != 0 or count == 0:
                raise bench.BenchError("capture_failed_or_empty")
        return count
    except (OSError, subprocess.TimeoutExpired):
        raise bench.BenchError("capture_io_or_timeout") from None
    finally:
        if process is not None:
            if process.poll() is None:
                process.kill()
            process.wait()
            if process.stdin and not process.stdin.closed:
                try:
                    process.stdin.close()
                except OSError:
                    pass
            if process.stdout:
                process.stdout.close()


class Device(bench.Device):
    def __init__(self, serial, port, raw, runner=bench.capture):
        super().__init__(serial, False, port, runner)
        self.raw = raw
        self.trace_bytes = 0

    def allowed(self, args):
        return list(args) in [["get-state"], ["emu", "avd", "name"], ["shell", "pidof", PACKAGE],
                              ["shell", "getprop", "ro.build.version.sdk"],
                              ["shell", "-T", "perfetto", "--txt", "-c", "-", "-o", "-"]]

    def run(self, *args, required=False):
        # Binary capture must go through stream_capture, never the text command collector.
        if not self.allowed(args) or "perfetto" in args:
            raise bench.BenchError("command_rejected")
        before = time.monotonic()
        text, status = self.runner(self.prefix + list(args))
        self.calls += 1
        self.command_seconds += time.monotonic() - before
        if status != "ok":
            self.failures[status] = self.failures.get(status, 0) + 1
            if required:
                raise bench.BenchError("device_command_failed")
        return text or ""

    def capture_trace(self, duration):
        text_config = config(duration)
        self.verify()
        if self.pid() is None:
            raise bench.BenchError("app_not_running")
        args = ["shell", "-T", "perfetto", "--txt", "-c", "-", "-o", "-"]
        if not self.allowed(args):
            raise bench.BenchError("command_rejected")
        before = time.monotonic()
        self.calls += 1
        try:
            self.trace_bytes = stream_capture(self.prefix + args, text_config, self.raw, duration + 20)
        except bench.BenchError:
            self.failures["capture_failed"] = self.failures.get("capture_failed", 0) + 1
            raise
        finally:
            self.command_seconds += time.monotonic() - before


def allocate():
    base = bench.measurement_root(ROOT)
    identifier = dt.datetime.now(dt.timezone.utc).strftime("%Y%m%dT%H%M%SZ") + "-" + uuid.uuid4().hex[:8]
    directory = base / identifier
    directory.mkdir(mode=0o700)
    return identifier, directory


def arguments(argv=None):
    parser = bench.Parser(description=__doc__)
    parser.add_argument("mode", choices=["capture", "analyze"])
    parser.add_argument("--serial", metavar="GILIGILI_EMULATOR")
    parser.add_argument("--adb-port", type=int)
    parser.add_argument("--duration", type=float, default=10)
    parser.add_argument("--input", type=Path)
    parser.add_argument("--processor", type=Path, default=ROOT / ".mobile/toolchains/tools/trace_processor_shell")
    parser.add_argument("--offset", type=float, default=0)
    parser.add_argument("--window", type=float)
    parser.add_argument("--keep-raw", action="store_true")
    args = parser.parse_args(argv)
    config(args.duration)
    queries(args.offset, args.window)
    if args.mode == "capture":
        if not args.serial or not re.fullmatch(r"emulator-[0-9]+", args.serial) or args.input:
            raise bench.BenchError("invalid_capture_target")
    elif not args.input or args.serial or args.keep_raw or args.adb_port is not None:
        raise bench.BenchError("invalid_analysis_arguments")
    return args


def main(argv=None):
    device = directory = raw = None
    keep_raw = False
    report = None
    status = 0
    try:
        args = arguments(argv)
        tool = native_tool(args.processor)
        identifier, directory = allocate()
        report = {"schema": 1, "id": identifier, "mode": args.mode, "result": "complete",
                  "started_utc": dt.datetime.now(dt.timezone.utc).isoformat(),
                  "conditions": {"duration_s": args.duration if args.mode == "capture" else None,
                                 "offset_s": args.offset, "window_s": args.window,
                                 "buffer_kib": 32768, "max_trace_bytes": MAX_TRACE,
                                 "transport": "adb_shell_v2_stdout",
                                 "app_started": False, "screen_modified": False},
                  "collector": {"script_sha256": digest(__file__), "processor_sha256": digest(tool)},
                  "raw_retained": False}
        if args.mode == "capture":
            raw = directory / "raw.pftrace"
            device = Device(args.serial, args.adb_port, raw)
            label = device.verify()
            sdk = device.run("shell", "getprop", "ro.build.version.sdk").strip()
            report["target"] = {"kind": "avd", "model": label, "sdk": int(sdk) if sdk.isdecimal() else None}
            device.capture_trace(args.duration)
            keep_raw = args.keep_raw and raw.is_file() and 0 < raw.stat().st_size <= MAX_TRACE
        else:
            raw = args.input
            report["target"] = {"kind": "offline_unverified"}
        report["summary"] = analyze(raw, tool, args.offset, args.window)
    except KeyboardInterrupt:
        status = 130
        if report is not None:
            report["result"] = "interrupted"
    except (bench.BenchError, OSError, ValueError):
        status = 2
        if report is not None:
            report["result"] = "collector_failed"
    finally:
        if device is not None:
            report["collector"].update({"adb_calls": device.calls, "adb_command_seconds": device.command_seconds,
                                        "trace_bytes": device.trace_bytes, "failures": device.failures})
        if device is not None and raw is not None and raw.exists():
            try:
                if keep_raw:
                    os.chmod(raw, 0o600)
                    report["raw_retained"] = True
                else:
                    raw.unlink()
            except OSError:
                status = 2
                report["result"] = "cleanup_incomplete"
    if report is None:
        print("Trace request refused or local tool unavailable.", file=sys.stderr)
        return status or 2
    try:
        fd = os.open(directory / "trace-summary.json", os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o600)
        with os.fdopen(fd, "w", encoding="utf-8") as output:
            json.dump(report, output, ensure_ascii=False, indent=2, allow_nan=False)
            output.write("\n")
    except (OSError, ValueError):
        print("Could not write private trace summary.", file=sys.stderr)
        return 2
    print("Saved private trace summary " + report["id"] + ".")
    return status


if __name__ == "__main__":
    sys.exit(main())
