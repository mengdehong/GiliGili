import json
import os
import re
import shlex
import sys
from dataclasses import dataclass
from enum import StrEnum
from pathlib import Path

from ... import HOST
from ...core import cli_profile, metrics, process
from ...platform import check_interrupted
from ...report import decode, ensure, perf

MAX_REPORT = 64 * 1024 * 1024
WINDOWS_SCRIPT = Path(__file__).with_name("windows.ps1")
TARGETS = (
    "linux-local",
    "linux-weston",
    "macos-ssh",
    "windows-vm",
    "android",
    "tvos-sim",
    "ios-sim",
)
PLAYBACK_PROMPT = "请在测试设备上开始播放 "


class Operation(StrEnum):
    Measure = "measure"
    Android = "android"
    Fetch = "fetch"
    Guest = "guest"
    Close = "close"


def checked(value, flag):
    ensure(
        value and value.strip() and not re.search(r"[\r\n\0]", value),
        f"需要有效的 --{flag}",
    )
    return value.strip()


def host(value, flag):
    s = checked(value, flag)
    ensure(not s.startswith("-") and not re.search(r"\s", s), f"无效的 --{flag}")
    return s


def plans(args):
    system = args.host_os or HOST
    raw = (
        args.targets.strip()
        if args.targets is not None
        else ("macos-ssh" if system == "macos" else "linux-weston")
    )
    targets = (
        TARGETS
        if raw == "all"
        else list(dict.fromkeys(x.strip() for x in raw.split(",")))
    )
    for name in targets:
        ensure(name in TARGETS, f"invalid variant: {name}")
    ensure(args.profile is None or len(targets) == 1, "--profile 仅支持单个目标")
    if args.win_user is not None:
        checked(args.win_user, "win-user")
    checked(args.libvirt_uri, "libvirt-uri")
    for item in args.remote_env:
        ensure("=" in item, "--remote-env 需要 KEY=VAL")
        ensure(
            re.fullmatch(r"[A-Za-z_][A-Za-z_0-9]*=[^\r\n\0]*", item),
            "无效的 --remote-env",
        )
    return [plan(args, name, system) for name in targets]


@dataclass
class Ssh:
    host: str
    repo: str


def plan(options, name, system):
    from .qga import Guest

    args = []
    mobile = name in ("android", "ios-sim", "tvos-sim")
    if name.startswith("linux-"):
        native = name == "linux-local"
        args.extend(["--display", "native" if native else "weston"])
        display = (
            "wayland"
            if os.getenv("WAYLAND_DISPLAY")
            else "x11"
            if os.getenv("DISPLAY")
            else "native"
        )
        default = "linux-x86_64-" + (display if native else "weston")
    elif name == "macos-ssh":
        default = "macos-aarch64-native"
    elif name == "windows-vm":
        default = "windows-x86_64-vm"
    elif name == "android":
        args.append("android")
        ensure(
            (options.android_serial is None) != (options.android_device is None),
            "请指定 --android-serial 或 --android-device 中的一项",
        )
        if options.android_serial is not None:
            device = options.android_serial.strip()
            ensure(
                re.fullmatch("emulator-[0-9]+", device),
                "请指定 --android-serial emulator-数字",
            )
            args.extend(["--serial", device])
        else:
            device = options.android_device.strip().removeprefix("--")
            ensure(
                device == "ace3",
                "请指定 --android-device ace3 或 --android-serial emulator-数字",
            )
            args.append("--ace3")
        args.extend(
            ["--engine", options.engine, "--max-thermal", str(options.max_thermal)]
        )
        if options.apk is not None:
            args.extend(["--apk", options.apk])
        default = options.android_profile or f"android-{device}-{options.engine}"
    else:
        args.append(name.removesuffix("-sim"))
        default = name
    profile = cli_profile(options.profile or default)
    args.extend(["--profile", profile])
    if mobile:
        args.extend(["--out", f"outputs/perf/latest/{profile}.json"])
    if options.only:
        args.extend(["--only", ",".join(options.only)])
    if options.runs:
        ensure(mobile or options.runs <= 100, "桌面采样最多支持 100 轮")
        args.extend(["--runs", str(options.runs)])
    transport = None
    if name == "windows-vm":
        transport = Guest(
            host(options.win_vm, "win-vm"),
            checked(options.win_repo, "win-repo"),
            host(options.linux_host, "linux-host") if system != "linux" else None,
            options.libvirt_uri.strip(),
            options.win_user.strip() if options.win_user else None,
        )
    elif name in ("macos-ssh", "ios-sim", "tvos-sim") and system != "macos":
        transport = Ssh(
            host(options.ssh_host, "ssh-host"), checked(options.ssh_repo, "ssh-repo")
        )
    elif name in ("linux-local", "linux-weston", "android") and system != "linux":
        transport = Ssh(
            host(options.linux_host, "linux-host"),
            checked(options.linux_repo, "linux-repo"),
        )
    return Plan(name, profile, transport, args, mobile)


def ssh(host, command):
    return ["ssh", "--", host, command]


def remote_path(repo):
    if repo == "~":
        return '"$HOME"'
    if repo.startswith("~/"):
        return '"$HOME"/' + shlex.quote(repo[2:])
    ensure(not repo.startswith("-"), "远程仓库路径不能以 - 开头")
    return shlex.quote(repo)


class PlaybackPrompts:
    def __init__(self, output):
        self.output = output
        self.line = bytearray()

    def write(self, data):
        for part in bytes(data).splitlines(keepends=True):
            self.line.extend(part[: 256 - len(self.line)])
            if part.endswith(b"\n"):
                match = re.fullmatch(
                    PLAYBACK_PROMPT.encode()
                    + rb"http://127\.0\.0\.1:([0-9]+)/video\.mp4\s*\n",
                    self.line,
                )
                if match and 0 < int(match[1]) <= 65535:
                    self.output.write(
                        f"{PLAYBACK_PROMPT}http://127.0.0.1:{int(match[1])}/video.mp4\n".encode()
                    )
                    self.output.flush()
                self.line.clear()
        return len(data)


def execute(command, operation):
    if operation in (Operation.Measure, Operation.Android):
        with open(os.devnull, "wb") as sink:
            output = (
                PlaybackPrompts(sys.stderr.buffer)
                if operation == Operation.Android
                else sink
            )
            process.stream(command, 3600, MAX_REPORT, b"", output, True)
        return b""
    if operation == Operation.Fetch:
        return process.capture(command, 120, MAX_REPORT)
    if operation == Operation.Guest:
        return process.capture(command, 60, 8 * 1024 * 1024)
    return process.capture_cleanup(command, 60, 65536)


def invoke(runner, cmd, op, error):
    try:
        return runner(cmd, op)
    except (RuntimeError, OSError, ValueError) as e:
        raise RuntimeError(error) from e


@dataclass
class Plan:
    name: str
    profile: str
    transport: object
    args: list[str]
    mobile: bool

    def label(self):
        t = self.transport
        if not t:
            return "local"
        if isinstance(t, Ssh):
            return f"ssh:{t.host}"
        return (f"ssh:{t.via}+" if t.via else "") + f"qga:{t.domain}"

    def command(self, variables=()):
        return shlex.join(
            [
                *(["env", *variables] if variables else []),
                "scripts/bench",
                "perf",
                *self.args,
            ]
        )

    def preview(self, baseline):
        print(f"[{self.name}] profile={self.profile} transport={self.label()}")
        print(f"  run: {self.command()}")
        t = self.transport
        if isinstance(t, Ssh):
            print(
                f"  fetch: ssh {t.host} cat {remote_path(t.repo)}/outputs/perf/latest/{self.profile}.json"
            )
        elif t:
            print(f"  fetch: qga-file-read {t.domain}:{t.latest(self.profile)}")
        if self.mobile or t:
            print(f"  import: {self.profile}")
        if baseline:
            print(f"  baseline: {self.profile}")

    def collect(self, store, options, runner=execute):
        op = Operation.Android if self.name == "android" else Operation.Measure
        t = self.transport
        if t is None:
            invoke(
                runner,
                [sys.executable, "-B", "-m", "tools.bench", "perf", *self.args],
                op,
                "本地采样失败",
            )
            if self.mobile:
                perf.run_import(
                    store,
                    store.latest_path(self.profile),
                    self.profile,
                    options.baseline,
                )
            elif options.baseline:
                perf.run_baseline(store, self.profile)
            return store.load_latest(self.profile)
        if isinstance(t, Ssh):
            repo = remote_path(t.repo)
            invoke(
                runner,
                ssh(t.host, f"cd {repo} && {self.command(options.remote_env)}"),
                op,
                "SSH 采样失败",
            )
            data = invoke(
                runner,
                ssh(t.host, f"cat {repo}/outputs/perf/latest/{self.profile}.json"),
                Operation.Fetch,
                "SSH 报告读取失败",
            )
        else:
            data = t.collect(runner, self.args, options.remote_env, self.profile)
        try:
            report = decode(perf.Report, json.loads(data))
        except (ValueError, TypeError, OverflowError) as e:
            raise ValueError("解析远程报告失败") from e
        try:
            perf.import_report(store, report, self.profile, options.baseline)
        except (ValueError, OSError, RuntimeError) as e:
            raise RuntimeError("导入远程报告失败") from e
        return store.load_latest(self.profile)


def summary(report):
    scenes = []
    highlights = []
    labels = {
        "package": ("Installer MB", "pkg", "MB"),
        "startup": ("Window ms", "start", "ms"),
        "opening": ("Media to frame ms", "open", "ms"),
    }
    for name, record in perf.ordered_scenes(report):
        scenes.append(name)
        if name in labels:
            key, label, unit = labels[name]
            if (n := metrics.median(perf.values(record, key))) is not None:
                highlights.append(f"{label}={n:.1f}{unit}")
        elif name in ("idle", "1080p", "4k"):
            cpu, mb = (
                metrics.median(perf.values(record, k)) for k in ("CPU %", "Memory MB")
            )
            if None not in (cpu, mb):
                highlights.append(f"{name}={cpu:.1f}%/{mb:.1f}MB")
    return ",".join(scenes), ", ".join(highlights) or "-"


def table(rows):
    header = ["Target", "Profile", "Transport", "Status", "Scenes", "Highlights"]
    widths = [max(map(len, col)) for col in zip(header, *rows)]
    return "\n".join(
        "  ".join(v.ljust(w) for v, w in zip(row, widths)).rstrip()
        for row in [header, ["-" * w for w in widths], *rows]
    )


def run(args):
    store = perf.PerfStore.default_root()
    rows = []
    failed = False
    for item in plans(args):
        check_interrupted()
        if args.dry_run:
            item.preview(args.baseline)
            status, scenes, info = "dry-run", ",".join(args.only) or "all", "planned"
        else:
            try:
                scenes, info = summary(item.collect(store, args))
                status = "ok"
            except (ValueError, RuntimeError, OSError) as e:
                failed = True
                status, scenes, info = "error", "-", str(e)
        rows.append([item.name, item.profile, item.label(), status, scenes, info])
    print("\n" + table(rows))
    ensure(not failed, "部分性能采样失败")
