import hashlib
import json
import math
import platform
import re
import subprocess
import time
from dataclasses import dataclass, field, fields, is_dataclass
from datetime import UTC, datetime
from enum import StrEnum
from pathlib import Path


class TargetName(StrEnum):
    Giligili = "giligili"
    Bilibili = "bilibili"
    Chrome = "chrome"
    Safari = "safari"
    Piliplus = "piliplus"
    Custom = "custom"


class TargetKind(StrEnum):
    Bundle = "bundle"
    Executable = "executable"


class DanmakuState(StrEnum):
    Off = "false"
    Reduced = "mixed"
    On = "true"


@dataclass
class AppTarget:
    name: TargetName
    path: Path
    executable: Path
    bundle_id: str | None = None
    version: str | None = None
    build: str | None = None
    architectures: list[str] = field(default_factory=list)
    kind: TargetKind = TargetKind.Executable

    @classmethod
    def from_executable(cls, name, executable, bundle_id=None):
        arch = platform.machine().lower()
        arch = {
            "amd64": "x86_64",
            "arm64": "aarch64",
            "i386": "x86",
            "i686": "x86",
        }.get(arch, arch)
        return cls(
            TargetName(name),
            Path(executable),
            Path(executable),
            bundle_id,
            architectures=[arch],
        )


def json_value(value):
    if is_dataclass(value):
        return {
            f.name: json_value(getattr(value, f.name))
            for f in fields(value)
            if not (f.metadata.get("omit_empty") and not getattr(value, f.name))
            and not (f.metadata.get("omit_none") and getattr(value, f.name) is None)
        }
    if isinstance(value, Path):
        return str(value)
    if isinstance(value, dict):
        return {k: json_value(v) for k, v in value.items()}
    if isinstance(value, (list, tuple)):
        return [json_value(v) for v in value]
    return value


def path_override(value):
    name, sep, path = value.partition("=")
    if not sep:
        raise ValueError("expected NAME=PATH")
    if not path.strip():
        raise ValueError("override path cannot be empty")
    if name not in list(TargetName):
        raise ValueError(f"invalid variant: {name}")
    return TargetName(name), Path(path)


WEB_ORIGIN = "https://www.bilibili.com"


@dataclass
class Video:
    bvid: str
    part: int | None = None

    def __post_init__(self):
        if self.part is not None and (
            type(self.part) is not int or not 1 <= self.part < 2**32
        ):
            raise ValueError("invalid part")

    @classmethod
    def from_bvid(cls, value):
        if not re.fullmatch(r"[Bb][Vv][a-zA-Z0-9]{10}", value):
            raise ValueError("invalid Bilibili BV ID")
        return cls("BV" + value[2:])

    def part_number(self):
        return self.part or 1

    def web_url(self):
        return self.url(WEB_ORIGIN)

    def native_url(self):
        return self.url("bilibili:/")

    def url(self, origin):
        return f"{origin}/video/{self.bvid}" + (f"?p={self.part}" if self.part else "")


def package_mb(package):
    from .metrics import megabytes

    path = Path(package)
    try:
        size = path.stat().st_size
    except OSError as e:
        raise OSError(f"读取 {package}") from e
    if not path.is_file():
        raise ValueError("安装包必须是文件")
    if not size:
        raise ValueError("安装包不能为空")
    return megabytes(size)


def validate_profile(name):
    trimmed = name.strip()
    if not trimmed:
        raise ValueError("配置档名称不能为空")
    if (
        trimmed.startswith(".")
        or ".." in trimmed
        or not re.fullmatch(r"[A-Za-z0-9_.-]+", trimmed)
    ):
        raise ValueError(f"无效的配置档名称：{name}")
    return trimmed


def cli_profile(value):
    try:
        if len(value) <= 64 and validate_profile(value) == value:
            return value
    except ValueError:
        pass
    raise ValueError("invalid_profile_name")


def nonnegative(value):
    try:
        s = float(value)
        if (
            str(value).strip() == str(value)
            and "_" not in str(value)
            and str(value).isascii()
            and math.isfinite(s)
            and 0 <= s < 2**63 - time.monotonic()
        ):
            return s
    except ValueError:
        pass
    raise ValueError("invalid duration")


def positive(value):
    s = nonnegative(value)
    if s < 1e-9:
        raise ValueError("duration must be positive")
    return s


def read_command(cmd, **kwargs):
    result = subprocess.run(
        cmd, check=False, capture_output=True, stdin=subprocess.DEVNULL, **kwargs
    )
    if result.returncode:
        command = " ".join(json.dumps(str(arg), ensure_ascii=False) for arg in cmd)
        raise RuntimeError(
            f"{command} 执行失败，{result.stderr.decode(errors='replace')}"
        )
    return result.stdout.decode().strip()


def parse_workspace_version(manifest):
    active = False
    for raw in manifest.splitlines():
        line = raw.partition("#")[0].strip()
        if line.startswith("[") and line.endswith("]"):
            active = line == "[workspace.package]"
        elif active and line.partition("=")[0].strip() == "version" and "=" in line:
            value = line.partition("=")[2].strip()
            return (
                value[1:-1]
                if len(value) >= 2 and value.startswith('"') and value.endswith('"')
                else None
            )


def app_version():
    try:
        return (
            parse_workspace_version(
                (Path(__file__).resolve().parents[3] / "Cargo.toml").read_text(
                    encoding="utf8"
                )
            )
            or "0.1.0"
        )
    except (OSError, UnicodeError):
        return "0.1.0"


def git_commit():
    return read_command(["git", "rev-parse", "HEAD"]) + (
        "-dirty" if read_command(["git", "status", "--porcelain"]) else ""
    )


def now_timestamp():
    return datetime.now(UTC).astimezone().strftime("%Y-%m-%d-%H%M%S")


def sha256_file(path):
    try:
        with open(path, "rb") as f:
            return hashlib.file_digest(f, "sha256").hexdigest()
    except OSError as e:
        raise OSError(f"打开 {path}") from e


def stderr_tail(path):
    try:
        return " | ".join(Path(path).read_text(encoding="utf8").splitlines()[-8:])
    except (OSError, UnicodeError):
        return ""
