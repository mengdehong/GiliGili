import math
import os
import re
import tempfile
import time
import uuid
from contextlib import suppress
from dataclasses import dataclass
from pathlib import Path

from .. import HOST, core
from ..core import metrics, process
from ..platform import check_interrupted, wait_until
from ..report import ensure
from ..report.perf import Round, Scene
from . import architecture, desktop, mobile


def output(cmd, seconds, **kwargs):
    return (
        process.capture(cmd, seconds, 1024 * 1024, **kwargs)
        .decode(errors="replace")
        .strip()
    )


@dataclass
class Simulator:
    set: Path
    tmp: Path
    udid: str
    bundle: str

    def command(self, operation):
        return ["xcrun", "simctl", "--set", self.set, operation]

    @classmethod
    def boot(cls, name, udid):
        root = Path(os.getenv("GILIGILI_APPLE_ROOT") or "outputs/mobile")
        runtime = root / "runtime"
        suffix = "ios" if name == "ios" else "tv"
        path = runtime / f"{suffix}-id"
        if udid is None:
            if not path.is_file() or not path.read_text().strip():
                try:
                    output(
                        ["scripts/mobile/tvos", "boot"],
                        120,
                        env=dict(os.environ, GILIGILI_APPLE_PLATFORM=name),
                    )
                except (OSError, RuntimeError) as e:
                    raise RuntimeError("无法创建模拟器") from e
            udid = path.read_text()
        udid = udid.strip()
        try:
            uuid.UUID(udid)
        except ValueError as e:
            raise ValueError("无效的模拟器 UDID") from e
        tmp = root / "tmp"
        tmp.mkdir(parents=True, exist_ok=True)
        sim = cls(
            (runtime / "Devices").absolute(),
            tmp.resolve(),
            udid,
            "io.github.giligili." + suffix,
        )
        try:
            output([*sim.command("bootstatus"), udid, "-b"], 120)
        except (OSError, RuntimeError) as e:
            raise RuntimeError("模拟器启动失败") from e
        return sim

    def log_directory(self):
        tmp = tempfile.TemporaryDirectory(prefix="perf-", dir=self.tmp)
        for key in ("stdout", "stderr"):
            (Path(tmp.name) / key).touch(exist_ok=False)
        return tmp

    def launch(self, plan, directory):
        env = {
            k: v
            for k, v in os.environ.items()
            if not k.startswith("SIMCTL_CHILD_GILIGILI_")
        }
        env.update(
            SIMCTL_CHILD_GILIGILI_PERF_WORKER="1",
            SIMCTL_CHILD_GILIGILI_TRACE_STARTUP="1",
            SIMCTL_CHILD_GILIGILI_PERF_SCENE=str(plan.scene),
            SIMCTL_CHILD_no_proxy="127.0.0.1",
            SIMCTL_CHILD_NO_PROXY="127.0.0.1",
        )
        if plan.video:
            env["SIMCTL_CHILD_GILIGILI_PERF_VIDEO"] = plan.video.url
        return [
            *self.command("launch"),
            "--terminate-running-process",
            f"--stdout={directory / 'stdout'}",
            f"--stderr={directory / 'stderr'}",
            self.udid,
            self.bundle,
        ], env

    def measure(self, plan, args, conditions):
        rounds = []
        metric = None
        for _ in range(plan.runs):
            check_interrupted()
            with self.log_directory() as tmp:
                directory = Path(tmp)
                cmd, env = self.launch(plan, directory)
                stop = [*self.command("terminate"), self.udid, self.bundle]
                try:
                    try:
                        result = output(cmd, 60, env=env)
                    except (RuntimeError, OSError) as e:
                        raise RuntimeError(
                            "模拟器启动应用失败，请先安装对应的模拟器构建"
                        ) from e
                    match = re.search(
                        r"(?m)^\s*" + re.escape(self.bundle) + r":\s*([0-9]+)\s*$",
                        result,
                    )
                    ensure(match and 0 < int(match[1]) < 2**31, "未找到模拟器应用 PID")
                    entry = wait_ready(directory, plan.scene, args.timeout)
                    if entry is None:
                        process.sleep(plan.warmup)
                        entry, key = sample(
                            int(match[1]), plan.sample_seconds, args.interval
                        )
                        ensure(metric in (None, key), "内存指标在不同轮次间发生变化")
                        metric = conditions["memory_metric"] = key
                        check_playback(log(directory, "stderr"))
                    rounds.append(entry)
                except BaseException:
                    with suppress(RuntimeError, OSError):
                        process.capture_cleanup(stop, 30, 65536)
                    raise
                try:
                    process.capture_cleanup(stop, 30, 65536)
                except (RuntimeError, OSError) as e:
                    raise RuntimeError("模拟器未能结束采样进程") from e
        return rounds


def log(directory, key):
    path = directory / key
    if not path.exists():
        return ""
    with path.open("rb") as f:
        return f.read(4 * 1024 * 1024).decode(errors="replace")


def check_playback(text):
    ensure("playback stopped" not in text.splitlines(), "播放未能持续到采样结束")


def wait_ready(directory, scene, timeout):
    deadline = time.monotonic() + timeout
    while True:
        trace, events = log(directory, "stderr"), log(directory, "stdout")
        check_playback(trace)
        if scene == Scene.Startup:
            if (us := desktop.window_presented_us(trace)) is not None:
                return Round({"Window ms": us / 1000})
        elif scene == Scene.Opening:
            if entry := opening(events, trace):
                return entry
        elif any(
            line.strip() == "home"
            if scene == Scene.Idle
            else line.startswith("playing ")
            for line in events.splitlines() + trace.splitlines()
        ):
            return None
        ensure(time.monotonic() < deadline, "模拟器未报告场景就绪，请检查已安装的构建")
        process.sleep(0.05)


def opening(events, trace):
    if any(line.startswith("opening ") for line in events.splitlines()):
        with suppress(ValueError):
            return desktop.opening(events, trace)
    if (us := desktop.first_frame_us(trace)) is not None:
        return Round({"Media to frame ms": us / 1000})
    for line in trace.splitlines() + events.splitlines():
        if match := re.search(
            r"(?:\[mpv-test\] firstFrameMs=|first frame .*?ms=)\s*(\S+)", line
        ):
            with suppress(ValueError):
                ms = float(match[1])
                if math.isfinite(ms) and ms >= 0:
                    return Round({"Media to frame ms": ms})


def sample(pid, seconds, interval):
    from ..platform import macos

    ensure(HOST == "macos", "需要 macOS")
    root = macos.identity(pid)
    ensure(root, "模拟器进程已退出")
    start = time.monotonic()
    ensure(seconds / interval <= 100000, "采样次数过多")
    samples = []
    while True:
        p = macos.read_usage(root)
        ensure(
            p.rss_bytes is not None or p.footprint_bytes is not None, "模拟器进程已变化"
        )
        elapsed = time.monotonic() - start
        samples.append(
            metrics.sample(
                elapsed,
                metrics.unix_micros(),
                metrics.Phase.Steady,
                [p],
                samples[-1] if samples else None,
            )
        )
        if elapsed >= seconds and len(samples) >= 2:
            return usage(samples)
        wait_until(start + min(seconds, elapsed + interval))


def usage(samples):
    cpu = metrics.median(s.cpu_percent for s in samples if s.cpu_percent is not None)
    ensure(cpu is not None, "缺少 CPU 采样")
    mb = metrics.memory_mb(samples)
    metric = "phys_footprint_mb"
    if mb is None:
        metric = "rss_mb"
        mb = metrics.median(
            metrics.megabytes(s.tree_rss_bytes)
            for s in samples
            if s.tree_rss_bytes is not None
        )
        ensure(mb is not None, "缺少内存采样")
    return Round(
        {
            "CPU %": math.floor(cpu * 10000 + 0.5) / 10000,
            "Memory MB": math.floor(mb * 10000 + 0.5) / 10000,
        }
    ), metric


def run(name, args):
    ensure(
        HOST == "macos" and architecture() == "aarch64",
        "Apple 模拟器需要 Apple Silicon Mac",
    )
    base = f"dist/GiliGili-{name}-{args.variant}-simulator.app"
    package = args.app or next(
        (p for p in (Path(base + ".zip"), Path(base)) if p.exists()), None
    )
    system = "macOS"
    chip = "Apple Silicon"
    with suppress(OSError, RuntimeError):
        system += " " + output(["sw_vers", "-productVersion"], 10)
    with suppress(OSError, RuntimeError):
        chip = output(["sysctl", "-n", "machdep.cpu.brand_string"], 10)
    conditions = {
        "runtime": f"{name}-simulator",
        "os": system,
        "chip": chip,
        "variant": args.variant,
        "memory_metric": "phys_footprint_mb",
    }
    sim = None

    def measure(plan, cond):
        nonlocal sim
        if sim is None:
            sim = Simulator.boot(name, args.udid)
        return sim.measure(plan, args, cond)

    mobile.run(args, f"{name}-sim", core.app_version(), conditions, package, measure)
