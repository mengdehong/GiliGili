import ctypes
import os
import platform
import re
import shutil
import sys
import time
from contextlib import contextmanager
from hashlib import sha256
from pathlib import Path
from tempfile import TemporaryDirectory

from . import ROOT, SCRIPTS, ensure
from .process import execute, read

OS = {"darwin": "macos", "win32": "windows"}.get(sys.platform, sys.platform)


def target_arch():
    arch = os.getenv("GILIGILI_MPV_ARCH")
    if not arch:
        target = os.getenv("RUST_TARGET", "")
        arch = (
            target.split("-", 1)[0]
            if target.startswith(("x86_64-", "aarch64-"))
            else platform.machine()
        )
    arch = arch.lower()
    return {"amd64": "x86_64", "arm64": "aarch64"}.get(arch, arch)


ARCH = target_arch()
LIBRARY = {"linux": "libmpv.so.2", "windows": "libmpv-2.dll"}.get(OS, "libmpv.2.dylib")
BUILD_SCRIPT = SCRIPTS / "build-libmpv"


def verify_api(path):
    bindings = (ROOT / "vendor/libmpv2-sys/src/bindings.rs").read_text("utf-8")
    symbols = re.findall(r"\bpub\s+fn\s+(mpv_\w+)\s*\(", bindings)
    ensure("mpv_client_api_version" in symbols, "Missing libmpv API bindings")
    if OS == "windows":
        load_dll_dir = 0x100
        load_system32 = 0x800
        library = ctypes.CDLL(str(path.resolve()), winmode=load_dll_dir | load_system32)
    else:
        library = ctypes.CDLL(str(path.resolve()), mode=os.RTLD_LOCAL | os.RTLD_NOW)
    for symbol in symbols:
        ensure(hasattr(library, symbol), f"Missing {symbol} in {path}")
    library.mpv_client_api_version.restype = ctypes.c_ulong
    library.mpv_client_api_version.argtypes = []
    version = library.mpv_client_api_version()
    ensure(
        version >> 16 == 2,
        f"libmpv client API {version >> 16}.{version & 65535}, expected 2.x",
    )


def verify_mpv(path):
    if OS == "linux":
        deps = read("readelf", "-d", path)
        ensure(
            all(
                f"[{name}]" in deps
                for name in ("libasound.so.2", "libpulse.so.0", "libvulkan.so.1")
            )
            and not any(name in deps for name in ("[libpipewire", "[libGL", "[libEGL")),
            f"Expected Vulkan, PulseAudio and ALSA without PipeWire, OpenGL or EGL in {path}",
        )
        symbols = read("nm", "-D", "--defined-only", path)
        required = {"mpv_giligili_vulkan_abi_v1": "Vulkan ABI symbol"}
    else:
        arch = target_arch()
        symbols = read(
            "nm", "-arch", "arm64" if arch == "aarch64" else arch, "-gU", path
        )
        required = {
            "_mpv_giligili_render_corevideo_v3": "CoreVideo patch",
            "_mpv_giligili_interpolate_v1": "interpolation patch",
        }
    names = {line.split()[-1] for line in symbols.splitlines() if line.strip()}
    for name, label in required.items():
        ensure(name in names, f"Missing {label} in {path}")


def verify_output(path):
    ensure(path.is_file(), f"Missing {path}")
    if OS in ("linux", "macos"):
        verify_mpv(path)
    if OS == "linux":
        for name in ("glslang", "libass"):
            ensure(
                path.with_name(name + ".LICENSE").is_file(), f"Missing {name} license"
            )


def cache_root():
    if OS == "macos":
        root = Path.home() / "Library/Caches"
    elif OS == "windows":
        root = Path(os.getenv("LOCALAPPDATA") or Path.home())
    else:
        root = Path(os.getenv("XDG_CACHE_HOME", ""))
        if not root.is_absolute():
            root = Path.home() / ".cache"
    return root / "GiliGili"


@contextmanager
def cache_lock(directory):
    directory.parent.mkdir(parents=True, exist_ok=True)
    with directory.with_suffix(".lock").open("a+b") as lock:
        if os.name == "nt":
            import msvcrt

            lock.seek(0)
            while True:
                try:
                    msvcrt.locking(lock.fileno(), msvcrt.LK_NBLCK, 1)
                    break
                except PermissionError:
                    time.sleep(0.2)
        else:
            import fcntl

            fcntl.flock(lock, fcntl.LOCK_EX)
        yield


def replace_cache(output, directory):
    previous = output.parent / "previous"
    if directory.exists():
        directory.rename(previous)
    try:
        output.rename(directory)
    except OSError:
        if previous.exists():
            previous.rename(directory)
        raise


def compile_library(directory, *, preparing):
    arch = target_arch()
    shell = ["bash"]
    env = {}
    if OS == "windows":
        ensure("MSYS2_LOCATION" in os.environ, "Missing MSYS2_LOCATION")
        shell = [Path(os.environ["MSYS2_LOCATION"]) / "usr/bin/bash.exe", "--login"]
        env = {
            "MSYSTEM": "CLANGARM64" if arch == "aarch64" else "UCRT64",
            "CHERE_INVOKING": "1",
        }
    elif OS == "macos":
        env["GILIGILI_MPV_ARCH"] = "arm64" if arch == "aarch64" else arch
    with TemporaryDirectory(dir=directory.parent) as tmp:
        execute(
            *shell,
            BUILD_SCRIPT.as_posix(),
            cwd=tmp,
            env=env,
            stdout=sys.stderr if preparing else None,
        )
        output = Path(tmp) / "build"
        verify_output(output / LIBRARY)
        replace_cache(output, directory)


def cached_library(*, preparing=False):
    digest = sha256()
    sources = [Path(__file__), BUILD_SCRIPT, ROOT / "scripts/libmpv-sources"]
    if OS == "macos":
        sources.extend(
            [SCRIPTS / "macos/libmpv-videotoolbox.patch", SCRIPTS / "macos/Info.plist"]
        )
    elif OS == "linux":
        sources.extend(
            [SCRIPTS / "linux/libmpv-vulkan.c", SCRIPTS / "linux/libmpv-vulkan.patch"]
        )
    for path in sources:
        digest.update(path.read_bytes())
    if OS == "macos":
        digest.update(os.getenv("MACOSX_DEPLOYMENT_TARGET", "").encode())
    directory = cache_root() / "libmpv" / f"{OS}-{target_arch()}-{digest.hexdigest()}"
    library = directory / LIBRARY
    with cache_lock(directory):
        try:
            verify_output(library)
        except (ValueError, RuntimeError, OSError):
            compile_library(directory, preparing=preparing)
    return library


def configured_library():
    if value := os.getenv("GILIGILI_PATCHED_LIBMPV"):
        path = Path(value).resolve(strict=True)
        verify_mpv(path)
        return path


def development_library():
    try:
        if path := configured_library():
            return path
    except (ValueError, RuntimeError, OSError) as error:
        print(f"指定的 libmpv 不可用（{error}），尝试共享缓存", file=sys.stderr)
    if OS == "linux":
        local = ROOT / "target/mpv/build" / LIBRARY
        if local.is_file():
            try:
                verify_mpv(local)
                return local
            except (ValueError, RuntimeError, OSError):
                pass
    return cached_library(preparing=True)


def build(directory):
    directory.mkdir(parents=True, exist_ok=True)
    target = directory / "build"
    ensure(not target.exists(), "Use a fresh libmpv build directory")
    library = cached_library()
    with TemporaryDirectory(dir=directory) as tmp:
        output = Path(tmp) / "build"
        output.mkdir()
        for entry in library.parent.iterdir():
            shutil.copy(entry, output / entry.name)
        output.rename(target)
