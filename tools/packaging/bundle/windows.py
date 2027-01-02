import ctypes
import os
import re
import shutil
import sys
from ctypes import POINTER, byref, c_uint, c_void_p, c_wchar_p
from pathlib import Path
from tempfile import TemporaryDirectory
from zipfile import ZIP_DEFLATED, ZipFile

from .. import ROOT, SCRIPTS, ensure, mpv, store
from ..process import execute


def product(binary, version):
    api = ctypes.WinDLL("version")
    api.GetFileVersionInfoSizeW.argtypes = [c_wchar_p, POINTER(c_uint)]
    api.GetFileVersionInfoSizeW.restype = c_uint
    api.GetFileVersionInfoW.argtypes = [c_wchar_p, c_uint, c_uint, c_void_p]
    api.VerQueryValueW.argtypes = [
        c_void_p,
        c_wchar_p,
        POINTER(c_void_p),
        POINTER(c_uint),
    ]
    path = str(binary)
    size = api.GetFileVersionInfoSizeW(path, None)
    ensure(size, "Missing executable version information")
    data = ctypes.create_string_buffer(size)
    ensure(
        api.GetFileVersionInfoW(path, 0, size, data), "Cannot read executable version"
    )

    def field(name):
        value = c_void_p()
        length = c_uint()
        ok = api.VerQueryValueW(
            data, rf"\StringFileInfo\040904b0\{name}", byref(value), byref(length)
        )
        ensure(ok and value.value and length.value > 1, f"Missing executable {name}")
        return ctypes.wstring_at(value, length.value).rstrip("\0")

    ensure(
        field("ProductVersion") == version,
        f"Executable metadata does not match Cargo version {version}",
    )
    return field("ProductName")


def tool(name):
    if path := shutil.which(name):
        return Path(path)
    ensure("ProgramFiles(x86)" in os.environ, "Missing ProgramFiles(x86)")
    base = Path(os.environ["ProgramFiles(x86)"])
    if name == "ISCC.exe":
        compiler = base / "Inno Setup 6" / name
        ensure(compiler.is_file(), "Install Inno Setup 6.6 or later")
        return compiler
    choices = {}
    for directory in (base / "Windows Kits/10/bin").iterdir():
        path = directory / "x64" / name
        if re.fullmatch(r"[0-9]+(?:\.[0-9]+)*", directory.name) and path.is_file():
            choices[tuple(map(int, directory.name.split(".")))] = path
    ensure(choices, f"Install the Windows SDK for {name}")
    return choices[max(choices)]


def output(path, extension):
    ensure(path.suffix.lower() == "." + extension, f"Expected .{extension} output")
    path = path.absolute()
    path.parent.mkdir(parents=True, exist_ok=True)
    return path


def portable_zip(payload, path):
    with ZipFile(path, "w", ZIP_DEFLATED) as archive:
        archive.writestr("portable.flag", b"")
        files = ["giligili.exe"] + [
            p.name for p in payload.iterdir() if p.suffix.lower() == ".dll"
        ]
        for name in sorted(files):
            archive.write(payload / name, name)
        for name in ("bin/gili.exe", "bin/giligili.exe"):
            archive.write(payload / "launcher.exe", name)


def bundle(spec, mpv_dir, mingw, msix=None):
    name = product(spec.binary, spec.version)
    installer = output(spec.output, "exe")
    resources = spec.resources.absolute()
    scripts = SCRIPTS / "windows"
    with TemporaryDirectory() as tmp:
        payload = Path(tmp)
        shutil.copyfile(spec.binary, payload / "giligili.exe")
        for path in mpv_dir.iterdir():
            if path.suffix.lower() == ".dll":
                shutil.copyfile(path, payload / path.name)
        shutil.copyfile(mingw / "vulkan-1.dll", payload / "vulkan-1.dll")
        try:
            execute(
                sys.executable,
                "-B",
                "-c",
                "import sys; from pathlib import Path; from tools.packaging.mpv import verify_api; verify_api(Path(sys.argv[1]))",
                payload / "libmpv-2.dll",
                cwd=ROOT,
            )
        except RuntimeError as error:
            raise ValueError(
                "Cannot load packaged libmpv-2.dll with vulkan-1.dll"
            ) from error
        launcher = payload / "launcher.exe"
        execute(
            "rustc",
            scripts / "launcher.rs",
            "--edition=2024",
            "-Copt-level=z",
            "-Cstrip=symbols",
            "-o",
            launcher,
        )
        portable_zip(payload, installer.with_suffix(".portable.zip"))
        arch = "arm64" if mpv.target_arch() == "aarch64" else "x64compatible"
        execute(
            tool("ISCC.exe"),
            f"/O{installer.parent}",
            f"/F{installer.stem}",
            f"/DAPP_ARCH={arch}",
            f"/DAPP_DIR={payload}",
            f"/DAPP_ICON={resources / 'giligili.ico'}",
            f"/DAPP_WIZARD_ICON={resources / 'installer-logo.png'}",
            f"/DAPP_NAME={name}",
            f"/DAPP_VERSION={spec.version}",
            f"/DWINDOWS_VERSION={spec.short_version}.0",
            scripts / "installer.iss",
        )
        launcher.unlink()
        if msix:
            path = output(msix, "msix")
            (payload / store.APPX_MANIFEST).write_bytes(
                store.package_manifest(spec.version).encode()
            )
            assets = payload / "msix-assets"
            assets.mkdir()
            for entry in (resources / "msix-assets").iterdir():
                shutil.copyfile(entry, assets / entry.name)
            execute(
                tool("MakePri.exe"),
                "new",
                "/pr",
                payload,
                "/cf",
                scripts / "priconfig.xml",
                "/of",
                payload / "resources.pri",
                "/o",
            )
            execute(tool("MakeAppx.exe"), "pack", "/o", "/d", payload, "/p", path)
