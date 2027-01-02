import json
import math
import sys
import tempfile
from dataclasses import dataclass, field
from enum import StrEnum
from pathlib import Path

from ..core import json_value, metrics, now_timestamp, validate_profile
from . import decode, ensure, read_value


class SceneTier(StrEnum):
    Core = "core"
    Extended = "extended"


class Suite(StrEnum):
    Core = "core"
    Extended = "extended"
    All = "all"


class Scene(StrEnum):
    Package = "package"
    Startup = "startup"
    Idle = "idle"
    Hd = "1080p"
    Uhd = "4k"
    Opening = "opening"
    Switch = "switch"
    Hidden = "hidden"
    DetailUi = "detail-ui"
    IdleAnim = "idle-anim"

    def spec(self):
        return _specs[self]


class Special(StrEnum):
    MixedDanmaku = "mixed-danmaku"
    Comments = "comments"
    SrGeneral = "sr-general"
    SrAnime = "sr-anime"
    HomeScroll = "home-scroll"
    SrGeneralFast = "sr-general-fast"
    SrAnimeFast = "sr-anime-fast"


SPECIAL_PROFILE = "macos-special"


@dataclass(frozen=True)
class SceneSpec:
    scene: Scene
    tier: SceneTier
    default_runs: int
    fixture_size: str | None = None
    sample_secs: int | None = None
    cpu_metric: str | None = None
    memory_metric: str | None = None
    parse_switch_trace: bool = False

    @property
    def name(self):
        return self.scene.value

    @property
    def worker_scenario(self):
        return self.name if self.tier == SceneTier.Extended else None


SCENES = (
    SceneSpec(Scene.Package, SceneTier.Core, 1),
    SceneSpec(Scene.Startup, SceneTier.Core, 5),
    SceneSpec(Scene.Idle, SceneTier.Core, 3),
    SceneSpec(Scene.Hd, SceneTier.Core, 3, "1920x1080"),
    SceneSpec(Scene.Uhd, SceneTier.Core, 3, "3840x2160"),
    SceneSpec(Scene.Opening, SceneTier.Core, 10, "1920x1080"),
    SceneSpec(
        Scene.Switch, SceneTier.Extended, 3, "1920x1080", parse_switch_trace=True
    ),
    SceneSpec(
        Scene.Hidden,
        SceneTier.Extended,
        2,
        "1920x1080",
        5,
        "Hidden CPU %",
        "Hidden Memory MB",
    ),
    SceneSpec(Scene.DetailUi, SceneTier.Extended, 3, "1920x1080"),
    SceneSpec(
        Scene.IdleAnim,
        SceneTier.Extended,
        2,
        None,
        4,
        "Idle anim CPU %",
        "Idle anim Memory MB",
    ),
)
_specs = {s.scene: s for s in SCENES}


def scene_names():
    return (s.value for s in (*Scene, *Special))


def is_registered_scene(name):
    return name in scene_names()


def selected_scenes(suite=Suite.Core, only=()):
    if only:
        return [s.scene for s in SCENES if s.scene in only]
    return [s.scene for s in SCENES if suite == Suite.All or s.tier == suite]


@dataclass
class Round:
    values: dict[str, float] = field(default_factory=dict, metadata={"required": True})
    samples: list[metrics.Sample] = field(
        default_factory=list, metadata={"omit_empty": True}
    )
    delays_us: list[int] = field(default_factory=list, metadata={"omit_empty": True})

    def add(self, key, value):
        self.values[key] = float(value)


@dataclass
class Record:
    version: str
    commit: str
    time: str
    conditions: object
    rounds: list[Round]


Report = dict[str, Record]


class PerfStore:
    def __init__(self, root, legacy_macos_fallback=False):
        self.root = Path(root)
        self.legacy_macos_fallback = legacy_macos_fallback

    @classmethod
    def default_root(cls):
        return cls("outputs/perf", sys.platform == "darwin")

    def baseline_path(self, profile):
        return self.root / "baselines" / f"{profile}.json"

    def latest_path(self, profile):
        return self.root / "latest" / f"{profile}.json"

    def history_dir(self, profile):
        return self.root / "history" / profile

    def history_path(self, profile, time, micros):
        return self.history_dir(profile) / f"{time}-{micros % 1000000}.json"

    def _load(self, profile, primary, legacy):
        if primary.exists():
            return read_report(primary)
        if (
            self.legacy_macos_fallback
            and profile != SPECIAL_PROFILE
            and (self.root / legacy).exists()
        ):
            return read_report(self.root / legacy)

    def load_baseline(self, profile):
        return self._load(profile, self.baseline_path(profile), "baseline.json") or {}

    def load_latest(self, profile):
        path = self.latest_path(profile)
        result = self._load(profile, path, "latest.json")
        ensure(
            result is not None,
            f"缺少最新采样结果 {path}，请先运行 scripts/bench perf 或 scripts/bench perf import",
        )
        return result


def read_report(path):
    return read_value(path, Report)


def save(path, report):
    path = Path(path)
    path.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.NamedTemporaryFile(dir=path.parent, delete=False) as tmp:
        source = Path(tmp.name)
        try:
            data = json_value(dict(sorted(report.items())))
            for record in data.values():
                for r in record["rounds"]:
                    r["values"] = {k: float(v) for k, v in sorted(r["values"].items())}
            tmp.write(
                json.dumps(data, indent=2, ensure_ascii=False, allow_nan=False).encode()
            )
            tmp.close()
            source.replace(path)
        finally:
            tmp.close()
            source.unlink(missing_ok=True)


def validate_report(report):
    ensure(report, "采样报告为空")
    for name, record in sorted(report.items()):
        ensure(is_registered_scene(name), f"不支持的场景：{name}")
        if isinstance(record, dict):
            record = decode(Record, record)
        ensure(record.rounds, f"场景 {name} 缺少采样轮次")
        keys = record.rounds[0].values.keys()
        ensure(keys, f"场景 {name} 缺少指标值")
        for r in record.rounds:
            ensure(r.values.keys() == keys, f"场景 {name} 各轮指标字段不一致")
            ensure(
                all(map(math.isfinite, r.values.values())),
                f"场景 {name} 包含非有限数值",
            )


def ordered_scenes(report):
    return [
        (name, decode(Record, report[name])) for name in scene_names() if name in report
    ]


def format_change(key, old, now):
    delta = now - old
    absolute = f"{0.0 if abs(delta) < 0.005 else delta:+.2f}"
    if key.endswith("CPU %") and old < 1:
        return absolute + " pp"
    if (
        not old
        or key.startswith("Delays")
        or key.endswith(("redraws", "cold starts", "video frames"))
    ):
        return absolute
    pct = delta / old * 100
    return f"{0.0 if abs(pct) < 0.05 else pct:+.1f}%"


def values(record, key):
    return (r.values[key] for r in record.rounds if key in r.values)


def worst_value(record, key):
    reducer = min if key.endswith((" FPS", "cues")) or key == "Painted covers" else max
    return reducer(values(record, key), default=0)


def rows(record, prior, terminal=False):
    ensure(record.rounds, "缺少采样")
    for key in sorted(record.rounds[0].values):
        now = metrics.median(values(record, key))
        ensure(now is not None, "无有效结果")
        old = metrics.median(values(prior, key)) if prior else None
        base = change = "—"
        if old is not None:
            base = f"{old:.2f}"
            change = format_change(key, old, now)
            delta = now - old
            pct = abs(delta / old * 100) if old > 0 else 100
            if (
                terminal
                and not key.endswith("cues")
                and key != "Painted covers"
                and abs(delta) >= 0.1
                and pct >= 5
            ):
                color = (
                    32
                    if (delta < 0) != key.endswith(" FPS")
                    else 33
                    if pct < 15
                    else 31
                )
                change = f"\x1b[{color}m{change:>12}\x1b[0m"
        yield key, base, now, worst_value(record, key), change


def same_conditions(a, b):
    return json.dumps(a, sort_keys=True) == json.dumps(b, sort_keys=True)


def show(name, record, prior=None):
    print(f"\n{name:<22} {'Baseline':>12} {'Current':>12} {'Worst':>12} {'Change':>12}")
    if prior:
        if same_conditions(prior.conditions, record.conditions):
            print(f"基线 v{prior.version} · {prior.time}")
        else:
            print("测试环境或采样条件不同，跳过对比")
            prior = None
    for key, base, now, worst, change in rows(record, prior, sys.stdout.isatty()):
        print(f"{key:<22} {base:>12} {now:>12.2f} {worst:>12.2f} {change:>12}")


def show_report(profile, current, prior):
    scenes = ordered_scenes(current)
    ensure(scenes, "采样报告为空")
    first = scenes[0][1]
    print(f"GiliGili {first.version} · {profile} · {first.time}")
    for name, record in scenes:
        show(name, record, prior.get(name))


def render_pair_markdown(baseline, candidate, allow_env_diff=False):
    scenes = ordered_scenes(candidate)
    ensure(scenes, "候选报告为空")
    old = dict(ordered_scenes(baseline))
    ensure(old, "基线报告为空")
    a, b = next(iter(old.values())), scenes[0][1]
    md = f"# 回归性能对比\n\n基线 v{a.version} ({a.time}) → 候选 v{b.version} ({b.time})\n\n"
    for name, record in scenes:
        prior = old.get(name)
        md += f"## {name}\n\n"
        if (
            prior
            and not allow_env_diff
            and not same_conditions(prior.conditions, record.conditions)
        ):
            prior = None
            md += "测试环境或采样条件不同，已跳过基线对比（传 `--allow-env-diff` 可强制对比）。\n\n"
        md += "| 指标 | Baseline | Current | Worst | Change |\n|:--|--:|--:|--:|--:|\n"
        for key, base, now, worst, change in rows(record, prior):
            md += f"| {key} | {base} | {now:.2f} | {worst:.2f} | {change} |\n"
        md += "\n"
    return md


def update_baseline(store, profile, prior, current):
    path = store.baseline_path(profile)
    save(path, {**prior, **current})
    print(f"已更新 {path} · {', '.join(k for k, _ in ordered_scenes(current))}")


def run_baseline(store, profile):
    profile = validate_profile(profile)
    prior = store.load_baseline(profile)
    current = store.load_latest(profile)
    validate_report(current)
    update_baseline(store, profile, prior, current)


def run_import(store, path, profile, update=False):
    import_report(store, read_report(path), profile, update)


def import_report(store, current, profile, should_update_baseline=False):
    profile = validate_profile(profile)
    validate_report(current)
    prior = store.load_baseline(profile)
    show_report(profile, current, prior)
    save(store.history_path(profile, now_timestamp(), metrics.unix_micros()), current)
    latest = store.latest_path(profile)
    save(latest, current)
    print(f"已导入 {latest}")
    if should_update_baseline:
        update_baseline(store, profile, prior, current)


def run_compare(store, profile, candidate=None):
    profile = validate_profile(profile)
    prior = store.load_baseline(profile)
    current = (
        read_report(candidate) if candidate is not None else store.load_latest(profile)
    )
    validate_report(current)
    show_report(profile, current, prior)
