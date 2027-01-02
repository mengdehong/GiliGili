import math
import os
import re
import tempfile
import time
from dataclasses import dataclass
from datetime import datetime, timezone
from pathlib import Path

from ...core import process, sha256_file
from ...platform import check_interrupted, interrupted
from ...report import ensure
from ..adb import PACKAGE, Device, Target, valid_serial
from ..inspect import allocate, save_private
from ..parse import uint

MAX_TRACE = 128 * 1024 * 1024
ROOT = Path(__file__).parent


@dataclass
class Query:
    name: str
    classes: tuple
    counts: tuple
    measurements: tuple

    def statement(self, offset=0, window=None):
        sql = (ROOT / (self.name + ".sql")).read_text(encoding="utf8")
        if self.name == "quality":
            return sql
        begin = f"start_ts + {offset * 1e9:.0f}"
        end = (
            "end_ts" if window is None else f"MIN(end_ts, {begin} + {window * 1e9:.0f})"
        )
        return f"WITH bounds AS (SELECT {begin} AS lo, {end} AS hi FROM trace_bounds), app AS (SELECT upid, pid FROM process WHERE name = '{PACKAGE}') {sql}"

    def parse(self, text):
        def fields(line):
            return [
                v[1:-1] if len(v) >= 2 and v[0] == v[-1] == '"' else v
                for v in map(str.strip, line.split(","))
            ]

        lines = text.strip().splitlines()
        ensure(lines, "missing query output")
        headers = fields(lines[0])
        expected = set(self.counts + self.measurements)
        if self.classes:
            expected.add("class")
        ensure(
            len(headers) == len(expected) and set(headers) == expected,
            "unexpected columns",
        )
        missing = set(self.classes)
        rows = []
        for line in lines[1:]:
            cells = fields(line)
            ensure(
                len(rows) < max(1, len(self.classes)) and len(cells) == len(headers),
                "unexpected rows",
            )
            row = {}
            for k, v in zip(headers, cells, strict=True):
                if k == "class":
                    ensure(v in missing, "invalid class")
                    missing.remove(v)
                    row[k] = v
                elif v in ("[NULL]", "NULL", ""):
                    row[k] = None
                elif k in self.counts:
                    row[k] = uint(v)
                    ensure(row[k] is not None, "invalid count")
                else:
                    ensure(
                        re.fullmatch(
                            r"[+\-]?(?:[0-9]+(?:\.[0-9]*)?|\.[0-9]+)(?:[eE][+-]?[0-9]+)?",
                            v,
                        ),
                        "invalid metric",
                    )
                    row[k] = float(v)
                    ensure(math.isfinite(row[k]) and row[k] >= 0, "invalid metric")
            rows.append(row)
        result = {"status": "available" if rows else "no_rows", "rows": rows}
        if self.classes:
            result["unobserved_classes"] = sorted(missing)
        if self.name == "frames":
            result["classification"] = "layer_name_heuristic_candidates_only"
        return result


QUERIES = [
    Query("coverage", (), ("process_count", "sched_present"), ("window_s",)),
    Query(
        "frames",
        ("main_window_candidate", "other_app_surface", "video_surface_candidate"),
        (
            "frame_rows",
            "process_count",
            "layer_count",
            "expected_matched_frames",
            "deadline_exceeded_frames",
            "finish_late_frames",
            "finish_classified_frames",
            "jank_frames",
            "jank_classified_frames",
            "dropped_frames",
            "display_linked_frames",
            "interval_count",
            "app_deadline_jank_frames",
            "sf_cpu_deadline_jank_frames",
            "sf_gpu_deadline_jank_frames",
            "buffer_stuffing_frames",
            "prediction_error_frames",
            "late_present_frames",
        ),
        (
            "present_interval_avg_ms",
            "present_interval_min_ms",
            "present_interval_max_ms",
        ),
    ),
    Query(
        "cpu",
        ("main", "nsh_images", "other_app_threads", "render_thread"),
        ("thread_count", "sched_slices"),
        ("cpu_ms",),
    ),
    Query("quality", (), ("data_loss_stat_count", "error_stat_count"), ()),
]


def native_tool(path):
    tool = Path(path).resolve(strict=True)
    ensure(
        tool.is_file() and (os.name != "posix" or tool.stat().st_mode & 0o111),
        "native_processor_required",
    )
    with tool.open("rb") as f:
        ensure(
            f.read(4).hex() in ("7f454c46", "cffaedfe", "feedfacf", "cafebabe"),
            "native_processor_required",
        )
    return tool


def analyze(raw, tool, options):
    raw = Path(raw).resolve(strict=True)
    ensure(raw.is_file() and 1 <= raw.stat().st_size <= MAX_TRACE, "invalid_trace_file")
    summary = {
        "gpu": {"status": "unavailable", "reason": "gpu_execution_not_collected"}
    }
    for query in QUERIES:
        try:
            output = process.capture(
                [
                    tool,
                    "--no-ftrace-raw",
                    "-Q",
                    query.statement(options.offset, options.window),
                    raw,
                ],
                120,
                65536,
            )
        except (OSError, RuntimeError):
            result = {
                "status": "unavailable",
                "reason": "query_failed_or_schema_unsupported",
            }
        else:
            try:
                result = query.parse(output.decode(errors="replace"))
            except ValueError:
                result = {"status": "unavailable", "reason": "unexpected_query_output"}
        check_interrupted()
        summary[query.name] = result
    return summary


def capture(device, duration, raw, report):
    report["target"] = {
        "kind": "avd",
        "model": device.verify(),
        "sdk": uint(
            device.read(["shell", "getprop", "ro.build.version.sdk"]).strip(), 32
        ),
    }
    ensure(device.pid(), "app_not_running")
    config = (
        f"duration_ms: {duration * 1000:.0f}\n" + (ROOT / "capture.pbtxt").read_text()
    )
    started = time.monotonic()
    size = 0
    try:
        size = process.stream(
            [
                *device.command(),
                "shell",
                "-T",
                "perfetto",
                "--txt",
                "-c",
                "-",
                "-o",
                "-",
            ],
            duration + 20,
            MAX_TRACE,
            config.encode(),
            raw,
            env=device.env,
        )
        ensure(size, "empty trace")
    finally:
        stats = device.collector()
        stats["adb_calls"] += 1
        stats["adb_command_seconds"] += time.monotonic() - started
        stats["trace_bytes"] = size
        if not size:
            stats["failures"]["capture_failed"] = 1
        report["collector"].update(stats)


def run(args):
    mode = args.trace_action
    ensure(mode in ("capture", "analyze"), "invalid trace action")
    duration = args.duration if mode == "capture" else None
    if mode == "capture":
        ensure(
            valid_serial(args.serial) and 1 <= duration <= 120,
            "invalid capture target or duration",
        )
    tool = native_tool(args.processor)
    id, folder = allocate()
    report = {
        "schema": 1,
        "id": id,
        "mode": mode,
        "result": "collector_failed",
        "started_utc": datetime.now(timezone.utc).isoformat(),
        "conditions": {
            "duration_s": duration,
            "offset_s": args.offset,
            "window_s": args.window,
            "buffer_kib": 32768,
            "max_trace_bytes": MAX_TRACE,
            "transport": "adb_shell_v2_stdout",
            "app_started": False,
            "screen_modified": False,
        },
        "collector": {
            "script_sha256": sha256_file(__file__),
            "processor_sha256": sha256_file(tool),
        },
        "raw_retained": False,
    }
    try:
        if mode == "analyze":
            report["target"] = {"kind": "offline_unverified"}
            report["summary"] = analyze(args.input, tool, args)
        else:
            d = Device(Target(args.serial, False, args.adb_port))
            with tempfile.NamedTemporaryFile(dir=folder, delete=False) as raw:
                path = Path(raw.name)
                try:
                    capture(d, duration, raw, report)
                    raw.flush()
                    try:
                        report["summary"] = analyze(path, tool, args)
                    finally:
                        if args.keep_raw:
                            os.link(path, folder / "raw.pftrace")
                            report["raw_retained"] = True
                finally:
                    try:
                        path.unlink()
                    except OSError:
                        report["result"] = "cleanup_incomplete"
                        raise
        report["result"] = "complete"
    finally:
        if report["result"] == "collector_failed" and interrupted():
            report["result"] = "interrupted"
        save_private(folder / "trace-summary.json", report)
        print(f"已保存追踪摘要 {id}")
