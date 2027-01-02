import contextlib
import io
import os
import shutil
import unittest
from pathlib import Path
from tempfile import TemporaryDirectory
from unittest.mock import patch

from tools.ci import checks


class CheckTests(unittest.TestCase):
    def test_pre_push_groups(self):
        for jobs, groups in [
            (set(), []),
            ({"apple"}, []),
            ({"tui"}, ["tui"]),
            ({"mobile", "tui"}, ["mobile", "tui"]),
            (
                {"linux", "mobile", "tui", "bench_linux"},
                ["desktop", "mobile", "tui", "bench"],
            ),
        ]:
            self.assertEqual(checks.pre_push_groups(jobs), groups)

    def test_routing(self):
        self.assertEqual(
            checks.check_args("tui", "fmt"),
            [["--manifest-path", "apps/tui/Cargo.toml", "--check"]],
        )
        self.assertEqual(
            checks.check_args("tui", "clippy"),
            [
                [
                    "--manifest-path",
                    "apps/tui/Cargo.toml",
                    "--locked",
                    "--all-targets",
                    "--no-deps",
                    "--",
                    "-D",
                    "warnings",
                ]
            ],
        )
        for group, mode in [("unknown", "fmt"), ("apple", "clippy"), ("tui", "test")]:
            with self.assertRaises(ValueError):
                checks.check_args(group, mode)
        for mode in ("fmt", "clippy"):
            self.assertFalse(checks.check_args("tui", mode, False))
            self.assertFalse(checks.check_args("bench", mode))
            self.assertEqual(len(checks.check_args("desktop", mode)), 1)
        self.assertEqual(len(checks.check_args("mobile", "clippy")), 4)
        self.assertEqual(
            checks.check_args("mobile", "clippy")[1],
            [
                "--manifest-path",
                "ui/nsh/widgets/Cargo.toml",
                "--all-targets",
                "--no-deps",
                "--",
                "-D",
                "warnings",
            ],
        )
        self.assertEqual(len(checks.check_args("web", "fmt")), 3)
        self.assertEqual(len(checks.check_args("web", "clippy")), 3)
        self.assertEqual(
            len(checks.check_args("mobile", "clippy", has_android_target=True)), 7
        )
        with TemporaryDirectory() as directory:
            root = Path(directory)
            snapshot = checks.Snapshot(root, root, root, None, {})
            checks.check("tui", "fmt", snapshot)
            checks.check("tui", "clippy", snapshot)

    def test_python_tools(self):
        with (
            TemporaryDirectory() as directory,
            contextlib.redirect_stdout(io.StringIO()),
        ):
            root = Path(directory)
            for tool in checks.TOOLS:
                (root / tool).mkdir(parents=True)
                (root / tool / "__init__.py").touch()
            env = {**os.environ, "PATH": directory}
            checks.python_checks("fmt", root, env)
            self.assertFalse(list(root.rglob("*.pyc")))
            with (
                patch("shutil.which", return_value="ruff"),
                patch.object(checks, "execute") as execute,
            ):
                for mode, flags in [
                    ("fmt", ["format", "--check"]),
                    ("clippy", ["check", "--target-version", "py311"]),
                ]:
                    checks.python_checks(mode, root, env)
                    self.assertEqual(
                        execute.call_args.args[0], ["ruff", *flags, *checks.TOOLS]
                    )
            (root / "tools/packaging/bad.py").write_text("def broken(")
            with self.assertRaises(ValueError):
                checks.python_checks("clippy", root, env)

    @unittest.skipUnless(
        os.name == "posix" and shutil.which("rsync"), "Unix hook with rsync"
    )
    def test_bench_snapshot_checks_exported_sources(self):
        with (
            TemporaryDirectory() as directory,
            contextlib.redirect_stdout(io.StringIO()),
        ):
            root = Path(directory)

            def export(repo, revision, dest, env):
                package = dest / "tools/bench"
                package.mkdir(parents=True)
                (package / "cli.py").write_text(
                    "def broken(" if revision == "invalid" else "pass"
                )

            with (
                patch.object(checks, "export", side_effect=export),
                patch("shutil.which", return_value=None),
                patch.object(
                    checks,
                    "output",
                    side_effect=AssertionError("unexpected Rust toolchain probe"),
                ),
            ):
                checks.check_revision(root, "valid", ["bench"], os.environ.copy())
                with self.assertRaises(ValueError):
                    checks.check_revision(root, "invalid", ["bench"], os.environ.copy())
