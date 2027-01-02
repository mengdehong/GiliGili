import subprocess
import sys
from time import monotonic

from ..core import TargetName, package_mb, stderr_tail
from ..core.process import sleep
from ..platform import check_interrupted
from ..platform.linux import Linux, snapshot_with_runtime
from ..platform.linux import desktop as d
from ..report import ensure
from ..report.showcase import HOME_SETTLE_SECS, PLAY_SAMPLE_SECS, PLAY_SETTLE_SECS
from . import Load, benchmark, client, environment, sample, save, scenarios, settle

SIZE = [d.DEFAULT_WINDOW_WIDTH, d.DEFAULT_WINDOW_HEIGHT]


def trace(path):
    try:
        return path.read_text(encoding="utf-8")
    except (OSError, UnicodeError):
        return ""


def spawn(desktop, session, profile, video, debug):
    env = profile.apply_env(desktop.apply_env())
    env["GILIGILI_TRACE_STARTUP"] = "1"
    if debug:
        env["WAYLAND_DEBUG"] = "client"
    else:
        env.pop("WAYLAND_DEBUG", None)
    cmd = [session.target.executable]
    if video:
        cmd.append(video.native_url())
    with profile.trace_path().open("wb") as log:
        started = monotonic()
        session.launcher = subprocess.Popen(
            cmd,
            process_group=0,
            env=env,
            stdin=subprocess.DEVNULL,
            stdout=subprocess.DEVNULL,
            stderr=log,
        )
        session.group = session.launcher.pid
    return started


def check_child(session, path, message):
    status = session.launcher.poll()
    if status is not None:
        raise RuntimeError(f"{message}（{status}）：{stderr_tail(path)}")


def wait_for_window(desktop, session, started, path, cold, allow):
    while True:
        check_interrupted()
        desktop.ensure_alive()
        tree = session.observe()
        if tree.roots:
            text = trace(path)
            presented = d.parse_window_presented(text)
            window = None if desktop.is_weston() else desktop.find_window(tree.members)
            if presented or window:
                return tree.roots[0], window, presented
            if desktop.is_weston() and (
                (cold and d.has_wayland_first_commit(text))
                or (not cold and allow and monotonic() - started >= 3)
            ):
                return tree.roots[0], None, None
        check_child(session, path, "GiliGili 提前退出")
        if monotonic() - started >= 45:
            raise TimeoutError(f"等待主窗口超时：{stderr_tail(path)}")
        sleep(0.01)


def confirm_window_size(desktop, window, presented, allow):
    if window:
        aligned = desktop.align_native_window(window, *SIZE)
        ensure(aligned.width is not None, "未确认窗口宽度")
        ensure(aligned.height is not None, "未确认窗口高度")
        return [aligned.width, aligned.height]
    if presented and None not in (presented.width, presented.height):
        size = [presented.width, presented.height]
        ensure(
            size == SIZE,
            f"窗口尺寸未对齐到 {SIZE[0]}×{SIZE[1]}（实测 {size[0]}×{size[1]}）",
        )
        return size
    ensure(
        allow,
        "当前被测二进制未输出 WindowPresented 窗口尺寸；请升级被测版本、改用 --display native，或显式传 --allow-unverified-stream",
    )


def verify_stream_trace(path, load, allow_unverified):
    observed = d.parse_playback_trace(trace(path))
    if not observed:
        ensure(
            allow_unverified,
            "未读取到 giligili.playback 结构化日志，无法验证实际分辨率、编码和弹幕状态；若需测试历史版本请显式传 --allow-unverified-stream",
        )
        return False
    load.validate(observed.width, observed.height)
    ensure(
        observed.avc,
        f"检测到 GiliGili 视频流编码为 {observed.codec}（{observed.width}×{observed.height}），不是 H.264（AVC）",
    )
    ensure(observed.danmaku_off, "播放日志显示弹幕已开启，不符合关闭弹幕条件")
    return True


def wait_for_playback(desktop, session, path):
    deadline = monotonic() + 45
    previous = None
    while monotonic() < deadline:
        check_interrupted()
        desktop.ensure_alive()
        check_child(session, path, "等待起播时进程提前退出")
        state = desktop.mpris_playback(session.observe().members)
        if state:
            if state.status != "Playing":
                previous = None
            elif previous is None or state.position_s < previous:
                previous = state.position_s
            elif state.position_s - previous >= 0.45:
                return
        sleep(0.25)
    raise TimeoutError(f"等待在线视频起播超时（45s）：{stderr_tail(path)}")


def read_progress(desktop, session):
    state = desktop.mpris_playback(session.observe().members)
    ensure(state, "无法读取 MPRIS 播放进度")
    ensure(state.status == "Playing", f"播放器未处于播放状态（{state.status}）")
    return d.Progress(state.position_s, monotonic())


def measure(desktop, session, profile, scenario, video, load, seconds, allow):
    cold = scenario == "cold-start"
    path = profile.trace_path()
    started = spawn(desktop, session, profile, video, cold and desktop.is_weston())
    root, window, presented = wait_for_window(
        desktop, session, started, path, cold, allow
    )
    if cold:
        return monotonic() - started, None, False
    size = confirm_window_size(desktop, window, presented, allow)
    if video:
        wait_for_playback(desktop, session, path)
    settle(PLAY_SETTLE_SECS if video else HOME_SETTLE_SECS, seconds)
    if video:
        verified = verify_stream_trace(path, load, allow)
        before = read_progress(desktop, session)

    def check(current):
        desktop.ensure_alive()
        if not video and desktop.is_weston():
            return
        members = current.observe().members
        if not desktop.is_weston():
            ensure(desktop.find_window(members), "采样期间主窗口不可见")
        if video:
            state = desktop.mpris_playback(members)
            ensure(state, "采样期间 MPRIS 播放状态丢失")
            ensure(state.status == "Playing", f"采样期间播放状态变为 {state.status}")

    stats = sample(session, root, seconds, check)
    if not video:
        return stats, size, False
    before.verify(read_progress(desktop, session))
    return stats, size, verify_stream_trace(path, load, allow) and verified


def run(args):
    with d.DesktopSession.start(args.display) as desktop:
        run_rounds(desktop, args)


def run_rounds(desktop, args):
    plan = scenarios(args, args.showcase_command)
    host = Linux()
    target = host.inspect_target(TargetName.Giligili, args.binary)
    accounts = d.resolve_accounts_dir(args.accounts_from)
    if any(video for _, video, _, _ in plan):
        ensure(
            accounts,
            "在线播放测试需要已登录的账号数据库，请先在 GiliGili 登录或通过 --accounts-from 指定",
        )
    suite = args.showcase_command == "run"
    if suite:
        env = snapshot_with_runtime(
            desktop.display_server(), desktop.window_mode(), desktop.primary_display()
        )
        c = client(
            target.name,
            args.version_label
            if args.version_label is not None
            else d.detect_binary_version(target.executable),
            args.seconds or PLAY_SAMPLE_SECS,
            package_mb=package_mb(args.package) if args.package else None,
        )
        c.danmaku_off_verified = True
        result = benchmark(
            args,
            "linux",
            [c],
            environment(env, env.os_version or "Linux", desktop.window_mode()),
            env.memory_metric,
            commit=args.commit,
        )
    quality = d.VideoQualityPreset
    for scenario, video, load, seconds in plan:
        preset = {
            None: quality.Automatic,
            Load.Daily: quality.P1080,
            Load.FourK: quality.P4k,
        }[load]
        for i in range(1, args.runs + 1):
            check_interrupted()
            desktop.ensure_alive()
            session = host.session(target)
            ensure(not session.observe().members, f"请先退出正在运行的 {target.name}")
            ensure(
                desktop.mpris_owner_pid() is None,
                "检测到已有 GiliGili MPRIS 实例正在运行，请先退出后再测试",
            )
            if video:
                print(f"giligili · {video.bvid} · {load}", file=sys.stderr)
            with d.IsolatedProfile.create(preset, accounts, SIZE) as profile:
                try:
                    value, size, verified = measure(
                        desktop,
                        session,
                        profile,
                        scenario,
                        video,
                        load,
                        seconds,
                        getattr(args, "allow_unverified_stream", False),
                    )
                except (OSError, RuntimeError, ValueError) as e:
                    check_interrupted()
                    raise RuntimeError(f"{target.name} 第 {i} 轮：{e}") from e
                finally:
                    if session.launcher:
                        host.ensure_stopped(session)
            if scenario == "cold-start":
                summary = f"冷启动 {value:.3f} s"
                if suite:
                    c.cold_s.append(value)
            else:
                summary = (
                    f"{load or '首页'}{'    ' if video and not suite else ' '}{value}"
                )
                if suite:
                    if c.home:
                        ensure(
                            result.window_size == size,
                            f"各轮实测窗口尺寸不一致：{result.window_size} vs {size}",
                        )
                    result.window_size = size
                    getattr(c, scenario).append(value)
                    if video:
                        c.danmaku_off_verified &= verified
            print(f"{target.name} · {i}/{args.runs}    {summary}")
    if suite:
        save(result, args.out)
