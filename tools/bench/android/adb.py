import copy
import os
import re
import time
from collections import Counter
from dataclasses import dataclass
from pathlib import Path

from ..core import process
from ..report import ensure
from . import parse

PACKAGE = "io.github.giligili"
ACTIVITY = PACKAGE + "/com.longbridge.nsh.MainActivity"
BILIBILI_PACKAGE = "tv.danmaku.bili"
PILIPLUS_PACKAGE = "com.example.piliplus"
MAX_OUTPUT = 4 * 1024 * 1024
FOCUS = ["shell", "dumpsys window | grep -F mCurrentFocus="]
DUMP = ["exec-out", "uiautomator", "dump", "/dev/tty"]
VIEW = "android.intent.action.VIEW"


@dataclass
class Target:
    serial: str | None = None
    ace3: bool = False
    adb_port: int | None = None


@dataclass
class AndroidApp:
    package: str
    version: str
    uid: int
    launcher_activity: str
    view_activity: str | None
    apk_bytes: int | None


def valid_package(package):
    return "." in package and bool(re.fullmatch(r"[A-Za-z0-9._]{1,128}", package))


def valid_component(component):
    pkg, _, cls = component.partition("/")
    return valid_package(pkg) and bool(re.fullmatch(r"[A-Za-z0-9._$]{1,192}", cls))


def valid_serial(s):
    return bool(re.fullmatch("emulator-[0-9]+", s or ""))


def allowed_url(url):
    if not url.startswith("https://") or len(url) > 2048:
        return False
    host, _, path = url[8:].partition("/")
    return host.lower() in {
        "bilibili.com",
        "www.bilibili.com",
        "m.bilibili.com",
        "t.bilibili.com",
        "space.bilibili.com",
        "live.bilibili.com",
        "b23.tv",
        "bili22.cn",
        "bili23.cn",
        "bili33.cn",
        "bili2233.cn",
    } and bool(re.fullmatch(r"[a-zA-Z0-9._~/%-]*", path))


def allowed_showcase_url(url):
    return allowed_url(url) or bool(
        re.fullmatch(r"bilibili://video/[Bb][Vv][A-Za-z0-9]{10}", url)
    )


def check_package(package):
    ensure(valid_package(package), f"无效的 Android 包名：{package}")


READABLE = {
    ("shell", "getprop", "ro.build.version.sdk"),
    ("shell", "wm", "size"),
    ("shell", "getconf", "CLK_TCK"),
    ("shell", "getconf", "_NPROCESSORS_ONLN"),
    ("shell", "pidof", PACKAGE),
    ("shell", "cat", "/proc/uptime"),
    ("shell", "dumpsys", "gfxinfo", PACKAGE, "framestats"),
    ("shell", "dumpsys", "package", PACKAGE),
    ("shell", "dumpsys", "meminfo", PACKAGE),
    ("shell", "dumpsys", "meminfo", "--local", PACKAGE),
    ("shell", "dumpsys", "SurfaceFlinger", "--latency"),
    ("shell", "dumpsys", "activity", "activities", PACKAGE),
    *(
        ("shell", "dumpsys", s)
        for s in ("power", "display", "cpuinfo", "thermalservice")
    ),
}


def permitted(args):
    if list(args) in (
        FOCUS,
        DUMP,
        ["shell", "wm", "size"],
        ["shell", "dumpsys", "gfxinfo", PACKAGE, "reset"],
    ):
        return True
    match args:
        case ["shell", "input", "keyevent", *keys]:
            return 1 <= len(keys) <= 30 and set(keys) <= {
                "3",
                "4",
                "21",
                "126",
                "127",
                "224",
            }
        case ["shell", "input", "tap", x, y]:
            coords = (x, y)
        case ["shell", "input", "swipe", x, y, a, b, ms]:
            if not re.fullmatch("[0-9]+", ms) or not 50 <= int(ms) <= 5000:
                return False
            coords = (x, y, a, b)
        case ["shell", line]:
            return bool(
                re.fullmatch(
                    r"read now idle < /proc/uptime && echo \$now && cat /proc/[0-9]+/stat",
                    line,
                )
            )
        case _:
            return False
    return all(re.fullmatch("[0-9]+", s) and int(s) <= 16384 for s in coords)


class Device:
    def __init__(self, target):
        self.serial = target.serial
        ensure(
            (target.ace3 and self.serial is None)
            or (not target.ace3 and valid_serial(self.serial)),
            "必须指定 --serial emulator-数字 或 --ace3",
        )
        self.port = (
            target.adb_port
            if target.adb_port is not None
            else parse.uint(
                os.getenv("GILIGILI_ADB_PORT", "5037" if target.ace3 else "5097"), 16
            )
        )
        ensure(type(self.port) is int and 0 < self.port <= 65535, "无效的 ADB 端口")
        adb = Path("outputs/mobile/toolchains/sdk/platform-tools/adb")
        self.adb = adb if adb.is_file() else "adb"
        self.env = os.environ.copy()
        self.env.pop("ADB_SERVER_SOCKET", None)
        if self.serial:
            runtime = Path("outputs/mobile/runtime").absolute()
            self.env.update(
                HOME=str(runtime / "home"), ANDROID_USER_HOME=str(runtime / "android")
            )
        self.resolved_serial = self.label = None
        self.resolved = False
        self.cleanup = False
        self.calls = self.elapsed = 0
        self.failures = Counter()

    @classmethod
    def new(cls, target):
        return cls(target)

    def base_command(self):
        return [str(self.adb), "-P", str(self.port)]

    def command(self):
        serial = self.serial or self.resolved_serial
        return self.base_command() + (["-s", serial] if serial else ["-d"])

    def resolve_ace3_serial(self):
        if self.serial or self.resolved:
            return self.resolved_serial
        try:
            if (
                process.capture(
                    self.base_command() + ["-d", "get-state"], 3, 1024, env=self.env
                ).strip()
                == b"device"
            ):
                self.resolved = True
                return None
        except (OSError, RuntimeError):
            pass
        try:
            lines = (
                process.capture(
                    self.base_command() + ["devices", "-l"], 5, 65536, env=self.env
                )
                .decode(errors="replace")
                .splitlines()
            )
        except (OSError, RuntimeError):
            return None
        found = [
            f[0]
            for line in lines
            if len(f := line.split()) > 2
            and f[1] == "device"
            and "model:PJE110" in f[2:]
        ]
        if len(found) == 1:
            self.resolved = True
            self.resolved_serial = found[0]
        return self.resolved_serial

    def clone_transport(self):
        d = copy.copy(self)
        d.cleanup = False
        d.calls = d.elapsed = 0
        d.failures = Counter()
        return d

    def cleanup_mode(self):
        self.cleanup = True

    def collector(self):
        return {
            "adb_calls": self.calls,
            "adb_command_seconds": self.elapsed,
            "failures": dict(self.failures),
            "output_limit_bytes": MAX_OUTPUT,
        }

    def execute(self, args):
        start = time.monotonic()
        capture = (
            process.capture_cleanup
            if self.cleanup or list(args[:2]) == ["reverse", "--remove"]
            else process.capture
        )
        try:
            return capture(
                [*self.command(), *args], 15, MAX_OUTPUT, env=self.env
            ).decode(errors="replace")
        except (OSError, RuntimeError) as e:
            key = str(e)
            status = (
                key
                if key in ("output_limit", "timeout", "interrupted")
                else "denied_or_unavailable"
                if key == "nonzero"
                else "command_failed"
            )
            self.failures[status] += 1
            raise RuntimeError(f"ADB 调用失败 ({status})") from None
        finally:
            self.calls += 1
            self.elapsed += time.monotonic() - start

    def capture(self, args):
        ensure(permitted(args), "拒绝未列入许可范围的设备操作")
        return self.execute(args)

    def optional(self, args):
        try:
            return self.execute(args)
        except RuntimeError:
            return ""

    def read(self, args):
        return self.optional(args) if tuple(args) in READABLE else ""

    def verify(self):
        if not self.serial:
            self.resolve_ace3_serial()
        ensure(self.execute(["get-state"]).strip() == "device", "Android 设备未就绪")
        if self.serial:
            lines = [
                s.strip() for s in self.execute(["emu", "avd", "name"]).splitlines()
            ]
            ensure(
                lines
                and lines[0] in ("GiliGiliPhone", "GiliGiliTablet", "GiliGiliTV")
                and all(s in ("", "OK") for s in lines[1:]),
                "非 GiliGili 模拟器",
            )
            label = lines[0]
        else:
            label = self.execute(["shell", "getprop", "ro.product.model"]).strip()
            ensure(label == "PJE110", "非指定测试设备")
        ensure(self.label in (None, label), "测试期间设备发生变化")
        self.label = label
        return label

    def pid(self):
        return parse.uint(self.read(["shell", "pidof", PACKAGE]).strip(), 32) or None

    def tick_hz(self):
        return parse.uint(self.read(["shell", "getconf", "CLK_TCK"]).strip()) or None

    def process(self, pid):
        return parse.parse_proc(
            self.optional(["shell", "cat", f"/proc/{int(pid)}/stat"])
        )

    def top(self, pid):
        return parse.top(
            self.optional(["shell", "top", "-b", "-n", "1", "-p", str(int(pid))]), pid
        )

    def state(self, exists):
        return parse.state(
            self.read(["shell", "dumpsys", "power"]),
            self.read(["shell", "dumpsys", "activity", "activities", PACKAGE]),
            exists,
        )

    def refresh(self):
        sf = self.read(["shell", "dumpsys", "SurfaceFlinger", "--latency"])
        refresh = parse.parse_refresh(sf, "")
        return (
            refresh
            if refresh["hz"]
            else parse.parse_refresh(sf, self.read(["shell", "dumpsys", "display"]))
        )

    def thermal(self):
        return parse.parse_thermal(self.read(["shell", "dumpsys", "thermalservice"]))

    def wake_screen(self):
        self.capture(["shell", "input", "keyevent", "224"])

    def resolve_app(self, package):
        check_package(package)
        self.verify()
        dump = self.execute(["shell", "dumpsys", "package", package])
        version = parse.parse_any_version(dump)
        uid = parse.parse_app_uid(dump)
        ensure(version, f"未在设备上找到已安装应用 {package}")
        ensure(uid is not None, f"无法读取 {package} 的应用 UID")
        cmd = ["shell", "cmd", "package", "resolve-activity", "--brief"]
        launcher = parse.parse_resolved_component(self.execute([*cmd, package]))
        ensure(launcher, f"无法解析 {package} 的启动 Activity")
        url = (
            "https://www.bilibili.com/video/"
            if package == PACKAGE
            else "bilibili://video/"
        ) + "BV1GJ411x7h7"
        view = parse.parse_resolved_component(
            self.optional([*cmd, "-a", VIEW, "-d", url, package])
        )
        try:
            size = (
                parse.uint(
                    self.shell_script(
                        f"""total=0; for f in $(pm path {package} | sed 's/^package://'); do s=$(stat -c %s "$f" 2>/dev/null || echo 0); total=$((total + s)); done; echo $total""",
                        15,
                    ).strip()
                )
                or None
            )
        except (OSError, RuntimeError):
            size = None
        return AndroidApp(package, version, uid, launcher, view, size)

    def app_pids(self, package):
        check_package(package)
        return parse.parse_package_pids(
            self.execute(["shell", "ps", "-A", "-o", "PID,NAME"]), package
        )

    def stop_app(self, package):
        check_package(package)
        self.verify()
        self.execute(["shell", "am", "force-stop", package])
        deadline = time.monotonic() + 4
        while self.app_pids(package):
            ensure(time.monotonic() < deadline, f"未能完全停止 {package}")
            process.sleep(0.15)

    def start_app(self, component):
        ensure(valid_component(component), f"无效的 Activity：{component}")
        self.verify()
        return parse.start(
            self.execute(["shell", "am", "start", "-W", "-n", component])
        )

    def start_app_view(self, component, url):
        ensure(valid_component(component), f"无效的 Activity：{component}")
        ensure(allowed_showcase_url(url), "拒绝非许可播放地址")
        self.verify()
        self.execute(
            ["shell", "am", "start", "-W", "-n", component, "-a", VIEW, "-d", url]
        )

    def sample_app_tree(self, package):
        check_package(package)
        script = f"""echo __UPTIME__; cat /proc/uptime; echo __POWER__; dumpsys power | grep -E 'mWakefulness=|Display Power:'; echo __FOCUS__; dumpsys window | grep -F mCurrentFocus=; for p in $(ps -A -o PID,NAME | awk -v pkg='{package}' '$2 == pkg || index($2, pkg ":") == 1 {{print $1}}'); do echo "__PROC__ $p"; cat "/proc/$p/stat" 2>/dev/null; echo "__MEM__ $p"; dumpsys meminfo --local "$p" 2>/dev/null; done"""
        return parse.parse_tree_snapshot(self.shell_script(script, 15))

    def reset_app_gfxinfo(self, package):
        check_package(package)
        self.verify()
        self.execute(["shell", "dumpsys", "gfxinfo", package, "reset"])

    def app_gfxinfo(self, package):
        check_package(package)
        return self.execute(["shell", "dumpsys", "gfxinfo", package, "framestats"])

    def app_media_active(self, package, uid):
        check_package(package)
        return parse.parse_media_session_playing(
            self.optional(["shell", "dumpsys", "media_session"]), package
        ) or parse.parse_audio_playing(
            self.optional(["shell", "dumpsys", "audio"]), uid
        )

    def app_codec_metrics(self, uid):
        return parse.parse_codec_metrics(
            self.execute(["shell", "dumpsys", "media.metrics"]), uid
        )

    def device_hardware(self):
        script = """echo brand=$(getprop ro.product.brand); echo model=$(getprop ro.product.model); echo soc=$(getprop ro.soc.model); echo release=$(getprop ro.build.version.release); echo sdk=$(getprop ro.build.version.sdk); awk '/^MemTotal:/ {print "mem_kib="$2}' /proc/meminfo"""
        return parse.parse_device_hardware(self.shell_script(script, 10))

    def start(self, recreate=False):
        self.verify()
        return parse.start(
            self.execute(
                ["shell", "am", "start", "-W", "-n", ACTIVITY]
                + (["-f", "0x10008000"] if recreate else [])
            )
        )

    def start_url(self, url):
        ensure(allowed_url(url), "拒绝非许可播放地址")
        self.start_app_view(ACTIVITY, url)

    def stop(self):
        self.verify()
        self.execute(["shell", "am", "force-stop", PACKAGE])
        ensure(self.pid() is None, "未能停止测试应用")

    def reverse(self, port, run):
        ensure(1024 <= port <= 65535, "无效的反向代理端口")
        self.verify()
        spec = f"tcp:{port}"
        self.execute(["reverse", spec, spec])
        try:
            return run()
        finally:
            self.execute(["reverse", "--remove", spec])

    def logs(self, pid):
        return self.optional(
            [
                "logcat",
                "-d",
                "-b",
                "main",
                "-v",
                "epoch",
                "--pid",
                str(int(pid)),
                "-t",
                "500",
                "GiliGiliMedia:I",
                "nsh:I",
                "*:S",
            ]
        )

    def launch_log(self, pid):
        return self.optional(
            [
                "logcat",
                "-d",
                "-b",
                "main",
                "-v",
                "raw",
                "--pid",
                str(int(pid)),
                "-t",
                "2000",
                "GiliGiliLaunch:I",
                "*:S",
            ]
        )

    def push(self, local, remote):
        ensure(
            remote.startswith("/data/local/tmp/") and ".." not in Path(remote).parts,
            "仅允许写入 /data/local/tmp/",
        )
        self.verify()
        process.capture(
            [*self.command(), "push", local, remote], 60, MAX_OUTPUT, env=self.env
        )

    def pull(self, remote, local):
        ensure(
            remote.startswith("/data/local/tmp/") and ".." not in Path(remote).parts,
            "仅允许从 /data/local/tmp/ 拉取",
        )
        self.verify()
        process.capture(
            [*self.command(), "pull", remote, local], 60, MAX_OUTPUT, env=self.env
        )

    def shell_script(self, script, timeout):
        self.verify()
        capture = process.capture_cleanup if self.cleanup else process.capture
        return capture(
            [*self.command(), "shell", script], timeout, MAX_OUTPUT, env=self.env
        ).decode(errors="replace")

    def is_ace3(self):
        return self.serial is None
