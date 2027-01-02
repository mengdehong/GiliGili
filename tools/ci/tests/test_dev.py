import os
import shutil
import subprocess
import sys
import time
import unittest
from pathlib import Path
from tempfile import TemporaryDirectory

linux = unittest.skipUnless(sys.platform == "linux", "Linux only")


def script(path, body):
    path.write_text("#!/bin/sh\n" + body + "\n")
    path.chmod(0o700)


@unittest.skipUnless(os.name == "posix", "Unix only")
class DevTests(unittest.TestCase):
    def setUp(self):
        temp = TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name).resolve()
        scripts = self.root / "scripts/mobile"
        scripts.mkdir(parents=True)
        source = Path(__file__).resolve().parents[3] / "scripts/mobile"
        for name in ("dev", "nsh.rev"):
            shutil.copy(source / name, scripts / name)
        self.dev = scripts / "dev"
        self.mobile = self.root / "outputs/mobile"
        self.tools = self.mobile / "toolchains/sdk/emulator"
        self.tools.mkdir(parents=True)
        (self.mobile / "toolchains/sdk/system-images/android-36/default/x86_64").mkdir(
            parents=True
        )
        avd = self.mobile / "runtime/android/avd"
        avd.mkdir(parents=True)
        (avd / "GiliGiliTablet.ini").touch()
        script(self.tools / "adb", 'test "$*" = start-server')
        script(self.tools / "emulator", r'printf "%s\n" "$@"')

    def command(self, *args, **env):
        return {
            "args": ["bash", self.dev, *args],
            "env": {"PATH": "/usr/bin:/bin", **env},
            "cwd": self.root,
        }

    def launch(self, *args, **env):
        return subprocess.run(
            **self.command(*args, **env),
            stdin=subprocess.DEVNULL,
            capture_output=True,
            text=True,
            check=False,
            timeout=10,
        )

    def output(self, *args, **env):
        result = self.launch(*args, **env)
        self.assertEqual(result.returncode, 0, result.stderr)
        return result.stdout

    def test_toolchain_overrides(self):
        def environment(**env):
            return {
                k: Path(v)
                for k, v in (
                    line.split("=", 1)
                    for line in self.output("run", "env", **env).splitlines()
                )
            }

        env = environment()
        for key, path in {
            "HOME": "runtime/home",
            "ANDROID_AVD_HOME": "runtime/android/avd",
            "ANDROID_HOME": "toolchains/sdk",
            "RUSTUP_HOME": "toolchains/rustup",
            "CARGO_HOME": "toolchains/cargo",
            "GRADLE_USER_HOME": "build/gradle",
            "CARGO_TARGET_DIR": "build/target",
            "TMPDIR": "tmp",
        }.items():
            self.assertEqual(env[key], self.mobile / path)
        self.assertEqual(
            {p.name for p in self.mobile.iterdir()},
            {"toolchains", "runtime", "build", "tmp"},
        )
        shared = self.root / "shared"
        (shared / "toolchains/sdk").mkdir(parents=True)
        (shared / "avd").mkdir()
        changed = environment(
            GILIGILI_TOOLCHAINS_DIR=shared / "toolchains",
            GILIGILI_AVD_HOME=shared / "avd",
        )
        self.assertEqual(changed["ANDROID_HOME"], shared / "toolchains/sdk")
        self.assertEqual(changed["RUSTUP_HOME"], shared / "toolchains/rustup")
        self.assertEqual(changed["ANDROID_AVD_HOME"], shared / "avd")
        for key in ("CARGO_TARGET_DIR", "GRADLE_USER_HOME"):
            self.assertEqual(changed[key], env[key])

    def test_install_precedence(self):
        script(self.tools / "adb", 'if [ "$3" = install ]; then echo "$5"; fi')
        name = "GiliGili-debug-x86_64.apk"
        apk = self.mobile / "tmp/builds/a" / name
        apk.parent.mkdir(parents=True)
        apk.touch()
        for task, args, expected in [
            ("a", [], apk),
            ("a", ["custom.apk"], Path("custom.apk")),
            ("b", [], self.root / "dist" / name),
        ]:
            self.assertEqual(
                Path(
                    self.output(
                        "install", "emulator-5588", *args, CODEX_THREAD_ID=task
                    ).strip()
                ),
                expected,
            )

    def test_avd_window_audio(self):
        args = ("avd", "tablet")
        for window, audio in [(False, False), (True, False), (True, True)]:
            env = {}
            if window:
                env["GILIGILI_AVD_WINDOW"] = "1"
            if audio:
                env["GILIGILI_AVD_AUDIO"] = "1"
            options = self.output(*args, **env).splitlines()
            self.assertEqual(options[:3], ["@GiliGiliTablet", "-port", "5588"])
            self.assertEqual("-no-window" in options, not window)
            self.assertEqual("-no-audio" in options, not audio)
            self.assertNotIn("", options)
        for key in ("GILIGILI_AVD_WINDOW", "GILIGILI_AVD_AUDIO"):
            result = self.launch(*args, **{key: "bad"})
            self.assertNotEqual(result.returncode, 0)
            self.assertFalse(result.stdout)

    def test_readonly_avd(self):
        options = self.output("avd", "tablet", "readonly").splitlines()
        self.assertEqual(options[:3], ["@GiliGiliTablet", "-port", "5590"])
        self.assertIn("-read-only", options)
        self.assertNotEqual(self.launch("avd", "phone", "readonly").returncode, 0)

    def test_orientation(self):
        script(
            self.tools / "adb",
            r"""if [ "$3 $4 $5" = "shell wm size" ]; then
    printf "Physical size: %s\r\n" "$SIZE"
else
    printf "%s\n" "$*"
fi""",
        )
        prefix = "-s emulator-5588 shell settings put system"
        for size, mode, expected in [
            ("2560x1600", "landscape", 0),
            ("2560x1600", "portrait", 1),
            ("1080x2400", "landscape", 1),
            ("1080x2400", "portrait", 0),
        ]:
            result = self.output("orient", "emulator-5588", mode, SIZE=size)
            self.assertEqual(
                result,
                f"{prefix} accelerometer_rotation 0\n{prefix} user_rotation {expected}\n",
            )
        self.assertEqual(
            self.output("orient", "emulator-5588", "auto"),
            f"{prefix} accelerometer_rotation 1\n",
        )

    @linux
    def test_boot_and_screenshot(self):
        script(
            self.tools / "adb",
            r"""if [ "$3" = wait-for-device ]; then exit 0; fi
if [ "$3 $4" = "shell getprop" ]; then printf "1\r\n"; exit 0; fi
if [ "$3 $4" = "exec-out screencap" ]; then printf "\211PNG\r\n"; exit 0; fi
exit 1""",
        )
        self.output("wait", "emulator-5588", "5")
        self.output("screenshot", "emulator-5588", "shots/tablet.png")
        self.assertEqual((self.root / "shots/tablet.png").read_bytes(), b"\x89PNG\r\n")

    @linux
    def test_instrument_avd_identity(self):
        script(self.dev.parent / "media-fixtures", "exit 42")
        script(
            self.tools / "adb",
            r"""case "$3 $4 $5" in
    "shell getprop ro.boot.qemu.avd_name") printf "%s\r\n" "$PROP";;
    "emu avd name") printf "%s\r\n" "$EMU";;
    *) exit 1;;
esac""",
        )

        def launch(prop, emu):
            return self.launch("instrument", "emulator-5588", PROP=prop, EMU=emu)

        self.assertEqual(launch("GiliGiliTablet", "").returncode, 42)
        self.assertEqual(launch("", "GiliGiliTablet").returncode, 42)
        foreign = launch("Pixel_8_API_35", "")
        self.assertEqual(foreign.returncode, 1)
        self.assertIn("Unexpected emulator Pixel_8_API_35", foreign.stderr)

    @linux
    def test_parallel_build_slot_reuse(self):
        script(
            self.tools / "cargo",
            '''echo "target=$CARGO_TARGET_DIR jobs=$CARGO_BUILD_JOBS"
read -r code || exit 0
exit "$code"''',
        )

        def stop(child):
            if child.poll() is None:
                child.kill()
            child.communicate(timeout=5)

        def start(task, custom=False):
            path = self.root / f"{task}-{custom}.log"
            args = ["--target-dir", "custom"] if custom else []
            with path.open("w") as log:
                child = subprocess.Popen(
                    **self.command("run", "cargo", "test", *args, CODEX_THREAD_ID=task),
                    stdin=subprocess.PIPE,
                    stdout=log,
                    stderr=log,
                    text=True,
                )
            self.addCleanup(stop, child)
            return child, path

        def wait_for(build, needle):
            deadline = time.monotonic() + 5
            while time.monotonic() < deadline:
                for line in build[1].read_text().splitlines():
                    if needle in line:
                        return line
                time.sleep(0.02)
            self.fail(f"Missing {needle} in {build[1].read_text()}")

        def target(build):
            line = wait_for(build, "target=")
            self.assertTrue(line.endswith(" jobs=6"))
            return Path(line[7:-7])

        def finish(build, code):
            child = build[0]
            child.communicate(f"{code}\n", timeout=5)
            self.assertEqual(child.returncode, code)

        first = start("a")
        base = target(first)
        self.assertEqual(base, self.mobile / "build/target")
        second = start("b")
        third = start("c")
        reused = target(second)
        self.assertEqual(len({base, reused, target(third)}), 3)
        waiting = start("d")
        wait_for(waiting, "Waiting for a free build slot")
        finish(second, 17)
        self.assertEqual(target(waiting), reused)
        finish(waiting, 0)
        custom = start("d", True)
        self.assertEqual(target(custom), base)
        resumed = start("d")
        wait_for(resumed, "Waiting for a free build slot")
        stop(first[0])
        self.assertEqual(target(resumed), reused)
        finish(third, 0)
        self.assertEqual(target(start("e")), base)
