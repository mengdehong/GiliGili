import json
import os
import subprocess
import sys
import tempfile
import time
from pathlib import Path

from ... import core
from ...core import metrics
from ...platform import check_interrupted, install_interrupt_handler, macos, wait_until
from ...report import decode, ensure, perf
from ...report.perf import Record, Round, Special
from .. import desktop
from . import fixtures
from .fixtures import backend


def check_power():
    power = core.read_command(["/usr/bin/pmset", "-g", "batt"])
    ensure("'AC Power'" in power.partition("\n")[0], "专项对比需要接入电源")


def run(args):
    profile = core.validate_profile(args.profile)
    store = perf.PerfStore("outputs/perf")
    prior = store.load_baseline(profile)
    version = args.label if args.label is not None else core.app_version()
    ensure(version.strip(), "版本标记不能为空")
    commit, stamp = core.git_commit(), core.now_timestamp()
    path = store.history_path(profile, stamp, metrics.unix_micros())
    ui = any(not backend(s) for s in args.only)
    check_power()
    if ui:
        desktop.check_desktop()
    host = macos.Macos().snapshot()
    worker = desktop.build_worker() if ui else None
    engine = (
        desktop.build_target(
            ["test", "-p", "media-mpv-desktop"],
            ["--lib", "--no-run", "--release", "--locked"],
            "media_mpv_desktop",
        )
        if any(map(backend, args.only))
        else None
    )
    directory = fixtures.prepare(store.root, args.only)
    report = {}
    install_interrupt_handler()
    print(f"专项历史报告 {path}", file=sys.stderr)
    for scene in dict.fromkeys(args.only):
        conditions = {
            "fixture": 1,
            "power": "AC",
            "profile": "release",
            "sample_ms": 50,
            "environment": {
                k: getattr(host, k)
                for k in ("machine", "chip", "memory_bytes", "os", "os_version")
            },
        }
        if backend(scene):
            cmd = [
                engine[0],
                "--exact",
                "playback::tests::special::super_resolution",
                "--ignored",
                "--nocapture",
            ]
        else:
            cmd = [worker[0]]
            conditions.update(
                window=[1120, 821],
                refresh_hz=host.primary_display.refresh_hz
                if host.primary_display
                else None,
            )
        env = dict(
            os.environ, GILIGILI_PERF_WORKER="1", GILIGILI_PERF_SCENARIO=scene.value
        )
        for key in ("GILIGILI_PERF_DANMAKU", "GILIGILI_PERF_VIDEO"):
            env.pop(key, None)
        if backend(scene) or scene == Special.MixedDanmaku:
            video = directory / ("720p30.mp4" if backend(scene) else "1080p60.mp4")
            lib = os.getenv(
                "GILIGILI_PATCHED_LIBMPV",
                "/Applications/GiliGili.app/Contents/Frameworks/libmpv.2.dylib",
            )
            conditions.update(
                sha256=core.sha256_file(video), libmpv_sha256=core.sha256_file(lib)
            )
            env.pop("GILIGILI_TEST_STOCK_LIBMPV", None)
            env.update(GILIGILI_PATCHED_LIBMPV=lib, GILIGILI_PERF_VIDEO=str(video))
        if scene == Special.MixedDanmaku:
            segment = directory / "segment.pb"
            conditions["segment_sha256"] = core.sha256_file(segment)
            env["GILIGILI_PERF_SEGMENT"] = str(segment)
        record = Record(version, commit, stamp, conditions, [])
        for n in range(1, args.runs + 1):
            check_interrupted()
            print(f"{scene} · {n}/{args.runs}", file=sys.stderr)
            try:
                record.rounds.append(measure(cmd, env, scene))
            except (ValueError, RuntimeError, OSError) as e:
                raise RuntimeError(f"{scene} 第 {n} 轮") from e
        perf.show(scene.value, record, prior.get(scene))
        report[scene.value] = record
        perf.validate_report(report)
        perf.save(path, report)
    perf.save(store.latest_path(profile), report)
    print(f"已保存 {profile} · {path}")


def measure(cmd, env, scene):
    check_power()
    if not backend(scene):
        desktop.check_desktop()
    with tempfile.TemporaryDirectory() as tmp:
        home = Path(tmp)
        if scene == Special.MixedDanmaku:
            config = home / "Library/Application Support/giligili"
            config.mkdir(parents=True)
            (config / "settings.json").write_text(json.dumps(SETTINGS))
        log, trace = home / "events", home / "trace"
        with log.open("wb") as out, trace.open("wb") as err:
            child = subprocess.Popen(
                cmd, env=dict(env, HOME=tmp), stdout=out, stderr=err
            )
            try:
                entry = sample(child, scene, log)
            except (ValueError, RuntimeError, OSError) as e:
                raise RuntimeError(f"采样失败 {core.stderr_tail(trace)}") from e
            finally:
                child.kill()
                child.wait()
                check_power()
                if not backend(scene):
                    desktop.check_desktop()
        ensure(
            "开发版 libmpv 加载失败" not in desktop.read(trace), "指定的 libmpv 未加载"
        )
        return entry


def sample(child, scene, log):
    root = macos.identity(child.pid)
    ensure(root, "无法识别专项进程")
    start = due = time.monotonic()
    power = start + 30
    timeout, poll = (245, 0.05) if scene == Special.MixedDanmaku else (50, 0.004)
    samples = []
    ended = False
    events = ""
    with log.open(encoding="utf8") as reader:
        while True:
            check_interrupted()
            now = time.monotonic()
            ensure(now - start <= timeout, "等待专项采样超时")
            if now >= power:
                check_power()
                power += 30
            status = child.poll()
            events += reader.read()
            if status is not None:
                ensure(status == 0, f"专项进程异常退出 exit status: {status}")
                break
            if not ended and "probe-sample-start" in events:
                ended = "probe-sample-end" in events
                if ended or time.monotonic() >= due:
                    p = macos.read_usage(root)
                    if p.user_cpu_ns is not None:
                        samples.append(
                            metrics.sample(
                                time.monotonic() - start,
                                metrics.unix_micros(),
                                metrics.Phase.Steady,
                                [p],
                                samples[-1] if samples else None,
                            )
                        )
                    due = time.monotonic() + 0.05
            now = time.monotonic()
            wait_until(min(now + poll, due) if due > now else now + poll)
    return summarize(scene, events, samples)


def summarize(scene, events, samples):
    ensure("probe-sample-end" in events and len(samples) > 50, "采样窗口不完整")
    values = desktop.find_probe_metrics(events)
    ensure(values is not None, "缺少专项结果")
    entry = Round(values, samples)
    first, last = samples[0], samples[-1]
    cpu = metrics.cpu_percent(first, last.elapsed_ms, last.processes)
    ensure(cpu is not None, "缺少 CPU 采样")
    elapsed = last.elapsed_ms - first.elapsed_ms
    if scene == Special.MixedDanmaku:
        ensure(abs(elapsed - 180000) < 1500, "弹幕采样时长异常")
    elif backend(scene):
        ensure(abs(elapsed - 6000) < 500, "超分采样时长异常")
    memory = metrics.memory_mb(samples)
    ensure(memory is not None, "缺少内存采样")
    entry.add("CPU %", cpu)
    entry.add("Memory MB", memory)
    entry.add(
        "Peak MB",
        metrics.megabytes(
            max(
                s.tree_footprint_bytes
                for s in samples
                if s.tree_footprint_bytes is not None
            )
        ),
    )
    if not backend(scene):
        raw = next(
            (s[16:] for s in events.splitlines() if s.startswith("probe-intervals ")),
            None,
        )
        ensure(raw is not None, "缺少绘制间隔")
        us = entry.delays_us = decode(list[int], json.loads(raw))
        if scene != Special.MixedDanmaku:
            ensure(len(us) == 360, "滚动步数不匹配")
            total = sum(us)
            ensure(total and abs(elapsed - total / 1000) < 150, "滚动采样时长异常")
            entry.add("CPU ms/step", cpu * elapsed / 100 / 360)
            entry.add("Scroll FPS", 360e6 / total)
        ensure(us, "缺少绘制间隔")
        entry.add("P95 ms", sorted(us)[(len(us) * 95 + 99) // 100 - 1] / 1000)
        entry.add("Over 25ms %", sum(n > 25000 for n in us) * 100 / len(us))
    return entry


SETTINGS = {
    "auto_check_updates": False,
    "watch_sync_enabled": False,
    "media": {"volume": {"level": 0, "limit": 100}},
    "danmaku": {
        "enabled": True,
        "area": 100,
        "opacity": 100,
        "font_size": 21,
        "line_height": 10,
        "massive": True,
        "fixed_to_scroll": False,
        "fixed_speed": True,
        "scroll_duration": 30,
        "fixed_duration": 20,
        "merge": False,
        "cloud_level": 0,
        "blocked": [],
        "rules": [],
        "sync_rules": False,
        "avoid_subjects": False,
        "hover_actions": False,
    },
}
