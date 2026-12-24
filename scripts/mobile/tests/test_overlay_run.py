import sys
from pathlib import Path
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
try:
    import overlay_run as trial
finally:
    sys.path.pop(0)


class LocalCrossover(unittest.TestCase):
    def test_balanced_speeds_and_control_arms(self):
        runs = list(trial.order(4))
        self.assertEqual(len(runs), 24)
        for rate in (1, 2):
            for state in (1, 0):
                group = "".join(variant for variant, speed, enabled in runs if (speed, enabled) == (rate, state))
                self.assertEqual(group, "abbaabba" if state else "baab")

    def test_untrusted_logs_are_never_copied(self):
        for body in ("run=4 private=1", "run=4 rate=1 name=sensitive", "run=5", "run=4 run=4",
                     "run=4 video=123", "run=4 rate=2.25"):
            self.assertIsNone(trial.numbers(body, 4))
        self.assertEqual(trial.numbers("run=4 translations=-1",4), {"run": 4, "translations": -1})
        counters = trial.numbers("run=4 gpu_p95_upper_us=1250 power_rails=0 current_end_ua=-30", 4)
        self.assertEqual(counters["current_end_ua"], -30)
        self.assertEqual(counters["gpu_p95_upper_us"], 1250)
        self.assertIsNone(trial.numbers("run=4 gpu_p95_upper_us=2 line2=4", 4))

    def test_missing_teardown_or_unverified_window_is_not_a_sample(self):
        start = "phase=3 variant=1 run=10 start_position_ms=1001 seconds=40"
        complete = "phase=4 variant=1 run=10 rate=1 overlay=0 valid=1 error=0 elapsed_ms=40012 rendered_frames=1200"
        release = "phase=4 variant=1 run=10 released=1 keep_screen_on=0 error=0"
        raw = "\n".join([start,complete,release])
        def read(text):
            return trial.result(text,10,"b",1,0,40)
        self.assertEqual(read(raw)["start_position_ms"],1001)
        self.assertIsNone(read(raw.replace(release,"")))
        for broken in [raw.replace(start,""), raw.replace("1001","1550"), raw.replace("40012","39500"),
                       raw.replace(release, release.replace("variant=1", "variant=0")),
                       raw.replace(release, release.replace("error=0", "error=3")),
                       raw.replace("rate=1", "rate=2"), raw.replace("keep_screen_on=0", "keep_screen_on=1")]:
            with self.assertRaises(trial.bench.BenchError):
                read(broken)

    def test_invalid_runs_do_not_pull_down_the_median(self):
        def record(cpu, valid):
            return dict(rate=1, overlay=1, variant=0, cpu_milli_percent=cpu, ui_mean_us=3000,
                        decoder_dropped=0, ui_deadline_miss=0, display_hz_milli_min=120000,
                        display_hz_milli_max=120000, valid=valid)
        summary = trial.summary([record(1,0),record(60000,1),record(55000,1)])
        self.assertEqual(summary[0]["count"],2)
        self.assertEqual(summary[0]["cpu_single_core_median"],57.5)
        self.assertIsNone(summary[0]["gpu_duration_us_median"])
        runs = [dict(record(50000, 1), gpu_mean_us=gpu, ui_gaps=gaps)
                for gpu, gaps in ((1250, 10), (-1, 2), (1350, 3))]
        timed, = trial.summary(runs)
        self.assertEqual(timed["gpu_duration_us_median"], 1300)
        self.assertEqual(timed["ui_gaps_median"], 3)

    def test_equal_source_is_not_enough_for_a_rendering_comparison(self):
        a = dict(valid=1, overlay=1, width_px=1264, height_px=711, density_milli=3000, font_scale_milli=1000,
                 admitted=33, cues=5, schedule=3364533706, load_dropped=-1)
        trial.verify_match([a, dict(a, load_dropped=0), dict(a, overlay=0, admitted=0)])
        for change in (dict(admitted=11), dict(schedule=123), dict(height_px=721), dict(cues=-1), dict(load_dropped=1)):
            with self.assertRaises(trial.bench.BenchError):
                trial.verify_match([a, {**a, **change}])
