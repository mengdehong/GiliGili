"""Check emulator switches without creating an AVD or connecting to adb."""
from pathlib import Path
import shutil
import subprocess
import tempfile
import unittest


class LabEmulator(unittest.TestCase):
    def setUp(self):
        work = tempfile.TemporaryDirectory()
        self.addCleanup(work.cleanup)
        root = Path(work.name)
        self.script = root / "scripts/mobile/lab"
        self.script.parent.mkdir(parents=True)
        for name in ("lab", "nsh.rev"):
            shutil.copy2(Path(__file__).resolve().parents[1] / name, self.script.parent)
        lab = root / ".lab"
        for path in ("toolchains/sdk/emulator", "toolchains/sdk/system-images/android-36/default/x86_64", "runtime/android/avd"):
            (lab / path).mkdir(parents=True)
        (lab / "runtime/android/avd/LabTablet.ini").touch()
        for name, body in (
            ("adb", 'test "$*" = start-server'),
            ("emulator", 'printf "%s\\n" "$@"'),
        ):
            tool = lab / "toolchains/sdk/emulator" / name
            tool.write_text("#!/bin/sh\n" + body + "\n")
            tool.chmod(0o700)

    def test_isolated_layout(self):
        lab = self.script.parents[2] / ".lab"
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
            self.assertEqual(Path(env[key]), lab / path)
        self.assertEqual({p.name for p in lab.iterdir()}, {"toolchains", "runtime", "build", "tmp"})

    def options(self, **env):
        result = subprocess.run(
            [self.script, "avd", "tablet"], check=True, capture_output=True,
            text=True, env={"PATH": "/usr/bin:/bin", **env},
        )
        return result.stdout.splitlines()

    def test_headless_default_and_opt_in_devices(self):
        headless = self.options()
        self.assertEqual(headless[:3], ["@LabTablet", "-port", "5588"])
        self.assertIn("-no-window", headless)
        self.assertIn("-no-audio", headless)
        visible = self.options(LAB_AVD_WINDOW="1")
        self.assertNotIn("-no-window", visible)
        self.assertIn("-no-audio", visible)
        interactive = self.options(LAB_AVD_WINDOW="1", LAB_AVD_AUDIO="1")
        self.assertNotIn("-no-window", interactive)
        self.assertNotIn("-no-audio", interactive)
        self.assertNotIn("", interactive)

    def test_invalid_configuration_fails_before_launch(self):
        for key in ("LAB_AVD_WINDOW", "LAB_AVD_AUDIO"):
            with self.assertRaises(subprocess.CalledProcessError):
                self.options(**{key: "bad-argument"})

    def test_related_comparison_requires_an_explicit_account_and_isolated_display(self):
        lab = self.script.parents[2] / ".lab"
        account = lab / "accounts.sqlite3"
        account.touch()
        launcher = lab / "toolchains/sdk/emulator/xvfb-run"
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
        self.assertTrue(Path(lines[0]).is_relative_to(lab / "build"))
        self.assertIn("playback-test,nsh", lines)
        self.assertEqual(lines[-2:], ["--related", "BV1GJ411x7h7"])
