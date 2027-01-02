import sys
from contextlib import contextmanager, suppress
from dataclasses import dataclass
from enum import StrEnum
from time import monotonic

from ..core import TargetName, git_commit, package_mb, path_override
from ..core.metrics import median, megabytes, percentile
from ..core.process import sleep
from ..platform import check_interrupted, interrupted
from ..report import ensure
from ..report.showcase import (
    ANDROID_CLIENTS,
    HOME_SETTLE_SECS,
    PLAY_SAMPLE_SECS,
    PLAY_SETTLE_SECS,
    Benchmark,
    ScrollUsage,
    Usage,
)
from . import benchmark, client, save, scenarios, settle

NAMES = [c[0] for c in ANDROID_CLIENTS]


class CodecExpectation(StrEnum):
    Avc = "avc"
    Hevc = "hevc"
    Av1 = "av1"
    Auto = "auto"

    def key(self):
        return None if self == self.Auto else self.value

    def label(self):
        return {
            "avc": "H.264（AVC）",
            "hevc": "H.265（HEVC）",
            "av1": "AV1",
            "auto": "自动匹配",
        }[self]


def app_override(value):
    if "=" in value and not value.partition("=")[2].strip():
        raise ValueError("path cannot be empty")
    name, path = path_override(value)
    ensure(
        name in NAMES, "Android showcase only supports giligili, bilibili, and piliplus"
    )
    return name, path


def validate_targets(targets):
    ensure(targets, "至少需要指定一个测试对象")
    for name in targets:
        ensure(
            name in NAMES,
            f"Android 对比仅支持 giligili、bilibili 和 piliplus，收到 {name}",
        )
    return list(dict.fromkeys(map(TargetName, targets)))


def video_url_for(target, video):
    return video.web_url() if target == TargetName.Giligili else video.native_url()


def tree_cpu_percent(prev, curr, hz):
    if (
        prev.uptime_s is None
        or curr.uptime_s is None
        or hz <= 0
        or curr.uptime_s <= prev.uptime_s
    ):
        return None
    ticks = {(p.pid, p.start_ticks): p.ticks for p in prev.procs}
    deltas = []
    for p in curr.procs:
        before = ticks.get((p.pid, p.start_ticks))
        if before is not None:
            if p.ticks >= before:
                deltas.append(p.ticks - before)
        elif p.start_ticks / hz >= prev.uptime_s:
            deltas.append(p.ticks)
    if deltas:
        return sum(deltas) / (hz * (curr.uptime_s - prev.uptime_s)) * 100


def tree_memory_mb(snapshot):
    if snapshot.total_pss_kib is not None:
        return megabytes(snapshot.total_pss_kib * 1024)


def pick_primary_codec(metrics, before_seen):
    return max(
        (m for m in metrics if m.identity() not in before_seen and m.input_frames > 0),
        key=lambda m: (m.playback_duration_s, m.input_frames, m.seq),
        default=None,
    )


def verify_stream_metric(metric, load, codec, allow_unverified):
    if metric is None:
        ensure(
            allow_unverified,
            "未在 dumpsys media.metrics 中读取到本次播放的解码器记录；如设备限制遥测请加 --allow-unverified-stream",
        )
        return None
    load.validate(metric.width, metric.height)
    codec = CodecExpectation(codec)
    family = metric.codec_family()
    if codec.key():
        ensure(
            metric.matches_codec(codec.key()),
            f"要求 {codec.label()} 编码，实际解码为 {family}（{metric.mime}，{metric.width}×{metric.height}）",
        )
    return family


class TreeSamples:
    def __init__(self, device, app, hz, scroll=False):
        self.device = device
        self.app = app
        self.hz = hz
        self.scroll = scroll
        self.previous = None
        self.cpu = []
        self.memory = []
        self.collect()

    def collect(self, playback=False):
        package = self.app.package
        curr = self.device.sample_app_tree(package)
        stage = ("滑动" if self.scroll else "采样") + (
            "期间" if self.previous else "开始时"
        )
        ensure(curr.screen_on, stage + ("屏幕熄灭" if self.previous else "屏幕未点亮"))
        ensure(
            curr.focused_package == package,
            f"{stage} {package} {'离开前台' if self.previous else '未处于前台'}（当前 {curr.focused_package}）",
        )
        if not self.scroll:
            ensure(
                curr.process_count > 0,
                f"采样期间 {package} 进程退出"
                if self.previous
                else f"未检测到 {package} 运行进程",
            )
        if playback:
            ensure(
                self.device.app_media_active(package, self.app.uid),
                f"采样期间 {package} 播放中断或未处于播放状态",
            )
        if self.previous:
            cpu = tree_cpu_percent(self.previous, curr, self.hz)
            if cpu is not None:
                self.cpu.append(cpu)
        if (mb := tree_memory_mb(curr)) is not None:
            self.memory.append(mb)
        self.previous = curr

    def usage(self):
        ensure(
            self.cpu,
            "缺少滑动 CPU 样本" if self.scroll else "缺少有效的 CPU 进程树样本",
        )
        ensure(
            self.memory,
            "缺少滑动内存样本" if self.scroll else "缺少有效的 PSS 进程树内存样本",
        )
        return Usage(median(self.cpu), median(self.memory))


def sample_steady(device, app, hz, seconds, verify_playback):
    samples = TreeSamples(device, app, hz)
    start = monotonic()
    next_time = start + 1
    while monotonic() < start + seconds:
        sleep(max(0, min(start + seconds, next_time) - monotonic()))
        samples.collect(verify_playback)
        next_time += 1
    return samples.usage()


@contextmanager
def session(device, app, delay=1):
    device.wake_screen()
    device.stop_app(app.package)
    sleep(delay)
    try:
        yield
    finally:
        if interrupted():
            device.cleanup_mode()
        with suppress(OSError, RuntimeError, ValueError):
            device.stop_app(app.package)


def launch(device, app):
    result = device.start_app(app.launcher_activity)
    ensure(result.get("status") == "ok", f"{app.package} 启动失败")
    return result


def measure_cold_start(device, app):
    with session(device, app, 1.5):
        result = launch(device, app)
        state = result.get("launch_state")
        ensure(state == "cold", f"{app.package} 非冷启动（状态 {state}）")
        ms = result.get("total_ms")
        ensure(type(ms) in (float, int), "am start 未返回 TotalTime")
        ensure(ms > 0, f"无效的冷启动耗时 {ms}")
        ensure(device.app_pids(app.package), f"启动后未找到 {app.package} 进程")
        return ms / 1000


def measure_home(device, app, hz, seconds):
    with session(device, app):
        launch(device, app)
        settle(HOME_SETTLE_SECS, seconds)
        return sample_steady(device, app, hz, seconds, False)


def wait_for_playback_active(device, app):
    deadline = monotonic() + 45
    while monotonic() < deadline:
        check_interrupted()
        if device.app_media_active(app.package, app.uid):
            return
        sleep(0.5)
    raise TimeoutError(
        f"等待 {app.package} 起播超时（45s）；若需手动跳过弹窗/选画质请加 --guided"
    )


def codec_metrics(device, app):
    try:
        return device.app_codec_metrics(app.uid)
    except (OSError, RuntimeError, ValueError):
        check_interrupted()
        return []


@dataclass
class PlaybackConfig:
    hz: int
    seconds: int
    codec: CodecExpectation
    guided: bool
    allow_unverified: bool


def measure_playback(device, name, app, video, load, cfg):
    ensure(app.view_activity, f"无法解析 {app.package} 的视频链接接收 Activity")
    while True:
        with session(device, app):
            seen = {m.identity() for m in codec_metrics(device, app)}
            print(f"{name} · {video.bvid} · {load}", file=sys.stderr)
            device.start_app_view(app.view_activity, video_url_for(name, video))
            if cfg.guided:
                print(
                    f"请在 {name} 确认 {load}、{cfg.codec.label()}编码且关闭弹幕正在播放后按回车开始采样…",
                    file=sys.stderr,
                )
                input()
                check_interrupted()
            else:
                wait_for_playback_active(device, app)
            settle(PLAY_SETTLE_SECS, cfg.seconds)
            try:
                usage = sample_steady(device, app, cfg.hz, cfg.seconds, not cfg.guided)
            finally:
                for delay in (0.5, 0.9):
                    with suppress(OSError, ValueError, RuntimeError):
                        device.capture(["shell", "input", "keyevent", "4"])
                    sleep(delay)
        sleep(0.35)
        primary = pick_primary_codec(codec_metrics(device, app), seen)
        try:
            return usage, verify_stream_metric(
                primary, load, cfg.codec, cfg.allow_unverified
            )
        except ValueError as e:
            if not cfg.guided or not sys.stdin.isatty():
                raise
            print(
                f"{e}。请调整画质/编码后按回车重试本轮（Ctrl+C 中止）。",
                file=sys.stderr,
            )
            input()
            check_interrupted()


def measure_scroll(device, app, hz, display, refresh_hz):
    from ..android.frames import Frames

    width, height = display
    x = str(width // 2)
    swipe = [
        "shell",
        "input",
        "swipe",
        x,
        str(height * 78 // 100),
        x,
        str(height * 24 // 100),
        "260",
    ]
    with session(device, app):
        launch(device, app)
        sleep(4)
        device.reset_app_gfxinfo(app.package)
        frames = Frames()
        frames.collect(device.app_gfxinfo(app.package), refresh_hz, True)
        samples = TreeSamples(device, app, hz, scroll=True)
        durations = []
        classified = missed = 0
        for i in range(1, 13):
            check_interrupted()
            device.capture(swipe)
            sleep(0.85)
            if i % 2 == 0:
                batch = frames.collect(
                    device.app_gfxinfo(app.package), refresh_hz, False
                )
                durations.extend(batch.durations_ms)
                classified += batch.classified
                missed += batch.missed
                samples.collect()
        ensure(classified and durations, "滑动期间未采集到有效帧数据")
        usage = samples.usage()
        return ScrollUsage(
            usage.cpu,
            usage.memory_mb,
            percentile(durations, 0.95),
            missed / classified * 100,
        )


def suite_report(args, device, targets, display, refresh, codec):
    overrides = {}
    for item in args.package or []:
        name, path = app_override(item) if isinstance(item, str) else item
        ensure(name not in overrides, f"重复指定 {name} 安装包路径")
        overrides[name] = path
    clients = {}
    for name, app in targets.items():
        size = (
            package_mb(overrides[name])
            if name in overrides
            else megabytes(app.apk_bytes)
            if app.apk_bytes is not None
            else None
        )
        clients[name] = client(
            name,
            app.version,
            args.seconds or PLAY_SAMPLE_SECS,
            app.package,
            size,
            not args.no_scroll,
        )
    environment = device.device_hardware().format_environment(display, refresh)
    commit = None
    with suppress(OSError, RuntimeError):
        commit = git_commit()
    result = benchmark(
        args,
        "android",
        list(clients.values()),
        environment,
        "android_tree_pss_mb",
        commit=commit,
        size=list(display),
        codec=codec.label(),
    )
    if args.baseline:
        result.reuse_comparisons(Benchmark.read(args.baseline), args.runs)
    return result, clients


def run(args):
    from ..android import adb, cool_down, parse

    command = args.android_showcase_action
    suite = command == "run"
    guided = getattr(args, "guided", False)
    ensure(not guided or sys.stdin.isatty(), "手动确认模式需要交互式终端")
    plan = scenarios(args, command)
    device = adb.Device.new(adb.Target(args.serial, args.ace3, args.adb_port))
    device.verify()
    hz = None
    if command != "cold-start":
        hz = device.tick_hz()
        ensure(hz, "无法读取设备 CLK_TCK")
    display = refresh = None
    if suite or command == "scroll":
        display = parse.parse_display_size(device.capture(["shell", "wm", "size"]))
        ensure(display, "无法读取设备屏幕分辨率")
        rate = device.refresh().get("hz")
        if rate is not None:
            refresh = int(rate * 10 + 0.5) / 10
    if suite:
        names = [TargetName.Giligili] if args.baseline else NAMES
    else:
        names = (
            args.targets.split(",") if isinstance(args.targets, str) else args.targets
        )
    targets = {
        name: device.resolve_app(getattr(args, f"{name}_package"))
        for name in validate_targets(names)
    }
    codec = CodecExpectation(getattr(args, "codec", "avc"))
    clients = {}
    if suite:
        result, clients = suite_report(args, device, targets, display, refresh, codec)
        if not args.no_scroll:
            plan.append(("scroll", None, None, 0))
    observed = None
    verified = True

    def measure(name, app):
        nonlocal observed, verified
        c = clients.get(name)
        if scenario == "cold-start":
            cold = measure_cold_start(device, app)
            if c:
                c.cold_s.append(cold)
            return f"冷启动 {cold:.3f} s"
        if scenario == "home":
            stats = measure_home(device, app, hz, seconds)
            if c:
                c.home.append(stats)
            return f"首页 {stats}"
        if scenario == "scroll":
            stats = measure_scroll(device, app, hz, display, refresh)
            if c:
                c.scroll.append(stats)
            return f"首页滑动 {stats}"
        cfg = PlaybackConfig(hz, seconds, codec, guided, args.allow_unverified_stream)
        stats, family = measure_playback(device, name, app, video, load, cfg)
        if not c:
            return f"{load}    {stats}" + (f" · {family}" if family else "")
        if family:
            ensure(
                not observed or family == observed or cfg.allow_unverified,
                f"各轮/各端实际解码编码不一致：{observed} vs {family}",
            )
            observed = observed or family
        else:
            verified = False
        getattr(c, scenario).append(stats)
        return f"{load} {stats}"

    for scenario, video, load, seconds in plan:
        for i in range(1, args.runs + 1):
            for name, app in targets.items():
                check_interrupted()
                if i > 1:
                    sleep(args.cooldown)
                cool_down(device, args.max_thermal, args.thermal_wait)
                try:
                    summary = measure(name, app)
                except (OSError, ValueError, RuntimeError) as e:
                    check_interrupted()
                    raise RuntimeError(f"{name} 第 {i} 轮：{e}") from e
                print(f"{name} · {i}/{args.runs}    {summary}")
    if suite:
        result.codec = observed or result.codec
        for c in clients.values():
            c.danmaku_off_verified = guided and verified
        save(result, args.out)
