import os
import subprocess
import sys
import unittest
from pathlib import Path
from tempfile import TemporaryDirectory

from tools.ci.scope import ALL, BENCH, DESKTOP, MOBILE, affected, classify
from tools.ci.version import PLATFORMS


class ScopeTests(unittest.TestCase):
    def test_affected(self):
        cases = [
            ("docs/readme.md", set()),
            ("website/src/pages/index.astro", set()),
            ("apps/web/nsh/src/live.rs", set()),
            ("apps/tui/src/video.rs", {"tui"}),
            ("apps/tui/tests/accounts.rs", {"tui"}),
            ("apps/tui/Cargo.lock", {"tui"}),
            ("ui/nsh/src/lib.rs", {"mobile", "tui"}),
            ("apps/mobile/client/src/lib.rs", {"mobile", "tui"}),
            ("scripts/web/package-site.py", set()),
            ("README.md", set()),
            (".gitignore", set()),
            ("LICENSE", set()),
            (".github/workflows/release.yml", set()),
            (".github/workflows/preview.yml", set()),
            (".github/publish-release", set()),
            (".github/actions/build-libmpv/action.yml", DESKTOP),
            (".github/actions/install-rustup/action.yml", {"linux"}),
            (
                "assets/icons/iconoir/wifi.svg",
                {"linux", "macos", "windows", "mobile", "tui"},
            ),
            ("apps/tvos/Tests/MediaTests.swift", {"apple"}),
            ("scripts/mobile/tvos", MOBILE),
            ("apps/tvos/Cargo.toml", {"mobile"}),
            (
                "shared/storage/Cargo.toml",
                {"linux", "macos", "windows", "mobile", "tui"},
            ),
            ("scripts/desktop/check-playback", {"linux", "macos"}),
            ("apps/desktop/media-mpv/src/playback/renderer/vulkan/foo.rs", {"linux"}),
            ("scripts/bench", {"bench_linux", "bench_macos"}),
            ("Cargo.lock", DESKTOP),
            ("scripts/mobile/build-libmpv", {"mobile"}),
            ("scripts/libmpv-sources", {"linux", "macos", "windows", "mobile"}),
            ("scripts/desktop/fetch-source", {"linux", "macos", "windows", "mobile"}),
            ("scripts/ci", ALL),
            ("tools/ci/__main__.py", ALL),
            ("tools/ci/tests/test_scope.py", ALL),
            ("scripts/packaging", DESKTOP),
            ("tools/packaging/mpv.py", DESKTOP),
            ("tools/packaging/interpolation.py", DESKTOP),
            ("tools/packaging/requirements.txt", DESKTOP),
            ("tools/packaging/bundle/__init__.py", DESKTOP),
            ("tools/packaging/bundle/windows.py", {"windows"}),
            ("tools/packaging/bundle/macos.py", {"macos"}),
            ("tools/packaging/bundle/linux.py", {"linux"}),
            ("tools/packaging/bundle/linux_deps.py", {"linux"}),
            ("tools/packaging/tests/test_bundle.py", {"windows", "linux"}),
            ("tools/packaging/github.py", {"windows", "linux"}),
        ]
        for path, jobs in cases:
            self.assertEqual(affected(path), jobs, path)

    def test_bench(self):
        for jobs, paths in [
            (
                {"bench_macos"},
                [
                    "platform/macos/footprint.py",
                    "platform/macos/chrome/profile.py",
                    "platform/macos/probe.swift",
                    "showcase/macos.py",
                    "showcase/playback.py",
                    "showcase/danmaku.py",
                ],
            ),
            ({"bench_windows"}, ["platform/windows/__init__.py"]),
            ({"bench_linux", "bench_macos"}, ["perf/apple.py", "benchmark.json"]),
            (
                BENCH,
                [
                    "__init__.py",
                    "__main__.py",
                    "cli.py",
                    "perf/__init__.py",
                    "perf/desktop.py",
                    "showcase/__init__.py",
                    "platform/__init__.py",
                    "platform/contracts.py",
                    "core/data.py",
                    "report/result.py",
                    "tests/test_perf.py",
                ],
            ),
            (
                {"bench_linux"},
                [
                    "android/__init__.py",
                    "platform/linux/__init__.py",
                    "showcase/linux.py",
                    "showcase/android.py",
                    "perf/android.py",
                    "perf/mobile.py",
                    "perf/remote/test.py",
                    "benchmark-android.json",
                ],
            ),
        ]:
            for path in paths:
                self.assertEqual(affected("tools/bench/" + path), jobs, path)

    def test_preview_inputs(self):
        for expected, paths in [
            (
                set(),
                [
                    ".github/workflows/release.yml",
                    "scripts/bench",
                    "tools/bench/__init__.py",
                    "tools/bench/cli.py",
                    "tools/bench/__main__.py",
                    "tools/packaging/github.py",
                    "scripts/desktop/build-rife",
                    "scripts/desktop/check-playback",
                    "README.md",
                    "apps/tvos/Tests/MediaTests.swift",
                    "ui/nsh/tests/guest.rs",
                ],
            ),
            (
                {"desktop"},
                [
                    "ui/gpui/app/src/lib.rs",
                    "apps/tui/src/video.rs",
                    "apps/web/server/src/main.rs",
                    "apps/web/nsh/src/lib.rs",
                    "scripts/desktop/build-libmpv",
                    "tools/packaging/bundle/macos.py",
                    "tools/packaging/mpv.py",
                    "tools/packaging/interpolation.py",
                    "tools/packaging/requirements.txt",
                    "scripts/desktop/linux/AppRun",
                    "Cargo.lock",
                ],
            ),
            ({"android"}, ["apps/android/src/lib.rs", "scripts/mobile/build-libmpv"]),
            ({"ios", "tvos"}, ["apps/tvos/Sources/MediaRelay.swift"]),
            (set(PLATFORMS), ["ui/nsh/src/lib.rs", "shared/media-core/src/lib.rs"]),
            ({"android", "ios", "tvos"}, ["assets/brand/mobile/icon.png"]),
            (
                {"desktop", "android"},
                ["scripts/libmpv-sources", "scripts/desktop/fetch-source"],
            ),
        ]:
            for path in paths:
                self.assertEqual(classify(path)[1], expected, path)

    def test_output_once_with_or_without_redirection(self):
        with TemporaryDirectory() as directory:
            path = Path(directory) / "output"
            env = {**os.environ, "SCOPE": "bench", "GITHUB_OUTPUT": str(path)}
            cmd = [sys.executable, "-B", "-m", "tools.ci", "scope"]
            result = subprocess.check_output(cmd, env=env)
            self.assertEqual(path.read_bytes(), result)
            self.assertEqual(
                result.decode().splitlines(),
                [f"{job}={str(job in BENCH).lower()}" for job in sorted(ALL)],
            )
            with path.open("ab") as stream:
                subprocess.run(cmd, env=env, stdout=stream, check=True)
            self.assertEqual(path.read_bytes(), result * 2)
