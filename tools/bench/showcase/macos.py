import sys
from contextlib import nullcontext
from dataclasses import dataclass
from time import monotonic

from ..core import TargetName, package_mb, path_override
from ..core.process import sleep
from ..platform import check_interrupted
from ..platform.macos import (
    Macos,
    active_displays,
    chrome,
    prepare_home,
    verify_baseline_display,
)
from ..platform.macos.observation import confirm
from ..platform.macos.presets import resolve_targets
from ..report import ensure
from ..report.showcase import (
    HOME_SETTLE_SECS,
    PLAY_SAMPLE_SECS,
    PLAY_SETTLE_SECS,
    Benchmark,
    FullscreenDisplay,
)
from . import (
    Load,
    benchmark,
    client,
    environment,
    run_options_targets,
    sample,
    save,
    scenarios,
    settle,
)
from .playback import Playback, validate_options

HOST = Macos()


@dataclass
class MacosRunOptions:
    all_targets: bool = False

    def targets(self):
        return run_options_targets(self)


def wait_for_window_matching(session, started, matches):
    while True:
        check_interrupted()
        tree = session.observe()
        if tree.roots and matches(tree.members):
            return tree.roots[0]
        ensure(monotonic() - started < 45, "等待主窗口超时")
        sleep(0.01)


def ready(session, started):
    root = wait_for_window_matching(session, started, HOST.has_main_window)
    if session.chrome_launch and session.devtools:
        session.chrome_launch.verify_login(session.devtools)
    return root


def startup(session):
    started = HOST.launch(session)
    wait_for_window_matching(session, started, HOST.has_main_window)
    if session.devtools:
        return session.devtools.home_timings(started)
    return monotonic() - started, None


def home(session, seconds, baseline):
    root = ready(session, HOST.launch(session))
    description, cursor = prepare_home(session.observe().members, baseline)
    with cursor or nullcontext():
        settle(HOME_SETTLE_SECS, seconds)
        stats = sample(session, root, seconds, lambda _: None)
        return stats, f"首页 {stats} · {description}"


def measure_playback(session, play, seconds, display):
    name = session.target.name
    print(f"{name} · {play.video.bvid} · {play.load}", file=sys.stderr)
    if name == TargetName.Giligili:
        started = HOST.launch_giligili_link(session, play.video.native_url())
    elif name == TargetName.Bilibili:
        started = HOST.launch_bilibili_player(session)
    else:
        started = HOST.launch(session)
    root = ready(session, started)
    player = play.prepare(session, root.pid)

    def measure():
        fullscreen = play.load == Load.FourK
        if not fullscreen:
            settle(PLAY_SETTLE_SECS, seconds)
        try:
            before = player.progress()
        except (ValueError, RuntimeError, OSError) as error:
            check_interrupted()
            if not play.require_avc or not sys.stdin.isatty():
                raise
            print(
                f"{error}。请在 {name} 选择 {play.load} 和 H.264（AVC），播放后按回车重试本轮。",
                file=sys.stderr,
            )
            confirm()
            settle(PLAY_SETTLE_SECS, seconds)
            before = player.progress()
        if fullscreen:
            player.wait_for_controls()
            settle(PLAY_SETTLE_SECS, seconds)
            player.check(session)
        stats = sample(session, root, seconds, player.check)
        if fullscreen:
            player.check(session)
        before.verify(player.progress())
        return stats

    return player.measure(display, measure)


def run_rounds(targets, runs, playback, measure):
    profile = nullcontext()
    for target in targets:
        if target.name == TargetName.Chrome:
            chrome.verify_login_browser(target)
            profile = chrome.Profile.benchmark_profile()
    with profile as active:
        for i in range(1, runs + 1):
            for target in targets:
                check_interrupted()
                launch = None
                if target.name == TargetName.Chrome:
                    launch = chrome.Launch(
                        active,
                        playback.video.web_url() if playback else chrome.HOME_PAGE,
                    )
                with HOST.session(target, launch) as session:
                    ensure(
                        not session.observe().members,
                        f"请先退出正在运行的 {target.name}",
                    )
                    try:
                        summary = measure(session)
                    except (RuntimeError, ValueError, OSError) as e:
                        check_interrupted()
                        raise RuntimeError(f"{target.name} 第 {i} 轮：{e}") from e
                    finally:
                        if session.launcher:
                            HOST.ensure_stopped(session)
                for line in summary.splitlines():
                    print(f"{target.name} · {i}/{runs}    {line}")


def overrides(items):
    return [path_override(v) if isinstance(v, str) else v for v in items or []]


def suite_report(args, targets, display, reuse):
    clients = {
        t.name: client(t.name, t.version or "—", args.seconds or PLAY_SAMPLE_SECS)
        for t in targets
    }
    for name, path in overrides(args.package):
        ensure(name in clients, "未识别的测试对象")
        c = clients[name]
        ensure(
            name != TargetName.Chrome and c.package_mb is None,
            f"安装包参数有误或重复 {name}",
        )
        c.package_mb = package_mb(path)
    env = HOST.snapshot()
    safe = display.fullscreen_safe_area_pt
    fullscreen = FullscreenDisplay(
        [display.backing_px.width, display.backing_px.height],
        [int(v * display.scale + 0.5) for v in (safe.width_pt, safe.height_pt)]
        if safe
        else None,
        display.scale,
        display.refresh_hz,
    )
    result = benchmark(
        args,
        "macos",
        list(clients.values()),
        environment(env, f"macOS {env.os_version or ''}"),
        "phys_footprint_mb",
        fullscreen=fullscreen,
    )
    if reuse:
        result.reuse_comparisons(
            Benchmark.read(args.baseline) if args.baseline else Benchmark.published(),
            args.runs,
        )
        verify_baseline_display()
    return result, clients


def run(args):
    HOST.verify_window_session()
    command = args.showcase_command
    if command == "danmaku":
        from . import danmaku

        return danmaku.run(args)
    suite = command == "run"
    plan = scenarios(args, command)
    names = run_options_targets(args) if suite else args.targets
    if isinstance(names, str):
        names = names.split(",")
    names = [TargetName(n) for n in names]
    guided = getattr(args, "guided", False) or any(
        load == Load.Dense for _, _, load, _ in plan
    )
    ensure(not guided or sys.stdin.isatty(), "手动播放测试需要交互式终端")
    if any(video for _, video, _, _ in plan):
        validate_options(names)
    targets = resolve_targets(HOST, names, overrides(args.target_override))
    display = None
    if any(load == Load.FourK for _, _, load, _ in plan):
        display = next((d for d in active_displays() if d.main), None)
        ensure(display, "未找到 macOS 主屏")
    reuse = suite and len(names) == 1
    clients = {}
    if suite:
        result, clients = suite_report(args, targets, display, reuse)

    def measure(session):
        c = clients.get(session.target.name)
        if scenario == "cold-start":
            cold, tab = startup(session)
            if c:
                c.cold_s.append(cold)
                if tab is not None:
                    c.tab_s.append(tab)
            elif tab is not None:
                return f"浏览器未启动 · 首页 {cold:.3f} s\n浏览器已启动 · 新标签页 {tab:.3f} s"
            return f"冷启动 {cold:.3f} s"
        if scenario == "home":
            stats, summary = home(session, seconds, reuse)
            if c:
                c.home.append(stats)
            return summary
        stats, pixels = measure_playback(session, play, seconds, display)
        if c:
            if load == Load.FourK:
                ensure(
                    c.four_k_window_px is None or c.four_k_window_px == pixels,
                    "4K 全屏窗口尺寸变化",
                )
                c.four_k_window_px = pixels
            getattr(c, scenario).append(stats)
            c.danmaku_off_verified = True
        return f"{load}{' ' if suite else '    '}{stats}"

    for scenario, video, load, seconds in plan:
        play = Playback(video, load, guided, suite) if video else None
        run_rounds(targets, args.runs, play, measure)
    if suite:
        save(result, args.out)
