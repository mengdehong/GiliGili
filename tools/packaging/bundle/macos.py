import json
import os
import re
import shutil
from pathlib import Path
from tempfile import TemporaryDirectory

from .. import SCRIPTS, ensure, mpv
from ..process import execute, read
from . import download

WHEELS = [
    (
        "dmgbuild-2.0.0-py3-none-any.whl",
        "https://files.pythonhosted.org/packages/c7/e6/c05f595fd48046d85e8dd47f6ef9d0f2ce82ad2c263f8e04c2fdf8fdcae3/dmgbuild-2.0.0-py3-none-any.whl",
        "3d4f33f3a0def7ae2a43701a40aa6ae341f90445433694abd4bc67aab779d2f8",
    ),
    (
        "ds_store-1.3.4-py3-none-any.whl",
        "https://files.pythonhosted.org/packages/48/9d/ced6d5b2d74d6b30e8afbb384fe7425e521ce963053a72984865aa6a326c/ds_store-1.3.4-py3-none-any.whl",
        "6d8ae662921846c96b03c244a92aab19a5b4fb3d9cada118fc83cace9250f049",
    ),
    (
        "mac_alias-2.2.4-py3-none-any.whl",
        "https://files.pythonhosted.org/packages/ef/5f/27dfff0e5ae012b4ddcf9db0357f64d51213b881dcef7d9acdedbf5ba42b/mac_alias-2.2.4-py3-none-any.whl",
        "c20f95f75d7f966dd8ea2f84c317d4ff4abee0db9cc8a13b454891c15aa04226",
    ),
]


def duplicate_paths(commands):
    rpath = False
    seen = set()
    duplicates = []
    for line in map(str.strip, commands.splitlines()):
        if line.startswith("cmd "):
            rpath = line == "cmd LC_RPATH"
        elif rpath and line.startswith("path "):
            path = line[5:].rsplit(" (offset ", 1)[0]
            if path in seen:
                duplicates.append(path)
            seen.add(path)
    return duplicates


def sign(path):
    execute("codesign", "--force", "--sign", "-", path)


def verify(path):
    execute("codesign", "--verify", "--deep", "--strict", path)


def strip_command(path, bundled):
    if path != bundled:
        return ["strip", "-x", path]


def frameworks(contents, binary):
    source = mpv.configured_library() or mpv.cached_library()
    license_path = source.with_name("libmpv.LICENSE")
    if license_path.is_file():
        shutil.copy(license_path, contents / "Resources/libmpv.LICENSE")
    directory = contents / "Frameworks"
    directory.mkdir()
    bundled = directory / mpv.LIBRARY
    execute("install", "-m", "755", source, bundled)
    prefix = "@executable_path/../Frameworks/"
    execute("install_name_tool", "-id", prefix + mpv.LIBRARY, bundled)
    for line in read("otool", "-L", binary).splitlines():
        dependency, separator, _ = line.strip().partition(" (compatibility version ")
        if separator and Path(dependency).name == mpv.LIBRARY:
            execute(
                "install_name_tool", "-change", dependency, prefix + mpv.LIBRARY, binary
            )
    execute(
        "dylibbundler",
        "-b",
        "-ns",
        "-x",
        bundled,
        "-x",
        binary,
        "-d",
        str(directory) + "/",
        "-p",
        prefix,
    )
    for path in directory.glob("*.dylib"):
        for duplicate in duplicate_paths(read("otool", "-l", path)):
            execute("install_name_tool", "-delete_rpath", duplicate, path)
        if command := strip_command(path, bundled):
            execute(*command)
        sign(path)
    mpv.verify_mpv(bundled)


def bundle(spec, destination=None):
    dmg = spec.output != Path("-")
    ensure(dmg or destination, "An app destination is required without a DMG")
    if destination:
        ensure(not destination.exists(), "App destination already exists")
    with TemporaryDirectory() as tmp:
        app = Path(tmp) / "GiliGili.app"
        contents = app / "Contents"
        binary = contents / "MacOS/giligili"
        binary.parent.mkdir(parents=True)
        (contents / "Resources").mkdir()
        execute("install", "-m", "755", spec.binary, binary)
        plist = contents / "Info.plist"
        shutil.copy(SCRIPTS / "macos/Info.plist", plist)
        version = spec.short_version
        build = os.getenv(
            "GILIGILI_DESKTOP_BUILD_NUMBER", os.getenv("GILIGILI_BUILD_NUMBER")
        )
        if build:
            ensure(
                re.fullmatch("[1-9][0-9]*", build),
                f"Invalid macOS build number: {build}",
            )
        execute(
            "/usr/libexec/PlistBuddy",
            "-c",
            f"Add :CFBundleShortVersionString string {version}",
            "-c",
            f"Add :CFBundleVersion string {build or version}",
            plist,
        )
        execute(
            "iconutil",
            "-c",
            "icns",
            spec.resources / "GiliGili.iconset",
            "-o",
            contents / "Resources/GiliGili.icns",
        )
        frameworks(contents, binary)
        sign(app)
        verify(app)
        if dmg:
            installer(Path(tmp), app, spec.output)
        if destination:
            execute("mv", app, destination)
            verify(destination)


def installer_config(staging, app):
    return {
        "title": "GiliGili",
        "format": "ULMO",
        "filesystem": "APFS",
        "window": {
            "position": {"x": 200, "y": 160},
            "size": {"width": 500, "height": 280},
        },
        "icon-size": 88,
        "text-size": 13,
        "background": str(staging / "installer.png"),
        "contents": [
            {"path": str(app), "x": 135, "y": 88},
            {"path": "/Applications", "type": "link", "x": 365, "y": 88},
        ],
    }


def installer(staging, app, output):
    svg = staging / "installer.svg"
    for scale, suffix in ((1, ""), (2, "@2x")):
        svg.write_text(
            f'''<svg xmlns="http://www.w3.org/2000/svg"
width="{500 * scale}" height="{195 * scale}" viewBox="0 0 500 195">
<path d="M 212 88 H 288 m -9 -9 l 9 9 -9 9"
fill="none" stroke="#747983" stroke-width="2.5" stroke-linecap="round" stroke-linejoin="round"/>
<text x="250" y="182" text-anchor="middle"
font-family="PingFang SC, sans-serif" font-size="16" fill="#494d56">将 GiliGili 拖到「应用程序」</text>
</svg>''',
            encoding="utf-8",
        )
        execute(
            "/usr/bin/sips",
            "-s",
            "format",
            "png",
            svg,
            "--out",
            staging / f"installer{suffix}.png",
        )
    config = staging / "installer.json"
    config.write_text(json.dumps(installer_config(staging, app)), encoding="utf-8")
    wheels = [str(download(staging, *item)) for item in WHEELS]
    execute(
        "python3",
        "-sP",
        "-m",
        "dmgbuild",
        "-s",
        config,
        "GiliGili",
        output,
        env={"PYTHONPATH": os.pathsep.join(wheels)},
    )
