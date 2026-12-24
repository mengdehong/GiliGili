from pathlib import Path
import sys
import unittest
from unittest.mock import Mock, call, patch

SCRIPTS = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(SCRIPTS))
try:
    import journey
finally:
    sys.path.pop(0)


class Replay(unittest.TestCase):
    def test_focus_is_scoped_to_actual_top_activity(self):
        app = journey.bench.ACTIVITY
        self.assertTrue(journey.focused(f"  mCurrentFocus=Window{{12 u0 {app}}}\n"))
        for line in [f"mFocusedApp={app}", f"mCurrentFocus=Window{{x {app}Extra}}",
                     f"mCurrentFocus=Window{{x other}}\n{app}", f"mCurrentFocus=Window{{x prefix{app}}}"]:
            self.assertFalse(journey.focused(line))

    def test_controls_do_not_keep_text_or_background_nodes(self):
        node = '<node package="io.github.giligili" resource-id="player-play" enabled="true" bounds="[9,33][120,302]" text="private"/>'
        other = node.replace("io.github.giligili", "example.unrelated")
        invalid = node.replace("9,33", "199,33")
        invisible = node.replace("true", "false")
        raw = '<?xml version="1.0"?><hierarchy>' + node + other + invalid + invisible + '</hierarchy>done'
        self.assertEqual(journey.controls(raw), {"player-play": (9, 33, 120, 302)})
        with self.assertRaises(journey.Interrupted):
            journey.controls("<hierarchy>" + node * 2 + "</hierarchy>")
        with self.assertRaises(journey.Interrupted):
            journey.controls("private string with no tree")

    @patch("journey.time.sleep")
    def test_history_uses_the_visible_navigation_for_each_device(self, _sleep):
        handheld = [call("nav-mine", "rail-home"), call("mine-history", "nav-mine")]
        sidebar = [call("rail-account", "rail-home"), call("mine-history", "rail-account")]
        for target, path in [("GiliGiliTV", sidebar), ("GiliGiliTablet", sidebar),
                             ("GiliGiliPhone", handheld), ("PJE110", handheld)]:
            with self.subTest(target=target):
                replay = Mock(target=target)
                replay.ready.return_value = ((0, {}, 0, 1000), {"width": 640, "height": 360}, [])
                journey.Journey.history(replay, 1000, 640, 360)
                self.assertEqual(replay.activate.call_args_list, path + [call("video-card-0", "history-heading")])

    def test_local_clock_not_wall_clock_or_core_count(self):
        self.assertAlmostEqual(journey.cpu((11.5, 110, 90), (13, 310, 90), 100), 133.33333333)
        for args in [((1, 0, 0), (2, 10, 1)), ((1, 10, 0), (2, 5, 0)), ((1, 1, 1), (1, 1, 1))]:
            with self.assertRaises(journey.Interrupted):
                journey.cpu(*args, 100)

    def test_logs_never_pass_through_private_fields(self):
        prefix = "200.125 5 8 I nsh : ui_nsh::features::player::session: "
        lines = ["first frame id=1 ms=112 size=640x360 decoder=synthetic candidate=0",
                 "media id=1 ready playing=false position=101 duration=9999 dropped=1 released=false",
                 "media id=1 ready playing=true position=799 duration=9999 dropped=1 released=false private"]
        logs = [prefix + line for line in lines]
        logs.append("200.125 5 8 I nsh : ui_nsh::features::player::layers: overlay id=1 count=78 captions=0")
        state, frame, overlay = journey.media_state("\n".join(logs))
        self.assertEqual(state[2:], (101, 9999))
        self.assertFalse(state[1]["playing"])
        self.assertEqual(frame["width"], 640)
        self.assertEqual(overlay, [78])
        self.assertNotIn("private", str(state))

    def test_no_key_event_when_foreground_has_changed(self):
        issued = []
        def runner(args):
            issued.append(args)
            return ({"get-state": "device", "ro.product.model": "PJE110", "CLK_TCK": "100",
                     journey.bench.PACKAGE: "571"}.get(args[-1], "mCurrentFocus=Window{x other}"), "ok")
        replay = journey.Journey(journey.bench.Device(ace3=True, runner=runner))
        replay.pid = 571
        with self.assertRaises(journey.Interrupted):
            replay.keys(126)
        with self.assertRaises(journey.Interrupted):
            replay.keys(3)
        self.assertFalse(any("input" in args for args in issued))
