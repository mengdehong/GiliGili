from pathlib import Path

from .. import ensure
from ..process import read

HOST = [
    "ld-linux-x86-64",
    "ld-linux-aarch64",
    "libc",
    "libdl",
    "libgcc_s",
    "libm",
    "libpthread",
    "librt",
    "libstdc++",
    "libglib-2.0",
    "libgobject-2.0",
    "libgmodule-2.0",
    "libgio-2.0",
    "libgthread-2.0",
    "libpcre",
    "libpcre2-8",
    "libmount",
    "libblkid",
    "libselinux",
    "libdrm",
    "libEGL",
    "libgbm",
    "libGL",
    "libGLX",
    "libGLdispatch",
    "libvulkan",
    "libwayland-client",
    "libX11",
    "libX11-xcb",
    "libxcb",
    "libexpat",
    "libfontconfig",
    "libfreetype",
    "libgmp",
    "libuuid",
    "libz",
]
BUNDLE = [
    "libmpv",
    "liblcms2",
    "libzimg",
    "libva",
    "libva-drm",
    "libva-x11",
    "libvdpau",
    "libasound",
    "libpulse",
    "libasyncns",
    "libsndfile",
    "libFLAC",
    "libmp3lame",
    "libmpg123",
    "libogg",
    "libopus",
    "libvorbis",
    "libvorbisenc",
    "libXau",
    "libXdmcp",
    "libXext",
    "libXfixes",
    "libXpresent",
    "libXrandr",
    "libXrender",
    "libXss",
    "libwayland-server",
    "libxcb-dri3",
    "libxcb-randr",
    "libxcb-xkb",
    "libxkbcommon",
    "libxkbcommon-x11",
    "libfribidi",
    "libgraphite2",
    "libharfbuzz",
    "libpng16",
    "libbrotlicommon",
    "libbrotlidec",
    "libffi",
    "libcrypto",
    "libssl",
    "libgnutls",
    "libgcrypt",
    "libgpg-error",
    "libhogweed",
    "libidn2",
    "libleancrypto",
    "libnettle",
    "libp11-kit",
    "libtasn1",
    "libunistring",
    "libapparmor",
    "libbsd",
    "libbz2",
    "libcap",
    "libdbus-1",
    "liblz4",
    "liblzma",
    "libmd",
    "libsystemd",
    "libzstd",
]
FORBIDDEN = [
    "libjack",
    "libjacknet",
    "libjackserver",
    "libass",
    "libplacebo",
    "libdav1d",
    "libavcodec",
    "libavdevice",
    "libavfilter",
    "libavformat",
    "libavutil",
    "libswresample",
    "libswscale",
    "libpostproc",
]


def policy(name):
    stem, separator, version = name.partition(".so")
    ensure(
        separator and (not version or version.startswith(".")),
        f"Invalid library name {name}",
    )
    if stem in FORBIDDEN or stem == "libpipewire" or stem.startswith("libpipewire-"):
        return "forbidden"
    if stem in HOST:
        return "host"
    if stem in BUNDLE or stem.startswith("libpulsecommon-"):
        return "bundle"
    raise ValueError(f"Unclassified AppImage dependency {name}")


def playback_libraries(mpv):
    dependencies = read("ldd", mpv, env={"LC_ALL": "C"})
    libraries = [mpv]
    for line in dependencies.splitlines():
        name, arrow, path = line.strip().partition(" => ")
        if not arrow:
            continue
        ensure(path != "not found", f"Missing libmpv dependency {name}")
        kind = policy(name)
        ensure(kind != "forbidden", f"Forbidden libmpv dependency {name}")
        if kind == "bundle":
            file, separator, _ = path.rpartition(" (")
            ensure(separator, "Invalid ldd output")
            libraries.append(Path(file))
    return libraries


def verify(app, patchelf):
    lib = app / "usr/lib"
    files = [app / "usr/bin/giligili"]
    for path in lib.iterdir():
        ensure(policy(path.name) == "bundle", f"Unexpected bundled library {path.name}")
        files.append(path)
    mpv = lib / "libmpv.so.2"
    ensure(mpv.is_file(), "Missing libmpv.so.2")
    for file in files:
        needed = read(patchelf, "--print-needed", file).splitlines()
        if file == mpv:
            for backend in ("libpulse.so.0", "libasound.so.2", "libvulkan.so.1"):
                ensure(backend in needed, f"libmpv must link {backend}")
        for name in needed:
            try:
                kind = policy(name)
            except ValueError as error:
                raise ValueError(f"Dependency of {file}: {error}") from error
            ensure(kind != "forbidden", f"{file} links forbidden {name}")
            if kind == "bundle":
                ensure((lib / name).is_file(), f"{file} needs bundled {name}")
