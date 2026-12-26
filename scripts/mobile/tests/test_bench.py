import importlib.util
import io
import json
import os
from pathlib import Path
import stat
import sys
import tempfile
import unittest
from unittest.mock import patch

SPEC = importlib.util.spec_from_file_location("mobile_bench", Path(__file__).resolve().parents[1] / "bench.py")
bench = importlib.util.module_from_spec(SPEC)
sys.modules[SPEC.name] = bench
SPEC.loader.exec_module(bench)


class Parsers(unittest.TestCase):
    def test_start_reports_actual_launch_state_and_missing_metrics(self):
        result = bench.parse_start("Status: ok\nLaunchState: WARM\nActivity: secret/path\nThisTime: 12\nTotalTime: 34\nWaitTime: 56\n")
        self.assertEqual(result, {"status": "ok", "launch_state": "warm", "activity_ms": 12, "total_ms": 34, "wait_ms": 56})
        self.assertIsNone(bench.parse_start("Permission Denial")['total_ms'])
        self.assertNotIn("secret", json.dumps(result))

    def test_home_timing_requires_one_in_window_commit_and_does_not_save_boot_time(self):
        row = "home boot=391249 source=snapshot prior=94 setup=21 ready=85 submitted=110"
        self.assertEqual(bench.uptime_ms("391.24 2273.44\n"), 391240)
        self.assertIsNone(bench.uptime_ms("391.24 private"))
        page = bench.parse_home("secret\n" + row, 391220, 391240, True)
        self.assertEqual(page, {"source": "snapshot", "activity_setup_ms": 21, "viewable_ms": 85,
                                "submitted_ms": 110, "since_process_ms": 204})
        self.assertIsNone(bench.parse_home(row, 391220, 391240, False)["since_process_ms"])
        for before, after in [(None, 391240), (391250, 392000), (390000, 391230), (391240, 391230)]:
            self.assertIsNone(bench.parse_home(row, before, after, True))
        for invalid in [row + "\n" + row, row + " token", row.replace("snapshot", "private"),
                        row.replace("85", "10"), row.replace("110", "78")]:
            self.assertIsNone(bench.parse_home(invalid, 391220, 391240, True))
        starts = [{"total_ms": 55, "activity_ms": None, "valid_for_requested_kind": True, "home": page},
                  {"total_ms": 0, "activity_ms": None, "valid_for_requested_kind": False, "home": page}]
        summary = bench.summarize([], starts)
        self.assertEqual(summary["startup_total_ms"]["median"], 55)
        self.assertEqual(summary["home_by_source"]["snapshot"]["submitted_ms"]["count"], 1)
        self.assertEqual(summary["startup_excluded"], 1)

    def test_proc_handles_spaces_and_parentheses_in_process_name(self):
        fields = ["S"] + ["0"] * 23
        fields[11], fields[12], fields[19] = "125", "75", "123456"
        self.assertEqual(bench.parse_proc("999 (private (name) value) " + " ".join(fields)), (200, 123456))
        self.assertIsNone(bench.parse_proc("Permission denied"))
        self.assertIsNone(bench.parse_proc("1 (x) malformed"))

    def test_cpu_fallbacks_use_headers_and_exact_process(self):
        text = "PID USER PR NI VIRT RES SHR S %CPU %MEM TIME+ ARGS\n777 u0 20 0 0 0 0 S 125.5 1 0 private\n"
        self.assertEqual(bench.parse_top(text, 777), 125.5)
        self.assertIsNone(bench.parse_top(text, 77))
        self.assertEqual(bench.parse_cpuinfo("  4.2% 777/private.app: 2% user + 2.2% kernel\n", 777), 4.2)
        self.assertIsNone(bench.parse_cpuinfo(" 4.2% 1777/private.app: 2% user", 777))

    def test_memory_preserves_kib_and_unknowns(self):
        memory = bench.parse_memory("TOTAL PSS: 12,345 TOTAL RSS: 42,000 TOTAL SWAP PSS: 123\nNative Heap: 321\nJava Heap: 222\nGraphics: 111")
        self.assertEqual(memory["pss_kib"], 12345)
        self.assertEqual(memory["rss_kib"], 42000)
        self.assertEqual(memory["native_heap_pss_kib"], 321)
        self.assertTrue(all(value is None for value in bench.parse_memory("permission denied").values()))
        self.assertEqual(bench.parse_memory(" TOTAL 100 0 0 0 900")['pss_kib'], 100)
        counts = bench.parse_memory("Views: 333   ViewRootImpl: 1\nAppContexts: 5 Activities: 2\nWebViews: 0")
        self.assertEqual([counts[k] for k in ("views", "view_roots", "app_contexts", "activities")], [333, 1, 5, 2])
        self.assertIsNone(bench.parse_memory("WebViews: 8\nViews: ,")["views"])

    def test_frames_use_ns_deadlines_and_deduplicate_rings(self):
        text = """---PROFILEDATA---
Flags,IntendedVsync,Vsync,FrameDeadline,FrameCompleted,
0,1000000000,1000000000,1016666667,1010000000,
0,1020000000,1020000000,1036666667,1040000000,
1,1040000000,1040000000,1056666667,1060000000,
0,1060000000,1060000000,1076666667,9223372036854775807,
---PROFILEDATA---
"""
        frames = bench.Frames()
        result = frames.consume(text)
        self.assertEqual(result["new_frames"], 2)
        self.assertEqual(result["frame_duration_ms"]["median"], 15)
        self.assertEqual(result["missed_deadline_frames"], 1)
        self.assertEqual(frames.consume(text)["new_frames"], 0)
        self.assertEqual(bench.Frames().consume(text, baseline=True)["new_frames"], 0)

    def test_old_frames_have_no_guessed_deadline_without_refresh(self):
        text = "Flags,IntendedVsync,FrameCompleted\n0,100000000,120000000\n"
        self.assertIsNone(bench.Frames().consume(text)["missed_deadline_frames"])
        self.assertEqual(bench.Frames().consume(text, 60)["missed_deadline_frames"], 1)
        self.assertEqual(bench.Frames().consume(text, 120)["new_frames"], 1)

    def test_segment_deadlines_and_refresh_exclude_transitions_and_unknowns(self):
        def sample(hz, changed=False):
            text = "Flags,IntendedVsync,FrameCompleted\n0,100000000,112000000\n"
            return {"time_s": 1, "state": {"app": "foreground", "screen": "on", "phase": "ready",
                                           "playing": True, "released": False},
                    "process_generation": 1, "state_changed": changed, "refresh": {"hz": hz},
                    "cpu": {"source": "proc", "single_core_percent": 10},
                    "memory": {"pss_kib": 100, "rss_kib": 200}, "collection": {"wall_ms": 20},
                    "ui": bench.Frames().consume(text, hz)}

        rows = [sample(144, changed=True), sample(60), sample(None), sample(120)]
        segment, = bench.summarize(rows, [])["segments"]
        self.assertEqual(segment["ui_deadline_classified_frames"], 2)
        self.assertEqual(segment["ui_missed_deadline_frames"], 1)
        self.assertEqual(segment["refresh_hz_range"], [60, 120])
        unknown, = bench.summarize([sample(None)], [])["segments"]
        self.assertIsNone(unknown["ui_missed_deadline_frames"])
        self.assertIsNone(unknown["refresh_hz_range"])

    def test_hwui_bins_use_process_deltas_and_never_treat_overflow_as_a_duration(self):
        def info(since, short, long):
            bins = [f"{i}ms={short if i == 2 else 0}" for i in range(1, 26)]
            line = "GPU HISTOGRAM: " + " ".join([*bins, f"4950ms={long}"])
            return (f"Stats since: {since}ns\n{line}\nTotal GPU memory usage:\n  456 bytes, 456 B\n"
                    f"Profile data in ms:\nWindow: private\nStats since: 77ns\n{line}\nTotal attached Views : 43\n")

        frames = bench.Frames()
        first = frames.consume(info(3, 10, 20))
        self.assertIsNone(first["gpu_delta"])
        self.assertEqual(first["hwui"], {"cpu_bytes": None, "gpu_bytes": 456, "attached_views": 43})
        self.assertNotIn("private", json.dumps(first))
        second = frames.consume(info(3, 28, 22))
        third = frames.consume(info(3, 29, 23))
        summary = bench.gpu_summary([{"ui": first}, {"ui": second}, {"ui": third, "state_changed": True}])
        self.assertEqual(summary, {"intervals": 1, "samples": 20, "at_least_25ms": 2,
                                   "p50_below_ms": 2, "p95_below_ms": None})
        self.assertIsNone(frames.consume(info(3, 0, 0))["gpu_delta"])
        self.assertIsNone(frames.consume(info(4, 11, 21))["gpu_delta"])
        self.assertIsNone(frames.consume(info(4, 12, 22).replace("10ms=", "9ms="))["gpu_delta"])
        self.assertIsNone(frames.consume(info(4, 14, 24))["gpu_delta"])
        self.assertIsNone(frames.consume(info(4, 15, 25), baseline=True)["gpu_delta"])
        self.assertIsNone(bench.gpu_summary([{"ui": first}]))
        idle = frames.consume(info(4, 15, 25))
        self.assertEqual(bench.gpu_summary([{"ui": idle}])["samples"], 0)
        self.assertIsNone(bench.gpu_summary([{"ui": idle}])["p50_below_ms"])

    def test_thermal_ignores_sensor_names_and_preserves_celsius(self):
        result = bench.parse_thermal("Thermal Status: 2\nTemperature{mValue=39.5, mType=3, mName=private/path, mStatus=0}\nTemperature{mValue=41.0, mType=3, mName=secret, mStatus=1}")
        self.assertEqual(result, {"status": 2, "temperature_c_max": {"skin": 41.0}})
        self.assertNotIn("private", json.dumps(result))
        self.assertIsNone(bench.parse_thermal("not available")["status"])
        self.assertIsNone(bench.parse_thermal("Temperature{mValue=39.5, mType=3, mName=x, mStatus=6}")["status"])

    def test_refresh_and_background_screen_states(self):
        self.assertAlmostEqual(bench.parse_refresh("16666666\n0 0 0")["hz"], 60, places=4)
        self.assertEqual(bench.parse_refresh("0", "renderFrameRate 120.0")['hz'], 120)
        self.assertIsNone(bench.parse_refresh("permission denied")["hz"])
        own = "mResumedActivity: ActivityRecord{abc u0 io.github.giligili/com.longbridge.nsh.MainActivity}"
        self.assertEqual(bench.parse_state("mWakefulness=Awake", own, True), {"screen": "on", "app": "foreground"})
        self.assertEqual(bench.parse_state("Display Power: state=OFF", "mResumedActivity: private.app/Home", True), {"screen": "off", "app": "background"})
        self.assertEqual(bench.parse_state("", "", False)["app"], "absent")

    def test_log_whitelist_drops_identifiers_decoder_names_and_all_free_text(self):
        line = "1790000000.125 111 222 I nsh: ui_nsh::features::player::session: first frame id=991 ms=3360 size=1920x1080 decoder=c2.android.avc.decoder candidate=0"
        timestamp, event = bench.parse_log_line(line)
        self.assertEqual(event["latency_ms"], 3360)
        self.assertEqual(timestamp, 1790000000.125)
        self.assertNotIn("id", event)
        self.assertNotIn("decoder", event)
        self.assertIsNone(bench.parse_log_line(line + " https://private.invalid/video?token=secret"))
        self.assertIsNone(bench.parse_log_line("1790000000.1 1 2 I nsh: other: private title"))
        self.assertIsNone(bench.parse_log_line("1790000000.1 1 2 I GiliGiliMedia: error category=privateUser"))
        release = "1790000001.0 1 2 I GiliGiliMedia: release renderedFrames=100 droppedFrames=2 audioBuffers=30 firstFrameMs=-1 retries=0 videoDecoder=c2.example audioDecoder=c2.example"
        event = bench.parse_log_line(release)[1]
        self.assertIsNone(event["first_frame_ms"])
        self.assertEqual(event["counter_scope"], "source_cumulative")

    def test_native_release_does_not_invent_surface_counters(self):
        prefix = "1790000001.0 1 2 I GiliGiliMedia: release "
        suffix = " droppedFrames=2 firstFrameMs=120 retries=0 videoDecoder=mediacodec audioDecoder=aac"
        native = bench.parse_log_line(prefix + "mpv" + suffix)[1]
        self.assertEqual((native["engine"], native["first_frame_ms"], native["dropped_frames"]), ("mpv", 120, 2))
        self.assertIsNone(native["rendered_frames"])
        self.assertIsNone(native["audio_buffers"])
        fallback = bench.parse_log_line(prefix + "exo renderedFrames=100 audioBuffers=30" + suffix)[1]
        self.assertEqual((fallback["engine"], fallback["rendered_frames"], fallback["audio_buffers"]), ("exo", 100, 30))

    def test_log_cursor_does_not_double_count_same_timestamp(self):
        first = "1790000000.125 1 2 I nsh: ui_nsh::features::player::session: media id=123 ready playing=true position=900 duration=123456 dropped=2 released=false"
        second = first.replace("ready playing=true", "buffering playing=false")
        logs = bench.Logs()
        self.assertEqual(logs.consume(first, baseline=True), [])
        self.assertEqual(len(logs.consume(first + "\n" + second)), 1)
        self.assertEqual(logs.consume(first + "\n" + second), [])
        self.assertFalse(logs.state["playing"])
        output = json.dumps(bench.parse_log_line(first)[1])
        self.assertNotIn("123456", output)
        self.assertNotIn("position", output)

    def test_summary_separates_screen_states_and_excludes_cross_state_cpu(self):
        def row(second, screen, changed, cpu):
            return {"time_s": second, "state": {"app": "foreground", "screen": screen, "phase": "ready", "playing": True, "released": False},
                    "process_generation": 1, "state_changed": changed,
                    "cpu": {"source": "proc", "single_core_percent": cpu},
                    "memory": {"pss_kib": 100, "rss_kib": 200}, "collection": {"wall_ms": 20}, "ui": {"new_frames": 2}}
        summary = bench.summarize([row(1, "on", False, 10), row(2, "off", True, 90), row(3, "off", False, 5)], [])
        segments = summary["segments"]
        self.assertEqual(len(segments), 2)
        self.assertEqual(segments[1]["cpu_single_core_percent"]["proc"]["median"], 5)
        self.assertEqual(segments[1]["cpu_intervals_excluded_at_transition"], 1)


class Protection(unittest.TestCase):
    def test_passive_sampler_skips_all_in_process_memory_and_window_calls(self):
        for profile in ("passive", "window", "objects"):
            device, calls = self.device()
            with patch.object(device, "pid", return_value=777):
                sample = bench.Sampler(device, profile).sample(baseline=True)
            graphics = [c for c in calls if "gfxinfo" in c]
            mem = [c for c in calls if "meminfo" in c]
            self.assertEqual(bool(graphics), profile != "passive")
            self.assertEqual(len(mem), 1)
            self.assertEqual("--local" in mem[0], profile != "objects")
            self.assertIsNone(sample["ui"]["new_frames"])
            self.assertIsNone(sample["ui"]["gpu_delta"])
            sample["time_s"] = 1.
            self.assertIsNone(bench.summarize([sample], [])["segments"][0]["ui_frames_observed"])
        self.assertEqual(bench.parse_args(["sample", "--ace3"]).profile, "window")

    def test_foreground_intent_delivery_is_not_an_activity_creation_or_hot_start(self):
        class Reuse:
            power = "mWakefulness=Awake"

            def pid(self):
                return 777

            def run(self, *args):
                if args == ("shell", "dumpsys", "power"):
                    return self.power
                return ""

            def start(self, recreate=False):
                return bench.parse_start(f"Status: ok\nLaunchState: {self.state}\nTotalTime: 0\n")

        device = Reuse()
        for mode, expected in [("recreate", "WARM"), ("resume", "HOT")]:
            args = bench.parse_args(["startup", "--ace3", "--kind", "warm", "--warm-mode", mode,
                                     "--runs", "1", "--settle", "0"])
            for state in ("UNKNOWN (0)", "HOT", "WARM", "COLD"):
                rows, device.state = [], state
                bench.startup(device, args, rows)
                self.assertEqual(rows[0]["valid_for_requested_kind"], state == expected)
                self.assertIsNone(rows[0]["home"])
            device.state = expected
            for device.power in ("mWakefulness=Dozing", "", "Display Power: state=OFF"):
                rows = []
                bench.startup(device, args, rows)
                self.assertFalse(rows[0]["valid_for_requested_kind"])
            device.power = "mWakefulness=Awake"

    def test_warm_start_rejects_process_replacement_even_if_pid_reused(self):
        class FakeDevice:
            def __init__(self, changed):
                self.changed, self.started, self.recreated = changed, False, None

            def pid(self):
                return 777

            def run(self, *args):
                if args == ("shell", "dumpsys", "power"):
                    return "mWakefulness=Awake"
                if args[:2] == ("shell", "cat"):
                    fields = ["S"] + ["0"] * 23
                    fields[19] = "200" if self.started and self.changed else "100"
                    return "777 (private) " + " ".join(fields)
                return "mResumedActivity: io.github.giligili/Activity"

            def start(self, recreate=False):
                self.started, self.recreated = True, recreate
                return bench.parse_start("Status: ok\nLaunchState: WARM\nTotalTime: 12\n")

        for changed in (False, True):
            device, rows = FakeDevice(changed), []
            args = bench.parse_args(["startup", "--ace3", "--kind", "warm", "--runs", "1", "--settle", "0"])
            with patch.object(bench.time, "monotonic", side_effect=[1.0, 1.125]):
                bench.startup(device, args, rows)
            self.assertTrue(device.recreated)
            self.assertEqual(rows[0]["same_process"], not changed)
            self.assertEqual(rows[0]["valid_for_requested_kind"], not changed)
            self.assertEqual(rows[0]["process_identity_check"], "pid_and_start_ticks")
            self.assertEqual(rows[0]["activity_transition"], "activity_created")
            self.assertNotIn("777", json.dumps(rows))

    def device(self, *, serial="emulator-5588", ace3=False, avd="GiliGiliTablet", model="PJE110", state="device"):
        calls = []
        def runner(command):
            calls.append(command)
            if command[-1:] == ["get-state"]:
                return state + "\n", "ok"
            if command[-3:] == ["emu", "avd", "name"]:
                return avd + "\nOK\n", "ok"
            if command[-2:] == ["getprop", "ro.product.model"]:
                return model + "\n", "ok"
            return "Status: ok\nLaunchState: WARM\nTotalTime: 100\n", "ok"
        return bench.Device(None if ace3 else serial, ace3, 5097, runner), calls

    def test_only_giligili_avds_can_reach_mutation(self):
        for avd in ["PersonalPhone", "GiliGiliTablet-extra", "GiliGiliTV\nsecret"]:
            device, calls = self.device(avd=avd)
            with self.assertRaises(bench.BenchError):
                device.start()
            self.assertFalse(any("am" in command for command in calls))
        device, calls = self.device()
        device.start(recreate=True)
        self.assertEqual(calls[-1][-3:], [bench.ACTIVITY, "-f", "0x10008000"])
        self.assertIn("-s", calls[-1])

    def test_physical_requires_explicit_ace3_and_uses_usb_selector(self):
        with self.assertRaises(bench.BenchError):
            bench.Device("physical-private-serial", False, 5097, lambda _: ("", "ok"))
        device, calls = self.device(ace3=True)
        device.stop()
        self.assertTrue(all("-d" in command and "-s" not in command for command in calls))
        for model in ["PJE110-other", "PrivatePhone"]:
            device, calls = self.device(ace3=True, model=model)
            with self.assertRaises(bench.BenchError):
                device.stop()
            self.assertFalse(any("am" in command for command in calls))

    def test_changed_device_is_rejected_and_no_settings_or_navigation_commands_exist(self):
        device, calls = self.device()
        device.label = "GiliGiliTV"
        with self.assertRaises(bench.BenchError):
            device.stop()
        self.assertFalse(any("am" in command for command in calls))
        for command in [["shell", "input", "keyevent", "HOME"], ["shell", "settings", "put", "system", "screen_brightness", "255"],
                        ["shell", "am", "force-stop", "private.app"], ["shell", "pm", "clear", bench.PACKAGE],
                        ["shell", "rm", "-rf", "/data"], ["logcat", "-c"], ["kill-server"], ["reboot"]]:
            self.assertFalse(bench.command_allowed(command), command)
        self.assertTrue(bench.command_allowed(["shell", "dumpsys", "gfxinfo", bench.PACKAGE, "framestats"]))

    def test_live_journal_is_readable_then_replaced_by_the_final_private_report(self):
        report = {"id": "20261219T010203Z-abcdef12", "samples": [], "result": "complete"}
        with tempfile.TemporaryDirectory() as tmp, patch.object(bench, "ROOT", Path(tmp)):
            log = bench.Journal(report)
            try:
                sample = {"time_s": 1.0}
                log.append(sample)
                self.assertEqual(stat.S_IMODE(log.path.stat().st_mode), 0o600)
                partial = [json.loads(line) for line in log.path.read_text().splitlines()]
                self.assertEqual(partial[0]["result"], "in_progress")
                self.assertEqual(partial[1], sample)
            finally:
                log.close()
            report["samples"].append(sample)
            bench.private_report(report, log)
            self.assertFalse(log.path.exists())
            self.assertEqual(json.loads((log.directory / "report.json").read_text()), report)

    def test_private_report_has_fixed_location_and_owner_only_permissions(self):
        report = {"id": "20261219T010203Z-abcdef12", "samples": []}
        with tempfile.TemporaryDirectory() as temporary, patch.object(bench, "ROOT", Path(temporary)):
            bench.private_report(report)
            output = Path(temporary) / ".mobile/tmp/measurements" / report["id"] / "report.json"
            self.assertEqual(stat.S_IMODE(output.stat().st_mode), 0o600)
            self.assertEqual(stat.S_IMODE(output.parent.stat().st_mode), 0o700)
            self.assertEqual(json.loads(output.read_text()), report)
            with self.assertRaises(bench.BenchError):
                bench.private_report({"id": "../../escape"})
        with tempfile.TemporaryDirectory() as temporary, patch.object(bench, "ROOT", Path(temporary)):
            root = Path(temporary)
            (root / ".mobile/tmp").mkdir(parents=True)
            (root / "outside").mkdir()
            (root / ".mobile/tmp/measurements").symlink_to(root / "outside", target_is_directory=True)
            with self.assertRaises(bench.BenchError):
                bench.private_report(report)

    def test_emulator_environment_and_measurement_parent(self):
        env = bench.command_environment(["adb", "-P", "5097", "-s", "emulator-5584"])
        self.assertEqual(Path(env["HOME"]), bench.ROOT / ".mobile/runtime/home")
        self.assertEqual(Path(env["ANDROID_USER_HOME"]), bench.ROOT / ".mobile/runtime/android")
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            (root / ".mobile").mkdir()
            (root / ".mobile/tmp").symlink_to(root, target_is_directory=True)
            with self.assertRaises(bench.BenchError):
                bench.measurement_root(root)

    def test_no_physical_duration_cap_and_distinct_startup_modes(self):
        args = bench.parse_args(["monitor", "--ace3", "--duration", "86400"])
        self.assertEqual(args.duration, 86400)
        self.assertEqual(args.interval, 5)
        self.assertEqual(bench.parse_args(["startup", "--serial", "emulator-5588", "--kind", "warm", "--warm-mode", "resume"]).warm_mode, "resume")
        for value in ["nan", "inf", "-1", "0"]:
            with self.assertRaises(bench.BenchError):
                bench.parse_args(["sample", "--ace3", "--duration", value])


class PerfMode(unittest.TestCase):
    def test_reverse_and_sanctioned_url_allowlist(self):
        self.assertTrue(bench.command_allowed(["reverse", "tcp:18080", "tcp:18080"]))
        self.assertTrue(bench.command_allowed(["reverse", "--remove", "tcp:18080"]))
        for bad in (
            ["reverse", "tcp:80", "tcp:80"],
            ["reverse", "tcp:70000", "tcp:70000"],
            ["reverse", "--remove-all"],
            ["reverse", "localabstract:sock", "tcp:18080"],
            ["forward", "tcp:18080", "tcp:18080"],
            ["reverse", "--remove", "tcp:80"],
        ):
            self.assertFalse(bench.command_allowed(bad), bad)
        valid_url = "https://www.bilibili.com/video/BV1GJ411x7h7"
        self.assertTrue(bench.command_allowed([
            "shell", "am", "start", "-W", "-n", bench.ACTIVITY,
            "-a", "android.intent.action.VIEW", "-d", valid_url,
        ]))
        for bad_url in (
            "http://127.0.0.1:8080/video.mp4",
            "http://www.bilibili.com/video/BV1GJ411x7h7",
            "https://evil.example/video/BV1GJ411x7h7",
            "https://user:pass@www.bilibili.com/video/BV1GJ411x7h7",
            "https://www.bilibili.com/video/BV1GJ411x7h7;id",
            "https://www.bilibili.com/video/BV1GJ411x7h7&id",
            "https://www.bilibili.com/video/BV1GJ411x7h7$(id)",
            "https://www.bilibili.com/video/BV1GJ411x7h7 bad",
            "file:///data/local/tmp/a.mp4",
        ):
            self.assertFalse(bench.sanctioned_playback_url(bad_url), bad_url)
        self.assertFalse(bench.command_allowed([
            "shell", "am", "start", "-W", "-n", bench.ACTIVITY,
            "-a", "android.intent.action.VIEW", "-d", "http://127.0.0.1:18080/video.mp4",
        ]))
        self.assertFalse(bench.command_allowed([
            "shell", "am", "start", "-W", "-n", bench.ACTIVITY,
            "-a", "android.intent.action.VIEW", "-d", "https://evil.example/x",
        ]))

    def test_profile_naming_and_arg_validation(self):
        self.assertEqual(bench.default_android_profile("PJE110", True, "exo"), "android-ace3-exo")
        self.assertEqual(bench.default_android_profile("PJE110", True, "mpv"), "android-ace3-mpv")
        self.assertEqual(bench.default_android_profile("GiliGiliPhone", False, "exo"), "android-avd-phone-exo")
        self.assertEqual(bench.default_android_profile("GiliGiliTablet", False, "mpv"), "android-avd-tablet-mpv")
        self.assertEqual(bench.default_android_profile("GiliGiliTV", False, "exo"), "android-avd-tv-exo")
        args = bench.parse_args([
            "perf", "--ace3", "--only", "startup", "--runs", "2",
            "--engine", "mpv", "--profile", "android-ace3-mpv", "--max-thermal", "1",
        ])
        self.assertEqual(args.mode, "perf")
        self.assertEqual(args.engine, "mpv")
        self.assertEqual(args.profile, "android-ace3-mpv")
        self.assertEqual(args.max_thermal, 1)
        with self.assertRaises(bench.BenchError):
            bench.parse_args(["perf", "--ace3", "--only", "bogus"])
        for bad_profile in ("../escape", ".hidden", "a..b"):
            with self.assertRaises(bench.BenchError):
                bench.parse_args(["perf", "--ace3", "--profile", bad_profile])
        with self.assertRaises(bench.BenchError):
            bench.parse_args(["perf", "--ace3", "--max-thermal", "7"])
        with patch.object(sys, "stderr", io.StringIO()):
            with self.assertRaises(SystemExit):
                bench.parse_args(["sample", "--ace3", "--profile", "android-ace3-exo"])

    def test_thermal_gate_waits_and_enforces_limit(self):
        statuses = iter(["Thermal Status: 2\n", "Thermal Status: 1\n", "Thermal Status: 0\n"])
        class FakeDevice:
            def run(self, *_args):
                return next(statuses)
        with patch.object(bench.time, "sleep"):
            self.assertEqual(bench.check_thermal_gate(FakeDevice(), 0, wait_seconds=10, poll_interval=0.1), 0)
        class HotDevice:
            def run(self, *_args):
                return "Thermal Status: 3\n"
        with self.assertRaises(bench.BenchError):
            bench.check_thermal_gate(HotDevice(), 0, wait_seconds=0, poll_interval=0.1)

    def test_local_video_server_supports_full_head_range_and_errors(self):
        import urllib.error
        import urllib.request

        payload = b"0123456789abcdef" * 16
        with tempfile.TemporaryDirectory() as tmp:
            video = Path(tmp) / "1920x1080.mp4"
            video.write_bytes(payload)
            with bench.LocalVideoServer(video) as server:
                self.assertGreaterEqual(server.port, 1024)
                with urllib.request.urlopen(server.url) as resp:
                    self.assertEqual(resp.status, 200)
                    self.assertEqual(resp.read(), payload)
                req = urllib.request.Request(server.url, headers={"Range": "bytes=4-11"})
                with urllib.request.urlopen(req) as resp:
                    self.assertEqual(resp.status, 206)
                    self.assertEqual(resp.headers["Content-Range"], f"bytes 4-11/{len(payload)}")
                    self.assertEqual(resp.read(), payload[4:12])
                head_req = urllib.request.Request(server.url, method="HEAD")
                with urllib.request.urlopen(head_req) as resp:
                    self.assertEqual(resp.status, 200)
                    self.assertEqual(int(resp.headers["Content-Length"]), len(payload))
                bad_req = urllib.request.Request(f"http://127.0.0.1:{server.port}/other.mp4")
                with self.assertRaises(urllib.error.HTTPError) as ctx:
                    urllib.request.urlopen(bad_req)
                self.assertEqual(ctx.exception.code, 404)
                ctx.exception.close()

    def test_run_perf_emits_unified_schema_and_cleans_up_reverse(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            apk = root / "GiliGili-release-arm64-v8a.apk"
            apk.write_bytes(b"a" * 24_500_000)
            video_file = root / "outputs" / "perf" / "fixture.mp4"
            video_file.parent.mkdir(parents=True)
            video_file.write_bytes(b"mp4data")

            calls = []
            state = {"running": False, "ticks": 1000, "log_seq": 0}

            def runner(command):
                calls.append(command)
                args = command[4:]
                if args == ["get-state"]:
                    return "device\n", "ok"
                if args == ["shell", "getprop", "ro.product.model"]:
                    return "PJE110\n", "ok"
                if args == ["shell", "getprop", "ro.build.version.sdk"]:
                    return "35\n", "ok"
                if args == ["shell", "getconf", "_NPROCESSORS_ONLN"]:
                    return "8\n", "ok"
                if args == ["shell", "getconf", "CLK_TCK"]:
                    return "100\n", "ok"
                if args == ["shell", "dumpsys", "package", bench.PACKAGE]:
                    return "versionName=0.1.24 \nversionCode=24\n", "ok"
                if args == ["shell", "dumpsys", "SurfaceFlinger", "--latency"]:
                    return "8333333\n0 0 0\n", "ok"
                if args == ["shell", "dumpsys", "thermalservice"]:
                    return "Thermal Status: 0\n", "ok"
                if args == ["shell", "dumpsys", "power"]:
                    return "mWakefulness=Awake\n", "ok"
                if args == ["shell", "dumpsys", "activity", "activities", bench.PACKAGE]:
                    return f"mResumedActivity: ActivityRecord{{1 u0 {bench.ACTIVITY}}}\n", "ok"
                if args == ["shell", "am", "force-stop", bench.PACKAGE]:
                    state["running"] = False
                    return "", "ok"
                if args[:4] == ["shell", "am", "start", "-W"]:
                    state["running"] = True
                    return "Status: ok\nLaunchState: COLD\nThisTime: 120\nTotalTime: 185\nWaitTime: 190\n", "ok"
                if args == ["shell", "pidof", bench.PACKAGE]:
                    return ("4321\n" if state["running"] else ""), "ok"
                if args == ["shell", "cat", "/proc/uptime"]:
                    return "391.24 1000.00\n", "ok"
                if args == ["shell", "cat", "/proc/4321/stat"]:
                    state["ticks"] += 15
                    fields = ["S"] + ["0"] * 23
                    fields[11], fields[12], fields[19] = str(state["ticks"]), "0", "999"
                    return "4321 (giligili) " + " ".join(fields), "ok"
                if args[:3] == ["shell", "dumpsys", "meminfo"]:
                    return "TOTAL PSS: 100,000 TOTAL RSS: 180,000\n", "ok"
                if args[:1] == ["logcat"] and "GiliGiliLaunch:I" in args:
                    return "home boot=391245 source=snapshot prior=50 setup=20 ready=90 submitted=140\n", "ok"
                if args[:1] == ["logcat"] and "GiliGiliMedia:I" in args:
                    state["log_seq"] += 1
                    ts = 1790000000.0 + state["log_seq"]
                    lines = [
                        f"{ts:.3f} 4321 4321 I nsh: ui_nsh::features::player::session: first frame id=1 ms=88 size=1920x1080 decoder=c2.avc candidate=0",
                        f"{ts + 0.1:.3f} 4321 4321 I nsh: ui_nsh::features::player::session: media id=1 ready playing=true position=1000 duration=30000 dropped=0 released=false",
                    ]
                    return "\n".join(lines) + "\n", "ok"
                if args[:1] == ["reverse"]:
                    return "", "ok"
                return "", "ok"

            class FakeServer:
                def __init__(self, _path):
                    self.port = 18901
                    self.url = "http://127.0.0.1:18901/video.mp4"

                def __enter__(self):
                    return self

                def __exit__(self, *_exc):
                    return False

            device = bench.Device(ace3=True, port=5037, runner=runner)
            out_file = root / "outputs" / "perf" / "latest" / "android-ace3-exo.json"
            args = bench.parse_args([
                "perf", "--ace3", "--runs", "1", "--engine", "exo",
                "--apk", str(apk), "--out", str(out_file),
                "--settle", "0", "--cooldown", "0", "--warmup", "0",
                "--sample-seconds", "1.0", "--interval", "0.5",
            ])

            clock = [100.0]

            def fake_monotonic():
                return clock[0]

            def fake_sleep(seconds):
                clock[0] += max(0.01, seconds)

            with (
                patch.object(bench.time, "sleep", side_effect=fake_sleep),
                patch.object(bench.time, "monotonic", side_effect=fake_monotonic),
                patch.object(bench, "git_commit", return_value="abc1234"),
                patch.object(bench, "perf_timestamp", return_value="2026-12-26-101500"),
                patch.object(sys, "stderr", io.StringIO()),
            ):
                profile, report, saved = bench.run_perf(
                    device,
                    args,
                    video_builder=lambda _dir, _size: (video_file, "deadbeef"),
                    video_server_factory=FakeServer,
                    root=root,
                )

            self.assertEqual(profile, "android-ace3-exo")
            self.assertEqual(saved, out_file)
            loaded = json.loads(out_file.read_text(encoding="utf-8"))
            self.assertEqual(loaded, report)
            self.assertEqual(set(loaded.keys()), {"package", "startup", "idle", "1080p", "4k", "opening"})
            expected_keys = {
                "package": {"Installer MB"},
                "startup": {"Window ms"},
                "idle": {"CPU %", "Memory MB"},
                "1080p": {"CPU %", "Memory MB"},
                "4k": {"CPU %", "Memory MB"},
                "opening": {"Media to frame ms"},
            }
            for scene, keys in expected_keys.items():
                record = loaded[scene]
                self.assertEqual(record["version"], "0.1.24")
                self.assertEqual(record["commit"], "abc1234")
                self.assertEqual(record["time"], "2026-12-26-101500")
                cond = record["conditions"]
                for req in ("target", "sdk", "cpu_count", "engine", "refresh_hz", "memory_metric", "thermal_gate"):
                    self.assertIn(req, cond)
                self.assertEqual(cond["target"], "PJE110")
                self.assertEqual(cond["sdk"], 35)
                self.assertEqual(cond["cpu_count"], 8)
                self.assertEqual(cond["engine"], "exo")
                self.assertEqual(cond["refresh_hz"], 120.0)
                self.assertEqual(cond["memory_metric"], "pss_mb")
                self.assertEqual(cond["thermal_gate"], 0)
                self.assertEqual(len(record["rounds"]), 1)
                self.assertEqual(set(record["rounds"][0]["values"].keys()), keys)
            self.assertAlmostEqual(loaded["package"]["rounds"][0]["values"]["Installer MB"], 24.5, places=4)
            self.assertEqual(loaded["startup"]["rounds"][0]["values"]["Window ms"], 140.0)
            self.assertAlmostEqual(loaded["idle"]["rounds"][0]["values"]["Memory MB"], 102.4, places=3)
            self.assertEqual(loaded["opening"]["rounds"][0]["values"]["Media to frame ms"], 88.0)
            reverse_adds = [c for c in calls if len(c) >= 7 and c[4:7] == ["reverse", "tcp:18901", "tcp:18901"]]
            reverse_dels = [c for c in calls if len(c) >= 7 and c[4:7] == ["reverse", "--remove", "tcp:18901"]]
            self.assertEqual(len(reverse_adds), 3)
            self.assertEqual(len(reverse_dels), 3)

    def test_startup_falls_back_to_total_ms_without_home_log(self):
        state = {"running": False}

        def runner(command):
            args = command[4:]
            if args == ["get-state"]:
                return "device\n", "ok"
            if args == ["shell", "getprop", "ro.product.model"]:
                return "PJE110\n", "ok"
            if args == ["shell", "am", "force-stop", bench.PACKAGE]:
                state["running"] = False
                return "", "ok"
            if args[:4] == ["shell", "am", "start", "-W"]:
                state["running"] = True
                return "Status: ok\nLaunchState: COLD\nTotalTime: 215\n", "ok"
            if args == ["shell", "pidof", bench.PACKAGE]:
                return ("900\n" if state["running"] else ""), "ok"
            if args == ["shell", "dumpsys", "power"]:
                return "mWakefulness=Awake\n", "ok"
            if args == ["shell", "cat", "/proc/uptime"]:
                return "100.00 100.00\n", "ok"
            return "", "ok"

        device = bench.Device(ace3=True, port=5037, runner=runner)
        with patch.object(bench.time, "sleep"):
            round_data = bench.perf_startup_round(device, 0)
        self.assertEqual(round_data, {"values": {"Window ms": 215.0}})

    def test_reverse_removed_even_when_playback_round_fails(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            video_file = root / "v.mp4"
            video_file.write_bytes(b"mp4")
            calls = []

            def runner(command):
                calls.append(command)
                args = command[4:]
                if args == ["get-state"]:
                    return "device\n", "ok"
                if args == ["shell", "getprop", "ro.product.model"]:
                    return "PJE110\n", "ok"
                if args == ["shell", "dumpsys", "thermalservice"]:
                    return "Thermal Status: 0\n", "ok"
                if args == ["shell", "pidof", bench.PACKAGE]:
                    return "1234\n", "ok"
                return "", "ok"

            class FakeServer:
                def __init__(self, _path):
                    self.port = 19111
                    self.url = "http://127.0.0.1:19111/video.mp4"

                def __enter__(self):
                    return self

                def __exit__(self, *_exc):
                    return False

            device = bench.Device(ace3=True, port=5037, runner=runner)
            args = bench.parse_args([
                "perf", "--ace3", "--only", "opening", "--runs", "1",
                "--wait-playback", "0", "--cooldown", "0",
            ])
            with (
                patch.object(bench.time, "sleep"),
                patch.object(sys, "stderr", io.StringIO()),
                self.assertRaises(bench.BenchError),
            ):
                bench.run_perf(
                    device,
                    args,
                    video_builder=lambda _d, _s: (video_file, "abcd"),
                    video_server_factory=FakeServer,
                    root=root,
                )
            self.assertTrue(any(c[4:7] == ["reverse", "tcp:19111", "tcp:19111"] for c in calls))
            self.assertTrue(any(c[4:7] == ["reverse", "--remove", "tcp:19111"] for c in calls))


if __name__ == "__main__":
    unittest.main()
