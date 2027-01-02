import argparse
import json
import os
import re
import sys
from pathlib import Path

from . import HOST, core, report
from .report.perf import SPECIAL_PROFILE, Scene, Special, Suite
from .report.showcase import (
    ANDROID_CLIENTS,
    DESKTOP_CLIENTS,
    HOME_SAMPLE_SECS,
    PLAY_SAMPLE_SECS,
)


class Parser(argparse.ArgumentParser):
    def __init__(self, *args, **kwargs):
        super().__init__(*args, allow_abbrev=False, **kwargs)


def integer(low, high):
    def parse(value):
        if not re.fullmatch(r"\+?[0-9]+", value) or not low <= int(value) <= high:
            raise argparse.ArgumentTypeError(f"expected {low}..{high}")
        return int(value)

    return parse


def checked(parser):
    def convert(value):
        try:
            return parser(value)
        except ValueError as e:
            raise argparse.ArgumentTypeError(str(e)) from e

    return convert


def option(p, name, kind=str, default=None, **kwargs):
    p.add_argument("--" + name, type=kind, default=default, **kwargs)


def flag(p, name, **kwargs):
    p.add_argument("--" + name, action="store_true", **kwargs)


def choice(p, name, values, default=None):
    option(p, name, choices=values.split(), default=default)


def scenes(p, enum=Scene, name="only"):
    def parse(value):
        return [enum(v) for v in value.split(",")]

    p.add_argument(
        "--" + name,
        type=parse,
        action="extend",
        help="逗号分隔，可选 " + ", ".join(enum),
    )


def target(p):
    group = p.add_mutually_exclusive_group()
    option(group, "serial", help="模拟器序列号，例如 emulator-5588")
    flag(group, "ace3", help="USB 连接的 Ace 3")
    option(p, "adb-port", integer(0, 65535))


def thermal(p, cooldown=3.0):
    option(p, "max-thermal", integer(0, 6), 0)
    option(p, "thermal-wait", checked(core.nonnegative), 60.0)
    option(p, "cooldown", checked(core.nonnegative), cooldown)


def mobile(p):
    scenes(p)
    option(p, "runs", integer(1, 1000))
    option(p, "profile", checked(core.cli_profile))
    option(p, "out", Path, help="保存 JSON，使用 - 写入标准输出")
    option(p, "warmup", checked(core.nonnegative))
    option(p, "sample-seconds", checked(core.positive))


def perf_parser(p, system):
    group = p.add_mutually_exclusive_group()
    option(
        group,
        "suite",
        Suite,
        choices=list(Suite),
        help="测试套件（core 默认发版主链，extended 扩展专项，all 全部）",
    )
    scenes(group)
    option(p, "runs", integer(1, 100), help="覆盖每项测试轮数")
    option(p, "profile", help="配置档名称，默认按当前平台与运行环境生成")
    option(p, "package", Path, help="直接测量现有安装包体积")
    option(
        p,
        "display",
        choices=["auto", "native", "weston"],
        help="Linux 显示会话模式（默认 auto）",
    )
    actions = p.add_subparsers(dest="perf_action")
    if system == "macos":
        sub = actions.add_parser("special", help="混合弹幕、评论滚动和 Metal 超分专项")
        scenes(sub, Special)
        option(sub, "runs", integer(1, 100), 3)
        option(sub, "profile", default=SPECIAL_PROFILE)
        option(sub, "label")
    sub = actions.add_parser("android", help="Android 核心离线采样")
    mobile(sub)
    target(sub)
    thermal(sub, 5.0)
    choice(sub, "engine", "exo mpv", "exo")
    option(sub, "apk", Path)
    option(sub, "settle", checked(core.nonnegative), 3.0)
    option(sub, "interval", checked(core.positive), 1.0)
    option(sub, "wait-playback", checked(core.nonnegative), 60.0)
    option(sub, "playback-url")
    for name in ("ios", "tvos"):
        sub = actions.add_parser(name, help=f"{name} 模拟器性能采样")
        mobile(sub)
        choice(sub, "variant", "debug release", "release")
        option(sub, "app", Path)
        option(sub, "udid")
        option(sub, "interval", checked(core.positive), 1.0)
        option(sub, "timeout", checked(core.positive), 30.0)
    sub = actions.add_parser("remote", help="跨平台采样、导入与基线对比")
    option(
        sub,
        "targets",
        help="linux-local、linux-weston、macos-ssh、windows-vm、android、tvos-sim、ios-sim，逗号分隔或 all",
    )
    scenes(sub)
    option(sub, "runs", integer(1, 1000))
    flag(sub, "baseline", help="用成功的采样更新各自的基线")
    flag(sub, "dry-run", help="只展示执行计划")
    option(sub, "profile", checked(core.cli_profile))
    choice(sub, "engine", "exo mpv", "exo")
    option(sub, "apk")
    option(sub, "max-thermal", integer(0, 6), 0)
    for key in (
        "android-serial",
        "android-device",
        "android-profile",
        "ssh-host",
        "ssh-repo",
        "linux-host",
        "linux-repo",
        "win-vm",
        "win-repo",
        "win-user",
        "libvirt-uri",
    ):
        env = "GILIGILI_PERF_" + key.replace("ssh-", "mac-").upper().replace("-", "_")
        option(
            sub,
            key,
            checked(core.cli_profile) if key == "android-profile" else str,
            os.getenv(env, "qemu:///system")
            if key == "libvirt-uri"
            else os.getenv(env),
        )
    sub.add_argument("--remote-env", action="append", default=[], metavar="KEY=VAL")
    choice(sub, "host-os", "linux macos")
    sub = actions.add_parser("baseline", help="用最近一次成功采样更新基线")
    option(sub, "profile")
    sub = actions.add_parser("import", help="导入外部采样报告并对比基线")
    sub.add_argument("path", type=Path)
    option(sub, "profile", required=True)
    flag(sub, "update-baseline")


def android_parser(p):
    actions = p.add_subparsers(dest="android_action", required=True)
    sub = actions.add_parser("home-scroll", help="离线首页浏览与快速滚动")
    target(sub)
    option(sub, "runs", integer(1, 20), 3)
    option(sub, "cards", integer(60, 200), 180)
    thermal(sub)
    option(sub, "version-label")
    option(sub, "profile", checked(core.cli_profile))
    option(sub, "out", Path)
    option(sub, "baseline", Path)
    sub = actions.add_parser("flow", help="多轮页面流转内存基准")
    target(sub)
    option(sub, "rounds", integer(2, 20), 3)
    option(sub, "swipes-per-tab", integer(1, 20), 4)
    for key in ("fullscreen-settle", "background-settle"):
        option(sub, key, checked(core.positive), 3.0)
    option(sub, "label")
    option(sub, "compare", Path)
    option(sub, "out", Path)
    sub = actions.add_parser("journey", help="回放指定历史记录并采样")
    target(sub)
    option(sub, "history-first-ms", integer(1, 86400000), required=True)
    option(sub, "width", integer(0, 2**32 - 1), 1920)
    option(sub, "height", integer(0, 2**32 - 1), 1080)
    option(sub, "seconds", integer(10, 600), 50)
    trace = actions.add_parser("trace", help="采集或分析 Perfetto 跟踪")
    nested = trace.add_subparsers(dest="trace_action", required=True)
    capture = nested.add_parser("capture")
    analyze = nested.add_parser("analyze")
    for sub in (trace, capture, analyze):
        option(
            sub,
            "processor",
            Path,
            Path("outputs/mobile/toolchains/tools/trace_processor_shell")
            if sub is trace
            else argparse.SUPPRESS,
        )
        option(
            sub,
            "offset",
            checked(core.nonnegative),
            0.0 if sub is trace else argparse.SUPPRESS,
        )
        option(
            sub,
            "window",
            checked(core.positive),
            None if sub is trace else argparse.SUPPRESS,
        )
    option(capture, "serial", required=True)
    option(capture, "adb-port", integer(0, 65535))
    option(capture, "duration", checked(core.positive), 10.0)
    flag(capture, "keep-raw")
    option(analyze, "input", Path, required=True)
    for name, desc in (
        ("startup", "冷启动或热启动"),
        ("sample", "采样当前应用状态"),
        ("monitor", "持续采样并保留中间记录"),
    ):
        sub = actions.add_parser(
            name, help=desc, aliases=["inspect"] if name == "sample" else []
        )
        target(sub)
        choice(sub, "scenario", "unspecified idle playback browse", "unspecified")
        option(sub, "settle", checked(core.nonnegative), 3.0)
        if name == "startup":
            choice(sub, "kind", "cold warm", "cold")
            choice(sub, "warm-mode", "recreate resume", "recreate")
            option(sub, "runs", integer(1, 1000), 5)
        else:
            choice(sub, "profile", "passive window objects", "window")
            option(sub, "interval", checked(core.positive))
            option(sub, "duration", checked(core.positive))


def android_package(value):
    if "=" in value and not value.partition("=")[2].strip():
        raise ValueError("path cannot be empty")
    name, path = core.path_override(value)
    if name not in [c[0] for c in ANDROID_CLIENTS]:
        raise ValueError(
            "Android showcase only supports giligili, bilibili, and piliplus"
        )
    return name, path


def showcase_scenarios(actions, system):
    android = system == "android"
    linux = system == "linux"
    mac = system == "macos"
    names = {
        "run": "默认只测 GiliGili，复用其余三端数据并导出四端报告与截图"
        if mac
        else "运行 Android 三端完整对比并导出报告与图表"
        if android
        else "运行 Linux 端 GiliGili 完整基准测试",
        "cold-start": "冷启动耗时",
        "home": "首页静置稳态内存和 CPU",
        "online-1080p": "1080p 在线播放稳态内存和 CPU",
        "stress": "4K 播放器全屏或密集弹幕下的稳态内存和 CPU"
        if mac
        else "4K 在线播放稳态内存和 CPU",
    }
    if android:
        names["scroll"] = "首页连续滑动流畅度对比"
    if mac:
        dm = actions.add_parser("danmaku", help="1080p 高密度弹幕开关对照")
        flag(dm, "foreground")
        option(dm, "runs", integer(1, 100), 3)
        option(dm, "out", Path, Path("outputs/bench/danmaku"))
    for name, description in names.items():
        sub = actions.add_parser(
            name, help=description, aliases=["4k"] if name == "stress" else []
        )
        suite = name == "run"
        video = name in ("online-1080p", "stress")
        option(sub, "runs", integer(1, 100 if android else 1000), 3 if suite else 1)
        if android:
            target(sub)
            thermal(sub)
            for key, package in (
                ("giligili", "io.github.giligili"),
                ("bilibili", "tv.danmaku.bili"),
                ("piliplus", "com.example.piliplus"),
            ):
                option(sub, key + "-package", default=package)
        if linux:
            option(sub, "binary", Path, Path("/usr/bin/giligili"))
            choice(sub, "display", "weston native", "weston")
            option(sub, "accounts-from", Path)
        if mac:
            option(
                sub,
                "target-override",
                checked(core.path_override),
                [],
                action="append",
                metavar="NAME=PATH",
            )
        if not linux and not suite:
            scenes(sub, core.TargetName, "targets")
        if video or suite or name == "home":
            option(
                sub,
                "seconds",
                integer(1, 600),
                None if suite else PLAY_SAMPLE_SECS if video else HOME_SAMPLE_SECS,
            )
        if video:
            option(sub, "bvid", required=True)
        if video or suite:
            if not linux:
                flag(sub, "guided")
            if android:
                choice(sub, "codec", "avc hevc av1 auto", "avc")
        if (android and (suite or video)) or (linux and name != "cold-start"):
            flag(sub, "allow-unverified-stream")
        if mac and name == "stress":
            flag(sub, "dense-danmaku")
        if suite:
            option(sub, "daily", default="BV1GJ411x7h7")
            option(sub, "four-k", default="BV1R1e4zKEh1")
            option(
                sub,
                "out",
                Path,
                Path("outputs/bench/android" if android else "outputs/bench"),
            )
            if linux:
                option(sub, "version-label")
                option(sub, "commit")
                option(sub, "package", Path)
            else:
                group = sub.add_mutually_exclusive_group() if mac else sub
                if mac:
                    flag(group, "all")
                else:
                    flag(sub, "no-scroll")
                option(group, "baseline", Path)
                option(
                    sub,
                    "package",
                    checked(android_package if android else core.path_override),
                    [],
                    action="append",
                    metavar="NAME=PATH",
                )


def build_parser(platform=None):
    system = platform or HOST
    parser = Parser(prog="bench", description="GiliGili 性能测试工具")
    parser.add_argument("-V", "--version", action="version", version="bench 0.1.0")
    commands = parser.add_subparsers(
        dest="command",
        required=True,
        metavar="{showcase,perf,android,compare,export,install,diagnostics}",
    )
    show = commands.add_parser("showcase", help="在线真实片源基准测试")
    actions = show.add_subparsers(dest="showcase_command", required=True)
    if system in ("macos", "linux"):
        showcase_scenarios(actions, system)
    phone = actions.add_parser("android", help="Android 三端对比测试")
    showcase_scenarios(
        phone.add_subparsers(dest="android_showcase_action", required=True), "android"
    )
    perf_parser(
        commands.add_parser("perf", help="离线可控回归套件与多配置档基线"), system
    )
    android_parser(commands.add_parser("android", help="Android 专项基准与诊断"))
    sub = commands.add_parser("compare", help="自动识别报告类型或按配置档对比基线")
    option(sub, "profile")
    for k in ("first", "second"):
        sub.add_argument(k, type=Path, nargs="?")
    flag(sub, "allow-env-diff", help="允许测试环境、设备或轮数口径不同")
    option(sub, "out", Path)
    option(sub, "special-chart", Path, help="将同条件专项对比导出为 HTML 和 PNG")
    sub = commands.add_parser("export", help="导出 Markdown 与 PNG 图表")
    sub.add_argument("input", type=Path)
    option(sub, "out", Path, Path("outputs/bench"))
    commands.add_parser("install", help="安装包体积（MB）").add_argument(
        "package", type=Path
    )
    actions = commands.add_parser(
        "diagnostics", help="环境与显示器检查"
    ).add_subparsers(dest="action", required=True)
    actions.add_parser("doctor")
    actions.add_parser("displays")
    if system == "macos":
        commands.add_parser("display-probe")
        sub = commands.add_parser("window-probe")
        sub.add_argument("pid", type=int)
        sub.add_argument("request")
    return parser


def parse_args(argv=None, platform=None):
    argv = list(sys.argv[1:] if argv is None else argv)
    parser = build_parser(platform)
    args = parser.parse_args(argv)
    repeatable = {"--only", "--remote-env", "--target-override"}
    if args.command == "showcase":
        repeatable.add("--targets")
    if args.command == "showcase" and isinstance(getattr(args, "package", None), list):
        repeatable.add("--package")
    seen = set()
    for item in argv:
        if item == "--":
            break
        if not item.startswith("--"):
            continue
        key = item.partition("=")[0]
        if key in seen and key not in repeatable:
            parser.error(f"{key} 不能重复指定")
        seen.add(key)
    if args.command == "perf":
        args.suite = args.suite or Suite.Core
        if args.perf_action and argv[1] != args.perf_action:
            parser.error("perf 参数不能与子命令混用")
        if not args.only:
            args.only = (
                [
                    Special.MixedDanmaku,
                    Special.Comments,
                    Special.SrGeneral,
                    Special.SrAnime,
                ]
                if args.perf_action == "special"
                else []
            )
    if args.command == "showcase":
        if getattr(args, "targets", True) is None:
            args.targets = (
                [c[0] for c in ANDROID_CLIENTS]
                if args.showcase_command == "android"
                else [core.TargetName.Giligili]
            )
        if hasattr(args, "all"):
            args.targets = (
                [c[0] for c in DESKTOP_CLIENTS]
                if args.all
                else [core.TargetName.Giligili]
            )
    if args.command == "compare":
        if args.profile is not None and args.second:
            parser.error("--profile 模式最多只能指定一个候选报告路径")
        if args.special_chart and (
            not args.second
            or args.allow_env_diff
            or args.out
            or args.profile is not None
        ):
            parser.error(
                "--special-chart 需要两份报告且不能与 --allow-env-diff、--profile、--out 混用"
            )
    return args


def run(args):
    match args.command:
        case "android":
            from . import android

            if args.android_action == "inspect":
                args = argparse.Namespace(**(vars(args) | {"android_action": "sample"}))
            return android.run(args)
        case "showcase":
            from . import showcase

            return showcase.run(args)
        case "perf":
            from . import perf

            return perf.run(args)
        case "compare":
            return report.compare(
                report.CompareArgs(
                    **{k: getattr(args, k) for k in report.CompareArgs.__annotations__}
                )
            )
        case "export":
            from .report.showcase import export

            return export(args.input, args.out)
        case "install":
            print(f"安装包 {core.package_mb(args.package):.2f} MB")
        case "diagnostics" | "window-probe" | "display-probe":
            from .platform import macos
            from .platform.macos import capture, commands

            if args.command == "window-probe":
                return capture.run(args.pid, args.request)
            if args.command == "display-probe":
                return print(
                    json.dumps(commands.probe("displays"), ensure_ascii=False), end=""
                )
            if HOST != "macos":
                raise RuntimeError(f"bench diagnostics {args.action} requires macOS")
            if args.action == "doctor":
                return macos.doctor(macos.Macos())
            print(
                json.dumps(
                    core.json_value(macos.active_displays()),
                    ensure_ascii=False,
                    indent=2,
                )
            )
