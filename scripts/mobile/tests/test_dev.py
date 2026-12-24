"""Check emulator switches without creating an AVD or connecting to adb."""
from pathlib import Path
import shutil
import subprocess
import tempfile
import unittest


class GiliGiliEmulator(unittest.TestCase):
    def setUp(self):
        work = tempfile.TemporaryDirectory()
        self.addCleanup(work.cleanup)
        root = Path(work.name)
        self.script = root / "scripts/mobile/dev"
        self.script.parent.mkdir(parents=True)
        for name in ("dev", "nsh.rev"):
            shutil.copy2(Path(__file__).resolve().parents[1] / name, self.script.parent)
        mobile = root / ".mobile"
        for path in ("toolchains/sdk/emulator", "toolchains/sdk/system-images/android-36/default/x86_64", "runtime/android/avd"):
            (mobile / path).mkdir(parents=True)
        (mobile / "runtime/android/avd/GiliGiliTablet.ini").touch()
        for name, body in (
            ("adb", 'test "$*" = start-server'),
            ("emulator", 'printf "%s\\n" "$@"'),
        ):
            tool = mobile / "toolchains/sdk/emulator" / name
            tool.write_text("#!/bin/sh\n" + body + "\n")
            tool.chmod(0o700)

    def test_isolated_layout(self):
        mobile = self.script.parents[2] / ".mobile"
        result = subprocess.run(
            [self.script, "run", "env"], check=True, capture_output=True, text=True,
            env={"PATH": "/usr/bin:/bin"},
        )
        env = dict(line.split("=", 1) for line in result.stdout.splitlines())
        for key, path in {
            "HOME": "runtime/home", "ANDROID_AVD_HOME": "runtime/android/avd",
            "ANDROID_HOME": "toolchains/sdk", "RUSTUP_HOME": "toolchains/rustup",
            "CARGO_HOME": "toolchains/cargo", "GRADLE_USER_HOME": "build/gradle",
            "CARGO_TARGET_DIR": "build/target", "TMPDIR": "tmp",
        }.items():
            self.assertEqual(Path(env[key]), mobile / path)
        self.assertEqual({p.name for p in mobile.iterdir()}, {"toolchains", "runtime", "build", "tmp"})

    def options(self, **env):
        result = subprocess.run(
            [self.script, "avd", "tablet"], check=True, capture_output=True,
            text=True, env={"PATH": "/usr/bin:/bin", **env},
        )
        return result.stdout.splitlines()

    def test_headless_default_and_opt_in_devices(self):
        headless = self.options()
        self.assertEqual(headless[:3], ["@GiliGiliTablet", "-port", "5588"])
        self.assertIn("-no-window", headless)
        self.assertIn("-no-audio", headless)
        visible = self.options(GILIGILI_AVD_WINDOW="1")
        self.assertNotIn("-no-window", visible)
        self.assertIn("-no-audio", visible)
        interactive = self.options(GILIGILI_AVD_WINDOW="1", GILIGILI_AVD_AUDIO="1")
        self.assertNotIn("-no-window", interactive)
        self.assertNotIn("-no-audio", interactive)
        self.assertNotIn("", interactive)

    def test_invalid_configuration_fails_before_launch(self):
        for key in ("GILIGILI_AVD_WINDOW", "GILIGILI_AVD_AUDIO"):
            with self.assertRaises(subprocess.CalledProcessError):
                self.options(**{key: "bad-argument"})

    def test_related_comparison_requires_an_explicit_account_and_isolated_display(self):
        mobile = self.script.parents[2] / ".mobile"
        account = mobile / "accounts.sqlite3"
        account.touch()
        launcher = mobile / "toolchains/sdk/emulator/xvfb-run"
        launcher.write_text(
            "#!/bin/sh\nset -e\ntest -z \"$WAYLAND_DISPLAY$DISPLAY\"\n"
            'test -d "$GILIGILI_PLAYBACK_OUTPUT"\n'
            'printf "%s\\n" "$GILIGILI_PLAYBACK_OUTPUT" "$@"\n'
        )
        launcher.chmod(0o700)
        args = [self.script, "nsh-related", "x11", "BV1GJ411x7h7"]
        env = {"PATH": "/usr/bin:/bin", "DISPLAY": ":1", "WAYLAND_DISPLAY": "wayland-0"}
        self.assertNotEqual(subprocess.run(args, capture_output=True, env=env).returncode, 0)
        env["GILIGILI_TEST_ACCOUNTS"] = str(account)
        result = subprocess.run(args, capture_output=True, text=True, check=True, env=env)
        lines = result.stdout.splitlines()
        self.assertTrue(Path(lines[0]).is_relative_to(mobile / "build"))
        self.assertIn("playback-test,nsh", lines)
        self.assertEqual(lines[-2:], ["--related", "BV1GJ411x7h7"])
        args = [self.script, "nsh-library", "x11"]
        result = subprocess.run(args, capture_output=True, text=True, check=True, env=env)
        lines = result.stdout.splitlines()
        self.assertEqual(Path(lines[0]), mobile / "build/nsh-desktop-test/library/x11")
        self.assertEqual(lines[-1], "--library")
        self.assertNotEqual(subprocess.run([*args, "extra"], capture_output=True, env=env).returncode, 0)
        args = [self.script, "nsh-cached", "x11"]
        self.assertNotEqual(subprocess.run(args, capture_output=True, env=env).returncode, 0)
        result = subprocess.run(
            [*args, "BV1et411b73Z"], capture_output=True, text=True, check=True, env=env
        )
        self.assertEqual(result.stdout.splitlines()[-2:], ["--cached", "BV1et411b73Z"])
