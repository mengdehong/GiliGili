#!/usr/bin/env python3
import argparse
import json
import math
import os
from pathlib import Path
import platform
import re
import statistics
import subprocess
import sys
import tempfile
import time

SCRIPT_DIR = Path(__file__).resolve().parent
if str(SCRIPT_DIR) not in sys.path:
    sys.path.insert(0, str(SCRIPT_DIR))

import bench

ROOT = bench.ROOT
PLATFORMS = {
    "tvos": {
        "bundle_id": "io.github.giligili.tv",
        "runtime": "tvos-simulator",
        "profile": "tvos-sim",
        "device_id_file": "tv-id",
    },
    "ios": {
        "bundle_id": "io.github.giligili.ios",
        "runtime": "ios-simulator",
        "profile": "ios-sim",
        "device_id_file": "ios-id",
    },
}
SIZE_UNITS = {
    "B": 1,
    "KB": 1_000,
    "KIB": 1024,
    "K": 1024,
    "MB": 1_000_000,
    "MIB": 1024 * 1024,
    "M": 1024 * 1024,
    "GB": 1_000_000_000,
    "GIB": 1024 * 1024 * 1024,
    "G": 1024 * 1024 * 1024,
}


class AppleBenchError(Exception):
    pass


def apple_root(root=ROOT, env=None):
    source = os.environ if env is None else env
    value = source.get("GILIGILI_APPLE_ROOT")
    return Path(value) if value else Path(root) / ".mobile"


def sim_set_path(mobile_root):
    return Path(mobile_root) / "runtime" / "Devices"


def simctl_command(sim_set, *args):
    return ["xcrun", "simctl", "--set", str(sim_set), *args]


def build_launch_command(sim_set, udid, bundle_id, stdout_path, stderr_path):
    return simctl_command(
        sim_set,
        "launch",
        "--terminate-running-process",
        f"--stdout={stdout_path}",
        f"--stderr={stderr_path}",
        udid,
        bundle_id,
    )


def build_terminate_command(sim_set, udid, bundle_id):
    return simctl_command(sim_set, "terminate", udid, bundle_id)


def build_launch_env(scene, video_url=None, base_env=None):
    env = dict(os.environ if base_env is None else base_env)
    for key in list(env):
        if key.startswith("SIMCTL_CHILD_GILIGILI_PERF_"):
            env.pop(key, None)
    env["SIMCTL_CHILD_GILIGILI_PERF_WORKER"] = "1"
    env["SIMCTL_CHILD_GILIGILI_TRACE_STARTUP"] = "1"
    env["SIMCTL_CHILD_GILIGILI_PERF_SCENE"] = scene
    env["SIMCTL_CHILD_no_proxy"] = "127.0.0.1"
    env["SIMCTL_CHILD_NO_PROXY"] = "127.0.0.1"
    if video_url:
        env["SIMCTL_CHILD_GILIGILI_PERF_VIDEO"] = video_url
    return env


def parse_simctl_launch_pid(text, bundle_id=None):
    for line in text.splitlines():
        match = re.match(r"^\s*([^\s:]+):\s*(\d+)\s*$", line)
        if not match:
            continue
        if bundle_id is not None and match[1] != bundle_id:
            continue
        return int(match[2])
    return None


def parse_cputime_seconds(text):
    value = text.strip()
    if not value:
        return None
    days = 0
    if "-" in value:
        day_part, _, rest = value.partition("-")
        if not day_part.isdecimal():
            return None
        days = int(day_part)
        value = rest
    parts = value.split(":")
    try:
        if len(parts) == 3:
            hours, minutes, seconds = int(parts[0]), int(parts[1]), float(parts[2])
        elif len(parts) == 2:
            hours, minutes, seconds = 0, int(parts[0]), float(parts[1])
        elif len(parts) == 1:
            hours, minutes, seconds = 0, 0, float(parts[0])
        else:
            return None
    except ValueError:
        return None
    total = days * 86400 + hours * 3600 + minutes * 60 + seconds
    return total if math.isfinite(total) and total >= 0 else None


def parse_ps_output(text):
    for line in text.splitlines():
        fields = line.split()
        if len(fields) < 3:
            continue
        cpu_seconds = parse_cputime_seconds(fields[0])
        cpu_percent = bench.number(fields[1])
        rss_kib = int(fields[2]) if fields[2].isdecimal() else None
        if cpu_seconds is None and cpu_percent is None and rss_kib is None:
            continue
        return {
            "cpu_seconds": cpu_seconds,
            "cpu_percent": cpu_percent,
            "rss_bytes": rss_kib * 1024 if rss_kib is not None else None,
        }
    return None


def parse_size_bytes(text):
    match = re.match(r"^\s*([0-9][0-9,]*(?:\.[0-9]+)?)\s*([A-Za-z]+)", text.strip())
    if not match:
        return None
    unit = SIZE_UNITS.get(match[2].upper())
    if unit is None:
        return None
    value = bench.number(match[1])
    if value is None or value < 0:
        return None
    return int(round(value * unit))


def parse_footprint_bytes(text, pid):
    entries = {}
    auxiliary = {}
    last_pid = None
    for raw_line in text.splitlines():
        line = raw_line.strip()
        if line.startswith("phys_footprint:"):
            size = parse_size_bytes(line.partition(":")[2])
            if last_pid is not None and size is not None:
                auxiliary[last_pid] = size
        elif "Footprint:" in line and not line.startswith("Summary Footprint:"):
            header, _, tail = line.partition("Footprint:")
            pid_match = re.search(r"\[(\d+)\]:", header)
            last_pid = int(pid_match[1]) if pid_match else None
            size = parse_size_bytes(tail)
            if last_pid is not None and size is not None:
                entries[last_pid] = size
    if pid in auxiliary:
        return auxiliary[pid]
    if pid in entries:
        return entries[pid]
    return None


def parse_startup_ms(stderr_text):
    for line in stderr_text.splitlines():
        match = re.search(r"\bgiligili\.startup\b.*\bstage=WindowPresented\b.*\belapsed_us=(\d+)\b", line)
        if match:
            return int(match[1]) / 1000.0
    return None


def parse_opening_metrics(stdout_text, stderr_text):
    values = {}
    received = None
    for line in stderr_text.splitlines():
        attempt = re.search(
            r"\bgiligili\.startup\s+attempt=(\S+)\s+stage=(MediaReceived|FirstFramePaintPass)\s+elapsed_us=(\d+)",
            line,
        )
        if attempt:
            attempt_id, stage, elapsed = attempt[1], attempt[2], int(attempt[3])
            if stage == "MediaReceived":
                received = (attempt_id, elapsed)
            elif stage == "FirstFramePaintPass" and received and received[0] == attempt_id and elapsed >= received[1]:
                values["Media to frame ms"] = (elapsed - received[1]) / 1000.0
                break
    if "Media to frame ms" not in values:
        for line in (stderr_text + "\n" + stdout_text).splitlines():
            mpv = re.search(r"\[mpv-test\]\s+firstFrameMs=(\d+(?:\.\d+)?)", line)
            if mpv:
                values["Media to frame ms"] = float(mpv[1])
                break
            first = re.search(r"\bfirst frame\b.*\bms=(\d+)\b", line)
            if first:
                values["Media to frame ms"] = float(first[1])
                break
    for line in stdout_text.splitlines():
        if line.startswith("opening "):
            parts = line.split(" ", 2)
            if len(parts) == 3 and parts[1].isdecimal():
                try:
                    delays = json.loads(parts[2])
                except json.JSONDecodeError:
                    delays = None
                if isinstance(delays, list) and delays and all(isinstance(item, (int, float)) for item in delays):
                    values["Detail paint ms"] = int(parts[1]) / 1000.0
                    values["Max UI delay ms"] = max(delays) / 1000.0
                    values["Delays >50ms"] = float(sum(1 for item in delays if item > 50_000))
                    break
    return values if "Media to frame ms" in values else None


def compute_apple_usage(samples):
    cpu_deltas = []
    ps_percents = []
    footprints = []
    rss_values = []
    previous = None
    for wall_s, ps_sample, footprint_bytes in samples:
        if ps_sample is None:
            continue
        if ps_sample.get("cpu_percent") is not None:
            ps_percents.append(ps_sample["cpu_percent"])
        if ps_sample.get("rss_bytes") is not None:
            rss_values.append(ps_sample["rss_bytes"])
        if footprint_bytes is not None:
            footprints.append(footprint_bytes)
        cpu_s = ps_sample.get("cpu_seconds")
        if previous is not None and cpu_s is not None and previous[1] is not None:
            dt_wall = wall_s - previous[0]
            dt_cpu = cpu_s - previous[1]
            if dt_wall > 0 and dt_cpu >= 0:
                cpu_deltas.append(dt_cpu / dt_wall * 100.0)
        if cpu_s is not None:
            previous = (wall_s, cpu_s)
    cpu_series = cpu_deltas or ps_percents
    if footprints:
        mem_series = [bench.decimal_mb(item) for item in footprints]
        memory_metric = "phys_footprint_mb"
    elif rss_values:
        mem_series = [bench.decimal_mb(item) for item in rss_values]
        memory_metric = "rss_mb"
    else:
        raise AppleBenchError("insufficient_memory_samples")
    if not cpu_series:
        raise AppleBenchError("insufficient_cpu_samples")
    return {
        "CPU %": round(float(statistics.median(cpu_series)), 4),
        "Memory MB": round(float(statistics.median(mem_series)), 4),
    }, memory_metric


def resolve_bundle_package(platform_name, variant, app_arg=None, root=ROOT):
    if app_arg:
        candidate = Path(app_arg)
        if not candidate.exists():
            raise AppleBenchError("app_bundle_not_found")
        return candidate
    dist = Path(root) / "dist"
    base = f"GiliGili-{platform_name}-{variant}-simulator.app"
    for name in (f"{base}.zip", base):
        candidate = dist / name
        if candidate.exists():
            return candidate
    return None


def measure_package_bytes(path):
    target = Path(path)
    if target.is_file():
        size = target.stat().st_size
    elif target.is_dir():
        size = sum(item.stat().st_size for item in target.rglob("*") if item.is_file())
    else:
        raise AppleBenchError("app_bundle_not_found")
    if size <= 0:
        raise AppleBenchError("empty_package")
    return size


def default_runner(command, *, env=None, timeout=60):
    result = subprocess.run(command, env=env, capture_output=True, text=True, timeout=timeout)
    return result.returncode, result.stdout, result.stderr


def probe_host_environment(runner=default_runner):
    os_name = "macOS"
    code_name, out_name, _ = runner(["sw_vers", "-productName"], timeout=10)
    code_ver, out_ver, _ = runner(["sw_vers", "-productVersion"], timeout=10)
    if code_name == 0 and code_ver == 0 and out_name.strip() and out_ver.strip():
        os_name = f"{out_name.strip()} {out_ver.strip()}"
    chip = "Apple Silicon"
    code_chip, out_chip, _ = runner(["sysctl", "-n", "machdep.cpu.brand_string"], timeout=10)
    if code_chip == 0 and out_chip.strip():
        chip = out_chip.strip()
    return {"os": os_name, "chip": chip}


def resolve_udid(platform_name, mobile_root, udid_arg=None, runner=default_runner, root=ROOT):
    if udid_arg:
        return udid_arg.strip()
    id_file = Path(mobile_root) / "runtime" / PLATFORMS[platform_name]["device_id_file"]
    if id_file.is_file():
        value = id_file.read_text(encoding="utf-8").strip()
        if value:
            return value
    env = dict(os.environ)
    env["GILIGILI_APPLE_PLATFORM"] = platform_name
    code, _, err = runner([str(Path(root) / "scripts" / "mobile" / "tvos"), "boot"], env=env, timeout=120)
    if code != 0 or not id_file.is_file():
        raise AppleBenchError(f"simulator_boot_failed: {err.strip()}")
    value = id_file.read_text(encoding="utf-8").strip()
    if not value:
        raise AppleBenchError("simulator_udid_missing")
    return value


def sample_pid(pid, duration, interval, runner=default_runner):
    samples = []
    start = time.monotonic()
    deadline = start + duration
    next_tick = start
    while True:
        now = time.monotonic()
        if now > deadline and len(samples) >= 2:
            break
        code_ps, out_ps, _ = runner(["ps", "-o", "time=", "-o", "%cpu=", "-o", "rss=", "-p", str(pid)], timeout=10)
        if code_ps != 0:
            raise AppleBenchError("process_exited_during_sampling")
        ps_sample = parse_ps_output(out_ps)
        fp_bytes = None
        code_fp, out_fp, _ = runner(
            ["/usr/bin/footprint", "--noCategories", "--format", "bytes", str(pid)],
            timeout=10,
        )
        if code_fp == 0:
            fp_bytes = parse_footprint_bytes(out_fp, pid)
        samples.append((time.monotonic() - start, ps_sample, fp_bytes))
        if time.monotonic() >= deadline and len(samples) >= 2:
            break
        next_tick += interval
        sleep_for = next_tick - time.monotonic()
        if sleep_for > 0:
            time.sleep(sleep_for)
    return compute_apple_usage(samples)


def wait_for_readiness(stdout_path, stderr_path, scene, timeout):
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        stdout_text = stdout_path.read_text(encoding="utf-8", errors="replace") if stdout_path.is_file() else ""
        stderr_text = stderr_path.read_text(encoding="utf-8", errors="replace") if stderr_path.is_file() else ""
        if scene == "startup":
            ms = parse_startup_ms(stderr_text)
            if ms is not None:
                return ms, stdout_text, stderr_text
        elif scene == "opening":
            opening = parse_opening_metrics(stdout_text, stderr_text)
            if opening is not None:
                return opening, stdout_text, stderr_text
        elif scene == "idle":
            if any(line.strip() == "home" for line in stdout_text.splitlines()):
                return True, stdout_text, stderr_text
        else:
            if any(line.startswith("playing ") for line in stdout_text.splitlines()):
                return True, stdout_text, stderr_text
        time.sleep(0.05)
    stdout_text = stdout_path.read_text(encoding="utf-8", errors="replace") if stdout_path.is_file() else ""
    stderr_text = stderr_path.read_text(encoding="utf-8", errors="replace") if stderr_path.is_file() else ""
    return None, stdout_text, stderr_text


def run_apple_perf(
    args,
    *,
    runner=default_runner,
    video_builder=bench.ensure_test_video,
    video_server_factory=bench.LocalVideoServer,
    root=ROOT,
    check_host=True,
):
    if check_host and (platform.system() != "Darwin" or platform.machine() != "arm64"):
        raise AppleBenchError("apple_bench_requires_darwin_arm64")
    meta = PLATFORMS[args.platform]
    profile = args.profile or meta["profile"]
    mobile_root = apple_root(root)
    sim_set = sim_set_path(mobile_root)
    host = probe_host_environment(runner)
    version = bench.workspace_version(root)
    commit = bench.git_commit(root)
    timestamp = bench.perf_timestamp()
    scenes = bench.parse_perf_scenes(args.only)
    if args.only is None and resolve_bundle_package(args.platform, args.variant, args.app, root) is None:
        scenes = [scene for scene in scenes if scene != "package"]
    udid = None
    if any(scene != "package" for scene in scenes):
        udid = resolve_udid(args.platform, mobile_root, args.udid, runner, root)
        code_boot, _, err_boot = runner(simctl_command(sim_set, "bootstatus", udid, "-b"), timeout=120)
        if code_boot != 0:
            raise AppleBenchError(f"simulator_not_booted: {err_boot.strip()}")
    perf_dir = Path(root) / "outputs" / "perf"
    report = {}
    for scene in scenes:
        conditions = {
            "runtime": meta["runtime"],
            "os": host["os"],
            "chip": host["chip"],
            "variant": args.variant,
            "memory_metric": "phys_footprint_mb",
        }
        rounds = []
        if scene == "package":
            pkg = resolve_bundle_package(args.platform, args.variant, args.app, root)
            if pkg is None:
                raise AppleBenchError("app_bundle_not_found")
            rounds.append({"values": {"Installer MB": round(bench.decimal_mb(measure_package_bytes(pkg)), 6)}})
        else:
            count = args.runs if args.runs is not None else bench.DEFAULT_PERF_RUNS[scene]
            if scene in bench.VIDEO_SIZES:
                size = bench.VIDEO_SIZES[scene]
                video_path, video_sha = video_builder(perf_dir, size)
                conditions["video"] = f"{size} 30fps AVC"
                conditions["sha256"] = video_sha
                server_cm = video_server_factory(video_path)
            else:
                server_cm = None

            def run_rounds(video_url):
                memory_metric = "phys_footprint_mb"
                for _ in range(count):
                    with tempfile.TemporaryDirectory() as tmp:
                        stdout_path = Path(tmp) / "stdout.log"
                        stderr_path = Path(tmp) / "stderr.log"
                        launch_cmd = build_launch_command(sim_set, udid, meta["bundle_id"], stdout_path, stderr_path)
                        launch_env = build_launch_env(scene, video_url)
                        started = time.monotonic()
                        code, out, err = runner(launch_cmd, env=launch_env, timeout=60)
                        if code != 0:
                            raise AppleBenchError(f"simctl_launch_failed: {err.strip()}")
                        pid = parse_simctl_launch_pid(out, meta["bundle_id"])
                        if pid is None:
                            raise AppleBenchError("simctl_pid_missing")
                        try:
                            if scene == "startup":
                                measured_ms, _, _ = wait_for_readiness(stdout_path, stderr_path, "startup", args.timeout)
                                if measured_ms is None:
                                    measured_ms = (time.monotonic() - started) * 1000.0
                                rounds.append({"values": {"Window ms": round(float(measured_ms), 4)}})
                            elif scene == "opening":
                                opening, _, _ = wait_for_readiness(stdout_path, stderr_path, "opening", args.timeout)
                                if opening is None:
                                    raise AppleBenchError("opening_metrics_missing")
                                rounds.append({"values": {k: round(float(v), 4) for k, v in opening.items()}})
                            else:
                                warmup = args.warmup if args.warmup is not None else bench.DEFAULT_WARMUP_S[scene]
                                sample_s = args.sample_seconds if args.sample_seconds is not None else bench.DEFAULT_SAMPLE_S[scene]
                                conditions["warmup_s"] = warmup
                                conditions["sample_s"] = sample_s
                                wait_for_readiness(stdout_path, stderr_path, scene, min(args.timeout, 15.0))
                                if warmup > 0:
                                    time.sleep(warmup)
                                values, memory_metric = sample_pid(pid, sample_s, args.interval, runner)
                                rounds.append({"values": values})
                        finally:
                            runner(build_terminate_command(sim_set, udid, meta["bundle_id"]), timeout=30)
                conditions["memory_metric"] = memory_metric

            if server_cm is not None:
                with server_cm as server:
                    run_rounds(server.url)
            else:
                run_rounds(None)
        report[scene] = {
            "version": version,
            "commit": commit,
            "time": timestamp,
            "conditions": conditions,
            "rounds": rounds,
        }
    out_path = args.out if args.out is not None else str(perf_dir / "latest" / f"{profile}.json")
    saved = bench.write_perf_report(report, out_path)
    return profile, report, saved


def parse_args(argv=None):
    parser = argparse.ArgumentParser()
    parser.add_argument("--platform", choices=["tvos", "ios"], default="tvos")
    parser.add_argument("--only")
    parser.add_argument("--runs", type=int)
    parser.add_argument("--variant", choices=["debug", "release"], default="release")
    parser.add_argument("--app")
    parser.add_argument("--profile")
    parser.add_argument("--out")
    parser.add_argument("--udid")
    parser.add_argument("--warmup", type=float)
    parser.add_argument("--sample-seconds", type=float)
    parser.add_argument("--interval", type=float, default=1.0)
    parser.add_argument("--timeout", type=float, default=30.0)
    args = parser.parse_args(argv)
    if args.only is not None:
        bench.parse_perf_scenes(args.only)
    if args.profile is not None and not bench.PROFILE_RE.fullmatch(args.profile):
        raise AppleBenchError("invalid_profile_name")
    if args.runs is not None and not 1 <= args.runs <= 1000:
        raise AppleBenchError("invalid_runs")
    if not (math.isfinite(args.interval) and args.interval > 0 and math.isfinite(args.timeout) and args.timeout > 0):
        raise AppleBenchError("invalid_timing")
    if args.warmup is not None and not (math.isfinite(args.warmup) and args.warmup >= 0):
        raise AppleBenchError("invalid_timing")
    if args.sample_seconds is not None and not (math.isfinite(args.sample_seconds) and args.sample_seconds > 0):
        raise AppleBenchError("invalid_timing")
    return args


def main(argv=None):
    try:
        args = parse_args(argv)
        profile, _report, saved = run_apple_perf(args)
        if saved is not None:
            print(f"Saved Apple Simulator perf report for {profile} to {saved}.")
        return 0
    except KeyboardInterrupt:
        print("Apple Simulator benchmark interrupted.", file=sys.stderr)
        return 130
    except (AppleBenchError, bench.BenchError, OSError, ValueError) as exc:
        print(f"Apple Simulator benchmark failed: {exc}", file=sys.stderr)
        return 2


if __name__ == "__main__":
    sys.exit(main())
