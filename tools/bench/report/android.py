from __future__ import annotations

from dataclasses import dataclass

from . import U32, Dimensions, ensure, read_value


@dataclass
class HomeScrollMetrics:
    cpu_percent: float
    frame_p95_ms: float
    jank_percent: float
    settle_image_ms: float
    peak_memory_mb: float


@dataclass
class FlingObservation:
    kind: str
    frames: int
    settle_s: float
    ready_s: float
    settle_image_ms: float
    cover_area_ratio: float
    settle_ready_ratio: float


@dataclass
class HomeScrollRound:
    round: U32
    metrics: HomeScrollMetrics
    observed_frames: int
    classified_frames: int
    missed_frames: int
    disjoint_ring_windows: int
    scroll_duration_s: float
    memory_samples: int
    flings: list[FlingObservation]


@dataclass
class HomeScrollReport:
    schema: U32
    scene: str
    fixture: str
    version: str
    commit: str
    time: str
    profile: str
    conditions: object
    summary: HomeScrollMetrics
    rounds: list[HomeScrollRound]


@dataclass
class MemorySnapshot:
    pss_mb: float
    effective_mb: float
    rss_mb: float | None
    native_heap_mb: float | None
    java_heap_mb: float | None
    graphics_pss_mb: float | None
    bitmap_malloced_mb: float | None
    bitmap_nonmalloced_mb: float | None
    bitmap_total_mb: float | None
    bitmap_count: int | None
    gpu_image_mb: float | None
    views: int | None


@dataclass
class FlowRound:
    round: U32
    scroll_peak_mb: float
    fullscreen_image_mb: float
    fullscreen_resident_mb: float
    return_home_mb: float
    background_mb: float
    scroll_samples: list[MemorySnapshot]
    fullscreen_samples: list[MemorySnapshot]
    return_home: MemorySnapshot
    background_samples: list[MemorySnapshot]


@dataclass
class FlowMetrics:
    scroll_peak_mb: float
    fullscreen_image_mb: float
    fullscreen_resident_mb: float
    background_mb: float
    multi_round_net_growth_mb: float


@dataclass
class FlowConditions:
    device: str
    sdk: U32 | None
    display: Dimensions
    rounds: U32
    swipes_per_tab: U32
    fullscreen_settle_s: float
    background_settle_s: float
    memory_metric: str
    image_metric: str


@dataclass
class FlowReport:
    schema: U32
    label: str
    version: str | None
    commit: str
    time: str
    conditions: FlowConditions
    metrics: FlowMetrics
    rounds: list[FlowRound]


HOME = [
    ("处理器占用", "%", "cpu_percent"),
    ("帧耗时 P95", "ms", "frame_p95_ms"),
    ("卡顿率", "%", "jank_percent"),
    ("停稳出图耗时", "ms", "settle_image_ms"),
    ("峰值内存", "MB", "peak_memory_mb"),
]
FLOW = [
    ("刷屏峰值内存", "scroll_peak_mb"),
    ("全屏图片内存", "fullscreen_image_mb"),
    ("全屏常驻内存", "fullscreen_resident_mb"),
    ("退后台内存", "background_mb"),
    ("多轮净增量", "multi_round_net_growth_mb"),
]


def read_home_scroll_report(path):
    return read_value(path, HomeScrollReport)


def read_flow_report(path):
    return read_value(path, FlowReport)


def clean(v, threshold=0.005):
    return 0.0 if abs(v) < threshold else v


def format_home_scroll_delta(base, now, pp):
    delta = now - base
    text = f"{clean(delta):+.2f}"
    if pp:
        return text + " pp"
    return (
        text
        if abs(base) < 1e-6
        else text + f" ({clean(delta / base * 100, 0.05):+.1f}%)"
    )


def render_home_scroll_comparison(baseline, candidate):
    md = f"| 核心指标 | 单位 | 基线版本（{baseline.version}） | 当前版本（{candidate.version}） | 变化 |\n| --- | --- | ---: | ---: | ---: |\n"
    for name, unit, key in HOME:
        a, b = getattr(baseline.summary, key), getattr(candidate.summary, key)
        md += f"| {name} | {unit} | {a:.2f} | {b:.2f} | {format_home_scroll_delta(a, b, key == 'jank_percent')} |\n"
    return md


def print_home_scroll_summary(report):
    print(
        f"\n首页离线浏览与快速滚动 · {report.version} · {report.profile} · {len(report.rounds)} 轮中位数\n| 核心指标 | 单位 | 中位数 |\n| --- | --- | ---: |"
    )
    for name, unit, key in HOME:
        print(f"| {name} | {unit} | {getattr(report.summary, key):.2f} |")


def escape_md(text):
    return text.replace("|", "&#124;").replace("\n", " ").replace("\r", " ")


def format_flow_delta(base, cand, relative):
    delta = cand - base
    text = f"{clean(delta):+.2f} MB"
    return (
        text
        if not relative or abs(base) < 0.01
        else text + f" ({clean(delta / base * 100, 0.05):+.1f}%)"
    )


def render_flow_single_markdown(report):
    label = escape_md(report.label)
    md = f"### 多轮页面流转内存结果 · {label} ({escape_md(report.conditions.device)} · {report.conditions.rounds} 轮)\n\n| 核心指标 | {label} |\n|:--|--:|\n"
    for name, key in FLOW:
        fmt = "+.2f" if key == "multi_round_net_growth_mb" else ".2f"
        md += f"| {name}（MB） | {getattr(report.metrics, key):{fmt}} |\n"
    return md


def render_flow_comparison(baseline, candidate, allow_diff=False):
    x, y = baseline.conditions, candidate.conditions
    if not allow_diff:
        ensure(
            (x.device, x.display) == (y.device, y.display),
            f"测试设备不一致：基线 {x.device} ({x.display}) vs 候选 {y.device} ({y.display})；如需横向参考请传 --allow-env-diff",
        )
        ensure(
            (x.rounds, x.swipes_per_tab) == (y.rounds, y.swipes_per_tab),
            f"流转参数不一致：基线 {x.rounds} 轮/{x.swipes_per_tab} 滑 vs 候选 {y.rounds} 轮/{y.swipes_per_tab} 滑；如需横向参考请传 --allow-env-diff",
        )
    md = f"| 核心指标 | {escape_md(baseline.label)} | {escape_md(candidate.label)} | 变化（相对基线） |\n|:--|--:|--:|--:|\n"
    for name, key in FLOW:
        a, b = getattr(baseline.metrics, key), getattr(candidate.metrics, key)
        relative = key != "multi_round_net_growth_mb"
        fmt = ".2f" if relative else "+.2f"
        md += f"| {name}（MB） | {a:{fmt}} | {b:{fmt}} | {format_flow_delta(a, b, relative)} |\n"
    return md
