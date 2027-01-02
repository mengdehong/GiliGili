import os
import shutil
from pathlib import Path
from tempfile import TemporaryDirectory

from .. import ROOT, SCRIPTS, ensure, mpv
from ..process import execute
from . import download, linux_deps

XKBCOMMON_URL = "https://codeload.github.com/xkbcommon/libxkbcommon/tar.gz/refs/tags/xkbcommon-1.13.3"
XKBCOMMON_SHA256 = "b50339154ec5351fe985cfa874cd3367e1e656b2688a1f23f3ed856fbb94d6f2"
TOOLS = {
    "linuxdeploy": (
        "https://github.com/linuxdeploy/linuxdeploy/releases/download/1-alpha-20251107-1/linuxdeploy-{arch}.AppImage",
        {
            "x86_64": "c20cd71e3a4e3b80c3483cef793cda3f4e990aca14014d23c544ca3ce1270b4d",
            "aarch64": "620095110d693282b8ebeb244a95b5e911cf8f65f76c88b4b47d16ae6346fcff",
        },
    ),
    "appimagetool": (
        "https://github.com/AppImage/appimagetool/releases/download/1.9.1/appimagetool-{arch}.AppImage",
        {
            "x86_64": "ed4ce84f0d9caff66f50bcca6ff6f35aae54ce8135408b3fa33abfc3cb384eb0",
            "aarch64": "f0837e7448a0c1e4e650a93bb3e85802546e60654ef287576f46c71c126a9158",
        },
    ),
    "runtime": (
        "https://github.com/AppImage/type2-runtime/releases/download/20251108/runtime-{arch}",
        {
            "x86_64": "2fca8b443c92510f1483a883f60061ad09b46b978b2631c807cd873a47ec260d",
            "aarch64": "00cbdfcf917cc6c0ff6d3347d59e0ca1f7f45a6df1a428a0d6d8a78664d87444",
        },
    ),
    "patchelf_archive": (
        "https://github.com/NixOS/patchelf/releases/download/0.19.3/patchelf-0.19.3-{arch}.tar.gz",
        {
            "x86_64": "38861b171079e440b25ac86483284f690d0ee7921dba98b0c8fe04a9b0a11667",
            "aarch64": "2281dd071995b449b9ce7c53c71d6d56ec3a280ae1cc66b779442abf624f7c10",
        },
    ),
}


def xkbcommon_cached(directory):
    return all(
        (directory / name).is_file()
        for name in ("libxkbcommon.so.0", "libxkbcommon-x11.so.0", "LICENSE")
    )


def license_file(app, name, source):
    directory = app / "usr/share/licenses" / name
    directory.mkdir(parents=True, exist_ok=True)
    shutil.copy(source, directory / "LICENSE")


def build_xkbcommon(app):
    parent = mpv.cache_root() / "xkbcommon"
    cached = parent / f"{mpv.ARCH}-{XKBCOMMON_SHA256}"
    with mpv.cache_lock(cached):
        if not xkbcommon_cached(cached):
            with TemporaryDirectory(dir=parent) as tmp:
                directory = Path(tmp)
                archive = download(
                    directory, "libxkbcommon.tar.gz", XKBCOMMON_URL, XKBCOMMON_SHA256
                )
                source = directory / "libxkbcommon"
                build = directory / "xkb-build"
                source.mkdir()
                execute("tar", "-xf", archive, "--strip-components=1", "-C", source)
                execute(
                    "meson",
                    "setup",
                    build,
                    source,
                    "--prefix=/usr",
                    "--buildtype=minsize",
                    "-Ddebug=false",
                    "-Denable-tools=false",
                    "-Denable-xkbregistry=false",
                )
                execute("meson", "compile", "-C", build, "xkbcommon", "xkbcommon-x11")
                shutil.copy(source / "LICENSE", build / "LICENSE")
                ensure(xkbcommon_cached(build), "Missing built libxkbcommon artifacts")
                mpv.replace_cache(build, cached)
        license_file(app, "libxkbcommon", cached / "LICENSE")
    return cached


def bundle(spec):
    override = os.getenv("MPV_DIR")
    library = Path(override) / "libmpv.so.2" if override else mpv.cached_library()
    ensure(library.is_file(), f"Missing {library}")
    libraries = linux_deps.playback_libraries(library)
    arch = mpv.ARCH
    ensure(arch in ("x86_64", "aarch64"), f"Unsupported AppImage architecture {arch}")
    with TemporaryDirectory() as tmp:
        directory = Path(tmp)
        app = directory / "GiliGili.AppDir"
        tools = {
            name: download(directory, name, url.format(arch=arch), checksums[arch])
            for name, (url, checksums) in TOOLS.items()
        }
        execute(
            "tar", "-xf", tools["patchelf_archive"], "-C", directory, "./bin/patchelf"
        )
        execute("chmod", "+x", tools["linuxdeploy"], tools["appimagetool"])
        license_file(app, "iconoir", ROOT / "assets/icons/iconoir/LICENSE")
        for name in ("libass", "glslang"):
            license_file(app, name, library.with_name(name + ".LICENSE"))
        desktop = directory / "giligili.desktop"
        template = (SCRIPTS / "linux/giligili.desktop").read_text("utf-8")
        desktop.write_text(
            f"{template.rstrip()}\nX-AppImage-Version={spec.version}\n",
            encoding="utf-8",
        )
        env = {
            "APPIMAGE_EXTRACT_AND_RUN": "1",
            "NO_STRIP": "1",
            "PATCHELF": directory / "bin/patchelf",
        }
        xkb = build_xkbcommon(app)
        deploy = [tools["linuxdeploy"]]
        for name in linux_deps.HOST:
            deploy.extend(["--exclude-library", f"{name}.so*"])
        for path in libraries:
            deploy.extend(["--library", path])
        execute(
            *deploy,
            "--appdir",
            app,
            "--executable",
            spec.binary,
            "--desktop-file",
            desktop,
            "--icon-file",
            ROOT / "assets/brand/logo.svg",
            "--icon-filename",
            "giligili",
            "--custom-apprun",
            SCRIPTS / "linux/AppRun",
            env=env | {"LD_LIBRARY_PATH": xkb},
        )
        linux_deps.verify(app, env["PATCHELF"])
        try:
            mpv.verify_api(app / "usr/lib/libmpv.so.2")
        except (OSError, ValueError) as error:
            raise ValueError(f"Cannot load bundled libmpv: {error}") from error
        options = []
        for value in ("-processors", "2", "-b", "256K", "-Xcompression-level", "19"):
            options.extend(["--mksquashfs-opt", value])
        execute(
            tools["appimagetool"],
            "--runtime-file",
            tools["runtime"],
            *options,
            app,
            spec.output,
            env=env | {"ARCH": arch},
        )
        execute("test", "-x", spec.output)
