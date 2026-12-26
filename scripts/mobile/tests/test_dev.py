from pathlib import Path
import select
import shutil
import subprocess
import tempfile
import unittest


class MobileDev(unittest.TestCase):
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

    def test_parallel_builds_wait_for_any_slot_and_reuse_it(self):
        mobile = self.script.parents[2] / ".mobile"
        cargo = mobile / "toolchains/sdk/emulator/cargo"
        cargo.write_text('#!/bin/sh\necho "$CARGO_TARGET_DIR $CARGO_BUILD_JOBS"\nread -r code || exit 0\nexit "$code"\n')
        cargo.chmod(0o700)

        def start(task, *args):
            process = subprocess.Popen(
                [self.script, *(args or ("run", "cargo", "test"))],
                stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True,
                env={"PATH": "/usr/bin:/bin", "CODEX_THREAD_ID": task},
            )
            self.addCleanup(process.communicate, timeout=5)
            return process

        def target(process):
            self.assertTrue(select.select([process.stdout], [], [], 5)[0])
            directory, jobs = process.stdout.readline().split()
            self.assertEqual(jobs, "6")
            return Path(directory)

        def queued(task):
            process = start(task)
            self.assertTrue(select.select([process.stderr], [], [], 5)[0])
            self.assertIn("Waiting for a free build slot", process.stderr.readline())
            return process

        first = start("a")
        self.assertEqual(target(first), mobile / "build/target")
        second, third = start("b"), start("c")
        targets = [mobile / "build/target", target(second), target(third)]
        self.assertEqual(len(set(targets)), 3)
        waiting = queued("d")
        second.communicate("17\n", timeout=5)
        self.assertEqual(second.returncode, 17)
        self.assertEqual(target(waiting), targets[1])
        waiting.communicate("0\n", timeout=5)
        custom = start("d", "run", "cargo", "test", "--target-dir", "custom")
        self.assertEqual(target(custom), mobile / "build/target")
        resumed = queued("d")
        first.terminate()
        first.communicate(timeout=5)
        self.assertEqual(target(resumed), targets[1])
        third.communicate("0\n", timeout=5)
        self.assertEqual(target(start("e")), targets[0])

    def test_install_prefers_own_apk_and_respects_explicit_path(self):
        root = self.script.parents[2]
        adb = root / ".mobile/toolchains/sdk/emulator/adb"
        adb.write_text('#!/bin/sh\nif [ "$3" = install ]; then echo "$5"; fi\n')
        name = "GiliGili-debug-x86_64.apk"
        own = root / ".mobile/tmp/builds/a" / name
        own.parent.mkdir(parents=True)
        own.touch()

        def installed(task, *args):
            result = subprocess.run(
                [self.script, "install", "emulator-5588", *args],
                check=True, capture_output=True, text=True,
                env={"PATH": "/usr/bin:/bin", "CODEX_THREAD_ID": task},
            )
            return Path(result.stdout.strip())

        self.assertEqual(installed("a"), own)
        self.assertEqual(installed("a", "custom.apk"), Path("custom.apk"))
        self.assertEqual(installed("b"), root / "dist" / name)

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

    def test_shared_toolchain_overrides_keep_build_isolated(self):
        root = self.script.parents[2]
        shared = root / "shared-mobile"
        (shared / "toolchains/sdk").mkdir(parents=True)
        (shared / "avd").mkdir(parents=True)
        result = subprocess.run(
            [self.script, "run", "env"], check=True, capture_output=True, text=True,
            env={
                "PATH": "/usr/bin:/bin",
                "GILIGILI_TOOLCHAINS_DIR": str(shared / "toolchains"),
                "GILIGILI_AVD_HOME": str(shared / "avd"),
            },
        )
        env = dict(line.split("=", 1) for line in result.stdout.splitlines())
        self.assertEqual(Path(env["ANDROID_HOME"]), shared / "toolchains/sdk")
        self.assertEqual(Path(env["RUSTUP_HOME"]), shared / "toolchains/rustup")
        self.assertEqual(Path(env["ANDROID_AVD_HOME"]), shared / "avd")
        self.assertEqual(Path(env["CARGO_TARGET_DIR"]), root / ".mobile/build/target")
        self.assertEqual(Path(env["GRADLE_USER_HOME"]), root / ".mobile/build/gradle")

    def test_orient_respects_natural_display_aspect(self):
        root = self.script.parents[2]
        log = root / "adb.log"
        adb = root / ".mobile/toolchains/sdk/emulator/adb"
        adb.write_text(
            '#!/bin/sh\n'
            'if [ "$3" = shell ] && [ "$4" = wm ] && [ "$5" = size ]; then\n'
            '  printf "Physical size: %s\\r\\n" "$TEST_SIZE"\n'
            '  exit 0\n'
            'fi\n'
            'printf "%s\\n" "$*" >> "$TEST_LOG"\n'
        )
        for size, mode, expected in (
            ("2560x1600", "landscape", "0"),
            ("2560x1600", "portrait", "1"),
            ("1080x2400", "landscape", "1"),
            ("1080x2400", "portrait", "0"),
        ):
            log.unlink(missing_ok=True)
            subprocess.run(
                [self.script, "orient", "emulator-5588", mode], check=True,
                env={"PATH": "/usr/bin:/bin", "TEST_SIZE": size, "TEST_LOG": str(log)},
            )
            self.assertEqual(
                log.read_text().splitlines(),
                [
                    "-s emulator-5588 shell settings put system accelerometer_rotation 0",
                    f"-s emulator-5588 shell settings put system user_rotation {expected}",
                ],
            )
        log.unlink(missing_ok=True)
        subprocess.run(
            [self.script, "orient", "emulator-5588", "auto"], check=True,
            env={"PATH": "/usr/bin:/bin", "TEST_SIZE": "2560x1600", "TEST_LOG": str(log)},
        )
        self.assertEqual(
            log.read_text().splitlines(),
            ["-s emulator-5588 shell settings put system accelerometer_rotation 1"],
        )

    def test_wait_and_screenshot(self):
        root = self.script.parents[2]
        adb = root / ".mobile/toolchains/sdk/emulator/adb"
        adb.write_text(
            '#!/bin/sh\n'
            'if [ "$3" = wait-for-device ]; then exit 0; fi\n'
            'if [ "$3" = shell ] && [ "$4" = getprop ]; then printf "1\\r\\n"; exit 0; fi\n'
            'if [ "$3" = exec-out ] && [ "$4" = screencap ]; then printf "\\211PNG\\r\\n"; exit 0; fi\n'
            'exit 1\n'
        )
        subprocess.run(
            [self.script, "wait", "emulator-5588", "5"], check=True,
            env={"PATH": "/usr/bin:/bin"},
        )
        out = root / "shots/tablet.png"
        subprocess.run(
            [self.script, "screenshot", "emulator-5588", str(out)], check=True,
            env={"PATH": "/usr/bin:/bin"},
        )
        self.assertEqual(out.read_bytes(), b"\x89PNG\r\n")

    def test_instrument_detects_avd_via_boot_prop_and_rejects_foreign(self):
        root = self.script.parents[2]
        fixtures = self.script.parent / "media-fixtures"
        fixtures.write_text("#!/bin/sh\nexit 42\n")
        fixtures.chmod(0o700)
        adb = root / ".mobile/toolchains/sdk/emulator/adb"
        adb.write_text(
            '#!/bin/sh\n'
            'if [ "$3" = shell ] && [ "$4" = getprop ] && [ "$5" = ro.boot.qemu.avd_name ]; then\n'
            '  printf "%s\\r\\n" "$TEST_PROP_AVD"\n'
            '  exit 0\n'
            'fi\n'
            'if [ "$3" = emu ] && [ "$4" = avd ] && [ "$5" = name ]; then\n'
            '  printf "%s\\r\\n" "$TEST_EMU_AVD"\n'
            '  exit 0\n'
            'fi\n'
            'exit 1\n'
        )
        prop_only = subprocess.run(
            [self.script, "instrument", "emulator-5588"], capture_output=True, text=True,
            env={"PATH": "/usr/bin:/bin", "TEST_PROP_AVD": "GiliGiliTablet", "TEST_EMU_AVD": ""},
        )
        self.assertEqual(prop_only.returncode, 42)
        emu_fallback = subprocess.run(
            [self.script, "instrument", "emulator-5588"], capture_output=True, text=True,
            env={"PATH": "/usr/bin:/bin", "TEST_PROP_AVD": "", "TEST_EMU_AVD": "GiliGiliTablet"},
        )
        self.assertEqual(emu_fallback.returncode, 42)
        foreign = subprocess.run(
            [self.script, "instrument", "emulator-5588"], capture_output=True, text=True,
            env={"PATH": "/usr/bin:/bin", "TEST_PROP_AVD": "Pixel_8_API_35", "TEST_EMU_AVD": ""},
        )
        self.assertEqual(foreign.returncode, 1)
        self.assertIn("Unexpected emulator Pixel_8_API_35", foreign.stderr)
