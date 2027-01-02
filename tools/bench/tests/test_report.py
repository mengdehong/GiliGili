import io
import json
import tempfile
import unittest
from contextlib import redirect_stdout
from copy import deepcopy
from pathlib import Path

from tools.bench import report
from tools.bench.core import TargetName, json_value
from tools.bench.core.metrics import Phase, ProcessIdentity, ProcessSample, sample
from tools.bench.report import (
    android as a,
)
from tools.bench.report import (
    perf as p,
)
from tools.bench.report import (
    render as r,
)
from tools.bench.report import (
    showcase as s,
)
from tools.bench.report import (
    special,
)

ROOT = Path(__file__).resolve().parents[3]


def record(key, value, scenario=None):
    conditions = {"runtime": "linux"}
    if scenario:
        conditions["scenario"] = scenario
    return p.Record(
        "0.1.24", "abc", "2026-12-26-120000", conditions, [p.Round({key: value})]
    )


class PerfTests(unittest.TestCase):
    def test_registry(self):
        self.assertEqual(len(p.SCENES), len(p.Scene))
        for scene in p.Scene:
            spec = scene.spec()
            self.assertEqual(spec.scene, scene)
            self.assertEqual(spec.name, scene.value)
            self.assertGreaterEqual(spec.default_runs, 1)
            if spec.tier == p.SceneTier.Core:
                self.assertIsNone(spec.worker_scenario)
                self.assertIsNone(spec.sample_secs)
            else:
                self.assertEqual(spec.worker_scenario, spec.name)
            if spec.sample_secs:
                self.assertTrue(spec.cpu_metric)
                self.assertTrue(spec.memory_metric)

    def test_special_scenes(self):
        data = {}
        for scene in p.Special:
            self.assertEqual(p.Special(scene.value), scene)
            self.assertRaises(ValueError, p.Scene, scene.value)
            self.assertNotIn(scene, p.selected_scenes(p.Suite.All))
            rec = record("Overlay FPS", 60, scene.value)
            rec.rounds.append(p.Round({"Overlay FPS": 45}))
            self.assertEqual(p.worst_value(rec, "Overlay FPS"), 45)
            data[scene.value] = rec
        p.validate_report(data)
        self.assertEqual(len(p.ordered_scenes(data)), len(p.Special))

    def test_suite_order(self):
        self.assertEqual(
            p.selected_scenes(p.Suite.Core),
            ["package", "startup", "idle", "1080p", "4k", "opening"],
        )
        self.assertEqual(
            p.selected_scenes(p.Suite.Extended),
            ["switch", "hidden", "detail-ui", "idle-anim"],
        )
        self.assertEqual(p.selected_scenes(p.Suite.All), list(p.Scene))
        self.assertEqual(
            p.selected_scenes(p.Suite.Core, ["idle-anim", "idle", "startup", "idle"]),
            ["startup", "idle", "idle-anim"],
        )
        self.assertEqual(p.selected_scenes(p.Suite.Extended, ["package"]), ["package"])

    def test_change(self):
        for k, x, y, change in (
            ("CPU %", 0.4, 0.75, "+0.35 pp"),
            ("Hidden CPU %", 0.2, 0.201, "+0.00 pp"),
            ("Idle anim CPU %", 0, 0.5, "+0.50 pp"),
            ("CPU %", 10, 12, "+20.0%"),
            ("Delays >50ms", 0, 0, "+0.00"),
            ("Hover outer redraws", 0, 2, "+2.00"),
            ("Worker cold starts", 0, 1, "+1.00"),
            ("Hidden video frames", 1, 0, "-1.00"),
            ("Offscreen wakes / s", 0, 0, "+0.00"),
            ("Switch to frame ms", 50, 40, "-20.0%"),
        ):
            self.assertEqual(p.format_change(k, x, y), change)

    def test_store(self):
        data = {
            "idle-anim": record("Idle anim CPU %", 0.3, "idle-anim"),
            "switch": record("Worker cold starts", 0, "switch"),
            "startup": record("Window ms", 180),
            "hidden": record("Hidden video frames", 0, "hidden"),
            "detail-ui": record("Hover outer redraws", 0, "detail-ui"),
            "1080p": record("CPU %", 8.5),
        }
        p.validate_report(data)
        self.assertEqual(
            list(dict(p.ordered_scenes(data))),
            ["startup", "1080p", "switch", "hidden", "detail-ui", "idle-anim"],
        )
        self.assertRaises(
            ValueError, p.validate_report, {"unknown-scene": record("CPU %", 1)}
        )
        with tempfile.TemporaryDirectory() as tmp, redirect_stdout(io.StringIO()):
            store = p.PerfStore(tmp)
            name = "linux-x86_64-weston"
            for group in (["startup"], ["switch", "idle-anim"]):
                path = Path(tmp) / "incoming.json"
                p.save(path, {k: data[k] for k in group})
                p.run_import(store, path, name, True)
            baseline = store.load_baseline(name)
            p.validate_report(baseline)
            self.assertEqual(
                list(dict(p.ordered_scenes(baseline))),
                ["startup", "switch", "idle-anim"],
            )
            self.assertEqual(set(store.load_latest(name)), set(group))
            p.run_compare(store, name, path)
            self.assertEqual(len(list(store.history_dir(name).glob("*.json"))), 2)

    def test_legacy_and_profiles(self):
        with tempfile.TemporaryDirectory() as tmp, redirect_stdout(io.StringIO()):
            store = p.PerfStore(tmp, True)
            p.save(Path(tmp) / "baseline.json", {"startup": record("Window ms", 200)})
            self.assertIn("startup", store.load_baseline("macos-aarch64-native"))
            self.assertEqual(store.load_baseline("macos-special"), {})
            path = Path(tmp) / "incoming.json"
            rec = record("Window ms", 180)
            rec.conditions = {"runtime": "android", "engine": "exo"}
            p.save(path, {"startup": rec})
            name = "android-device-exo"
            p.run_import(store, path, name, False)
            self.assertTrue(store.latest_path(name).exists())
            self.assertFalse(store.baseline_path(name).exists())
            p.run_baseline(store, name)
            self.assertTrue(store.baseline_path(name).is_file())
            p.run_compare(store, name)
            p.run_import(store, path, "tvos-sim", True)
            self.assertTrue(store.baseline_path("tvos-sim").is_file())
            for bad in ("../escape", "a/b", ""):
                self.assertRaises(ValueError, p.run_import, store, path, bad, True)

    def test_samples_roundtrip(self):
        rec = record("Window ms", 180)
        rec.rounds[0].samples = [
            sample(0.1, 1, Phase.Steady, [ProcessSample(ProcessIdentity(7, 1), 100)])
        ]
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "report.json"
            p.save(path, {"startup": rec})
            self.assertEqual(p.read_report(path), {"startup": rec})
            self.assertNotIn("delays_us", json_value(rec.rounds[0]))
        rec.rounds.append(p.Round({"CPU %": 1.0}))
        self.assertRaisesRegex(
            ValueError, "各轮指标字段不一致", p.validate_report, {"startup": rec}
        )
        self.assertRaisesRegex(
            ValueError,
            "非有限",
            p.validate_report,
            {"idle": record("CPU %", float("inf"))},
        )

    def test_special_chart(self):
        data = {}
        for key in ("mixed-danmaku", "comments", "sr-general", "sr-anime"):
            rec = record("CPU %", 12)
            rec.conditions = {
                "fixture": 1,
                "power": "AC",
                "environment": {
                    "chip": "M5",
                    "memory_bytes": 17179869184,
                    "os_version": "26",
                },
            }
            rec.rounds[0].values.update(
                {
                    "Memory MB": 125,
                    "Overlay FPS": 60,
                    "Drawn cues": 8000,
                    "CPU ms/step": 2,
                    "Scratch MB": 10,
                    "GPU ms": 5,
                }
            )
            data[key] = rec
        cand = deepcopy(data)
        chart = special.chart(data, cand)
        self.assertEqual(chart.count("<article>"), 12)
        self.assertIn("M5 · 16 GB", chart)
        cand["comments"].conditions["power"] = "battery"
        self.assertRaises(ValueError, special.chart, data, cand)
        del cand["comments"]
        self.assertRaises(ValueError, special.chart, data, cand)


def home(version, cpu, p95=10, jank=1, settle=100, memory=200):
    return a.HomeScrollReport(
        1,
        "home-scroll",
        "home-scroll-v1-n180",
        version,
        "abc",
        "2026-12-28-140000",
        "android-ace3-home-scroll",
        {},
        a.HomeScrollMetrics(cpu, p95, jank, settle, memory),
        [],
    )


def flow(label, peak):
    conditions = a.FlowConditions(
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
    return a.FlowReport(
        1,
        label,
        label,
        "abc",
        "2026-12-28 14:00:00",
        conditions,
        a.FlowMetrics(peak, 20, 250, 220, 5),
        [],
    )


class CompareTests(unittest.TestCase):
    def test_android_table(self):
        md = a.render_home_scroll_comparison(
            home("0.1.25", 42, 14.5, 6.2, 380, 240),
            home("current", 33.6, 9.8, 2.1, 190, 192),
        )
        for text in (
            "处理器占用",
            "帧耗时 P95",
            "卡顿率",
            "停稳出图耗时",
            "峰值内存",
            "-4.10 pp",
            "-50.0%",
        ):
            self.assertIn(text, md)

    def test_flow(self):
        base, cand = flow("a|b", 300), flow("new", 270)
        self.assertIn("a&#124;b", a.render_flow_single_markdown(base))
        self.assertIn(
            "+5.00 | +5.00 | +0.00 MB |", a.render_flow_comparison(base, cand)
        )
        cand.conditions.rounds += 1
        self.assertRaises(ValueError, a.render_flow_comparison, base, cand)
        cand.conditions.device = "other"
        self.assertRaises(ValueError, a.render_flow_comparison, base, cand)
        self.assertIn("-10.0%", a.render_flow_comparison(base, cand, True))

    def test_auto_detect(self):
        base, cand = s.Benchmark.published(), s.Benchmark.published()
        base.clients[0].version = "0.1.24"
        cand.clients = cand.clients[:1]
        cand.clients[0].version = "0.1.25"
        with tempfile.TemporaryDirectory() as tmp, redirect_stdout(io.StringIO()):
            left, right, out = [
                Path(tmp) / name for name in ("a", "b", "sub/report.md")
            ]
            for first, second, expected in (
                (base, cand, "| 指标 | 0.1.24 | 0.1.25 | 变化幅度 |"),
                (home("old", 40), home("new", 30), "-25.0%"),
                (flow("old", 300), flow("new", 270), "-10.0%"),
                (
                    {"startup": record("Window ms", 200)},
                    {"startup": record("Window ms", 160)},
                    "-20.0%",
                ),
            ):
                left.write_text(json.dumps(json_value(first)))
                right.write_text(json.dumps(json_value(second)))
                report.compare(
                    report.CompareArgs(
                        first=left, second=right, allow_env_diff=True, out=out
                    )
                )
                self.assertIn(expected, out.read_text(encoding="utf8"))
            self.assertRaisesRegex(
                ValueError,
                "报告类型不一致",
                report.render_file_comparison,
                left,
                ROOT / "tools/bench/benchmark.json",
            )
        self.assertRaises(ValueError, report.detect_kind, {})
        self.assertRaises(ValueError, report.compare, report.CompareArgs())


def linux(version, cpu=1, mem=1, cold=0.25):
    data = s.Benchmark.published()
    data.platform = "linux"
    data.environment = "Intel i7-14700 · 64 GB · Arch Linux · Wayland"
    data.memory_metric = "pss_mb"
    data.window_size = [1280, 800]
    data.four_k_fullscreen = None
    data.clients = data.clients[:1]
    client = data.clients[0]
    client.four_k_window_px = client.four_k_version = None
    client.version = version
    client.package_mb = 40 * mem
    client.cold_s = [cold - 0.01, cold, cold + 0.02]
    client.home = [s.Usage(0, 120 * mem) for _ in range(3)]
    client.daily = [s.Usage(20 * cpu, 240 * mem) for _ in range(3)]
    client.four_k = [s.Usage(40 * cpu, 300 * mem) for _ in range(3)]
    return data


def android():
    data = s.Benchmark.read(ROOT / "tools/bench/benchmark-android.json")
    for c, cpu, pkg, p95, jank in zip(
        data.clients,
        [14.2, 41.5, 24.5],
        [24.11, 251.92, 25.45],
        [6.4, 16.8, 10.2],
        [0.2, 4.6, 1.4],
    ):
        c.package_mb = pkg
        c.daily = [s.Usage(cpu, 420) for _ in range(3)]
        c.scroll = [s.ScrollUsage(56, 390, p95, jank) for _ in range(3)]
    return data


class ShowcaseTests(unittest.TestCase):
    def test_versions(self):
        base, cand = linux("v0.1.24"), linux("v0.1.25-preview.3", 0.5, 0.9, 0.2)
        for reading in cand.clients[0].home:
            reading.cpu = 0.2
        md = s.render_comparison(base, cand)
        for text in (
            "| 指标 | v0.1.24 | v0.1.25-preview.3 | 变化幅度 |",
            "| 1080p 在线播放 · CPU（%） | 20.00 | 10.00 | -10.00 (-50.0%) |",
            "| 1080p 在线播放 · 内存（MB） | 240.00 | 216.00 | -24.00 (-10.0%) |",
            "| 首页静置 · CPU（%） | 0.00 | 0.20 | +0.20 pp |",
            "| 启动耗时（s） | 0.250 | 0.200 | -0.050 (-20.0%) |",
            "| 安装包（MB） | 40.00 | 36.00 | -4.00 (-10.0%) |",
        ):
            self.assertIn(text, md)
        mac = s.Benchmark.published()
        mac.four_k_fullscreen = None
        mac.clients[0].four_k_window_px = None
        mac.clients[0].four_k_version = None
        mac.clients[0].version = "0.1.24"
        for reading in mac.clients[0].daily:
            reading.cpu = 8.05
        md = s.render_comparison(mac, linux("v0.1.25-preview.3"), True)
        self.assertIn("| 指标 | 0.1.24 | v0.1.25-preview.3 | 变化幅度 |", md)
        self.assertIn("| 1080p 在线播放 · CPU（%） | 8.05 | 20.00 |", md)
        self.assertIn("smaps_rollup", s.render_single_markdown(base))

    def test_conditions(self):
        base, cand = linux("v1"), linux("v2")
        cand.environment = "other"
        self.assertRaises(ValueError, s.render_comparison, base, cand)
        self.assertIn("候选环境：other", s.render_comparison(base, cand, True))
        cand.daily = "BV1yt4y1Q7SS"
        self.assertRaises(ValueError, s.render_comparison, base, cand, True)

    def test_android(self):
        data = android()
        data.validate()
        md, chart, height = r.android_report(data)
        for text in (
            "| 指标 | GiliGili | 哔哩哔哩官方 | PiliPlus |",
            "| 1080p 在线播放 · CPU（%） | 14.20 | 41.50 | 24.50 |",
            "| 首页滑动 · 帧耗时 P95（ms） | 6.40 | 16.80 | 10.20 |",
            "| 首页滑动 · 卡顿率（%） | 0.20 | 4.60 | 1.40 |",
            "| 安装包（MB） | 24.11 | 251.92 | 25.45 |",
        ):
            self.assertIn(text, md)
        self.assertEqual(chart.count("<section"), 12)
        self.assertIn("<main class='scroll'>", chart)
        self.assertIn("首页滑动", chart)
        self.assertEqual(height, 1260)
        no = android()
        for c in no.clients:
            c.scroll = None
        md, chart, h = r.android_report(no)
        self.assertNotIn("首页滑动", md)
        self.assertEqual(chart.count("<section"), 8)
        self.assertEqual(h, 860)
        cand = android()
        cand.clients[0].version = "0.2.1"
        for item in cand.clients[0].scroll:
            item.jank_percent = 0
            item.frame_p95_ms = 5.12
        diff = s.render_comparison(data, cand)
        self.assertIn(
            "| 首页滑动 · 帧耗时 P95（ms） | 6.40 | 5.12 | -1.28 (-20.0%) |", diff
        )
        self.assertIn("| 首页滑动 · 卡顿率（%） | 0.20 | 0.00 | -0.20 pp |", diff)
        cand.clients = cand.clients[:1]
        cand.reuse_comparisons(data, 3)
        cand.validate()
        self.assertEqual(len(cand.clients), 3)

    def test_reuse(self):
        base, current = s.Benchmark.published(), s.Benchmark.published()
        base.date = "2026-12-12 至 2026-12-13"
        current.date = "2026-12-14"
        current.chrome_extensions = None
        current.clients = current.clients[:1]
        current.clients[0].version = "new"
        current.clients[0].package_mb = None
        expected = deepcopy(base.clients[1:])
        base.clients.reverse()
        current.reuse_comparisons(base, 3)
        current.validate()
        self.assertEqual(current.date, "2026-12-12 至 2026-12-14")
        self.assertEqual(current.chrome_extensions, base.chrome_extensions)
        self.assertEqual(current.clients[0].version, "new")
        self.assertIsNone(current.clients[0].package_mb)
        self.assertEqual(current.clients[:0:-1], expected)

    def test_incompatible(self):
        current = s.Benchmark.published()
        current.clients = current.clients[:1]
        self.assertRaises(
            ValueError, current.reuse_comparisons, s.Benchmark.published(), 4
        )
        for k, v in (("seconds", 31), ("environment", "other")):
            base = s.Benchmark.published()
            setattr(base, k, v)
            self.assertRaises(ValueError, current.reuse_comparisons, base, 3)
        self.assertEqual(len(current.clients), 1)

    def test_fullscreen(self):
        data = s.Benchmark.published()
        window = data.clients[0].four_k_window_px
        data.clients[0].four_k_window_px = None
        self.assertRaises(ValueError, data.validate)
        data.clients[0].four_k_window_px = window
        data.validate()
        for text in r.desktop_report(data):
            self.assertIn("4K 播放器全屏", text)
        old = deepcopy(data)
        old.four_k_fullscreen = None
        for c in old.clients:
            c.four_k_window_px = c.four_k_version = None
        self.assertRaises(ValueError, s.render_comparison, old, data, True)
        data.clients = data.clients[:1]
        self.assertRaises(ValueError, data.reuse_comparisons, old, 3)
        base = s.Benchmark.published()
        base.clients[1].four_k_window_px = [2560, 1600]
        self.assertRaises(ValueError, data.reuse_comparisons, base, 3)
        base = s.Benchmark.published()
        base.four_k_fullscreen.refresh_hz = 120
        self.assertRaises(ValueError, data.reuse_comparisons, base, 3)
        data.reuse_comparisons(s.Benchmark.published(), 3)
        data.validate()

    def test_timing(self):
        data = s.Benchmark.published()
        timing = s.PlaybackTiming(5, 15)
        for c in data.clients:
            c.playback_timing = None
        data.clients[0].playback_timing = timing
        md, chart = r.desktop_report(data)
        self.assertIn("首页每轮预热 15 秒，采样 30 秒", md)
        self.assertEqual(md.count("播放预热 5 秒，采样 15 秒"), 1)
        self.assertEqual(md.count("播放预热 15 秒，采样 30 秒"), 3)
        self.assertIn("各端播放计时不同", chart)
        for c in data.clients:
            c.playback_timing = timing
        md, chart = r.desktop_report(data)
        self.assertIn("播放每轮预热 5 秒，采样 15 秒", md)
        self.assertNotIn("各端播放计时不同", chart)

    def test_home_mean(self):
        data = s.Benchmark.published()
        c = data.clients[0]
        c.home = [s.Usage(v, v * 10) for v in (1, 2, 9)]
        c.daily = deepcopy(c.home)
        md, chart = r.desktop_report(data)
        for text in (md, s.render_comparison(data, data)):
            self.assertIn("| 首页静置 · 内存（MB） | 40.00 |", text)
            self.assertIn("| 首页静置 · CPU（%） | 2.00 |", text)
            self.assertIn("| 1080p 在线播放 · 内存（MB） | 20.00 |", text)
        self.assertIn("<strong>40.00</strong>", chart)

    def test_published(self):
        for data, fn, path in (
            (s.Benchmark.published(), r.desktop_report, "docs/BENCHMARK.md"),
            (
                s.Benchmark.read(ROOT / "tools/bench/benchmark-android.json"),
                r.android_report,
                "docs/android/BENCHMARK.md",
            ),
        ):
            data.clients.reverse()
            data.validate()
            md, chart = fn(data)[:2]
            self.assertEqual(md, (ROOT / path).read_text(encoding="utf8"))
            self.assertNotIn("<table", chart)
            self.assertIn("安装包（MB）", chart)
            for value in (data.codec, data.daily, data.four_k):
                self.assertIn(value, md)
                self.assertIn(value, chart)

    def test_verified(self):
        data = s.Benchmark.published()
        for client in data.clients:
            client.danmaku_off_verified = True
        md, chart = r.desktop_report(data)
        self.assertIn("关闭弹幕", md)
        self.assertIn(">关闭弹幕<", chart)
        legacy = json_value(data)
        del legacy["clients"][1]["danmaku_off_verified"]
        md, chart = r.desktop_report(report.decode(s.Benchmark, legacy))
        self.assertNotIn("关闭弹幕", md)
        self.assertNotIn("<span>关闭弹幕</span></div>", chart)

    def test_danmaku(self):
        data = s.Benchmark.published()
        data.clients[0].danmaku = None
        chart = r.desktop_report(data)[1]
        self.assertEqual(chart.count("<section"), 8)
        self.assertNotIn("弹幕测试", chart)
        data.clients[0].danmaku = s.DanmakuComparison(
            "BV1yt4y1Q7SS",
            56,
            15,
            "高密度弹幕",
            [775, 791, 780],
            [s.Usage(8, 200)] * 3,
            [s.Usage(cpu, 200) for cpu in (49.65, 48.89, 48.25)],
        )
        data.validate()
        chart = r.desktop_report(data)[1]
        self.assertEqual(chart.count("<section"), 10)
        self.assertIn("780 条", chart)
        self.assertIn("<strong>48.89</strong>", chart)

    def test_changes_and_escaping(self):
        data = s.Benchmark.published()
        for reading, v in zip(data.clients[0].daily, [191, 150, 1]):
            reading.cpu = v
        data.clients[0].package_mb = 123.45
        md, chart = r.desktop_report(data)
        self.assertIn("| 安装包（MB） | 123.45 |", md)
        self.assertIn("<strong>123.45</strong>", chart)
        for c in data.clients:
            c.package_mb = None
        data.environment = "<script>alert(42)</script>"
        md, chart = r.desktop_report(data)
        self.assertIn("| 150.00 |", md)
        self.assertIn("<strong>150.00</strong>", chart)
        self.assertNotIn("安装包", md + chart)
        self.assertNotIn("<script>", chart)

    def test_invalid_samples(self):
        for mutate in (
            lambda c: c.home.pop(),
            lambda c: setattr(c, "name", TargetName.Chrome),
            lambda c: setattr(c, "package_mb", 0),
            lambda c: setattr(c.daily[0], "cpu", -1),
        ):
            data = s.Benchmark.published()
            mutate(data.clients[0])
            self.assertRaises(ValueError, data.validate)
