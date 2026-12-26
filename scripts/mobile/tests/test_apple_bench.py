import json
from pathlib import Path
import sys
import tempfile
import unittest
from unittest.mock import patch

SCRIPTS = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(SCRIPTS))
try:
    import apple_bench
finally:
    sys.path.pop(0)


class AppleBenchParsersAndCommands(unittest.TestCase):
    def test_launch_command_and_env_construction(self):
        sim_set = Path("/tmp/mobile/runtime/Devices")
        cmd = apple_bench.build_launch_command(
            sim_set, "UDID-1234", "io.github.giligili.tv", Path("/tmp/out"), Path("/tmp/err")
        )
        self.assertEqual(
            cmd,
            [
                "xcrun", "simctl", "--set", "/tmp/mobile/runtime/Devices",
                "launch", "--terminate-running-process",
                "--stdout=/tmp/out", "--stderr=/tmp/err",
                "UDID-1234", "io.github.giligili.tv",
            ],
        )
        env = apple_bench.build_launch_env(
            "1080p",
            "http://127.0.0.1:18080/video.mp4",
            base_env={"PATH": "/usr/bin", "SIMCTL_CHILD_GILIGILI_PERF_OLD": "stale"},
        )
        self.assertNotIn("SIMCTL_CHILD_GILIGILI_PERF_OLD", env)
        self.assertEqual(env["SIMCTL_CHILD_GILIGILI_PERF_WORKER"], "1")
        self.assertEqual(env["SIMCTL_CHILD_GILIGILI_TRACE_STARTUP"], "1")
        self.assertEqual(env["SIMCTL_CHILD_GILIGILI_PERF_SCENE"], "1080p")
        self.assertEqual(env["SIMCTL_CHILD_GILIGILI_PERF_VIDEO"], "http://127.0.0.1:18080/video.mp4")
        self.assertEqual(env["SIMCTL_CHILD_no_proxy"], "127.0.0.1")

    def test_simctl_pid_ps_and_footprint_parsers(self):
        self.assertEqual(
            apple_bench.parse_simctl_launch_pid("io.github.giligili.tv: 54321\n", "io.github.giligili.tv"),
            54321,
        )
        self.assertIsNone(
            apple_bench.parse_simctl_launch_pid("io.github.other: 54321\n", "io.github.giligili.tv")
        )
        self.assertAlmostEqual(apple_bench.parse_cputime_seconds("0:01.50"), 1.5)
        self.assertAlmostEqual(apple_bench.parse_cputime_seconds("1:02:03.25"), 3723.25)
        self.assertAlmostEqual(apple_bench.parse_cputime_seconds("1-00:00:02.00"), 86402.0)
        ps = apple_bench.parse_ps_output("  0:02.50  12.4  50000\n")
        self.assertEqual(ps, {"cpu_seconds": 2.5, "cpu_percent": 12.4, "rss_bytes": 51_200_000})
        fp_text = (
            "GiliGili [54321]: 64-bit Footprint: 120,000,000 B (16384 bytes per page)\n"
            "phys_footprint: 125,000,000 B\n"
            "Other [99999]: 64-bit Footprint: 50,000,000 B\n"
        )
        self.assertEqual(apple_bench.parse_footprint_bytes(fp_text, 54321), 125_000_000)
        self.assertEqual(apple_bench.parse_footprint_bytes(fp_text, 99999), 50_000_000)
        self.assertIsNone(apple_bench.parse_footprint_bytes(fp_text, 11111))

    def test_startup_and_opening_parsers(self):
        stderr = "giligili.startup stage=WindowPresented elapsed_us=142500\n"
        self.assertEqual(apple_bench.parse_startup_ms(stderr), 142.5)
        open_stderr = (
            "giligili.startup attempt=1 stage=MediaReceived elapsed_us=10000\n"
            "giligili.startup attempt=1 stage=FirstFramePaintPass elapsed_us=75000\n"
        )
        open_stdout = "home\nopening 18750 [1200,50000,51000]\n"
        parsed = apple_bench.parse_opening_metrics(open_stdout, open_stderr)
        self.assertEqual(
            parsed,
            {
                "Media to frame ms": 65.0,
                "Detail paint ms": 18.75,
                "Max UI delay ms": 51.0,
                "Delays >50ms": 1.0,
            },
        )
        mpv_only = apple_bench.parse_opening_metrics("", "[mpv-test] firstFrameMs=92.5\n")
        self.assertEqual(mpv_only, {"Media to frame ms": 92.5})

    def test_compute_apple_usage_footprint_and_rss_fallback(self):
        samples_fp = [
            (0.0, {"cpu_seconds": 1.0, "cpu_percent": 5.0, "rss_bytes": 150_000_000}, 100_000_000),
            (1.0, {"cpu_seconds": 1.2, "cpu_percent": 5.0, "rss_bytes": 150_000_000}, 110_000_000),
            (2.0, {"cpu_seconds": 1.4, "cpu_percent": 5.0, "rss_bytes": 150_000_000}, 120_000_000),
        ]
        vals, metric = apple_bench.compute_apple_usage(samples_fp)
        self.assertEqual(metric, "phys_footprint_mb")
        self.assertEqual(vals["CPU %"], 20.0)
        self.assertEqual(vals["Memory MB"], 110.0)

        samples_rss = [
            (0.0, {"cpu_seconds": 2.0, "cpu_percent": 8.0, "rss_bytes": 160_000_000}, None),
            (1.0, {"cpu_seconds": 2.1, "cpu_percent": 8.0, "rss_bytes": 170_000_000}, None),
        ]
        vals2, metric2 = apple_bench.compute_apple_usage(samples_rss)
        self.assertEqual(metric2, "rss_mb")
        self.assertEqual(vals2["CPU %"], 10.0)
        self.assertEqual(vals2["Memory MB"], 165.0)

    def test_run_apple_perf_schema_for_tvos_and_ios(self):
        for plat, expected_profile, expected_runtime, bundle_id in (
            ("tvos", "tvos-sim", "tvos-simulator", "io.github.giligili.tv"),
            ("ios", "ios-sim", "ios-simulator", "io.github.giligili.ios"),
        ):
            with self.subTest(platform=plat), tempfile.TemporaryDirectory() as tmp:
                root = Path(tmp)
                pkg = root / "dist" / f"GiliGili-{plat}-release-simulator.app.zip"
                pkg.parent.mkdir(parents=True)
                pkg.write_bytes(b"z" * 18_250_000)
                video = root / "outputs" / "perf" / "fixture.mp4"
                video.parent.mkdir(parents=True)
                video.write_bytes(b"mp4")
                id_file = root / ".mobile" / "runtime" / ("tv-id" if plat == "tvos" else "ios-id")
                id_file.parent.mkdir(parents=True)
                id_file.write_text("SIM-UDID-001\n", encoding="utf-8")

                ps_ticks = [0]

                def fake_runner(command, *, env=None, timeout=60):
                    if command[:2] == ["sw_vers", "-productName"]:
                        return 0, "macOS\n", ""
                    if command[:2] == ["sw_vers", "-productVersion"]:
                        return 0, "15.4\n", ""
                    if command[:3] == ["sysctl", "-n", "machdep.cpu.brand_string"]:
                        return 0, "Apple M5\n", ""
                    if "bootstatus" in command:
                        return 0, "", ""
                    if "launch" in command:
                        stdout_arg = next(a for a in command if a.startswith("--stdout=")).split("=", 1)[1]
                        stderr_arg = next(a for a in command if a.startswith("--stderr=")).split("=", 1)[1]
                        scene = env["SIMCTL_CHILD_GILIGILI_PERF_SCENE"]
                        if scene == "startup":
                            Path(stderr_arg).write_text("giligili.startup stage=WindowPresented elapsed_us=135000\n")
                        elif scene == "opening":
                            Path(stderr_arg).write_text(
                                "giligili.startup attempt=1 stage=MediaReceived elapsed_us=1000\n"
                                "giligili.startup attempt=1 stage=FirstFramePaintPass elapsed_us=51000\n"
                            )
                        elif scene == "idle":
                            Path(stdout_arg).write_text("home\n")
                        else:
                            Path(stdout_arg).write_text("playing 1.0 1920x1080 h264 hw\n")
                        return 0, f"{bundle_id}: 7777\n", ""
                    if "terminate" in command:
                        return 0, "", ""
                    if command[0] == "ps":
                        ps_ticks[0] += 1
                        return 0, f"0:0{ps_ticks[0]}.00 10.0 90000\n", ""
                    if command[0] == "/usr/bin/footprint":
                        return 0, "GiliGili [7777]: 64-bit Footprint: 95,000,000 B\nphys_footprint: 98,500,000 B\n", ""
                    return 0, "", ""

                class FakeServer:
                    def __init__(self, _path):
                        self.port = 19001
                        self.url = "http://127.0.0.1:19001/video.mp4"

                    def __enter__(self):
                        return self

                    def __exit__(self, *_exc):
                        return False

                out_file = root / "outputs" / "perf" / "latest" / f"{expected_profile}.json"
                args = apple_bench.parse_args([
                    "--platform", plat, "--runs", "1", "--out", str(out_file),
                    "--warmup", "0", "--sample-seconds", "0.02", "--interval", "0.01",
                ])
                clock = [10.0]

                def fake_mono():
                    clock[0] += 0.02
                    return clock[0]

                with (
                    patch.object(apple_bench.time, "sleep"),
                    patch.object(apple_bench.time, "monotonic", side_effect=fake_mono),
                    patch.object(apple_bench.bench, "workspace_version", return_value="0.1.24"),
                    patch.object(apple_bench.bench, "git_commit", return_value="def5678"),
                    patch.object(apple_bench.bench, "perf_timestamp", return_value="2026-12-26-102000"),
                ):
                    profile, report, saved = apple_bench.run_apple_perf(
                        args,
                        runner=fake_runner,
                        video_builder=lambda _d, _s: (video, "cafe01"),
                        video_server_factory=FakeServer,
                        root=root,
                        check_host=False,
                    )

                self.assertEqual(profile, expected_profile)
                self.assertEqual(saved, out_file)
                loaded = json.loads(out_file.read_text(encoding="utf-8"))
                self.assertEqual(loaded, report)
                self.assertEqual(set(loaded.keys()), {"package", "startup", "idle", "1080p", "4k", "opening"})
                for scene, rec in loaded.items():
                    self.assertEqual(rec["conditions"]["runtime"], expected_runtime)
                    self.assertEqual(rec["conditions"]["os"], "macOS 15.4")
                    self.assertEqual(rec["conditions"]["chip"], "Apple M5")
                    self.assertEqual(rec["conditions"]["memory_metric"], "phys_footprint_mb")
                self.assertEqual(loaded["package"]["rounds"][0]["values"], {"Installer MB": 18.25})
                self.assertEqual(loaded["startup"]["rounds"][0]["values"], {"Window ms": 135.0})
                self.assertEqual(loaded["opening"]["rounds"][0]["values"], {"Media to frame ms": 50.0})
                self.assertEqual(set(loaded["idle"]["rounds"][0]["values"].keys()), {"CPU %", "Memory MB"})
                self.assertAlmostEqual(loaded["idle"]["rounds"][0]["values"]["Memory MB"], 98.5, places=3)

    def test_host_guard_rejects_non_darwin(self):
        args = apple_bench.parse_args(["--platform", "tvos", "--only", "package"])
        with patch.object(apple_bench.platform, "system", return_value="Linux"):
            with self.assertRaises(apple_bench.AppleBenchError):
                apple_bench.run_apple_perf(args, check_host=True)


if __name__ == "__main__":
    unittest.main()
