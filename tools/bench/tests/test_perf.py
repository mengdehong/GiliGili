import base64
import io
import json
import os
import shlex
import subprocess
import sys
import tempfile
import time
import unittest
from contextlib import redirect_stderr, redirect_stdout
from pathlib import Path
from unittest.mock import patch

from tools.bench.cli import parse_args
from tools.bench.core import json_value, metrics, sha256_file
from tools.bench.perf import apple, mobile, remote, special
from tools.bench.perf import desktop as d
from tools.bench.perf.special import mixed
from tools.bench.report.perf import (
    PerfStore,
    Record,
    Round,
    Scene,
    Special,
    run_import,
    save,
)

TRACE = "giligili.startup attempt=1 stage=MediaReceived elapsed_us=10000\ngiligili.startup attempt=1 stage=FirstFramePaintPass elapsed_us=75000"


class TempCase(unittest.TestCase):
    def setUp(self):
        self.root = Path(self.enterContext(tempfile.TemporaryDirectory()))
        self.store = PerfStore(self.root)
        self.enterContext(redirect_stdout(io.StringIO()))
        self.enterContext(redirect_stderr(io.StringIO()))


class DesktopTests(TempCase):
    def test_opening(self):
        events = "home\nopening 18750 [1200,50000,51000]"
        trace = TRACE.replace(
            "attempt=1 stage=FirstFramePaintPass elapsed_us=75000",
            "attempt=2 stage=FirstFramePaintPass elapsed_us=12000",
        )
        self.assertRaises(ValueError, d.opening, events, trace)
        trace += (
            "\ngiligili.startup attempt=1 stage=FirstFramePaintPass elapsed_us=75000"
        )
        self.assertEqual(
            d.opening(events, trace).values,
            {
                "Detail paint ms": 18.75,
                "Media to frame ms": 65,
                "Max UI delay ms": 51,
                "Delays >50ms": 1,
            },
        )
        self.assertEqual(
            d.window_presented_us(
                "other\ngiligili.startup stage=WindowPresented elapsed_us=142500\n"
            ),
            142500,
        )
        self.assertIsNone(d.window_presented_us(TRACE))

    def test_probe(self):
        self.assertIsNone(d.parse_probe_line("home"))
        self.assertIsNone(d.parse_probe_line("probe-sample-start"))
        self.assertEqual(
            d.parse_probe_line(
                'probe {"Max UI delay ms": 4.25, "Hover outer redraws": 0.0}'
            ),
            {"Max UI delay ms": 4.25, "Hover outer redraws": 0},
        )
        for raw in ("not-json", '{"bad":"str"}', "[1,2]"):
            self.assertRaises(ValueError, d.parse_probe_line, "probe " + raw)
        self.assertEqual(
            d.find_probe_metrics(
                'home\nprobe-sample-start\nprobe {"Visible wakes / s": 5.0}\n'
            ),
            {"Visible wakes / s": 5},
        )

    def test_switch(self):
        def trace(*rows):
            return "\n".join(
                f"giligili.startup attempt={i} stage={key} elapsed_us={us}"
                for i, (begin, cold, end) in enumerate(
                    ((10000, True, 180000), *rows), 1
                )
                for key, us in (
                    ("MediaReceived", begin),
                    ("WorkerStarted" if cold else "WorkerReused", begin + 1000),
                    ("FirstFramePaintPass", end),
                )
            )

        self.assertEqual(
            d.parse_switch_trace(trace((5000, False, 45000), (4000, False, 64000))),
            d.SwitchTrace(0, 50),
        )
        self.assertEqual(
            d.parse_switch_trace(
                trace((5000, True, 85000), (4000, False, 44000), (6000, True, 126000))
            ),
            d.SwitchTrace(2, 80),
        )
        self.assertRaises(ValueError, d.parse_switch_trace, trace((5000, False, 35000)))

    def test_environment(self):
        url = "http://127.0.0.1:9999/video.mp4"
        env = d.configure_perf_env({}, Scene.Hidden.spec(), url)
        self.assertEqual(env["GILIGILI_PERF_VIDEO"], url)
        self.assertEqual(env["GILIGILI_PERF_SCENARIO"], "hidden")
        d.configure_perf_env(env, Scene.Idle.spec(), None)
        for key in ("GILIGILI_PERF_WORKER", "GILIGILI_TRACE_STARTUP"):
            self.assertEqual(env[key], "1")
        for key in ("GILIGILI_PERF_SCENARIO", "GILIGILI_PERF_VIDEO"):
            self.assertNotIn(key, env)

    def test_probe_wait(self):
        log, trace = self.root / "events", self.root / "trace"
        script = """import time
print('probe-sample-start',flush=True)
time.sleep(.1)
print('probe {"Max UI delay ms": 3.5}',end='')"""
        with (
            log.open("wb") as out,
            trace.open("wb") as err,
            subprocess.Popen(
                [sys.executable, "-B", "-c", script], stdout=out, stderr=err
            ) as child,
        ):
            start = time.monotonic()
            d.wait_for_probe_sample_start(child, log, trace, False, start, 5)
            self.assertEqual(
                d.wait_for_probe_result(child, log, trace, False, start, 5),
                {"Max UI delay ms": 3.5},
            )
        trace.write_text(
            "giligili.startup attempt=1 stage=PlaybackFailed elapsed_us=12000\n"
        )
        with (
            log.open("wb") as out,
            subprocess.Popen(
                [sys.executable, "-B", "-c", "import time;time.sleep(2)"], stdout=out
            ) as child,
        ):
            try:
                self.assertRaisesRegex(
                    RuntimeError,
                    "本地视频起播失败",
                    d.wait_for_probe_result,
                    child,
                    log,
                    trace,
                    True,
                    time.monotonic(),
                    5,
                )
            finally:
                child.kill()

    def test_dll_staging(self):
        binary = self.root / "examples/perf-worker.exe"
        mpv = self.root / "mpv"
        mingw = self.root / "mingw"
        binary.parent.mkdir()
        binary.touch()
        (mpv / "bin").mkdir(parents=True)
        mingw.mkdir()
        files = [mpv / "bin/libmpv-2.dll", mingw / "vulkan-1.dll"]
        for f in files:
            f.write_bytes(b"new")
        d.stage_windows_playback_dlls_from(binary, None, mingw)
        for f in files:
            self.assertFalse((binary.parent / f.name).exists())
        d.stage_windows_playback_dlls_from(binary, mpv, mingw)
        for f in files:
            f.write_bytes(b"updated")
        d.stage_windows_playback_dlls_from(binary, mpv, mingw)
        for f in files:
            self.assertEqual((binary.parent / f.name).read_bytes(), b"new")

    def test_bundle_python_packaging(self):
        def fake(cmd):
            self.assertEqual(
                cmd[:6],
                [sys.executable, "-B", "-m", "tools.packaging", "bundle", d.HOST],
            )
            cmd[7].write_bytes(b"x" * 42)

        for host in ("linux", "macos", "windows"):
            with (
                patch.object(d, "HOST", host),
                patch.dict(
                    os.environ, GILIGILI_MPV_DIR="mpv", GILIGILI_MINGW_DIR="mingw"
                ),
                patch.object(d.core, "read_command", fake),
            ):
                self.assertEqual(
                    d.bundle_package("binary", "resources").values["Installer MB"],
                    0.000042,
                )

    def test_mixed_fixture(self):
        mixed.generate(self.root)
        self.assertEqual(
            sha256_file(self.root / "segment.pb"),
            "1fd3b368f7338f16f6ab2fdd4552fe924516fccaaa92384fe0fbdfd3fe171462",
        )

    def test_special_intervals(self):
        samples = []
        for i in range(73):
            p = metrics.ProcessSample(
                metrics.ProcessIdentity(1, 0), 100000000, 0, i * 10000000, 0
            )
            samples.append(
                metrics.sample(
                    i * 0.05,
                    0,
                    metrics.Phase.Steady,
                    [p],
                    samples[-1] if samples else None,
                )
            )
        events = 'probe-sample-end\nprobe {"test":1}\nprobe-intervals ' + json.dumps(
            [10000] * 360
        )
        entry = special.summarize(Special.Comments, events, samples)
        self.assertEqual(entry.values["Scroll FPS"], 100)
        self.assertEqual(entry.values["P95 ms"], 10)
        self.assertEqual(entry.values["CPU ms/step"], 2)


class MobileTests(TempCase):
    def test_import(self):
        app = self.root / "Example.app"
        app.mkdir()
        (app / "app").write_bytes(bytes(256))
        path = self.root / "report.json"
        args = parse_args(["perf", "ios", "--only", "package,idle", "--out", str(path)])

        def collect(plan, _):
            self.assertEqual((plan.scene, plan.runs), (Scene.Idle, 3))
            return [Round({"CPU %": 17}) for _ in range(plan.runs)]

        mobile.run(args, "ios-sim", "1", {"runtime": "ios-simulator"}, app, collect)
        run_import(self.store, path, "ios-sim", True)
        report = self.store.load_baseline("ios-sim")
        self.assertEqual(report["package"].rounds[0].values["Installer MB"], 0.000256)
        self.assertEqual(report["idle"].conditions["sample_s"], 20)

    def test_launch(self):
        sim = apple.Simulator(
            self.root / "runtime/Devices",
            self.root,
            "simulator",
            "io.github.giligili.tv",
        )
        with sim.log_directory() as tmp:
            cmd, env = sim.launch(mobile.Plan(Scene.Startup, 1, None, 0, 1), Path(tmp))
            for key in ("stdout", "stderr"):
                path = Path(tmp) / key
                self.assertTrue(path.is_file())
                self.assertIn(f"--{key}={path}", cmd)
            self.assertEqual(env["SIMCTL_CHILD_GILIGILI_PERF_SCENE"], "startup")

    def test_ready(self):
        for text, expected in ((TRACE, 65), ("[mpv-test] firstFrameMs=92.5", 92.5)):
            self.assertEqual(
                apple.opening("", text).values["Media to frame ms"], expected
            )
        trace = self.root / "stderr"
        trace.write_text(
            "giligili.startup stage=WindowPresented elapsed_us=142500\nhome\n"
        )
        self.assertEqual(
            apple.wait_ready(self.root, Scene.Startup, 0).values["Window ms"], 142.5
        )
        self.assertIsNone(apple.wait_ready(self.root, Scene.Idle, 0))
        self.assertRaises(ValueError, apple.wait_ready, self.root, Scene.Hd, 0)
        trace.write_text("playing 1.0\nplayback stopped\n")
        self.assertRaises(ValueError, apple.wait_ready, self.root, Scene.Hd, 0)

    def test_metrics(self):
        samples = []
        for i in range(3):
            p = metrics.ProcessSample(
                metrics.ProcessIdentity(1, 1),
                (100 + i * 10) * 1000000,
                150000000,
                i * 200000000,
                0,
            )
            samples.append(
                metrics.sample(
                    i, 0, metrics.Phase.Steady, [p], samples[-1] if samples else None
                )
            )
        entry, key = apple.usage(samples)
        self.assertEqual(entry.values, {"CPU %": 20, "Memory MB": 110})
        self.assertEqual(key, "phys_footprint_mb")
        for s in samples:
            s.tree_footprint_bytes = None
        self.assertEqual(apple.usage(samples)[1], "rss_mb")


def fixture():
    def rec(*rows):
        return Record("1.0.0", "abc", "2026-01-01-120000", {}, [Round(v) for v in rows])

    return {
        "package": rec({"Installer MB": 21.8}),
        "startup": rec({"Window ms": 140}, {"Window ms": 160}),
        "idle": rec({"CPU %": 0.4, "Memory MB": 110.2}),
        "opening": rec({"Media to frame ms": 62.5}),
    }


def parse(*args):
    with patch.dict(os.environ, clear=True):
        return parse_args(["perf", "remote", *args])


class RemoteTests(TempCase):
    def test_prompts(self):
        out = io.BytesIO()
        prompts = remote.PlaybackPrompts(out)
        hint = (remote.PLAYBACK_PROMPT + "http://127.0.0.1:5017/video.mp4\n").encode()
        for data in (
            b"other\n",
            hint.replace(b"5017", b"65536"),
            hint.replace(b".mp4", b".mp4?token=private"),
            hint[:5],
            hint[5:],
        ):
            prompts.write(data)
        self.assertEqual(out.getvalue(), hint)

    def test_plans(self):
        linux = parse("--host-os", "linux")
        self.assertEqual(remote.plans(linux)[0].profile, "linux-x86_64-weston")
        self.assertEqual(
            remote.plans(parse("--host-os", "macos"))[0].profile, "macos-aarch64-native"
        )
        for target in (
            "macos-ssh",
            "tvos-sim",
            "ios-sim",
            "windows-vm",
            "android",
            "linux-weston",
        ):
            self.assertRaises(
                ValueError,
                remote.plan,
                linux,
                target,
                "macos" if target == "linux-weston" else "linux",
            )
        args = parse(
            *[
                "--targets",
                "all",
                "--host-os",
                "linux",
                "--ssh-host",
                "mac.example",
                "--ssh-repo",
                "~/src/giligili",
                "--linux-host",
                "linux.example",
                "--linux-repo",
                "/srv/giligili",
                "--win-vm",
                "windows-test",
                "--win-repo",
                "D:/work/giligili",
                "--android-serial",
                "emulator-5588",
                "--engine",
                "mpv",
                "--only",
                "startup,idle",
                "--runs",
                "2",
            ]
        )
        plans = remote.plans(args)
        self.assertEqual(len(plans), 7)
        self.assertEqual(
            [plans[i].label() for i in (0, 2, 3)],
            ["local", "ssh:mac.example", "qga:windows-test"],
        )
        self.assertEqual(
            remote.plan(args, "windows-vm", "macos").label(),
            "ssh:linux.example+qga:windows-test",
        )
        self.assertEqual(plans[4].profile, "android-emulator-5588-mpv")
        self.assertEqual(plans[4].args[:3], ["android", "--serial", "emulator-5588"])
        self.assertEqual([p.args[0] for p in plans[5:]], ["tvos", "ios"])
        (phone,) = remote.plans(
            parse(
                "--targets",
                "android,android",
                "--host-os",
                "linux",
                "--android-device=--ace3",
            )
        )
        self.assertEqual(phone.profile, "android-ace3-exo")

    def test_invalid(self):
        for line in (
            "--targets unknown",
            "--targets linux-local,linux-weston --profile single",
            "--targets android --android-device ace3 --android-serial emulator-5588",
            "--targets android --android-device=--help",
            "--targets android --android-serial usb",
            "--remote-env BAD",
            "--remote-env 1BAD=x",
            "--remote-env NAME=bad\nvalue",
            "--win-user bad\nuser",
            "--targets macos-ssh --host-os linux --ssh-host=-oProxyCommand --ssh-repo ~/repo",
        ):
            self.assertRaises(ValueError, remote.plans, parse(*line.split(" ")))

    def test_ssh(self):
        args = parse(
            "--targets",
            "ios-sim",
            "--host-os",
            "linux",
            "--ssh-host",
            "mac.example",
            "--ssh-repo",
            "~/src/my repo",
            "--remote-env",
            "CARGO_PROFILE_DIST_LTO=thin",
            "--remote-env",
            "CUSTOM_FLAG=hello '$world'",
            "--baseline",
            "--only",
            "startup,idle",
        )
        calls = []

        def runner(cmd, op):
            calls.append(op)
            self.assertEqual(cmd[0], "ssh")
            self.assertIn('"$HOME"/', cmd[-1])
            argv = shlex.split(cmd[-1])
            if op == remote.Operation.Measure:
                self.assertEqual(
                    argv[:9],
                    [
                        "cd",
                        "$HOME/src/my repo",
                        "&&",
                        "env",
                        *args.remote_env,
                        "scripts/bench",
                        "perf",
                        "ios",
                    ],
                )
                return b""
            self.assertEqual(
                argv, ["cat", "$HOME/src/my repo/outputs/perf/latest/ios-sim.json"]
            )
            return json.dumps(json_value(fixture())).encode()

        data = remote.plans(args)[0].collect(self.store, args, runner)
        self.assertEqual(len(calls), 2)
        self.assertEqual(
            remote.summary(self.store.load_baseline("ios-sim")), remote.summary(data)
        )
        scenes, info = remote.summary(data)
        self.assertEqual(scenes, "package,startup,idle,opening")
        self.assertEqual(
            info, "pkg=21.8MB, start=150.0ms, idle=0.4%/110.2MB, open=62.5ms"
        )
        self.assertIn(
            "start=150.0ms",
            remote.table([["ios-sim", "ios-sim", "local", "ok", scenes, info]]),
        )

    def test_local_import(self):
        args = parse(
            "--targets",
            "android",
            "--host-os",
            "linux",
            "--android-serial",
            "emulator-5588",
            "--baseline",
        )
        item = remote.plans(args)[0]
        save(self.store.latest_path(item.profile), fixture())

        def fail(cmd, op):
            raise RuntimeError("collector failed")

        self.assertRaises(RuntimeError, item.collect, self.store, args, fail)
        self.assertEqual(self.store.load_baseline(item.profile), {})

        def success(cmd, op):
            self.assertEqual(
                cmd[:6], [sys.executable, "-B", "-m", "tools.bench", "perf", "android"]
            )
            return b""

        data = item.collect(self.store, args, success)
        self.assertEqual(
            remote.summary(data), remote.summary(self.store.load_baseline(item.profile))
        )

    def guest(self, via):
        args = parse(
            "--targets",
            "windows-vm",
            "--host-os",
            "macos" if via else "linux",
            "--linux-host",
            "linux.example",
            "--win-vm",
            "windows-test",
            "--win-repo",
            r"D:\work\giligili",
            "--win-user",
            "alice",
            "--remote-env",
            "FLAG=quoted 'text'",
            "--only",
            "startup,idle",
            "--runs",
            "2",
        )
        item = remote.plans(args)[0]
        raw = json.dumps(json_value(fixture())).encode()
        calls = []

        def runner(cmd, op):
            self.assertEqual(cmd[0], "ssh" if via else "virsh")
            request = json.loads(shlex.split(cmd[-1])[-1] if via else cmd[-1])
            key = request["execute"]
            payload = request["arguments"]
            calls.append(key)
            if key == "guest-exec":
                script = base64.b64decode(payload["arg"][5]).decode("utf-16le")
                config = json.loads(
                    base64.b64decode(script.splitlines()[0].split("'")[1])
                )
                self.assertEqual(config["user"], "alice")
                self.assertEqual(config["env"], ["FLAG=quoted 'text'"])
                self.assertEqual(
                    config["args"],
                    [
                        "--profile",
                        "windows-x86_64-vm",
                        "--only",
                        "startup,idle",
                        "--runs",
                        "2",
                    ],
                )
                for text in (
                    "-LogonType Interactive",
                    "& python -B -m tools.bench perf @perfArgs",
                    "& py -3 -B -m tools.bench perf @perfArgs",
                ):
                    self.assertIn(text, script)
                reply = {"pid": 42}
            elif key == "guest-exec-status":
                self.assertEqual(payload["pid"], 42)
                reply = {"exited": True, "exitcode": 0}
            elif key == "guest-file-open":
                self.assertEqual(
                    payload["path"],
                    r"D:\work\giligili\outputs\perf\latest\windows-x86_64-vm.json",
                )
                reply = 88
            elif key == "guest-file-read":
                self.assertEqual(payload["handle"], 88)
                if via:
                    raise RuntimeError("read error")
                part = raw[:25] if len(calls) == 4 else raw[25:]
                reply = {
                    "count": len(part),
                    "buf-b64": base64.b64encode(part).decode(),
                    "eof": len(calls) == 5,
                }
            else:
                self.assertEqual(key, "guest-file-close")
                self.assertEqual(payload["handle"], 88)
                self.assertEqual(op, remote.Operation.Close)
                self.assertFalse(self.store.latest_path(item.profile).exists())
                reply = {}
            return json.dumps({"return": reply}).encode()

        if via:
            self.assertRaises(RuntimeError, item.collect, self.store, args, runner)
        else:
            data = item.collect(self.store, args, runner)
            self.assertEqual(len(calls), 6)
            self.assertEqual(
                remote.summary(data),
                remote.summary(self.store.load_latest(item.profile)),
            )
        self.assertEqual(calls[-1], "guest-file-close")

    def test_guest(self):
        self.guest(False)

    def test_failed_guest_read(self):
        self.guest(True)
