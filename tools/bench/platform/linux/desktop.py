import json
import os
import re
import shutil
import socket
import subprocess
import sys
import tempfile
import time
from contextlib import AbstractContextManager, suppress
from dataclasses import dataclass
from enum import StrEnum
from pathlib import Path

from ...core.metrics import ProcessIdentity
from .. import Display, check_interrupted, wait_until
from .parse import uint
from .weston import WestonSession

DEFAULT_WINDOW_WIDTH = 1280
DEFAULT_WINDOW_HEIGHT = 800


class DisplayMode(StrEnum):
    Weston = "weston"
    Native = "native"


@dataclass
class WindowInfo:
    id: int | None
    pid: int
    width: int | None
    height: int | None


@dataclass
class WindowPresentedTrace:
    elapsed_us: int
    width: int | None
    height: int | None


@dataclass
class ObservedPlayback:
    width: int
    height: int
    codec: str
    avc: bool
    danmaku_off: bool


class VideoQualityPreset(StrEnum):
    Automatic = "automatic"
    P1080 = "P1080"
    P4k = "P4k"

    def json_value(self):
        return "automatic" if self == self.Automatic else {"fixed": self.value}


@dataclass
class MprisPlayback:
    status: str
    position_s: float


@dataclass
class Progress:
    position_s: float
    at: float

    def verify(self, end):
        elapsed = max(end.at - self.at, 0)
        advanced = end.position_s - self.position_s
        if not (advanced > 0 and elapsed * 0.85 - 1 <= advanced <= elapsed * 1.15 + 1):
            raise RuntimeError(
                f"采样期间播放进度异常（{elapsed:.1f} 秒内前进 {advanced:.1f} 秒）"
            )


def run(cmd, env=None, context=None, failure=None):
    try:
        result = subprocess.run(
            cmd, env=env, stdin=subprocess.DEVNULL, check=False, capture_output=True
        )
    except OSError as e:
        if context:
            raise OSError(context) from e
        raise
    if not result.returncode:
        return result.stdout.decode(errors="replace").strip()
    if failure:
        raise RuntimeError(
            f"{failure}：{result.stderr.decode(errors='replace').strip()}"
        )


@dataclass
class DesktopSession(AbstractContextManager):
    runtime_dir: Path
    wayland_display: str | None
    niri_socket: Path | None
    x11_display: str | None
    xauthority: Path | None
    dbus_address: str | None
    weston: WestonSession | None = None
    weston_gl: bool = False

    @classmethod
    def start(cls, mode=DisplayMode.Weston):
        runtime = os.getenv("XDG_RUNTIME_DIR")
        root = (
            Path(runtime)
            if runtime and Path(runtime).is_dir()
            else Path(f"/run/user/{os.geteuid()}")
        )
        bus = root / "bus"
        dbus = os.getenv("DBUS_SESSION_BUS_ADDRESS") or (
            f"unix:path={bus}" if bus.exists() else None
        )
        if mode == DisplayMode.Weston:
            gl = True
            try:
                weston = WestonSession.start_gl(
                    DEFAULT_WINDOW_WIDTH, DEFAULT_WINDOW_HEIGHT
                )
            except (OSError, RuntimeError) as e:
                print(
                    f"weston --use-gl 启动失败（{e}），回退到 --use-pixman",
                    file=sys.stderr,
                )
                gl = False
                weston = WestonSession.start(
                    DEFAULT_WINDOW_WIDTH, DEFAULT_WINDOW_HEIGHT
                )
            return cls(
                root, str(weston.socket_path()), None, None, None, dbus, weston, gl
            )
        sock = os.getenv("NIRI_SOCKET")
        niri = Path(sock) if sock and Path(sock).exists() else find_niri_socket(root)
        wayland = next(
            (
                v
                for v in (
                    os.getenv("WAYLAND_DISPLAY"),
                    wayland_from_niri_socket(niri) if niri else None,
                )
                if v and (root / v).exists()
            ),
            None,
        ) or find_wayland_socket(root)
        x11 = os.getenv("DISPLAY") or (
            ":0" if Path("/tmp/.X11-unix/X0").exists() else None
        )
        auth = next(
            (
                Path(v)
                for v in (
                    os.getenv("XAUTHORITY"),
                    Path(os.environ["HOME"]) / ".Xauthority"
                    if "HOME" in os.environ
                    else None,
                )
                if v and Path(v).is_file()
            ),
            None,
        )
        if not wayland and not x11:
            raise RuntimeError(
                "未检测到可用的 Linux 图形会话（Wayland/X11），请使用默认 --display weston"
            )
        return cls(root, wayland, niri, x11, auth, dbus)

    def close(self):
        if self.weston:
            self.weston.close()

    def __exit__(self, *args):
        self.close()

    def is_weston(self):
        return self.weston is not None

    def display_server(self):
        if self.weston:
            return "weston-headless-gl" if self.weston_gl else "weston-headless-pixman"
        return "wayland" if self.wayland_display else "x11"

    def window_mode(self):
        if self.weston:
            return "weston-gl" if self.weston_gl else "weston-pixman"
        return "wayland-niri" if self.niri_socket else self.display_server()

    def apply_env(self, env=None):
        if env is None:
            env = os.environ.copy()
        for key, value in {
            "XDG_RUNTIME_DIR": self.runtime_dir,
            "WAYLAND_DISPLAY": self.wayland_display,
            "DISPLAY": self.x11_display,
            "XAUTHORITY": self.xauthority,
            "NIRI_SOCKET": self.niri_socket,
        }.items():
            if value is None:
                env.pop(key, None)
            else:
                env[key] = str(value)
        if self.dbus_address:
            env["DBUS_SESSION_BUS_ADDRESS"] = self.dbus_address
        return env

    def primary_display(self):
        if self.weston:
            return self.weston.display()
        if self.niri_socket:
            with suppress(OSError, RuntimeError):
                return parse_niri_primary_display(
                    niri_request(self.niri_socket, '"Outputs"\n')
                )

    def ensure_alive(self):
        if self.weston:
            self.weston.ensure_alive()

    def find_window(self, members):
        if not members or self.weston:
            return None
        if self.niri_socket:
            return parse_niri_window(
                niri_request(self.niri_socket, '"Windows"\n'), members
            )
        return (
            hyprland_window(members)
            or sway_window(members)
            or (x11_window(self, members) if self.x11_display else None)
        )

    def align_native_window(self, window, width, height):
        target = [ProcessIdentity(window.pid, 0)]

        def wid(name):
            if window.id is None:
                raise RuntimeError(f"{name} 窗口缺少 ID，无法调整尺寸")
            return str(window.id)

        def resize(cmd, env=None):
            msg = f"{cmd[0]} 调整窗口尺寸失败"
            run(cmd, env, "执行 " + msg, msg)

        if self.niri_socket:
            ident = wid("Niri")
            for action, args in (
                ("move-window-to-floating", []),
                ("set-window-width", [str(width)]),
                ("set-window-height", [str(height)]),
            ):
                niri_action(self.niri_socket, [action, "--id", ident, *args])
            return wait_window_size(width, height, lambda: self.find_window(target))
        if "HYPRLAND_INSTANCE_SIGNATURE" in os.environ:
            selector = f"pid:{window.pid}"
            with suppress(OSError):
                run(["hyprctl", "dispatch", "setfloating", selector])
            resize(
                [
                    "hyprctl",
                    "dispatch",
                    "resizewindowpixel",
                    f"exact {width} {height},{selector}",
                ]
            )
            return wait_window_size(width, height, lambda: hyprland_window(target))
        if "SWAYSOCK" in os.environ:
            resize(
                [
                    "swaymsg",
                    f"[con_id={wid('Sway')}] floating enable, resize set {width} {height}",
                ]
            )
            return wait_window_size(width, height, lambda: sway_window(target))
        if self.x11_display:
            resize(
                [
                    "xdotool",
                    "windowsize",
                    "--sync",
                    wid("X11"),
                    str(width),
                    str(height),
                ],
                self.apply_env(),
            )
            return wait_window_size(width, height, lambda: x11_window(self, target))
        if (window.width, window.height) != (width, height):
            raise RuntimeError(
                f"当前桌面环境无法确认窗口尺寸为 {width}×{height}（实际 {actual_size(window)}）"
            )
        return window

    def mpris_owner_pid(self):
        text = run(
            [
                "busctl",
                "--user",
                "call",
                "org.freedesktop.DBus",
                "/org/freedesktop/DBus",
                "org.freedesktop.DBus",
                "GetConnectionUnixProcessID",
                "s",
                "org.mpris.MediaPlayer2.giligili",
            ],
            self.apply_env(),
            "执行 busctl 查询 MPRIS 所有者失败",
        )
        return uint(parse_busctl_u32(text or ""), 31)

    def mpris_property(self, key):
        return run(
            [
                "busctl",
                "--user",
                "get-property",
                "org.mpris.MediaPlayer2.giligili",
                "/org/mpris/MediaPlayer2",
                "org.mpris.MediaPlayer2.Player",
                key,
            ],
            self.apply_env(),
            f"读取 MPRIS 属性 {key} 失败",
        )

    def mpris_playback(self, members):
        if self.mpris_owner_pid() not in {m.pid for m in members}:
            return None
        status = parse_busctl_string(self.mpris_property("PlaybackStatus") or "")
        if status is not None:
            return MprisPlayback(
                status,
                (parse_busctl_i64(self.mpris_property("Position") or "") or 0) / 1e6,
            )


class IsolatedProfile(AbstractContextManager):
    @classmethod
    def create(cls, quality, accounts_dir, window_size):
        profile = cls()
        try:
            profile.tmp = tempfile.TemporaryDirectory()
        except OSError as e:
            raise OSError("创建隔离测试配置目录失败") from e
        try:
            profile.setup(quality, accounts_dir, window_size)
        except BaseException:
            profile.close()
            raise
        return profile

    def setup(self, quality, accounts_dir, size):
        self.root = Path(self.tmp.name)
        self.env = {"HOME": str(self.root)}
        for name in ("config", "data", "cache", "state"):
            path = self.root / name
            path.mkdir()
            self.env[f"XDG_{name.upper()}_HOME"] = str(path)
        config = self.root / "config/giligili"
        data = self.root / "data/giligili"
        config.mkdir()
        data.mkdir()
        (config / "settings.json").write_text(
            json.dumps(benchmark_settings(quality), sort_keys=True, indent=2)
        )
        window = {
            "bounds": {
                "origin": {"x": 0.0, "y": 0.0},
                "size": {"width": float(size[0]), "height": float(size[1])},
            },
            "maximized": False,
        }
        (config / "window.json").write_text(
            json.dumps(window, sort_keys=True, separators=(",", ":"))
        )
        if accounts_dir is not None:
            db = Path(accounts_dir) / "accounts.sqlite3"
            if not db.is_file():
                raise ValueError(
                    f"未找到登录账号数据库 {db}，请先在 GiliGili 登录账号或通过 --accounts-from 指定目录"
                )
            try:
                shutil.copy(db, data)
            except OSError as e:
                raise OSError(f"复制 {db}") from e
            for suffix in ("-wal", "-shm"):
                extra = db.with_name(db.name + suffix)
                if extra.is_file():
                    with suppress(OSError):
                        shutil.copy(extra, data)

    def apply_env(self, env=None):
        if env is None:
            env = os.environ.copy()
        env.update(self.env)
        return env

    def trace_path(self):
        return self.root / "stderr.log"

    def close(self):
        self.tmp.cleanup()

    def __exit__(self, *args):
        self.close()


def benchmark_settings(quality):
    return {
        "auto_check_updates": False,
        "watch_sync_enabled": False,
        "media": {
            "video_quality": VideoQualityPreset(quality).json_value(),
            "codecs": ["Avc", "Hevc", "Av1"],
            "hardware": "auto",
            "hdr": "off",
            "interpolation": {
                "enabled": False,
                "engine": "auto",
                "quality": "adaptive",
            },
            "volume": {"balance": False, "level": 1, "limit": 100},
            "system_media": {
                "enabled": True,
                "hide_metadata": False,
                "track_buttons": "episodes",
                "pause_on_disconnect": False,
            },
        },
        "danmaku": {"enabled": False},
    }


def default_accounts_dir():
    base = os.getenv("XDG_DATA_HOME")
    if not base and "HOME" not in os.environ:
        return None
    path = (
        Path(base) if base else Path(os.environ["HOME"]) / ".local/share"
    ) / "giligili"
    if (path / "accounts.sqlite3").is_file():
        return path


def resolve_accounts_dir(explicit=None):
    if explicit is None:
        return default_accounts_dir()
    db = Path(explicit) / "accounts.sqlite3"
    if not db.is_file():
        raise ValueError(f"未找到指定的账号数据库 {db}")
    return db.parent


def tokens(line):
    return dict(t.split("=", 1) for t in line.split() if "=" in t)


def parse_window_presented(trace):
    for line in trace.splitlines():
        if (
            line.startswith("giligili.startup ")
            and "stage=WindowPresented" in line.split()
        ):
            data = tokens(line)
            if (us := uint(data.get("elapsed_us"))) is not None:
                return WindowPresentedTrace(
                    us, uint(data.get("width"), 32), uint(data.get("height"), 32)
                )


def parse_playback_trace(trace):
    for line in reversed(trace.splitlines()):
        if not line.startswith("giligili.playback "):
            continue
        data = tokens(line)
        w, _, h = data.get("resolution", "").partition("x")
        codec = data.get("codec")
        if (
            uint(w, 32) is not None
            and uint(h, 32) is not None
            and codec is not None
            and data.get("danmaku") in ("on", "off")
        ):
            return ObservedPlayback(
                int(w),
                int(h),
                codec,
                codec.upper() in ("H264", "H.264", "AVC", "AVC1"),
                data["danmaku"] == "off",
            )


def has_wayland_first_commit(trace):
    attached = False
    for line in trace.splitlines():
        if re.search("wl_surface[#@]", line):
            if ".attach(" in line and ".attach(nil" not in line:
                attached = True
            elif attached and ".commit()" in line:
                return True
    return False


def find_niri_socket(root):
    return min(root.glob("niri.*.sock"), default=None)


def wayland_from_niri_socket(path):
    if match := re.fullmatch(r"niri\.(.+)\.[^.]*\.sock", Path(path).name):
        return match[1]


def find_wayland_socket(root):
    return min(
        (
            p.name
            for p in root.glob("wayland-*")
            if not p.name.endswith(".lock") and "agent" not in p.name
        ),
        default=None,
    )


def niri_request(sock, payload):
    with socket.socket(socket.AF_UNIX) as stream:
        try:
            stream.connect(str(sock))
        except OSError as e:
            raise OSError(f"连接 Niri socket {sock}") from e
        stream.settimeout(2)
        stream.sendall(payload.encode())
        with stream.makefile(encoding="utf8") as reader:
            line = reader.readline()
        if not line.strip():
            raise RuntimeError("Niri IPC 返回空响应")
        return line


def parse_niri_window(response, members):
    with suppress(ValueError, TypeError, KeyError, AttributeError):
        windows = json.loads(response)["Ok"]["Windows"]
        found = None
        for w in windows:
            size = (w.get("layout") or {}).get("window_size")
            if type(w["id"]) is not int or uint(w["id"]) is None:
                return None
            if size is not None and (
                len(size) != 2
                or any(type(i) is not int or uint(i, 32) is None for i in size)
            ):
                return None
            if found is None and any(m.pid == w.get("pid") for m in members):
                found = WindowInfo(w["id"], w["pid"], *(size or [None, None]))
        return found


def parse_niri_primary_display(response):
    with suppress(ValueError, TypeError, KeyError, AttributeError, OverflowError):
        outputs = json.loads(response)["Ok"]["Outputs"]
        chosen = None
        for key in sorted(outputs):
            output = outputs[key]
            logical = output["logical"]
            w, h = logical["width"], logical["height"]
            if type(w) is not int or type(h) is not int or min(w, h) < 0:
                return None
            scale = float(logical.get("scale", 1))
            idx = uint(output.get("current_mode"))
            modes = output.get("modes") or []
            mode = modes[idx] if idx is not None and idx < len(modes) else {}
            rate = uint(mode.get("refresh_rate"))
            display = Display(
                mode.get("width", int(w * scale + 0.5)),
                mode.get("height", int(h * scale + 0.5)),
                w,
                h,
                scale,
                rate / 1000 if rate is not None else None,
            )
            if logical.get("x") == logical.get("y") == 0:
                return display
            chosen = chosen or display
        return chosen


def hyprland_window(members):
    if "HYPRLAND_INSTANCE_SIGNATURE" in os.environ and (
        text := run(["hyprctl", "clients", "-j"])
    ):
        for client in json.loads(text):
            if client.get("mapped") is True and any(
                m.pid == client.get("pid") for m in members
            ):
                w, h = ((client.get("size") or []) + [None, None])[:2]
                return WindowInfo(None, client["pid"], uint(w, 32), uint(h, 32))


def sway_window(members):
    if "SWAYSOCK" in os.environ and (text := run(["swaymsg", "-t", "get_tree"])):
        return find_sway_node(json.loads(text), members)


def find_sway_node(node, members):
    if node.get("visible") is True and any(m.pid == node.get("pid") for m in members):
        rect = node.get("rect") or {}
        return WindowInfo(
            uint(node.get("id")),
            node["pid"],
            uint(rect.get("width"), 32),
            uint(rect.get("height"), 32),
        )
    for key in ("nodes", "floating_nodes"):
        for child in node.get(key, []):
            if found := find_sway_node(child, members):
                return found


def x11_window(session, members):
    for member in members:
        with suppress(OSError):
            text = run(
                ["xdotool", "search", "--onlyvisible", "--pid", str(member.pid)],
                session.apply_env(),
            )
            if text and (wid := uint(text.splitlines()[0].strip())) is not None:
                geometry = None
                with suppress(OSError):
                    geometry = run(
                        ["xdotool", "getwindowgeometry", "--shell", str(wid)],
                        session.apply_env(),
                    )
                return WindowInfo(wid, member.pid, *parse_x11_geometry(geometry or ""))


def parse_x11_geometry(output):
    data = dict(line.split("=", 1) for line in output.splitlines() if "=" in line)
    return tuple(uint(data.get(k, "").strip(), 32) for k in ("WIDTH", "HEIGHT"))


def niri_action(sock, args):
    run(
        ["niri", "msg", "action", *args],
        dict(os.environ, NIRI_SOCKET=str(sock)),
        "执行 niri msg action 失败",
        f"niri msg action {json.dumps(args)} 失败",
    )


def actual_size(window):
    return "×".join(
        "None" if n is None else f"Some({n})" for n in (window.width, window.height)
    )


def wait_window_size(width, height, query):
    deadline = time.monotonic() + 3
    last = None
    while time.monotonic() < deadline:
        check_interrupted()
        with suppress(OSError, RuntimeError, ValueError):
            if current := query():
                if (current.width, current.height) == (width, height):
                    return current
                last = current
        wait_until(time.monotonic() + 0.025)
    if last:
        raise RuntimeError(
            f"窗口尺寸未对齐到 {width}×{height}（实际 {actual_size(last)}）"
        )
    raise RuntimeError("调整窗口尺寸后未检测到目标窗口")


def parse_busctl_u32(output):
    if output.strip().startswith("u "):
        return uint(output.strip()[2:].strip(), 32)


def parse_busctl_i64(output):
    if output.strip().startswith("x "):
        v = output.strip()[2:].strip()
        if re.fullmatch(r"[-+]?[0-9]{1,19}", v) and -(2**63) <= int(v) < 2**63:
            return int(v)


def parse_busctl_string(output):
    if output.strip().startswith("s "):
        rest = output.strip()[2:].strip()
        with suppress(ValueError):
            value = json.loads(rest)
            if isinstance(value, str):
                return value
        return rest.strip('"')


def detect_binary_version(binary):
    if Path(binary).resolve() == Path("/usr/bin/giligili"):
        with suppress(OSError, IndexError):
            return (
                (run(["pacman", "-Q", "giligili-bin"]) or "").split()[1].split("-")[0]
            )
    raise RuntimeError("无法自动识别版本，请通过 --version-label 指定版本号")
