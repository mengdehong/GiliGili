import hashlib
import json
import os
import re
import shutil
import subprocess
import sys
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
from tempfile import TemporaryDirectory
from urllib.parse import urlsplit


def proxy_options(proxy):
    if not proxy.isascii() or any(c.isspace() for c in proxy):
        return None
    try:
        uri = urlsplit(proxy)
        host, port = uri.hostname, uri.port
    except ValueError:
        return None
    if uri.scheme and host and port and "@" not in uri.netloc:
        return f"-Dhttp.proxyHost={host} -Dhttp.proxyPort={port} -Dhttps.proxyHost={host} -Dhttps.proxyPort={port}"


def runtime(data, name):
    if not isinstance(data, dict) or not isinstance(data.get("runtimes"), list):
        raise TypeError("Missing simulator runtimes")
    for item in reversed(data["runtimes"]):
        if isinstance(item, dict) and item.get("isAvailable") is True:
            identifier = item.get("identifier")
            if isinstance(identifier, str) and name in identifier:
                return identifier
    raise ValueError(f"No available {name} simulator runtime")


TREES = ("apps/android", "apps/mobile", "apps/tvos", "ui/nsh", "shared", "assets")
EXCLUDED = {"dist", "target", ".gradle", "__pycache__", "local.properties"}


def equal_files(source, previous):
    if source.stat().st_size != previous.stat().st_size:
        return False
    with source.open("rb") as left, previous.open("rb") as right:
        while block := left.read(1024 * 1024):
            if block != right.read(len(block)):
                return False
        return not right.read(1)


def copy_tree(source, previous, target, trusted, android):
    target.mkdir(parents=True)
    trusted = trusted and not previous.is_symlink()
    for path in source.iterdir():
        if path.name in EXCLUDED or (android and path.name == "build"):
            continue
        old = previous / path.name
        dest = target / path.name
        if path.is_dir():
            copy_tree(path, old, dest, trusted, android)
        elif (
            trusted
            and not old.is_symlink()
            and old.is_file()
            and equal_files(path, old)
        ):
            os.link(old, dest)
        else:
            shutil.copy(path, dest)
            os.utime(dest, None)


def stage(root, work):
    root = root.resolve(strict=True)
    work = work.resolve(strict=True)
    if (
        work.parts[-3:] != ("build", "tvos", "project")
        or root.is_relative_to(work)
        or any(work.is_relative_to(root / tree) for tree in TREES)
        or any((work / name).is_symlink() for name in ("apps", "ui", ".content-staged"))
    ):
        raise ValueError("Expected an isolated Apple build directory")
    marker = work / ".content-staged"
    trusted = marker.is_file()
    with TemporaryDirectory(prefix=".stage-", dir=work) as directory:
        temp = Path(directory)
        for tree in TREES:
            try:
                copy_tree(
                    root / tree,
                    work / tree,
                    temp / tree,
                    trusted,
                    tree == "apps/android",
                )
            except OSError as exc:
                raise ValueError(f"Staging {tree}: {exc}") from exc
        for tree in TREES:
            dest = work / tree
            dest.parent.mkdir(parents=True, exist_ok=True)
            if dest.exists() or dest.is_symlink():
                dest.rename(temp / (tree + ".old"))
            (temp / tree).rename(dest)
        marker.touch()


def fetch(root, entry):
    digest, sep, url = entry.partition(" ")
    if not sep:
        raise ValueError("Invalid mpv-apple.lock entry")
    if not re.fullmatch("[0-9a-fA-F]{64}", digest) or not url.startswith("https://"):
        raise ValueError("Invalid Apple mpv dependency")
    dest = root / digest
    if dest.is_dir():
        return dest
    with TemporaryDirectory(dir=root) as directory:
        archive = Path(directory) / "library.zip"
        subprocess.run(
            ["curl", "-fsSL", "--retry", "3", "--max-time", "240", url, "-o", archive],
            check=True,
        )
        with archive.open("rb") as stream:
            if hashlib.file_digest(stream, "sha256").hexdigest() != digest:
                raise ValueError(f"Checksum mismatch for {url}")
        extracted = Path(directory) / "library"
        subprocess.run(
            ["unzip", "-oq", archive, "*ios-arm64*", "*tvos-arm64*", "-d", extracted],
            check=True,
        )
        try:
            extracted.rename(dest)
        except OSError:
            if not dest.is_dir():
                raise
    return dest


def library_paths(directory, arch):
    paths = []
    for bundle in directory.iterdir():
        if bundle.suffix != ".xcframework":
            continue
        folder = bundle / arch
        if not folder.is_dir():
            raise ValueError(f"Missing {folder}")
        for path in folder.iterdir():
            if path.suffix == ".framework":
                paths.append(path / path.stem)
            elif path.suffix == ".a":
                paths.append(path)
    if not paths or not all(p.is_file() for p in paths):
        raise ValueError(f"Missing {arch} libraries in {directory}")
    return sorted(paths)


def libraries(root, arch):
    if arch not in {
        "ios-arm64",
        "tvos-arm64_arm64e",
        "ios-arm64_x86_64-simulator",
        "tvos-arm64_x86_64-simulator",
    }:
        raise ValueError(f"Unsupported Apple target {arch}")
    root.mkdir(parents=True, exist_ok=True)
    entries = (
        Path("scripts/mobile/mpv-apple.lock").read_text(encoding="utf-8").splitlines()
    )
    if not entries:
        raise ValueError("Empty mpv-apple.lock")
    with ThreadPoolExecutor(max_workers=5) as pool:
        for start in range(0, len(entries), 5):
            batch = [
                pool.submit(fetch, root, line) for line in entries[start : start + 5]
            ]
            for future in batch:
                for path in library_paths(future.result(), arch):
                    print(path)


def run(args):
    match args:
        case ["java-proxy"]:
            if options := proxy_options(os.getenv("https_proxy", "")):
                print(options)
        case ["stage", work]:
            stage(Path.cwd(), Path(work))
        case ["mpv-apple", root, arch]:
            libraries(Path(root), arch)
        case ["runtime", name]:
            print(runtime(json.load(sys.stdin), name))
        case _:
            raise ValueError(
                "Usage: scripts/ci mobile java-proxy | stage WORK | mpv-apple ROOT ARCH | runtime NAME"
            )
