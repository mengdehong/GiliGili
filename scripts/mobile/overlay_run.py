#!/usr/bin/env python3
"""Bounded crossover runs of the standalone, offline OverlayBench APKs."""
import argparse
import collections
import datetime as dt
import hashlib
import json
import re
import statistics
import sys
import time
import uuid

import bench

PACKAGE = "io.github.giligili.lab.overlaybench"
BASE = bench.ROOT / ".lab/build/overlaybench"
FIELDS = frozenset("""phase variant rate overlay run valid error width_px height_px density_milli
                     font_scale_milli elapsed_ms cpu_ms cpu_milli_percent rendered_frames decoder_dropped
                     decoder_fps_milli position_ms ui_frames ui_fps_milli ui_mean_us ui_deadline_miss
                     ui_metrics_lost display_hz_milli_min display_hz_milli_max text_recordings translations
                     released keep_screen_on init_category init_line warmup_s seconds start_position_ms
                     admitted cues schedule load_dropped power_status power_rails power_consumers
                     ui_deadlines ui_p95_upper_us gpu_samples gpu_mean_us gpu_p95_upper_us
                     plugged_before plugged_after current_start_ua current_end_ua
                     charge_delta_uah energy_delta_nwh ui_gaps ui_longest_gap_us overlay_ticks""".split())


def order(pairs):
    # Rotate the order of speeds too. Two additional controls per speed
    # check whether differences persist with both overlays disabled.
    for i in range(pairs):
        for rate in ([1, 2] if i % 2 == 0 else [2, 1]):
            for variant in ("ab" if i % 2 == 0 else "ba"):
                yield variant, rate, 1
        if i in {0, pairs - 1}:
            for rate in ([2, 1] if i == 0 else [1, 2]):
                for variant in ("ba" if i == 0 else "ab"):
                    yield variant, rate, 0


def numbers(line, run):
    if not re.fullmatch(r"[a-z_0-9]+=-?\d{1,15}(?: [a-z_0-9]+=-?\d{1,15})*", line):
        return None
    record = {}
    for item in line.split():
        k, v = item.split("=")
        if k not in FIELDS or k in record:
            return None
        record[k] = int(v)
    return record if record.get("run") == run else None


def result(text, run, variant, rate, enabled, duration):
    rows = [d for line in text.splitlines() if (d := numbers(line.strip(), run))]
    last = next((d for d in rows if d.get("phase") == 4 and "valid" in d), None)
    released = next((d for d in rows if d.get("released") == 1), None)
    if last is None or released is None:
        return None
    start = next((d for d in rows if "start_position_ms" in d), {})
    if (last.get("variant"), last.get("rate"), last.get("overlay")) != (int(variant == "b"), rate, enabled):
        raise bench.BenchError("variant_mismatch")
    if (released.get("variant"), released.get("error")) != (last["variant"], last.get("error")):
        raise bench.BenchError("wrong_teardown")
    if released.get("keep_screen_on") != 0:
        raise bench.BenchError("still_awake")
    last["released"] = 1
    last["start_position_ms"] = start.get("start_position_ms")
    if last["valid"]:
        if start.get("seconds") != duration or last.get("error") != 0 or abs(start.get("start_position_ms", 0) - 1000) > 500:
            raise bench.BenchError("invalid_alignment")
        if abs(last["elapsed_ms"] - duration * 1000) > 250 or last["rendered_frames"] <= 0:
            raise bench.BenchError("invalid_window")
    return last


def verify_match(rows):
    """Reject a pair with different input geometry or different scheduled text."""
    active = [r for r in rows if r["valid"] and r["overlay"]]
    fields = ("width_px", "height_px", "density_milli", "font_scale_milli", "admitted", "cues", "schedule")
    for row in active:
        if any(row.get(k, -1) <= 0 for k in fields) or row.get("load_dropped", -1) > 0:
            raise bench.BenchError("invalid_plan")
        if any(row[k] != active[0][k] for k in fields):
            raise bench.BenchError("different_plans")


def summary(results):
    def median_reading(rows, key):
        readings = [r[key] for r in rows if r.get(key, -1) >= 0]
        return statistics.median(readings) if readings else None

    groups = collections.defaultdict(list)
    for row in results:
        if row["valid"]:
            groups[(row["rate"], row["overlay"], row["variant"])].append(row)
    return [
        {"rate": rate, "overlay": enabled, "variant": variant, "count": len(rows),
         "cpu_single_core_median": statistics.median(d["cpu_milli_percent"] for d in rows) / 1000,
         "ui_duration_us_median": median_reading(rows, "ui_mean_us"),
         "gpu_duration_us_median": median_reading(rows, "gpu_mean_us"),
         "ui_p95_upper_us_median": median_reading(rows, "ui_p95_upper_us"),
         "gpu_p95_upper_us_median": median_reading(rows, "gpu_p95_upper_us"),
         "ui_frames_median": median_reading(rows, "ui_frames"),
         "ui_gaps_median": median_reading(rows, "ui_gaps"),
         "decoder_dropped_sum": sum(d["decoder_dropped"] for d in rows),
         "deadlines_missed": sum(d["ui_deadline_miss"] for d in rows),
         "display_millihz": [min(d["display_hz_milli_min"] for d in rows), max(d["display_hz_milli_max"] for d in rows)]}
        for (rate, enabled, variant), rows in sorted(groups.items())
    ]


def artifacts():
    manifest = json.loads((BASE / "build-manifest.json").read_text())
    if manifest.get("schema") != 2 or not re.fullmatch("[0-9a-f]{40}", manifest.get("baseline_revision", "")):
        raise bench.BenchError("rebuild_benchmark")
    hashes = {key: manifest[key] for key in ("video_sha256", "a_overlay_sha256", "b_overlay_sha256",
                                              "arm64-v8a_sha256", "x86_64_sha256")}
    artifacts = {}
    for variant in "ab":
        path = BASE / f"build/outputs/apk/{variant}/release/GiliGiliOverlayBench-{variant}-release.apk"
        expected = manifest["apks"][variant]
        if path.is_symlink() or hashlib.sha256(path.read_bytes()).hexdigest() != expected:
            raise bench.BenchError("stale_benchmark_apk")
        hashes[variant] = expected
        artifacts[variant] = path
    if not all(isinstance(v, str) and re.fullmatch("[0-9a-f]{64}", v) for v in hashes.values()):
        raise bench.BenchError("bad_manifest")
    return artifacts, hashes


def invoke(d, *args, timeout=15):
    output, status = bench.capture(d.prefix + list(map(str, args)), timeout=timeout)
    if status != "ok":
        raise bench.BenchError("device_command_failed")
    return output


def measure(d, apk, variant, rate, enabled, seconds, run):
    d.verify()
    invoke(d, "shell", "am", "force-stop", PACKAGE)
    if "Success" not in invoke(d, "install", "-r", apk, timeout=60):
        raise bench.BenchError("install_failed")
    d.verify()
    thermal = bench.parse_thermal(d.run("shell", "dumpsys", "thermalservice"))
    if (thermal["status"] or 0) >= 3:
        raise bench.BenchError("thermal_throttle")
    invoke(d, "shell", "input", "keyevent", "224")
    started = invoke(d, "shell", "am", "start", "-S", "-W", "-n", f"{PACKAGE}/.BenchActivity",
                     "--ei", "rate", rate, "--ei", "overlay", enabled, "--ei", "seconds", seconds,
                     "--ei", "warmup", "10", "--ei", "run", run)
    if bench.parse_start(started)["status"] != "ok":
        raise bench.BenchError("launch_failed")
    pid = invoke(d, "shell", "pidof", PACKAGE).strip()
    if not re.fullmatch(r"\d+", pid):
        raise bench.BenchError("process_missing")
    deadline = time.monotonic() + seconds + 40
    while time.monotonic() < deadline:
        time.sleep(3)
        d.verify()
        if invoke(d, "shell", "pidof", PACKAGE).strip() != pid:
            raise bench.BenchError("process_changed")
        raw = invoke(d, "logcat", "-d", "--pid", pid, "-t", "160", "-v", "raw", "-s", "OverlayBench:I", "*:S")
        row = result(raw, run, variant, rate, enabled, seconds)
        if row is not None:
            row["thermal_before"] = thermal
            row["thermal_after"] = bench.parse_thermal(d.run("shell", "dumpsys", "thermalservice"))
            return row
    raise bench.BenchError("no_completed_result")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    target = parser.add_mutually_exclusive_group(required=True)
    target.add_argument("--serial")
    target.add_argument("--ace3", action="store_true")
    parser.add_argument("--pairs", type=int, choices=range(1, 9), default=4)
    parser.add_argument("--seconds", type=int, choices=range(20, 121), default=40)
    args = parser.parse_args()
    d, journal, status = None, None, 0
    try:
        files, hashes = artifacts()
        d = bench.Device(args.serial, args.ace3)
        label = d.verify()
        now = dt.datetime.now(dt.timezone.utc)
        identifier = now.strftime("%Y%m%dT%H%M%SZ") + "-" + uuid.uuid4().hex[:8]
        report = {"id": identifier, "schema": 3, "mode": "offline_overlay", "target": label,
                  "pairs": args.pairs, "seconds": args.seconds, "hashes": hashes, "runs": []}
        journal = bench.Journal(report)
        print(f"Recording offline crossover {identifier}", flush=True)
        start = int(now.timestamp()) % 900000
        for index, (variant, rate, enabled) in enumerate(order(args.pairs), start=1):
            row = measure(d, files[variant], variant, rate, enabled, args.seconds, start + index)
            journal.append(row)
            report["runs"].append(row)
            print(f"{index} {variant} rate={rate} overlay={enabled} cpu={row['cpu_milli_percent'] / 1000:.3f}"
                  f" dropped={row['decoder_dropped']} valid={row['valid']} error={row['error']}"
                  f" admitted={row.get('admitted', -1)}", flush=True)
            if not row["valid"]:
                raise bench.BenchError("invalid_trial")
            verify_match(report["runs"])
        report["result"] = "complete"
        report["summary"] = summary(report["runs"])
        journal.close()
        bench.private_report(report, journal)
    except (bench.BenchError, KeyboardInterrupt, OSError, ValueError, KeyError) as error:
        if journal:
            journal.close()
        print("Stopped", str(error) if isinstance(error, bench.BenchError) else "interrupted_or_invalid", file=sys.stderr)
        status = 2
    finally:
        if d and journal:
            try:
                d.verify()
                invoke(d, "shell", "am", "force-stop", PACKAGE)
            except (bench.BenchError, OSError):
                print("Could not confirm benchmark shutdown", file=sys.stderr)
                status = 2
    return status


if __name__ == "__main__":
    raise SystemExit(main())
