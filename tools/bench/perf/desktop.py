import json
import math
import os
import re
import shutil
import subprocess
import sys
import tempfile
import time
from contextlib import ExitStack
from dataclasses import dataclass
from pathlib import Path

from .. import HOST, core, platform
from ..core import media, metrics
from ..platform import check_interrupted, wait_until
from ..platform.linux.desktop import parse_window_presented
from ..platform.macos import check_background
from ..report import decode, ensure, perf
from ..report.perf import Round, Scene
from ..report.showcase import PLAY_SAMPLE_SECS, PLAY_SETTLE_SECS
from . import (
    DisplayMode,
    architecture,
    default_profile_for_host,
    host_environment_preview,
)


def build_target(command, args, name):
    proc = subprocess.run(
        [
            os.getenv("CARGO") or "cargo",
            *command,
            "--message-format=json-render-diagnostics",
            *args,
        ],
        stdout=subprocess.PIPE,
        check=False,
    )
    ensure(proc.returncode == 0, f"构建 {name} 失败")
    dirs = {}
    for line in proc.stdout.decode().splitlines():
        msg = json.loads(line)
        key = msg.get("package_id")
        if isinstance(msg.get("out_dir"), str):
            dirs[key] = Path(msg["out_dir"])
        if (msg.get("target") or {}).get("name") == name and isinstance(
            msg.get("executable"), str
        ):
            ensure(key in dirs, "缺少构建资源")
            return Path(msg["executable"]), dirs[key]
    raise RuntimeError(f"未找到 {name}")


def build(args, name):
    return build_target(["build", "-p", "giligili"], args, name)


def build_worker():
    return build(
        ["--release", "--features", "memory-soak", "--example", "perf-worker"],
        "perf-worker",
    )


def check_desktop():
    session = core.read_command(["/usr/sbin/ioreg", "-n", "Root", "-d1"])
    ensure(
        '"CGSSessionScreenIsLocked"=Yes' not in session,
        "屏幕已锁定，请在桌面可见时运行体检",
    )


def measure_package_file(path):
    return Round({"Installer MB": core.package_mb(path)})


def bundle_package(binary, resources):
    extra = []
    if HOST == "macos":
        suffix, label, error = ".dmg", "DMG", "DMG 打包失败"
    elif HOST == "linux":
        suffix, label, error = (
            ".AppImage",
            "AppImage",
            "Linux AppImage 打包失败；请确认已安装 meson/tar 且已准备 MPV_DIR 或缓存 libmpv，或使用 --package <path> 直接测量现有安装包",
        )
    elif HOST == "windows":
        extra = [os.getenv(k) for k in ("GILIGILI_MPV_DIR", "GILIGILI_MINGW_DIR")]
        ensure(
            all(extra),
            "Windows 本地打包需要设置 GILIGILI_MPV_DIR 和 GILIGILI_MINGW_DIR 环境变量，或使用 --package <path> 直接测量现有安装包",
        )
        suffix, label, error = (
            "-Setup.exe",
            "Windows 安装包",
            "Windows 安装包打包失败；请确认 Inno Setup 6、GILIGILI_MPV_DIR 和 GILIGILI_MINGW_DIR 可用，或使用 --package <path>",
        )
    else:
        raise RuntimeError(
            "当前平台不支持本地打包，请使用 --package <path> 直接测量现有安装包"
        )
    with tempfile.TemporaryDirectory() as tmp:
        path = Path(tmp) / ("GiliGili" + suffix)
        print(f"构建本地 {label}…", file=sys.stderr)
        try:
            core.read_command(
                [
                    sys.executable,
                    "-B",
                    "-m",
                    "tools.packaging",
                    "bundle",
                    HOST,
                    binary,
                    path,
                    resources,
                    *extra,
                ]
            )
        except (RuntimeError, OSError) as e:
            raise RuntimeError(error) from e
        return measure_package_file(path)


def window_presented_us(trace):
    if presented := parse_window_presented(trace):
        return presented.elapsed_us


def stage_windows_playback_dlls_from(binary, mpv_dir, mingw_dir):
    if not mpv_dir:
        return
    for root, name in ((mpv_dir, "libmpv-2.dll"), (mingw_dir, "vulkan-1.dll")):
        dest = binary.parent / name
        if not root or dest.exists():
            continue
        for src in (Path(root) / name, Path(root) / "bin" / name):
            if src.is_file():
                try:
                    with src.open("rb") as reader, dest.open("xb") as writer:
                        shutil.copyfileobj(reader, writer)
                except FileExistsError:
                    pass
                except OSError as e:
                    raise OSError(f"复制 {src} 到 {dest}") from e
                break


def stage_windows_playback_dlls(binary):
    stage_windows_playback_dlls_from(
        binary,
        os.getenv("GILIGILI_MPV_DIR") or os.getenv("MPV_DIR"),
        os.getenv("GILIGILI_MINGW_DIR"),
    )


def configure_perf_env(env, spec, url):
    env.update(
        GILIGILI_PERF_WORKER="1",
        GILIGILI_TRACE_STARTUP="1",
        no_proxy="127.0.0.1",
        NO_PROXY="127.0.0.1",
    )
    for key, value in (
        ("GILIGILI_PERF_VIDEO", url),
        ("GILIGILI_PERF_SCENARIO", spec.worker_scenario),
    ):
        if value is None:
            env.pop(key, None)
        else:
            env[key] = value
    return env


def parse_probe_line(line):
    if not line.startswith("probe "):
        return None
    payload = line[6:]
    try:
        data = decode(dict[str, float], json.loads(payload))
    except (ValueError, TypeError, OverflowError) as e:
        raise ValueError(f"解析 probe 指标失败：{payload}") from e
    ensure(all(map(math.isfinite, data.values())), "probe 指标包含非有限数值")
    return data


def find_probe_metrics(events):
    for line in events.splitlines():
        if (values := parse_probe_line(line)) is not None:
            return values


def uint(text):
    if not re.fullmatch(r"\+?[0-9]+", text):
        raise ValueError("invalid digit found in string")
    return decode(int, int(text))


def stages(trace):
    for line in trace.splitlines():
        if m := re.fullmatch(
            r"giligili\.startup attempt=(.*?) stage=(.*?) elapsed_us=(.*)", line
        ):
            yield m.groups()


def first_frame_us(trace):
    received = None
    for attempt, stage, us in stages(trace):
        if stage == "MediaReceived":
            received = (attempt, uint(us))
        elif stage == "FirstFramePaintPass" and received and attempt == received[0]:
            delta = uint(us) - received[1]
            return delta if delta >= 0 else None


@dataclass
class SwitchTrace:
    worker_cold_starts: int
    switch_to_frame_ms: float


def parse_switch_trace(trace):
    attempts = {}
    for key, stage, elapsed in stages(trace):
        attempt = uint(key)
        if attempt < 2:
            continue
        fields = elapsed.split()
        ensure(fields, "缺少 elapsed_us 数值")
        attempts.setdefault(attempt, {}).setdefault(stage, uint(fields[0]))
    delays = []
    for attempt, data in sorted(attempts.items()):
        if "MediaReceived" in data and "FirstFramePaintPass" in data:
            delta = data["FirstFramePaintPass"] - data["MediaReceived"]
            ensure(delta >= 0, f"attempt={attempt} 首帧绘制时间早于媒体接收时间")
            delays.append(delta / 1000)
    ensure(
        len(delays) >= 2,
        f"缺少足够的热切视频播放轨迹（至少需要 2 次 attempt>=2 的完整起播，实际 {len(delays)} 次）",
    )
    return SwitchTrace(
        sum("WorkerStarted" in data for data in attempts.values()),
        metrics.median(delays),
    )


def progress(events):
    line = next(
        (s[8:] for s in reversed(events.splitlines()) if s.startswith("playing ")), ""
    )
    pos, sep, stream = line.partition(" ")
    ensure(sep, "缺少播放进度")
    return float(pos), stream


def opening(events, trace):
    line = next((s[8:] for s in events.splitlines() if s.startswith("opening ")), "")
    paint, sep, data = line.partition(" ")
    ensure(sep, "缺少详情页绘制时间")
    delays = decode(list[int], json.loads(data))
    frame = first_frame_us(trace)
    result = Round(delays_us=delays)
    result.add("Detail paint ms", uint(paint) / 1000)
    ensure(frame is not None, "缺少同一次播放的首帧绘制记录")
    result.add("Media to frame ms", frame / 1000)
    ensure(delays, "缺少首秒采样")
    result.add("Max UI delay ms", max(delays) / 1000)
    result.add("Delays >50ms", sum(t > 50000 for t in delays))
    return result


def read(path):
    return path.read_text(encoding="utf8")


def has_playback_failed(trace):
    return any(
        line.startswith("giligili.startup ") and " stage=PlaybackFailed " in line
        for line in read(trace).splitlines()
    )


def early_exit(status, trace):
    detail = f"exit status: {status}" if status >= 0 else f"signal: {-status}"
    raise RuntimeError(f"测试窗口提前退出（{detail}）：{core.stderr_tail(trace)}")


def wait_log(child, log, trace, expect_video, start, timeout_secs, kind):
    while True:
        check_interrupted()
        events = read(log)
        if kind == "probe 结果":
            if (result := find_probe_metrics(events.rpartition("\n")[0])) is not None:
                return result
        elif kind == "probe-sample-start":
            if any(line.strip() == kind for line in events.splitlines()):
                return None
        elif any(
            line.startswith("playing ") if expect_video else line == "home"
            for line in events.splitlines()
        ):
            return events
        if (status := child.poll()) is not None:
            if (
                kind == "probe 结果"
                and (result := find_probe_metrics(read(log))) is not None
            ):
                return result
            early_exit(status, trace)
        if expect_video and has_playback_failed(trace):
            raise RuntimeError(f"本地视频起播失败：{core.stderr_tail(trace)}")
        if time.monotonic() - start >= timeout_secs:
            message = (
                "等待首页或播放超时，请确保测试窗口已正常绘制"
                if kind == "首页或播放"
                else f"等待 {kind} 超时"
            )
            raise TimeoutError(f"{message}：{core.stderr_tail(trace)}")
        wait_until(time.monotonic() + 0.05)


def wait_for_probe_sample_start(child, log, trace, expect_video, start, timeout_secs):
    return wait_log(
        child, log, trace, expect_video, start, timeout_secs, "probe-sample-start"
    )


def wait_for_probe_result(child, log, trace, expect_video, start, timeout_secs):
    return wait_log(child, log, trace, expect_video, start, timeout_secs, "probe 结果")


def wait_for_events(child, log, trace, expect_video, start, timeout_secs):
    return wait_log(child, log, trace, expect_video, start, timeout_secs, "首页或播放")


def finish_probe(session, spec, log, trace, start, check):
    entry = Round()
    video = spec.fixture_size is not None
    child = session.launcher
    timeout = 45
    if spec.sample_secs:
        wait_for_probe_sample_start(child, log, trace, video, start, 30)
        roots = session.observe().roots
        ensure(roots, "未找到采样目标进程")
        root = next((r for r in roots if r.pid == child.pid), roots[0])
        check(root)
        cpu, mb, entry.samples = metrics.sample_usage(
            session, root, spec.sample_secs, lambda _: check(root)
        )
        if spec.cpu_metric:
            entry.add(spec.cpu_metric, cpu)
        if spec.memory_metric:
            entry.add(spec.memory_metric, mb)
        start, timeout = time.monotonic(), 20
    entry.values.update(wait_for_probe_result(child, log, trace, video, start, timeout))
    if spec.parse_switch_trace:
        switch = parse_switch_trace(read(trace))
        entry.add("Worker cold starts", switch.worker_cold_starts)
        entry.add("Switch to frame ms", switch.switch_to_frame_ms)
    ensure(entry.values, f"场景 {spec.name} 缺少指标值")
    return entry


def finish_measure(session, root, spec, url, events, log, trace, conditions, check):
    if spec.fixture_size:
        _, stream = progress(events)
        ensure(
            stream.startswith(f"{spec.fixture_size} h264 "),
            f"播放分辨率或编码不匹配，{stream}",
        )
        ensure(
            conditions.setdefault("stream", stream) == stream, "播放解码条件发生变化"
        )
    if spec.scene == Scene.Opening:
        return opening(events, read(trace))
    warmup, seconds = (
        (10, 20) if spec.scene == Scene.Idle else (PLAY_SETTLE_SECS, PLAY_SAMPLE_SECS)
    )
    conditions.update(warmup_s=warmup, sample_s=seconds)
    wait_until(time.monotonic() + warmup)
    before = read(log)
    cpu, mb, samples = metrics.sample_usage(session, root, seconds, lambda _: check())
    if url:
        pos, stream = progress(before)
        end, last = progress(read(log))
        ensure(
            conditions["stream"] == stream == last and abs(end - pos - seconds) <= 1,
            "采样期间播放中断或解码条件改变",
        )
    return Round({"CPU %": cpu, "Memory MB": mb}, samples)


def wait_for_window_presented(session, trace, start):
    while True:
        check_interrupted()
        if window_presented_us(read(trace)) is not None:
            ms = metrics.millis(time.monotonic() - start)
            if roots := session.observe().roots:
                return roots[0], ms
        if (status := session.launcher.poll()) is not None:
            early_exit(status, trace)
        if time.monotonic() - start >= 30:
            raise TimeoutError(f"等待 WindowPresented 超时：{core.stderr_tail(trace)}")
        wait_until(time.monotonic() + 0.01)


def finish_desktop_session(
    host, session, spec, url, log, trace, start, conditions, weston
):
    def check(root):
        if weston:
            weston.ensure_alive()
        if HOST == "macos":
            if not spec.worker_scenario:
                ensure(host.has_perf_window([root]), "采样期间主窗口不可见")
            check_background(root.pid)
        elif HOST == "windows" and not spec.worker_scenario:
            ensure(host.has_main_window([root]), "采样期间主窗口不可见")

    if spec.worker_scenario:
        return finish_probe(session, spec, log, trace, start, check)
    if HOST == "macos":
        while True:
            check_interrupted()
            tree = session.observe()
            if tree.roots and host.has_perf_window(tree.members):
                break
            ensure(time.monotonic() - start < 45, "等待主窗口超时")
            wait_until(time.monotonic() + 0.01)
        root = tree.roots[0]
        ms = metrics.millis(time.monotonic() - start)
        check_background(root.pid)
        ensure(root.pid == session.launcher.pid, "另一个测试窗口正在运行")
    else:
        root, ms = wait_for_window_presented(session, trace, start)
    if spec.scene == Scene.Startup:
        return Round({"Window ms": ms})
    events = wait_for_events(
        session.launcher,
        log,
        trace,
        url is not None,
        start,
        20 if HOST == "macos" else 30,
    )
    if HOST == "macos":
        check_background(root.pid)
    return finish_measure(
        session, root, spec, url, events, log, trace, conditions, lambda: check(root)
    )


def measure(binary, home, weston, spec, url, conditions):
    env = configure_perf_env(dict(os.environ, HOME=str(home)), spec, url)
    kwargs = {}
    if HOST == "linux":
        from ..platform.linux import Linux

        host = Linux()
        kwargs["process_group"] = 0
        for name in ("config", "data", "cache", "state"):
            (home / name).mkdir()
            env[f"XDG_{name.upper()}_HOME"] = str(home / name)
        if weston:
            weston.ensure_alive()
            env.update(
                XDG_RUNTIME_DIR=str(weston.runtime_dir), WAYLAND_DISPLAY=weston.socket
            )
            env.pop("DISPLAY", None)
            env.pop("XAUTHORITY", None)
        elif not env.get("XAUTHORITY") and (Path.home() / ".Xauthority").is_file():
            env["XAUTHORITY"] = str(Path.home() / ".Xauthority")
    elif HOST == "windows":
        from ..platform.windows import Windows

        host = Windows()
        env["USERPROFILE"] = str(home)
        for key, name in (("APPDATA", "Roaming"), ("LOCALAPPDATA", "Local")):
            path = home / "AppData" / name
            path.mkdir(parents=True)
            env[key] = str(path)
    elif HOST == "macos":
        from ..platform.macos import Macos

        check_desktop()
        host = Macos()
    else:
        raise RuntimeError("当前平台暂不支持本地采样")
    target = host.inspect_target(core.TargetName.Giligili, binary)
    session = host.session(target)
    ensure(not session.observe().members, "请先退出同一构建的运行实例")
    log, trace = home / "events", home / "trace"
    with log.open("wb") as out, trace.open("wb") as err:
        start = time.monotonic()
        child = session.launcher = subprocess.Popen(
            [target.executable], env=env, stdout=out, stderr=err, **kwargs
        )
    if HOST == "linux":
        session.group = child.pid
    try:
        return finish_desktop_session(
            host, session, spec, url, log, trace, start, conditions, weston
        )
    finally:
        try:
            if HOST != "macos":
                host.ensure_stopped(session)
        finally:
            if child.poll() is None:
                child.kill()
            child.wait()
            if HOST == "macos":
                check_desktop()


def runtime(stack, mode, need_window):
    weston = None
    if HOST == "linux":
        from ..platform import linux

        native = linux.detect_native_display()
        headless = mode == DisplayMode.Weston or (
            mode == DisplayMode.Auto and not native
        )
        if need_window:
            ensure(
                headless or native,
                "未检测到可用的 Wayland/X11 图形会话，请改用 --display weston",
            )
            if headless:
                weston = stack.enter_context(linux.WestonSession.start(1280, 800))
        label = "wayland-headless" if headless else "native"
        env = linux.snapshot_with_runtime(
            "weston-headless" if headless else native,
            label,
            weston.display() if weston else None,
        )
    else:
        label = {"macos": "passive-floating", "windows": "passive"}.get(HOST, "native")
        if HOST == "macos" and need_window:
            from ..platform.macos import Macos

            check_desktop()
            Macos().verify_window_session()
        env = host_environment_preview(mode)
        if HOST == "windows":
            env.window_mode = label
    return weston, env, label


def run_local(store, options):
    mode = options.display or DisplayMode.Auto
    scenes = perf.selected_scenes(options.suite, options.only)
    store.root.mkdir(parents=True, exist_ok=True)
    with ExitStack() as stack:
        weston, env, label = runtime(
            stack, mode, any(s != Scene.Package for s in scenes)
        )
        profile = (
            core.validate_profile(options.profile)
            if options.profile is not None
            else default_profile_for_host(mode, env)
        )
        prior = store.load_baseline(profile)
        commit, stamp = core.git_commit(), core.now_timestamp()
        dist = worker = None
        if Scene.Startup in scenes or Scene.Package in scenes and not options.package:
            dist = build(["--profile", "dist", "--bin", "giligili"], "giligili")
        if any(s not in (Scene.Startup, Scene.Package) for s in scenes):
            worker = build_worker()
        start = time.monotonic()
        current = {}
        sources = {}
        platform.install_interrupt_handler()
        version = core.app_version()
        print(f"GiliGili {version} · {profile} · {env.chip or env.os} · {stamp}")
        for scene in scenes:
            spec = scene.spec()
            conditions = {
                "environment": core.json_value(env),
                "profile": "release",
                "fixture": 1,
            }
            rounds = []
            if scene == Scene.Package:
                conditions = {"profile": "dist", "arch": architecture()}
                rounds.append(
                    measure_package_file(options.package)
                    if options.package
                    else bundle_package(*dist)
                )
            else:
                if scene == Scene.Startup:
                    conditions = {
                        "environment": core.json_value(env),
                        "profile": "dist",
                    }
                    binary = dist[0]
                else:
                    binary = worker[0]
                conditions["window"] = label
                if spec.worker_scenario:
                    conditions["scenario"] = spec.worker_scenario
                if spec.sample_secs:
                    conditions["sample_s"] = spec.sample_secs
                url = None
                if size := spec.fixture_size:
                    if HOST == "windows":
                        stage_windows_playback_dlls(binary)
                    if size not in sources:
                        sources[size] = stack.enter_context(
                            media.serve(store.root, size)
                        )
                    url = sources[size].url
                    conditions.update(
                        sha256=core.sha256_file(store.root / f"{size}.mp4"),
                        video=f"{size} 30fps AVC",
                    )
                count = options.runs or spec.default_runs
                for n in range(1, count + 1):
                    check_interrupted()
                    print(f"{scene} · {n}/{count}", file=sys.stderr)
                    with tempfile.TemporaryDirectory() as tmp:
                        try:
                            rounds.append(
                                measure(
                                    binary, Path(tmp), weston, spec, url, conditions
                                )
                            )
                        except (OSError, ValueError, RuntimeError) as e:
                            raise RuntimeError(f"{scene} 第 {n} 轮") from e
            record = perf.Record(version, commit, stamp, conditions, rounds)
            perf.show(scene.value, record, prior.get(scene))
            current[scene.value] = record
        history = store.history_path(profile, stamp, metrics.unix_micros())
        perf.save(history, current)
        perf.save(store.latest_path(profile), current)
        print(f"完成 · {time.monotonic() - start:.1f}s · {history}")
