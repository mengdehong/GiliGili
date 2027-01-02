import os
import subprocess
import sys
from pathlib import PurePosixPath

from .version import PLATFORMS

DESKTOP = frozenset(("linux", "macos", "windows"))
MOBILE = frozenset(("mobile", "apple"))
BENCH = frozenset(("bench_linux", "bench_macos", "bench_windows"))
ALL = DESKTOP | MOBILE | BENCH | {"tui"}
SCOPES = {
    "all": ALL,
    "desktop": DESKTOP | {"tui"},
    "mobile": MOBILE,
    "bench": BENCH,
    "tui": {"tui"},
}
IGNORED = {
    ".gitignore",
    ".gitattributes",
    "LICENSE",
    ".github/publish-release",
    ".github/test-release",
    ".github/android-installers",
    ".github/desktop-installers",
    ".github/select-runners",
    *(
        f".github/workflows/{name}.yml"
        for name in (
            "release",
            "preview",
            "website",
            "release-publish",
            "flatpak",
            "microsoft-store",
            "rife",
            "full-tests",
        )
    ),
}


def bench_jobs(path):
    if path.startswith("platform/macos/") or path in {
        "showcase/macos.py",
        "showcase/playback.py",
        "showcase/danmaku.py",
    }:
        return {"bench_macos"}
    if path.startswith("platform/windows/"):
        return {"bench_windows"}
    if path in {"perf/apple.py", "benchmark.json"}:
        return {"bench_linux", "bench_macos"}
    if path.startswith(("core/", "report/", "tests/")) or path in {
        "__init__.py",
        "__main__.py",
        "cli.py",
        "perf/__init__.py",
        "perf/desktop.py",
        "showcase/__init__.py",
        "platform/__init__.py",
        "platform/contracts.py",
    }:
        return BENCH
    return {"bench_linux"}


def affected(path):
    if (
        path.startswith(("docs/", "website/", "apps/web/", "scripts/web/"))
        or ("/" not in path and path.endswith(".md"))
        or path in IGNORED
    ):
        return set()
    if path.startswith("apps/tvos/") and path.endswith(".swift"):
        return {"apple"}
    if path == "scripts/mobile/tvos":
        return MOBILE
    if path.startswith("apps/tui/"):
        return {"tui"}
    if (
        path.startswith(("apps/mobile/client/", "ui/nsh/"))
        and not path.startswith("ui/nsh/tests/")
    ) or path in {"apps/mobile/Cargo.toml", "scripts/mobile/nsh.rev"}:
        return {"mobile", "tui"}
    if path.startswith(
        (
            "apps/android/",
            "apps/mobile/",
            "apps/tvos/",
            "ui/nsh/",
            "patches/nsh/",
            "scripts/mobile/",
            "assets/brand/mobile/",
        )
    ):
        return {"mobile"}
    if path == "Cargo.toml" or path.startswith(
        ("shared/", "vendor/libmpv2-sys/", "assets/")
    ):
        return DESKTOP | {"mobile", "tui"}
    if path in {"scripts/libmpv-sources", "scripts/desktop/fetch-source"}:
        return DESKTOP | {"mobile"}
    if path == "scripts/desktop/check-playback":
        return {"linux", "macos"}
    if path == "scripts/bench":
        return {"bench_linux", "bench_macos"}
    if path == "scripts/ci" or path.startswith("tools/ci/"):
        return ALL
    if path.startswith("tools/bench/"):
        return bench_jobs(path.removeprefix("tools/bench/"))
    if path in {
        "scripts/packaging",
        "tools/packaging/mpv.py",
        "tools/packaging/interpolation.py",
        "tools/packaging/requirements.txt",
        "tools/packaging/bundle/__init__.py",
    }:
        return DESKTOP
    if path.startswith("tools/packaging/"):
        for platform in DESKTOP:
            if path == f"tools/packaging/bundle/{platform}.py":
                return {platform}
        if path == "tools/packaging/bundle/linux_deps.py":
            return {"linux"}
        return {"linux", "windows"}
    if path.startswith(("apps/desktop/", "scripts/desktop/")):
        file = PurePosixPath(path)
        for platform in sorted(DESKTOP):
            if platform in file.parts or file.stem == platform:
                return {platform}
        if path.startswith(
            "apps/desktop/media-mpv/src/playback/renderer/vulkan/"
        ) or path.endswith(("/vulkan.rs", "/wayland.rs")):
            return {"linux"}
        return DESKTOP
    if path in {
        "Cargo.lock",
        ".github/actions/build-libmpv/action.yml",
    } or path.startswith(("ui/gpui/", "vendor/gpui-component/", "tools/")):
        return DESKTOP
    if path in {
        ".github/workflows/linux-libmpv.yml",
        ".github/actions/use-linux-libmpv/action.yml",
        ".github/actions/install-rustup/action.yml",
    }:
        return {"linux"}
    return ALL


def classify(path):
    jobs = affected(path)
    previews = set()
    desktop = path.startswith(
        (
            ".cargo/",
            "apps/desktop/",
            "assets/",
            "shared/",
            "ui/gpui/",
            "vendor/",
            "tools/packaging/bundle/",
            "scripts/desktop/macos/",
            "scripts/desktop/windows/",
            "scripts/desktop/linux/libmpv-",
        )
    ) or path in {
        "Cargo.toml",
        "Cargo.lock",
        "rust-toolchain.toml",
        "tools/packaging/mpv.py",
        "tools/packaging/interpolation.py",
        "tools/packaging/requirements.txt",
        "scripts/libmpv-sources",
        "scripts/desktop/build-libmpv",
        "scripts/desktop/fetch-source",
        "scripts/desktop/linux/AppRun",
        "scripts/desktop/linux/giligili.desktop",
    }
    frontend = (
        path.startswith(
            (
                "apps/tui/",
                "apps/web/server/",
                "apps/web/nsh/src/",
                "apps/web/nsh/web/",
                "apps/web/demo/",
                "apps/mobile/client/",
                "ui/nsh/",
            )
        )
        and not path.startswith("ui/nsh/tests/")
    ) or path in {
        "apps/web/nsh/Cargo.toml",
        "apps/web/nsh/Cargo.lock",
        "apps/web/nsh/build.sh",
        "apps/web/nsh/build.rs",
        "scripts/mobile/nsh.rev",
    }
    if frontend or (desktop and jobs & DESKTOP):
        previews.add("desktop")
    if path.startswith(
        (
            "apps/android/app/src/androidTest/",
            "apps/android/app/src/patchedAndroidTest/",
            "apps/android/app/src/upstreamAndroidTest/",
            "apps/tvos/Tests/",
            "apps/tvos/UITests/",
            "ui/nsh/tests/",
        )
    ):
        return jobs, previews
    shared = path.startswith(
        (
            "apps/mobile/",
            "ui/nsh/",
            "patches/nsh/",
            "assets/brand/mobile/",
            "shared/",
            "vendor/libmpv2-sys/",
        )
    ) or path in {"Cargo.toml", "rust-toolchain.toml", "scripts/mobile/nsh.rev"}
    if (
        shared
        or path.startswith("apps/android/")
        or path
        in {
            "scripts/mobile/dev",
            "scripts/mobile/build-libmpv",
            "scripts/libmpv-sources",
            "scripts/desktop/fetch-source",
        }
    ):
        previews.add("android")
    if shared or path.startswith("apps/tvos/") or path == "scripts/mobile/tvos":
        previews.update(("ios", "tvos"))
    return jobs, previews


def changes(base, head, pre_push=False):
    if (
        not base.strip("0")
        or subprocess.run(
            ["git", "cat-file", "-e", f"{base}^{{commit}}"],
            stderr=subprocess.DEVNULL,
            check=False,
        ).returncode
    ):
        return ALL, set(PLATFORMS)
    if pre_push:
        subprocess.run(["git", "diff", "--check", base, head, "--"], check=True)
    paths = subprocess.check_output(
        ["git", "diff", "--no-renames", "--name-only", "-z", base, head, "--"],
        stderr=subprocess.PIPE,
    )
    jobs, previews = set(), set()
    for path in paths.decode(errors="replace").split("\0"):
        if path:
            checks, ships = classify(path)
            jobs.update(checks)
            previews.update(ships)
    return jobs, previews


def run():
    scope = os.getenv("SCOPE", "")
    values = {}
    if scope in SCOPES:
        jobs = SCOPES[scope]
    elif scope:
        raise ValueError(f"Unknown scope {scope}")
    else:
        base = os.getenv("BASE_SHA") or os.getenv("BEFORE", "")
        jobs, previews = changes(base, os.getenv("GITHUB_SHA", "HEAD"))
        values["preview"] = "desktop" in previews
        values.update({f"preview_{p}": p in previews for p in PLATFORMS})
    values.update({job: job in jobs for job in sorted(ALL)})
    result = "".join(f"{key}={str(value).lower()}\n" for key, value in values.items())
    print(result, end="")
    if output := os.getenv("GITHUB_OUTPUT"):
        with open(output, "a", encoding="utf-8") as stream:
            if not os.path.sameopenfile(stream.fileno(), sys.stdout.fileno()):
                stream.write(result)
