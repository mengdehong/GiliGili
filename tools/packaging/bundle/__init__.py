import sys
from dataclasses import dataclass
from pathlib import Path

from .. import SCRIPTS, ensure, version_parts
from ..process import execute


@dataclass(frozen=True)
class Bundle:
    binary: Path
    output: Path
    resources: Path
    version: str
    short_version: str


def download(directory, name, url, checksum):
    path = directory / name
    execute("bash", SCRIPTS / "fetch-source", path, url, checksum)
    return path


def run(args):
    ensure(
        len(args) >= 4,
        "Usage: packaging bundle <macos|linux|windows> <executable> <output> <resources> [app destination | mpv directory mingw bin [msix]]",
    )
    platform, binary, output, resources, *extra = args
    version = (Path(resources) / "release-version").read_text("utf-8").strip()
    short = ".".join(map(str, version_parts(version)))
    bundle = Bundle(Path(binary), Path(output), Path(resources), version, short)
    if platform == "macos" and len(extra) <= 1:
        from . import macos

        macos.bundle(bundle, *map(Path, extra))
    elif platform == "linux" and not extra:
        from . import linux

        linux.bundle(bundle)
    elif platform == "windows" and sys.platform == "win32" and len(extra) in (2, 3):
        from . import windows

        windows.bundle(bundle, *map(Path, extra))
    else:
        raise ValueError("Unsupported bundle platform or arguments")
