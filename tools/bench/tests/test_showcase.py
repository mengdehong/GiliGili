import io
import json
import unittest
from argparse import Namespace
from dataclasses import replace
from types import SimpleNamespace
from unittest.mock import Mock, call, patch
from urllib.parse import parse_qs, urlsplit

from tools.bench.core import DanmakuState, Video, json_value
from tools.bench.core import TargetName as Name
from tools.bench.report.showcase import DESKTOP_CLIENTS
from tools.bench.showcase import (
    Load,
    android,
    danmaku,
    playback,
    run_options_targets,
    scenarios,
)
from tools.bench.showcase.android import CodecExpectation as Codec
from tools.bench.showcase.playback import Progress, Reply


class AndroidTests(unittest.TestCase):
    def test_tree_cpu_and_pss(self):
        def tree(t, pss, *values):
            return SimpleNamespace(
                uptime_s=t,
                total_pss_kib=pss,
                procs=[
                    SimpleNamespace(pid=p, ticks=ticks, start_ticks=start)
                    for p, ticks, start in values
                ],
            )

        prev = tree(100, 500000, (100, 500, 1000), (101, 200, 1010))
        curr = tree(102, 600000, (100, 580, 1000), (101, 220, 1010), (102, 40, 10050))
        self.assertAlmostEqual(android.tree_cpu_percent(prev, curr, 100), 70)
        self.assertAlmostEqual(android.tree_memory_mb(curr), 614.4)
        self.assertIsNone(android.tree_cpu_percent(prev, curr, 0))
        self.assertIsNone(android.tree_cpu_percent(prev, prev, 100))
        self.assertIsNone(
            android.tree_cpu_percent(prev, tree(102, None, (100, 530, 5000)), 100)
        )

    def test_verify_stream_metric(self):
        def metric(seq, timestamp, identifier):
            return SimpleNamespace(
                seq=seq,
                width=1920,
                height=1080,
                mime="video/avc",
                playback_duration_s=20,
                input_frames=600,
                identity=lambda: (timestamp, identifier),
                codec_family=lambda: "H.264（AVC）",
                matches_codec=lambda key: key == "avc",
            )

        prev = metric(2500, "12-31 02:30:00.000", 1)
        avc = metric(10, "12-31 02:38:10.358", -9090399123521142784)
        self.assertIs(android.pick_primary_codec([prev, avc], {prev.identity()}), avc)
        for codec in (Codec.Avc, Codec.Auto):
            self.assertEqual(
                android.verify_stream_metric(avc, Load.Daily, codec, False),
                "H.264（AVC）",
            )
        for load, codec in ((Load.FourK, Codec.Avc), (Load.Daily, Codec.Av1)):
            with self.assertRaises(ValueError):
                android.verify_stream_metric(avc, load, codec, False)
        with self.assertRaises(ValueError):
            android.verify_stream_metric(None, Load.Daily, Codec.Avc, False)
        self.assertIsNone(
            android.verify_stream_metric(None, Load.Daily, Codec.Avc, True)
        )

    def test_validate_targets_and_overrides(self):
        names = [Name.Giligili, Name.Bilibili, Name.Piliplus]
        self.assertEqual(android.validate_targets(names + [Name.Giligili]), names)
        for name in names:
            self.assertEqual(android.app_override(f"{name}=app.apk")[0], name)
        for invalid in ([], [Name.Chrome]):
            with self.assertRaises(ValueError):
                android.validate_targets(invalid)
        for value in ("chrome=c.apk", "giligili=", "bad"):
            with self.assertRaises(ValueError):
                android.app_override(value)

    def test_rejects_warm_launch_and_stops_app(self):
        device = Mock()
        device.start_app.return_value = {
            "status": "ok",
            "launch_state": "warm",
            "total_ms": 200,
        }
        with (
            patch.object(android, "sleep"),
            self.assertRaisesRegex(ValueError, "非冷启动"),
        ):
            android.measure_cold_start(
                device, SimpleNamespace(package="p", launcher_activity="a")
            )
        self.assertEqual(device.stop_app.call_args_list, [call("p"), call("p")])


class DanmakuTests(unittest.TestCase):
    def test_stream_and_overlay(self):
        frame = danmaku.Frame(
            56, True, danmaku.RESOLUTION, "h264", 200, 30, None, [1120, 821]
        )
        with self.assertRaises(ValueError):
            frame.verify(True)
        frame.fps = 60
        frame.verify(True)
        frame.interval_cues = 0
        with self.assertRaises(ValueError):
            frame.verify(True)
        frame.enabled = False
        with self.assertRaises(ValueError):
            frame.verify(False)
        frame.fps = None
        frame.verify(False)
        with self.assertRaises(ValueError):
            replace(frame, resolution=(1280, 544)).verify(False)

    def test_ignores_incomplete_events(self):
        frame = danmaku.Frame(56, True, [1920, 816], "h264", 200, 30, 60, [1120, 821])
        path = Mock()
        path.read_bytes.return_value = (
            b"account-verified\ndanmaku "
            + json.dumps(json_value(frame)).encode()
            + b"\ndanmaku {"
        )
        self.assertEqual(danmaku.latest(path), frame)
        path.read_bytes.return_value += b"\n"
        with self.assertRaisesRegex(ValueError, "读取播放状态"):
            danmaku.latest(path)


class PlaybackTests(unittest.TestCase):
    def test_targets(self):
        playback.validate_options([Name.Giligili, Name.Piliplus])
        with self.assertRaises(ValueError):
            playback.validate_options([Name.Piliplus, Name.Safari])
        self.assertEqual(run_options_targets(Namespace()), [Name.Giligili])
        for field in ("all", "all_targets"):
            self.assertEqual(
                run_options_targets(Namespace(**{field: True})),
                [c[0] for c in DESKTOP_CLIENTS],
            )
        for command in ("4k", "stress"):
            self.assertEqual(
                scenarios(
                    Namespace(bvid="BV1GJ411x7h7", seconds=15, dense_danmaku=True),
                    command,
                )[0][2],
                Load.Dense,
            )

    def test_select_page(self):
        data = {"title": "video", "duration": 30}
        multi = Reply(0, data | {"pages": [{"page": 2, "duration": 12}]})
        self.assertEqual(multi.select(2).duration, 12)
        with self.assertRaisesRegex(ValueError, "missing requested video part"):
            multi.select(1)
        for single in (data, data | {"pages": None}, data | {"pages": []}):
            self.assertEqual(Reply(0, single).select(1).duration, 30)
            with self.assertRaisesRegex(ValueError, "missing requested video part"):
                Reply(0, single).select(2)

    def test_reply_errors(self):
        for reply, error in [
            (Reply(-404), "public video request failed (code -404)"),
            (Reply(0), "missing public video data"),
            (Reply(0, {"title": "  ", "duration": 1}), "empty public video title"),
        ]:
            with self.assertRaises(ValueError) as raised:
                reply.select(1)
            self.assertEqual(str(raised.exception), error)
        for invalid in (0, -1, float("inf"), float("nan"), True, "1", None):
            with self.assertRaisesRegex(ValueError, "invalid public video duration"):
                Reply(0, {"title": "video", "duration": invalid}).select(1)
        for invalid in (0, -1, True, 2**32):
            with self.assertRaises(ValueError):
                Reply(0, {"title": "video", "duration": 30}).select(invalid)

    def test_http_selects_part_and_checks_code(self):
        video = Video("BV1GJ411x7h7", 2)
        payload = {
            "code": 0,
            "data": {
                "title": "片名",
                "duration": 60,
                "pages": [{"page": 2, "duration": 17}],
            },
        }
        with patch.object(
            playback, "urlopen", return_value=io.BytesIO(json.dumps(payload).encode())
        ) as request:
            result = playback.public_video(video)
        self.assertEqual((result.title, result.duration), ("片名", 17))
        url = urlsplit(request.call_args.args[0])
        self.assertEqual(
            (url.scheme, url.netloc, url.path),
            ("https", "api.bilibili.com", "/x/web-interface/view"),
        )
        self.assertEqual(parse_qs(url.query), {"bvid": [video.bvid]})
        self.assertEqual(request.call_args.kwargs, {"timeout": 7})
        with (
            patch.object(playback, "urlopen", return_value=io.BytesIO(b'{"code":-1}')),
            self.assertRaisesRegex(ValueError, "code -1"),
        ):
            playback.public_video(video)

    def test_resolution(self):
        for load, sizes in [
            (Load.Daily, [(1920, 1080), (1080, 1920)]),
            (Load.FourK, [(3840, 2160)]),
            (Load.Dense, [(1920, 1080)]),
        ]:
            for size in sizes:
                self.assertTrue(load.matches(*size))
        for load, sizes in [
            (Load.Daily, [(1280, 720), (3840, 2160), (2560, 1440)]),
            (Load.FourK, [(1920, 1080), (7680, 4320)]),
            (Load.Dense, [(0, 0)]),
        ]:
            for size in sizes:
                self.assertFalse(load.matches(*size))

    def test_rejects_stalls_and_seeks(self):
        before = Progress(12, 0)
        before.verify(Progress(42, 30))
        for position in (12, 80):
            with self.assertRaises(ValueError):
                before.verify(Progress(position, 30))

    def test_restore_danmaku_after_sampling_error(self):
        player = playback.Player(
            Mock(), SimpleNamespace(load=Load.Daily), 1, 2, None, None
        )
        with (
            patch.object(player, "danmaku", return_value=DanmakuState.On) as toggle,
            self.assertRaisesRegex(RuntimeError, "failed"),
        ):
            player.with_danmaku_off(Mock(side_effect=RuntimeError("failed")))
        self.assertEqual(
            toggle.call_args_list,
            [call(), call(DanmakuState.Off), call(DanmakuState.On)],
        )

    def test_leave_fullscreen_after_failure(self):
        from tools.bench.platform.macos import capture

        session = SimpleNamespace(devtools=Mock())
        player = playback.Player(
            session, SimpleNamespace(load=Load.FourK), 1, 2, "page", None
        )
        display = object()
        with (
            patch.object(capture, "wait_for_window", side_effect=TimeoutError),
            patch.object(capture, "leave") as leave,
            self.assertRaises(TimeoutError),
        ):
            player.measure(display, Mock())
        leave.assert_called_once_with(1, display)
        session.devtools.enter_fullscreen.assert_called_once_with("page")

    def test_legacy_flag_allows_missing_trace_only(self):
        from tools.bench.showcase.linux import verify_stream_trace

        path = Mock()
        path.read_text.return_value = ""
        with self.assertRaises(ValueError):
            verify_stream_trace(path, Load.Daily, False)
        self.assertFalse(verify_stream_trace(path, Load.Daily, True))
        line = "giligili.playback resolution=1920x1080 codec=h264 danmaku=off"
        path.read_text.return_value = line
        self.assertTrue(verify_stream_trace(path, Load.Daily, False))
        for invalid in ("codec=av1", "danmaku=on", "resolution=1280x720"):
            path.read_text.return_value = line + " " + invalid
            with self.assertRaises(ValueError):
                verify_stream_trace(path, Load.Daily, True)
