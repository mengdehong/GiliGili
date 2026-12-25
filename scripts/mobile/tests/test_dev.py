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
        desktop = start("d", "desktop", "test")
        self.assertEqual(target(desktop), mobile / "build/desktop-integration")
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

    def test_gpui_backend_runs_filtered_tests_against_the_desktop_sources(self):
        root = self.script.parents[2]
        upstream = root / ".mobile/build/sources/nsh"
        packages = {"nsh-core": "crates/nsh-core", "nsh-platform-gpui": "crates/gpui/nsh-platform-gpui"}
        for directory in ("", *packages.values()):
            (upstream / directory).mkdir(parents=True, exist_ok=True)
            (upstream / directory / "Cargo.toml").write_text("original\n")
        env = {"PATH": "/usr/bin:/bin", "HOME": str(root)}

        def git(*args):
            return subprocess.check_output(["git", *args], cwd=upstream, env=env, text=True).strip()

        git("init", "-q")
        git("add", ".")
        git("-c", "user.name=Fixture", "-c", "user.email=fixture@example.test", "commit", "-qm", "source")
        revision = git("rev-parse", "HEAD")
        self.script.with_name("nsh.rev").write_text(revision)
        for name in packages:
            vendor = root / "vendor" / name
            (vendor / "src").mkdir(parents=True)
            (vendor / "Cargo.toml").write_text(f'[package.metadata.upstream]\nrev = "{revision}"\n')
        (root / "vendor/nsh-platform-gpui/tests").mkdir()
        patch = root / "patches/nsh/gpui.patch"
        patch.parent.mkdir(parents=True)
        patch.write_text("--- a/Cargo.toml\n+++ b/Cargo.toml\n@@ -1 +1 @@\n-original\n+patched\n")
        cargo = root / ".mobile/toolchains/sdk/emulator/cargo"
        cargo.write_text('#!/bin/sh\nprintf "%s\\n" "$@"\n')
        cargo.chmod(0o700)
        args = [self.script, "nsh-gpui", "tests::windows", "--exact"]
        command = subprocess.check_output(args, env=env, text=True).splitlines()
        self.assertEqual(command[-4:], ["--lib", "--", "tests::windows", "--exact"])
        source = Path(command[command.index("--manifest-path") + 1]).parents[2]
        for name, directory in packages.items():
            self.assertTrue((source / directory / "src").samefile(root / "vendor" / name / "src"))
        self.assertTrue((source / packages["nsh-platform-gpui"] / "tests").samefile(
            root / "vendor/nsh-platform-gpui/tests"
        ))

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
        self.assertEqual(lines[lines.index("--features") + 1], "playback-test")
        self.assertEqual(lines[-2:], ["--related", "BV1GJ411x7h7"])
        args = [self.script, "nsh-library", "x11"]
        result = subprocess.run(args, capture_output=True, text=True, check=True, env=env)
        lines = result.stdout.splitlines()
        self.assertEqual(Path(lines[0]), mobile / "build/nsh-desktop-test/library/x11")
        self.assertEqual(lines[lines.index("--features") + 1], "playback-test")
        self.assertEqual(lines[-1], "--library")
        self.assertNotEqual(subprocess.run([*args, "extra"], capture_output=True, env=env).returncode, 0)
        args = [self.script, "nsh-favorites", "x11", "categories"]
        lines = subprocess.check_output(args, env=env, text=True).splitlines()
        self.assertEqual(lines[-2:], ["--favorites", "categories"])
        self.assertNotEqual(subprocess.run([*args, "extra"], capture_output=True, env=env).returncode, 0)
        args = [self.script, "nsh-cached", "x11"]
        self.assertNotEqual(subprocess.run(args, capture_output=True, env=env).returncode, 0)
        result = subprocess.run(
            [*args, "BV1et411b73Z"], capture_output=True, text=True, check=True, env=env
        )
        self.assertEqual(result.stdout.splitlines()[-2:], ["--cached", "BV1et411b73Z"])
        full = [*args, "BV1et411b73Z", "full"]
        lines = subprocess.check_output(full, env=env, text=True).splitlines()
        self.assertEqual(lines[-3:], ["--cached", "BV1et411b73Z", "full"])
        self.assertNotEqual(subprocess.run([*full, "extra"], capture_output=True, env=env).returncode, 0)
        for mode in ("home", "search", "space", "mine", "favorites", "cached", "finished"):
            args = [self.script, f"nsh-{mode}", "x11"]
            if mode in ("space", "cached", "finished"):
                args.append("BV1et411b73Z")
            lines = subprocess.check_output(args, env=env, text=True).splitlines()
            self.assertIn(f"--{mode}", lines)
            self.assertEqual(lines[lines.index("--features") + 1], "playback-test")
