import hashlib
import json
import os
import shutil
import sqlite3
import struct
import subprocess
import tempfile
import unittest
import zlib
from contextlib import closing
from pathlib import Path
from unittest.mock import patch

from tools.bench import android as a
from tools.bench.android import (
    adb,
    flow,
    frames,
    inspect,
    journey,
    parse,
    sample,
    trace,
)
from tools.bench.android import (
    home_scroll as home,
)
from tools.bench.core import process


def stat(user, system, start):
    fields = ["0"] * 24
    fields[0] = "S"
    fields[11], fields[12], fields[19] = map(str, (user, system, start))
    return "999 (private (name) value) " + " ".join(fields)


PREFIX = "1790000000.125 1 2 I nsh: ui_nsh::features::player::session: "
READY = (
    PREFIX
    + "media id=1 ready playing=true position=900 duration=123456 dropped=2 released=false"
)
FIRST = (
    PREFIX
    + "first frame id=991 ms=3360 size=1920x1080 decoder=c2.android.avc.decoder candidate=0"
)
LINK = "https://www.bilibili.com/video/BV1GJ411x7h7"


class AndroidTests(unittest.TestCase):
    def test_launch(self):
        self.assertEqual(
            parse.start(
                "Status: ok\nLaunchState: WARM\nActivity: private\nThisTime: 12\nTotalTime: 34\nWaitTime: 56\n"
            ),
            {
                "status": "ok",
                "launch_state": "warm",
                "activity_ms": 12,
                "total_ms": 34,
                "wait_ms": 56,
            },
        )
        self.assertIsNone(parse.start("Permission Denial")["total_ms"])
        self.assertEqual(parse.uptime("391.24 2273.44\n"), 391240)
        self.assertIsNone(parse.uptime("391.24 private"))
        line = (
            "home boot=391249 source=snapshot prior=94 setup=21 ready=85 submitted=110"
        )
        page = parse.home(line, 391220, 391240, True)
        self.assertEqual(
            page,
            {
                "source": "snapshot",
                "activity_setup_ms": 21,
                "viewable_ms": 85,
                "submitted_ms": 110,
                "since_process_ms": 204,
            },
        )
        self.assertIsNone(parse.home(line, 391220, 391240, False)["since_process_ms"])
        self.assertIsNone(parse.home(line, 391220, 391230, True))
        for s in [
            line + "\n" + line,
            line + " token",
            line.replace("snapshot", "other"),
            line.replace("85", "10"),
            line.replace("110", "78"),
        ]:
            self.assertIsNone(parse.home(s, 391220, 391240, True))
        summary = inspect.summarize(
            [],
            [
                {"total_ms": n, "valid_for_requested_kind": bool(n), "home": page}
                for n in (55, 0)
            ],
        )
        self.assertEqual(summary["startup_total_ms"]["median"], 55)
        self.assertEqual(
            summary["home_by_source"]["snapshot"]["submitted_ms"]["count"], 1
        )
        self.assertEqual(summary["startup_excluded"], 1)

    def test_cpu(self):
        self.assertEqual(parse.parse_proc(stat(125, 75, 123456)), (200, 123456))
        self.assertIsNone(parse.parse_proc("1 (x) malformed"))
        top = "PID USER PR NI VIRT RES SHR S %CPU %MEM TIME+ ARGS\n777 u0 20 0 0 0 0 S 125.5 1 0 private\n"
        cpu = "  4.2% 777/private.app: 2% user + 2.2% kernel\n"
        for fn, s, n in [(parse.top, top, 125.5), (parse.cpuinfo, cpu, 4.2)]:
            self.assertEqual(fn(s, 777), n)
            self.assertIsNone(fn(s, 77))

    def test_statistics(self):
        self.assertEqual(
            parse.parse_memory(
                "TOTAL PSS: 12,345 TOTAL RSS: 42,000 TOTAL SWAP PSS: 123\nNative Heap: 321\nJava Heap: 222\nGraphics: 111\nViews: 333   ViewRootImpl: 1\nAppContexts: 5 Activities: 2\nWebViews: 0"
            ),
            {
                "pss_kib": 12345,
                "rss_kib": 42000,
                "swap_pss_kib": 123,
                "native_heap_pss_kib": 321,
                "java_heap_pss_kib": 222,
                "graphics_pss_kib": 111,
                "views": 333,
                "view_roots": 1,
                "app_contexts": 5,
                "activities": 2,
            },
        )
        self.assertEqual(parse.parse_memory(" TOTAL 100 0 0 0 900")["pss_kib"], 100)
        self.assertEqual(
            set(parse.parse_memory("WebViews: 8\nViews: ,").values()), {None}
        )
        self.assertEqual(
            parse.parse_thermal(
                "Thermal Status: 2\nTemperature{mValue=39.5, mType=3, mName=private/path, mStatus=0}\nTemperature{mValue=41.0, mType=3, mName=secret, mStatus=1}"
            ),
            {"status": 2, "temperature_c_max": {"skin": 41.0}},
        )
        self.assertIsNone(
            parse.parse_thermal(
                "Temperature{mValue=39.5, mType=3, mName=x, mStatus=6}"
            )["status"]
        )
        self.assertAlmostEqual(
            parse.parse_refresh("16666666\n0 0 0", "")["hz"], 60, places=4
        )
        self.assertEqual(parse.parse_refresh("0", "renderFrameRate 120.0")["hz"], 120)
        self.assertIsNone(parse.parse_refresh("permission denied", "")["hz"])
        self.assertEqual(
            parse.state(
                "mWakefulness=Awake",
                "mResumedActivity: ActivityRecord{abc u0 " + a.ACTIVITY + "}",
                True,
            ),
            {"screen": "on", "app": "foreground"},
        )
        self.assertEqual(
            parse.state(
                "Display Power: state=OFF", "mResumedActivity: private.app/Home", True
            ),
            {"screen": "off", "app": "background"},
        )
        self.assertEqual(parse.state("", "", False)["app"], "absent")

    def test_ring(self):
        ring = "Flags,IntendedVsync,Vsync,FrameDeadline,FrameCompleted,\n0,1000000000,1000000000,1016666667,1010000000,\n0,1020000000,1020000000,1036666667,1040000000,\n1,1040000000,1040000000,1056666667,1060000000,\n0,1060000000,1060000000,1076666667,9223372036854775807,\n"
        f = frames.Frames()
        row = f.consume(ring)
        self.assertEqual(
            (
                row["new_frames"],
                row["frame_duration_ms"]["median"],
                row["missed_deadline_frames"],
            ),
            (2, 15, 1),
        )
        self.assertEqual(f.consume(ring)["new_frames"], 0)
        self.assertEqual(frames.Frames().consume(ring, None, True)["new_frames"], 0)
        old = "Flags,IntendedVsync,FrameCompleted\n0,100000000,120000000\n"
        self.assertIsNone(frames.Frames().consume(old)["missed_deadline_frames"])
        self.assertEqual(frames.Frames().consume(old, 60)["missed_deadline_frames"], 1)

    def test_gpu(self):
        def info(since, short, long):
            bins = " ".join(f"{i}ms={short if i == 2 else 0}" for i in range(1, 26))
            line = f"GPU HISTOGRAM: {bins} 4950ms={long}"
            return f"Stats since: {since}ns\n{line}\nTotal GPU memory usage:\n  456 bytes, 456 B\nProfile data in ms:\nWindow: private\nStats since: 77ns\n{line}\nTotal attached Views : 43\n"

        f = frames.Frames()
        first = f.consume(info(3, 10, 20))
        self.assertIsNone(first["gpu_delta"])
        self.assertEqual(
            first["hwui"], {"cpu_bytes": None, "gpu_bytes": 456, "attached_views": 43}
        )
        rows = [
            {"ui": first},
            {"ui": f.consume(info(3, 28, 22))},
            {"ui": f.consume(info(3, 29, 23)), "state_changed": True},
        ]
        self.assertEqual(
            frames.gpu_summary(rows),
            {
                "intervals": 1,
                "samples": 20,
                "at_least_25ms": 2,
                "p50_below_ms": 2,
                "p95_below_ms": None,
            },
        )
        for value in [
            info(3, 0, 0),
            info(4, 11, 21),
            info(4, 12, 22).replace("10ms=", "9ms="),
            info(4, 14, 24),
        ]:
            self.assertIsNone(f.consume(value)["gpu_delta"])
        self.assertIsNone(f.consume(info(4, 15, 25), None, True)["gpu_delta"])
        empty = frames.gpu_summary([{"ui": f.consume(info(4, 15, 25))}])
        self.assertEqual(empty["samples"], 0)
        self.assertIsNone(empty["p50_below_ms"])

    def test_logs(self):
        self.assertEqual(
            parse.parse_log_line(FIRST),
            (
                1790000000.125,
                {
                    "kind": "first_frame",
                    "latency_ms": 3360,
                    "width": 1920,
                    "height": 1080,
                    "candidate": 0,
                },
            ),
        )
        self.assertIsNone(parse.parse_log_line(FIRST + " private"))
        self.assertIsNone(
            parse.parse_log_line("1.1 1 2 I GiliGiliMedia: error category=privateUser")
        )
        prefix = "1790000001.0 1 2 I GiliGiliMedia: release "
        suffix = " droppedFrames=2 firstFrameMs=120 retries=0 videoDecoder=mediacodec audioDecoder=aac"
        mpv = parse.parse_log_line(prefix + "mpv" + suffix)[1]
        self.assertEqual(
            (
                mpv["engine"],
                mpv["first_frame_ms"],
                mpv["rendered_frames"],
                mpv["audio_buffers"],
            ),
            ("mpv", 120, None, None),
        )
        exo = parse.parse_log_line(
            prefix + "exo renderedFrames=100 audioBuffers=30" + suffix
        )[1]
        self.assertEqual((exo["rendered_frames"], exo["audio_buffers"]), (100, 30))
        old = parse.parse_log_line(
            prefix
            + "renderedFrames=100 droppedFrames=2 audioBuffers=30 firstFrameMs=-1 retries=0 videoDecoder=c2.example audioDecoder=c2.example"
        )[1]
        self.assertIsNone(old["first_frame_ms"])
        self.assertEqual(old["counter_scope"], "source_cumulative")
        pair = (
            READY
            + "\n"
            + READY.replace("ready playing=true", "buffering playing=false")
        )
        logs = parse.Logs()
        self.assertFalse(logs.consume(READY, True))
        events = logs.consume(pair)
        self.assertEqual(len(events), 1)
        self.assertFalse({"position", "duration"} & events[0].keys())
        self.assertFalse(logs.state["playing"])
        self.assertFalse(logs.consume(pair))

    def test_summaries(self):
        def row(screen, changed, hz, cpu):
            text = "Flags,IntendedVsync,FrameCompleted\n0,100000000,112000000\n"
            return {
                "time_s": 1,
                "state": {"app": "foreground", "screen": screen, "playing": True},
                "process_generation": 1,
                "state_changed": changed,
                "refresh": {"hz": hz},
                "cpu": {"source": "proc", "single_core_percent": cpu},
                "memory": {"pss_kib": 100000},
                "ui": frames.Frames().consume(text, hz),
            }

        rows = [
            row("off", False, None, 5),
            row("on", True, 144, 90),
            *(row("on", False, hz, 10) for hz in (60, None, 120)),
        ]
        x, y = inspect.summarize(rows, [])["segments"]
        self.assertIsNone(x["ui_missed_deadline_frames"])
        self.assertIsNone(x["refresh_hz_range"])
        self.assertEqual(
            (
                y["ui_deadline_classified_frames"],
                y["ui_missed_deadline_frames"],
                y["refresh_hz_range"],
                y["cpu_intervals_excluded_at_transition"],
                y["cpu_single_core_percent"]["proc"]["median"],
            ),
            (2, 1, [60, 120], 1, 10),
        )
        self.assertEqual(a.aggregate(rows).values, {"CPU %": 10.0, "Memory MB": 102.4})

    def test_allowed(self):
        for serial, ace in [
            ("physical-serial", False),
            ("emulator-5554", True),
            (None, False),
        ]:
            with self.assertRaises(ValueError):
                a.Device(a.Target(serial, ace, 5097))
        physical = a.Device(a.Target(None, True, 5097))
        self.assertIn("-d", physical.command())
        with self.assertRaises(ValueError):
            physical.capture(["shell", "input", "keyevent", "HOME"])
        emulator = a.Device(a.Target("emulator-5588", False, 5097))
        self.assertIn("-s", emulator.command())
        self.assertEqual(
            Path(emulator.env["ANDROID_USER_HOME"]),
            Path("outputs/mobile/runtime/android").absolute(),
        )
        self.assertTrue(adb.allowed_url(LINK))
        for link in [
            "http://127.0.0.1:8080/video.mp4",
            "https://evil.example/video",
            "https://user:pass@www.bilibili.com/",
            "https://www.bilibili.com/x;id",
            "https://b23.tv/x&y",
            "https://b23.tv/x$(id)",
            "https://b23.tv/x y",
            "file:///tmp/video",
        ]:
            self.assertFalse(adb.allowed_url(link))


@unittest.skipUnless(os.name == "posix", "Unix only")
class DeviceTests(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)
        self.d = a.Device.new(a.Target("emulator-5588", False, 5097))
        self.d.adb = self.root / "adb"
        self.d.adb.write_text(r"""#!/bin/sh
cd "$(dirname "$0")" || exit 1
shift 4
echo "$*" >> calls
case "$*" in
    get-state) echo device ;;
    'emu avd name') cat avd; echo OK ;;
    'shell pidof '*) test -f running && echo 4321 ;;
    'shell am force-stop '*) test ! -f running || unlink running ;;
    'shell am start '*)
        touch running
        if test -f replace; then echo 200 > start_ticks; fi
        if test -f next_media_logs; then cat next_media_logs >> media_logs && rm next_media_logs; fi
        echo 'Status: ok'
        cat launch
        echo 'TotalTime: 185' ;;
    'shell dumpsys power') echo mWakefulness=Awake ;;
    'shell cat /proc/uptime') echo '391.24 1000.00' ;;
    'shell cat /proc/4321/stat') echo "4321 (app) S 0 0 0 0 0 0 0 0 0 0 100 10 0 0 0 0 0 0 $(cat start_ticks)" ;;
    'shell dumpsys thermalservice') echo 'Thermal Status: 2' ;;
    'shell dumpsys meminfo '*) echo 'TOTAL PSS: 100,000' ;;
    'shell getconf CLK_TCK') echo 100 ;;
    'logcat '*'GiliGiliMedia:I '* ) test -f media_logs && cat media_logs ;;
    'logcat '*'GiliGiliLaunch:I '* ) cat home ;;
esac
exit 0
""")
        self.d.adb.chmod(0o700)
        self.write("avd", "GiliGiliTablet\n")
        self.write("launch", "LaunchState: COLD\n")
        self.write("start_ticks", "100\n")

    def write(self, name, text=""):
        (self.root / name).write_text(text)

    def calls(self):
        return (self.root / "calls").read_text()

    def test_mutation(self):
        self.write("avd", "GiliGiliTablet\nsecret\n")
        with self.assertRaises(ValueError):
            self.d.stop()
        self.write("avd", "GiliGiliTablet\n")
        self.assertEqual(self.d.verify(), "GiliGiliTablet")
        with self.assertRaises(ValueError):
            self.d.reverse(80, lambda: None)
        with self.assertRaises(ValueError):
            self.d.reverse(18901, lambda: a.cool_down(self.d, 0, 0))
        self.write("avd", "GiliGiliTV\n")
        with self.assertRaises(ValueError):
            self.d.start(True)
        self.assertNotIn("shell am", self.calls())
        self.assertIn("reverse tcp:18901 tcp:18901", self.calls())
        self.assertIn("reverse --remove tcp:18901", self.calls())

    def test_startup(self):
        rows = []

        def launch(kind="cold", mode="recreate"):
            sample.startup(self.d, kind, mode, 1, 0, rows)

        launch()
        self.assertTrue(rows[0]["valid_for_requested_kind"])
        self.assertIsNone(rows[0]["home"])
        self.assertEqual(rows[0]["total_ms"], 185)
        self.write(
            "home",
            "home boot=391245 source=snapshot prior=50 setup=20 ready=90 submitted=140\n",
        )
        launch()
        self.assertEqual(rows[1]["home"]["submitted_ms"], 140)
        self.write("launch", "LaunchState: WARM\n")
        launch("warm")
        launch("warm", "resume")
        self.assertEqual(rows[2]["process_identity_check"], "pid_and_start_ticks")
        self.assertTrue(rows[2]["valid_for_requested_kind"])
        self.assertFalse(rows[3]["valid_for_requested_kind"])
        self.write("replace")
        launch("warm")
        self.assertFalse(rows[4]["same_process"])
        self.assertFalse(rows[4]["valid_for_requested_kind"])
        self.assertIn("-f 0x10008000", self.calls())

    def test_passive(self):
        self.write("running")
        for mode in ("passive", "window", "objects"):
            self.write("calls")
            rows = sample.collect(self.d, mode, 0.001, 1)
            self.assertEqual(rows[0]["memory"]["pss_kib"], 100000)
            self.assertIsNone(rows[0]["ui"]["new_frames"])
            self.assertEqual("gfxinfo" in self.calls(), mode != "passive")
            self.assertEqual("meminfo --local" in self.calls(), mode != "objects")

    def test_playback(self):
        self.write("running")
        self.write(
            "media_logs", READY + "\n" + FIRST.replace("0000.125", "0000.200") + "\n"
        )

        def play(link):
            return a.playback(
                self.d, link, True, 0.05, "http://127.0.0.1:18902/video.mp4", False
            )

        with self.assertRaises(ValueError):
            play(None)
        self.assertIn("shell am force-stop", self.calls())
        self.write("next_media_logs", READY.replace("0000.125", "0010.000") + "\n")
        self.assertIsNone(play(None))
        self.write("calls")
        with self.assertRaises(ValueError):
            play(LINK)
        self.assertLess(
            self.calls().index("shell am force-stop"),
            self.calls().index("shell am start"),
        )
        self.write("next_media_logs", FIRST.replace("0000.125", "0020.000") + "\n")
        self.assertIsNone(play(LINK))


class ParseTests(unittest.TestCase):
    def test_tree(self):
        raw = f"""__UPTIME__
1234.56 4321.00
__POWER__
  mWakefulness=Awake
__FOCUS__
  mCurrentFocus=Window{{123 u0 tv.danmaku.bili/.MainActivityV2}}
__PROC__ 24431
{stat(100, 50, 50000)}
__MEM__ 24431
 TOTAL PSS: 570357 TOTAL RSS: 584672
__PROC__ 30167
{stat(40, 10, 50010)}
__MEM__ 30167
 TOTAL PSS: 226587 TOTAL RSS: 418144"""
        self.assertEqual(
            parse.parse_tree_snapshot(raw),
            parse.TreeSnapshot(
                1234.56,
                True,
                "tv.danmaku.bili",
                [parse.ProcTicks(24431, 150, 50000), parse.ProcTicks(30167, 50, 50010)],
                570357 + 226587,
                2,
            ),
        )

    def test_siblings(self):
        ps = "10265 9920 tv.danmaku.bili:download\n 9920 tv.danmaku.bili:download\n24431 tv.danmaku.bili\n22623 tv.danmaku.bilibilihd\n18225 tv.danmaku.bilibilihd:ijkservice\n30167 tv.danmaku.bili:web\n"
        self.assertEqual(
            parse.parse_package_pids(ps, "tv.danmaku.bili"),
            [
                (9920, "tv.danmaku.bili:download"),
                (24431, "tv.danmaku.bili"),
                (30167, "tv.danmaku.bili:web"),
            ],
        )

    def test_codec(self):
        raw = """ 2394: {codec, (12-28 18:14:26.304), (10265, 0, 10265), (android.media.mediacodec.codec=c2.qti.avc.decoder, android.media.mediacodec.encoder=0, android.media.mediacodec.height=1080, android.media.mediacodec.id=101, android.media.mediacodec.mime=video/avc, android.media.mediacodec.mode=video, android.media.mediacodec.playback-duration-sec=18, android.media.mediacodec.video.input.frames=540, android.media.mediacodec.width=1920)}\n 2395: {codec, (12-28 18:14:26.304), (10265, 0, 10265), (android.media.mediacodec.codec=c2.android.aac.decoder, android.media.mediacodec.encoder=0, android.media.mediacodec.mime=audio/mp4a-latm, android.media.mediacodec.mode=audio)}\n 2396: {codec, (12-28 18:14:26.304), (10265, 0, 10265), (android.media.mediacodec.codec=c2.qti.avc.encoder, android.media.mediacodec.encoder=1, android.media.mediacodec.height=1080, android.media.mediacodec.mime=video/avc, android.media.mediacodec.mode=video, android.media.mediacodec.width=1920)}\n 2448: {codec, (12-28 18:14:52.597), (io.github.giligili, 0, 10263), (android.media.mediacodec.codec=c2.qti.av1.decoder, android.media.mediacodec.encoder=0, android.media.mediacodec.height=2160, android.media.mediacodec.id=-42, android.media.mediacodec.mime=video/av01, android.media.mediacodec.mode=video, android.media.mediacodec.playback-duration-sec=21, android.media.mediacodec.video.input.frames=630, android.media.mediacodec.width=3840)}\n"""
        for uid, seq, timestamp, ident, w, h, family, codec in [
            (10265, 2394, "12-28 18:14:26.304", 101, 1920, 1080, "H.264（AVC）", "avc"),
            (10263, 2448, "12-28 18:14:52.597", -42, 3840, 2160, "AV1", "av1"),
        ]:
            (metric,) = parse.parse_codec_metrics(raw, uid)
            self.assertEqual(
                (
                    metric.seq,
                    metric.identity(),
                    metric.width,
                    metric.height,
                    metric.codec_family(),
                ),
                (seq, (timestamp, ident), w, h, family),
            )
            self.assertTrue(metric.matches_codec(codec))

    def test_session(self):
        session = "Sessions Stack - have 1 sessions:\n package=tv.danmaku.bili\n state=PlaybackState {state=PLAYING(3), position=2161, speed=1.0}\n"
        self.assertTrue(parse.parse_media_session_playing(session, "tv.danmaku.bili"))
        self.assertFalse(parse.parse_media_session_playing(session, a.PACKAGE))
        audio = "AudioPlaybackConfiguration piid:6471 type:android.media.AudioTrack u/pid:10265/24431 state:started attr:MEDIA"
        self.assertTrue(parse.parse_audio_playing(audio, 10265))
        self.assertFalse(parse.parse_audio_playing(audio, 10263))
        component = "tv.danmaku.bili/.MainActivityV2"
        self.assertEqual(
            parse.parse_resolved_component(
                "priority=0 preferredOrder=0\n" + component + "\n"
            ),
            component,
        )
        self.assertIsNone(parse.parse_resolved_component("No activity found"))
        hw = parse.parse_device_hardware(
            "brand=OnePlus\nmodel=PJE110\nsoc=SM8550\nrelease=17\nsdk=37\nmem_kib=15504544\n"
        )
        self.assertEqual(
            hw.format_environment((1264, 2780), 60),
            "OnePlus PJE110 (SM8550) · 16 GB · Android 17 · 1264×2780 · 60 Hz",
        )


class FlowTests(unittest.TestCase):
    def test_snapshot(self):
        mem = "TOTAL PSS: 203471 TOTAL RSS: 335644\nNative Heap: 51968 55660\nJava Heap: 16008 46888\nGraphics: 85428 85432\nNative Allocations\n Bitmap (malloced): 2 120\nBitmap (nonmalloced): 21 11,348\n"
        gfx = "GPU Caches:\n  Other:\n    StencilAttachment: 256.00 KB (4 entries)\n  Image:\n    Texture: 8.50 MB (21 entries)\n  Scratch:\n    Texture: 4.00 MB (2 entries)\nTotal GPU memory usage:\n  12460748 bytes, 11.88 MB\n"
        snap = flow.parse_snapshot(mem, gfx)
        self.assertEqual(snap.pss_mb, flow.kib_to_mb(203471))
        self.assertEqual(snap.effective_mb, snap.pss_mb)
        self.assertEqual(flow.compute_effective_mb(160, 0, 74.5, 0.6), 235.1)
        self.assertEqual(flow.compute_effective_mb(160, 85, 74.5, 0.6), 160)
        self.assertEqual(
            (snap.bitmap_total_mb, snap.bitmap_count, snap.gpu_image_mb),
            (flow.kib_to_mb(11468), 23, flow.bytes_to_mb(8.5 * 1024**2)),
        )
        self.assertEqual(
            parse.parse_display_size(
                "Physical size: 1080x2400\nOverride size: 1264x2780\n"
            ),
            (1264, 2780),
        )

    def test_metrics(self):
        conditions = flow.FlowConditions(
            "GiliGiliPhone",
            36,
            [1080, 2400],
            3,
            4,
            3,
            3,
            "pss_mb",
            "native_allocations_bitmap_mb",
        )

        def report(label, values):
            rounds = []
            for i, (peak, img, res, bg) in enumerate(values, 1):

                def snap(pss, image):
                    return flow.MemorySnapshot(
                        pss,
                        pss,
                        pss + 120,
                        50,
                        15,
                        80,
                        0.1,
                        image - 0.1,
                        image,
                        12,
                        0.05,
                        180,
                    )

                rounds.append(
                    flow.FlowRound(
                        i,
                        peak,
                        img,
                        res,
                        bg + 4,
                        bg,
                        [snap(peak, img)],
                        [snap(res, img)],
                        snap(bg + 4, img),
                        [snap(bg, img)],
                    )
                )
            return flow.FlowReport(
                1,
                label,
                label,
                "abc12345",
                "2026-12-28 14:00:00",
                conditions,
                flow.summarize_core_metrics(rounds),
                rounds,
            )

        base = report(
            "v0.1.25", [(320, 24, 295, 260), (345, 26, 305, 272), (355, 25, 310, 284)]
        )
        cand = report(
            "current",
            [(270, 4.2, 252, 226), (282, 4.1, 255, 229), (280, 4.3, 254, 231)],
        )
        self.assertEqual(base.metrics, flow.FlowMetrics(355, 25, 305, 272, 24))
        self.assertEqual(cand.metrics, flow.FlowMetrics(282, 4.2, 254, 229, 5))
        table = flow.render_flow_comparison(base, cand)
        for line in [
            "| 刷屏峰值内存（MB） | 355.00 | 282.00 | -73.00 MB (-20.6%) |",
            "| 全屏图片内存（MB） | 25.00 | 4.20 | -20.80 MB (-83.2%) |",
            "| 全屏常驻内存（MB） | 305.00 | 254.00 | -51.00 MB (-16.7%) |",
            "| 退后台内存（MB） | 272.00 | 229.00 | -43.00 MB (-15.8%) |",
            "| 多轮净增量（MB） | +24.00 | +5.00 | -19.00 MB |",
        ]:
            self.assertIn(line, table)

    def test_cards(self):
        nodes = {
            f"video-card-{i}": flow.Rect(*bounds, True)
            for i, bounds in enumerate(
                [(20, 100, 1060, 200), (20, 500, 520, 960), (560, 500, 1060, 960)]
            )
        }
        for i in (1, 2):
            self.assertEqual(
                flow.select_video_card(nodes, 2400, i)[0], f"video-card-{i}"
            )


class JourneyTests(unittest.TestCase):
    def test_controls(self):
        self.assertTrue(a.focused(f"  mCurrentFocus=Window{{12 u0 {a.ACTIVITY}}}\n"))
        for window in [
            f"mFocusedApp={a.ACTIVITY}",
            f"mCurrentFocus=Window{{x prefix{a.ACTIVITY}}}",
            f"mCurrentFocus=Window{{x other}}\n{a.ACTIVITY}",
        ]:
            self.assertFalse(a.focused(window))
        node = '<node package="io.github.giligili" resource-id="player-play" enabled="true" bounds="[9,33][120,302]" text="private"/>'

        def controls(s):
            return journey.controls("<hierarchy>" + s + "</hierarchy>done")

        self.assertEqual(
            controls(
                node + node.replace(a.PACKAGE, "other") + node.replace("true", "false")
            ),
            {"player-play": (64, 167)},
        )
        with self.assertRaises(ValueError):
            controls(node * 2)
        card = node.replace("player-play", "video-card")
        play = node.replace("player-play", "player-playback").replace(
            "text=", 'content-desc="播放" text='
        )
        self.assertEqual(
            controls(
                card + card.replace("[9,33][120,302]", "[130,33][250,302]") + play
            ),
            {"video-card-0": (64, 167), "player-play": (64, 167)},
        )

    def test_clock(self):
        x = journey.Clock(11.5, 110, 90)
        y = journey.Clock(13, 310, 90)
        self.assertAlmostEqual(x.cpu(y, 100), 133.333333, places=5)
        for left, right in [(x, journey.Clock(13, 310, 91)), (x, x), (y, x)]:
            with self.assertRaises(ValueError):
                left.cpu(right, 100)

    def test_private(self):
        logs = "\n".join(
            [
                FIRST.replace("1920x1080", "640x360"),
                READY.replace("900 duration=123456", "101 duration=9999").replace(
                    "true", "false"
                ),
                READY + " private",
                "200.125 5 8 I nsh : ui_nsh::features::player::layers: overlay id=1 count=78 captions=0",
            ]
        )
        p = journey.playback(logs)
        self.assertEqual(
            (p.frame["width"], p.overlays, p.state.position, p.state.duration),
            (640, [78], 101, 9999),
        )
        self.assertNotIn("private", str(p.state.data))


@unittest.skipUnless(os.name == "posix", "Unix only")
class InspectTests(unittest.TestCase):
    def test_journal(self):
        with tempfile.TemporaryDirectory() as temp:
            folder = inspect.directory(Path(temp), "entry")
            path = folder / "partial.jsonl"
            with inspect.private_file(path) as f:
                inspect.append(f, {"result": "in_progress"})
                inspect.append(f, {"time_s": 0.0})
            self.assertEqual(len(path.read_text().splitlines()), 2)
            self.assertEqual(folder.stat().st_mode & 0o777, 0o700)
            self.assertEqual(path.stat().st_mode & 0o777, 0o600)
            with self.assertRaises(FileExistsError):
                inspect.private_file(path)
        for name in ("outputs", "outputs/mobile/tmp"):
            with tempfile.TemporaryDirectory() as temp:
                root = Path(temp)
                (root / name).parent.mkdir(parents=True, exist_ok=True)
                (root / name).symlink_to(root)
                with self.assertRaises(ValueError):
                    inspect.directory(root, "entry")


class HomeTests(unittest.TestCase):
    def test_cache(self):
        url = home.cover_base_url(0) + "@640w_360h_1c.webp"
        body = b"fake-jpeg-bytes"
        entry = home.encode_nsh_cache_entry(url, body, home.NSH_FRESH_UNTIL)
        self.assertEqual(entry[:8], b"NSHIMG2\n")
        end = 12 + struct.unpack_from("<I", entry, 8)[0]
        header = entry[12:end]
        self.assertEqual(header, f"url\t{url}\nfresh\t4102444800\nstrict\t0\n".encode())
        self.assertEqual(
            struct.unpack_from("<QI", entry, end),
            (len(body), zlib.crc32(header + body)),
        )
        self.assertEqual(entry[end + 12 :], body)
        self.assertEqual(len(home.cache_filename(url)), 32)

    def test_db(self):
        with tempfile.TemporaryDirectory() as temp:
            path = Path(temp) / "page-snapshots.sqlite"
            home.write_snapshot_db(path, 60, 1766000000000000000)
            with closing(sqlite3.connect(path)) as db:
                schema, fp, payload = db.execute(
                    "SELECT schema_version,fingerprint,payload FROM page_snapshots WHERE scope='public' AND cache_key='giligili-home-web-recommended'"
                ).fetchone()
                self.assertEqual(
                    db.execute("SELECT COUNT(*) FROM page_snapshots").fetchone()[0], 3
                )
            self.assertEqual(schema, 3)
            self.assertEqual(fp, hashlib.sha256(payload).digest())
            page = json.loads(payload)["page"]
            self.assertEqual(len(page["items"]), 60)
            self.assertIsNone(page["next"])

    def test_settle(self):
        def frame(text_y, alpha):
            buf = bytearray([16]) * (80 * 120 * 3)
            for y in range(24, 66):
                for x in range(8, 72):
                    i = (y * 80 + x) * 3
                    buf[i : i + 3] = bytes(
                        [
                            int(24 + alpha * 200),
                            int(26 + alpha * 90),
                            int(30 + alpha * 20),
                        ]
                    )
            for y in range(text_y, text_y + 4):
                i = (y * 80 + 8) * 3
                buf[i : i + 56 * 3] = bytes([230]) * 56 * 3
            return buf

        pts = [0, 0.1, 0.2, 0.3, 0.45, 0.6, 0.9]
        raw = b"".join(
            frame(y, alpha)
            for y, alpha in [
                (72, 0),
                (80, 0),
                (88, 0),
                (88, 0),
                (88, 0.5),
                (88, 0.95),
                (88, 1),
            ]
        )
        obs = home.analyze_fling_clip(pts, raw, 80, 120, "fling_down_1")
        self.assertEqual(
            (obs.settle_s, obs.ready_s, obs.settle_image_ms), (0.2, 0.6, 400)
        )

    @unittest.skipUnless(shutil.which("ffmpeg"), "ffmpeg decoder")
    def test_jpeg(self):
        with patch("shutil.which", return_value=None):
            fallback = home.generate_cover_jpeg(3, 384, 216)
        for data in [fallback, *home.cover_batch(range(2), 384, 216)]:
            rgb = subprocess.check_output(
                [
                    "ffmpeg",
                    "-v",
                    "error",
                    "-i",
                    "pipe:0",
                    "-pix_fmt",
                    "rgb24",
                    "-f",
                    "rawvideo",
                    "pipe:1",
                ],
                input=data,
            )
            self.assertEqual(len(rgb), 384 * 216 * 3)
            self.assertGreater(max(rgb) - min(rgb), 100)


class TraceTests(unittest.TestCase):
    def setUp(self):
        self.db = sqlite3.connect(":memory:")
        self.addCleanup(self.db.close)
        self.db.executescript((trace.ROOT / "sample.sql").read_text())

    def result(self, i, offset=0, window=None):
        q = trace.QUERIES[i]
        cur = self.db.execute(q.statement(offset, window))
        lines = [",".join(c[0] for c in cur.description)]
        lines.extend(
            ",".join("[NULL]" if v is None else str(v) for v in r) for r in cur
        )
        return q.parse("\n".join(lines))

    def test_presentation(self):
        result = self.result(1)
        self.assertNotIn("private", str(result))
        row = result["rows"][0]
        self.assertEqual(
            (
                row["class"],
                row["frame_rows"],
                row["deadline_exceeded_frames"],
                row["app_deadline_jank_frames"],
                row["present_interval_avg_ms"],
            ),
            ("main_window_candidate", 2, 1, 1, 40.0),
        )
        self.db.executescript("""INSERT INTO expected_frame_timeline_slice SELECT * FROM expected_frame_timeline_slice WHERE surface_frame_token=12;
INSERT INTO actual_frame_timeline_slice SELECT upid,surface_frame_token,display_frame_token,layer_name,ts,dur+100,on_time_finish,jank_type,present_type FROM actual_frame_timeline_slice WHERE surface_frame_token=0 AND display_frame_token=22;
DELETE FROM actual_frame_timeline_slice WHERE layer_name LIKE 'SurfaceView%';""")
        result = self.result(1)
        row = result["rows"][0]
        self.assertEqual(
            (
                row["expected_matched_frames"],
                row["display_linked_frames"],
                row["interval_count"],
                row["present_interval_avg_ms"],
            ),
            (1, 1, 0, None),
        )
        self.assertIn("video_surface_candidate", result["unobserved_classes"])

    def test_scheduling(self):
        self.assertEqual(
            self.result(0)["rows"][0],
            {"window_s": 0.1, "process_count": 1, "sched_present": 1},
        )
        self.assertEqual(
            self.result(3)["rows"][0],
            {"data_loss_stat_count": 1, "error_stat_count": 1},
        )
        self.assertEqual(sum(r["cpu_ms"] for r in self.result(2)["rows"]), 25)
        self.assertEqual(
            self.result(2, 0.02, 0.01)["rows"],
            [
                {
                    "class": "render_thread",
                    "thread_count": 1,
                    "sched_slices": 1,
                    "cpu_ms": 5.0,
                }
            ],
        )

    def test_processor_output(self):
        q = trace.QUERIES[2]
        header = '"class","thread_count","sched_slices","cpu_ms"\n'
        self.assertEqual(q.parse(header + '"main",1,2,3.5')["status"], "available")
        for row in [
            "private,1,2,3",
            "main,1,2,secret",
            "main,1,2,nan",
            "main,1,2,3,secret",
            "main,1,2,3\nmain,1,2,3",
        ]:
            with self.assertRaises(ValueError):
                q.parse(header + row)

    @unittest.skipUnless(os.name == "posix", "Unix only")
    def test_capture_stream(self):
        with tempfile.NamedTemporaryFile() as temp:
            path = Path(temp.name)
            self.assertEqual(path.stat().st_mode & 0o777, 0o600)
            self.assertEqual(
                process.stream(
                    ["sh", "-c", "cat; echo private >&2"], 2, 2, b"\n\0", temp
                ),
                2,
            )
            temp.flush()
            self.assertEqual(path.read_bytes(), b"\n\0")
            with self.assertRaises(RuntimeError):
                process.stream(["sh", "-c", "echo too-big"], 2, 2, b"", temp)
        self.assertFalse(path.exists())

    def test_processor_validation_and_failures(self):
        from argparse import Namespace

        with tempfile.TemporaryDirectory() as folder:
            path = Path(folder) / "processor"
            path.write_bytes(b"#!/bin/sh")
            path.chmod(0o700)
            with self.assertRaises(ValueError):
                trace.native_tool(path)
            for magic in ("7f454c46", "cffaedfe", "feedfacf", "cafebabe"):
                path.write_bytes(bytes.fromhex(magic))
                self.assertEqual(trace.native_tool(path), path.resolve())
            with patch.object(
                process,
                "capture",
                side_effect=[
                    RuntimeError("nonzero"),
                    b"private",
                    b"class,thread_count,sched_slices,cpu_ms",
                    b"data_loss_stat_count,error_stat_count\n0,1",
                ],
            ):
                result = trace.analyze(path, path, Namespace(offset=0, window=None))
            self.assertEqual(
                result["coverage"]["reason"], "query_failed_or_schema_unsupported"
            )
            self.assertEqual(result["frames"]["reason"], "unexpected_query_output")
            self.assertEqual(result["cpu"]["status"], "no_rows")
            self.assertEqual(result["quality"]["status"], "available")
            self.assertNotIn("private", str(result))
