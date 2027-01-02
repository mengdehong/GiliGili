from __future__ import annotations

import copy
import json
import math
import tempfile
from dataclasses import dataclass, field
from enum import Enum
from pathlib import Path

from ..core import TargetName, Video
from ..core.metrics import median
from . import U32, Dimensions, ensure, read_value
from .android import clean
from .android import escape_md as escape

ANDROID_CLIENTS = (
    (TargetName.Giligili, "GiliGili", "#5AB8FF"),
    (TargetName.Bilibili, "哔哩哔哩官方", "#FB5D8D"),
    (TargetName.Piliplus, "PiliPlus", "#5AB77E"),
)
DESKTOP_CLIENTS = ANDROID_CLIENTS + ((TargetName.Chrome, "Chrome 网页端", "#EA4335"),)
CLIENTS = DESKTOP_CLIENTS
HOME_SETTLE_SECS = 15
HOME_SAMPLE_SECS = 30
PLAY_SETTLE_SECS = 5
PLAY_SAMPLE_SECS = 15


def valid_usage(s):
    return (
        math.isfinite(s.cpu)
        and s.cpu >= 0
        and math.isfinite(s.memory_mb)
        and s.memory_mb > 0
    )


@dataclass
class PlaybackTiming:
    warmup: int
    seconds: int


@dataclass
class FullscreenDisplay:
    backing_px: Dimensions
    safe_area_px: Dimensions | None = field(metadata={"omit_none": True})
    scale: float
    refresh_hz: float | None


@dataclass
class Benchmark:
    platform: str | None = field(metadata={"omit_none": True})
    commit: str | None = field(metadata={"omit_none": True})
    window_size: Dimensions | None = field(metadata={"omit_none": True})
    four_k_fullscreen: FullscreenDisplay | None = field(metadata={"omit_none": True})
    memory_metric: str | None = field(metadata={"omit_none": True})
    environment: str
    date: str
    daily: str
    four_k: str
    codec: str
    chrome_extensions: U32 | None = field(metadata={"omit_none": True})
    seconds: int
    clients: list[Client]

    @classmethod
    def published(cls):
        return cls.read(Path(__file__).resolve().parents[1] / "benchmark.json")

    @classmethod
    def read(cls, path):
        return read_value(path, cls)

    def is_android(self):
        return self.platform == "android"

    def validate_viewport(self, client):
        d = self.four_k_fullscreen
        size = client.four_k_window_px
        if d is None and size is None:
            return
        ensure(d and size, f"{client.name} 缺少匹配的 4K 全屏数据")
        w, h = size
        safe = d.safe_area_px
        ensure(
            0 < w <= d.backing_px[0]
            and 0 < h <= d.backing_px[1]
            and (
                size == d.backing_px
                or (safe and safe[0] == w and abs(safe[1] - h) <= d.scale)
            )
            and math.isfinite(d.scale)
            and d.scale > 0
            and (
                d.refresh_hz is None or math.isfinite(d.refresh_hz) and d.refresh_hz > 0
            ),
            f"{client.name} 的 4K 全屏显示参数无效",
        )

    def check_header(self):
        Video.from_bvid(self.daily)
        Video.from_bvid(self.four_k)
        ensure(self.codec.strip() and self.environment.strip(), "缺少编码或环境信息")
        ensure(self.seconds > 0, "采样时长应大于零")

    def validate_giligili(self):
        self.check_header()
        client = next((c for c in self.clients if c.name == TargetName.Giligili), None)
        ensure(client, "缺少 giligili 测试数据")
        ensure(client.cold_s, "缺少采样轮次")
        self.validate_viewport(client)
        self.check_client(client, len(client.cold_s))
        return client

    def check_client(self, client, runs):
        try:
            client.validate(runs)
        except ValueError as e:
            raise ValueError(f"{client.name} 数据无效") from e

    def reuse_comparisons(self, baseline, runs):
        android = self.is_android()
        if android:
            ensure(baseline.is_android(), "基线数据不是 Android 对比报告")
        else:
            ensure(
                self.four_k_fullscreen == baseline.four_k_fullscreen,
                "4K 播放模式或显示参数与基线不一致，请用 --all 重测四端，或用 --baseline 指定匹配的全屏报告",
            )
        try:
            baseline.validate()
        except ValueError as e:
            raise ValueError(
                "Android 基准数据不完整" if android else "基准数据不完整"
            ) from e
        ensure(
            all(
                getattr(self, k) == getattr(baseline, k)
                for k in ("daily", "four_k", "codec", "seconds")
            )
            and runs == len(baseline.clients[0].cold_s),
            "片源、编码、采样时长或轮数与基准不一致，请指定匹配的 --baseline 或重新测全部客户端",
        )
        ensure(
            self.environment == baseline.environment
            or baseline.environment.startswith(self.environment + " · "),
            "测试环境与基准不一致，请指定匹配的 --baseline 或重新测全部客户端",
        )
        start = baseline.date.partition(" 至 ")[0]
        if start != self.date:
            self.date = start + " 至 " + self.date
        if not android:
            self.chrome_extensions = baseline.chrome_extensions
        self.clients.extend(
            copy.deepcopy(c) for c in baseline.clients if c.name != TargetName.Giligili
        )

    def validate_android(self):
        ensure(self.is_android(), "需要 Android 平台对比数据")
        self.validate()

    def validate(self):
        self.check_header()
        ensure(self.clients, "缺少测试数据")
        runs = len(self.clients[0].cold_s)
        android = self.is_android()
        targets = ANDROID_CLIENTS if android else DESKTOP_CLIENTS
        ensure(
            runs and len(self.clients) == len(targets),
            "需要 GiliGili、哔哩哔哩官方与 PiliPlus 三端的完整测试数据"
            if android
            else "需要四端的完整测试数据",
        )
        scroll = android and any(c.scroll is not None for c in self.clients)
        for target, _, _ in targets:
            client = next((c for c in self.clients if c.name == target), None)
            ensure(client, f"缺少 {target}")
            if not android:
                self.validate_viewport(client)
            self.check_client(client, runs)
            ensure(
                not scroll or client.scroll is not None,
                f"{target} 缺少首页滑动数据，三端滑动场景需保持一致",
            )

    def write(self, out):
        from . import render

        self.validate()
        out = Path(out)
        out.mkdir(parents=True, exist_ok=True)
        with tempfile.TemporaryDirectory(dir=out) as tmp:
            if self.is_android():
                md, html, height = render.android_report(self)
            else:
                md, html = render.desktop_report(self)
                height = 1138 if "<main class='danmaku'>" in html else 970
            png = out / "screenshot/benchmark.png"
            png.parent.mkdir(exist_ok=True)
            render.screenshot(tmp, html, height)
            path = Path(tmp) / "BENCHMARK.md"
            path.write_bytes(md.encode())
            (Path(tmp) / "benchmark.png").replace(png)
            path.replace(out / path.name)
            print(out / path.name, png, sep="\n")


@dataclass
class Client:
    name: TargetName
    version: str
    package_id: str | None = field(metadata={"omit_none": True})
    package_mb: float | None
    cold_s: list[float]
    tab_s: list[float] = field(default_factory=list, kw_only=True)
    home: list[Usage]
    playback_timing: PlaybackTiming | None = field(metadata={"omit_none": True})
    danmaku_off_verified: bool = field(default=False, kw_only=True)
    four_k_version: str | None = field(metadata={"omit_none": True})
    four_k_window_px: Dimensions | None = field(metadata={"omit_none": True})
    danmaku: DanmakuComparison | None = field(metadata={"omit_none": True})
    daily: list[Usage]
    four_k: list[Usage]
    scroll: list[ScrollUsage] | None = field(metadata={"omit_none": True})

    def validate(self, rounds):
        ensure(
            not self.playback_timing or self.playback_timing.seconds > 0,
            "播放采样时长应大于零",
        )
        web = self.name == TargetName.Chrome
        ensure(not web or self.package_mb is None, "网页端不应包含安装包体积")
        ensure(len(self.tab_s) == (rounds if web else 0), "新标签页轮数有误")
        ensure(len(self.cold_s) == rounds, "冷启动轮数有误")
        groups = [self.home, self.daily, self.four_k]
        if dm := self.danmaku:
            Video.from_bvid(dm.video)
            ensure(
                self.name == TargetName.Giligili
                and dm.seconds > 0
                and dm.start_s + dm.seconds < 2**64
                and len(dm.counts) == rounds
                and all(dm.counts),
                "弹幕对照数据有误",
            )
            groups.extend([dm.off, dm.on])
        for group in groups:
            ensure(len(group) == rounds, "资源采样轮数有误")
            ensure(all(map(valid_usage, group)), "资源采样值有误")
        if self.scroll is not None:
            ensure(len(self.scroll) == rounds, "首页滑动采样轮数有误")
            ensure(
                all(
                    valid_usage(s)
                    and math.isfinite(s.frame_p95_ms)
                    and s.frame_p95_ms >= 0
                    and 0 <= s.jank_percent <= 100
                    for s in self.scroll
                ),
                "首页滑动采样值有误",
            )
        ensure(
            all(
                math.isfinite(n) and n > 0
                for n in [
                    *self.cold_s,
                    *self.tab_s,
                    *([self.package_mb] if self.package_mb is not None else []),
                ]
            ),
            "启动时间或安装包体积有误",
        )


@dataclass
class DanmakuComparison:
    video: str
    start_s: int
    seconds: int
    conditions: str
    counts: list[int]
    off: list[Usage]
    on: list[Usage]


@dataclass
class Usage:
    cpu: float
    memory_mb: float

    def __str__(self):
        return f"{self.memory_mb:.2f} MB    CPU {self.cpu:.2f}%"


@dataclass
class ScrollUsage:
    cpu: float
    memory_mb: float
    frame_p95_ms: float
    jank_percent: float

    def __str__(self):
        return f"P95 {self.frame_p95_ms:.2f} ms    卡顿 {self.jank_percent:.2f}%    {self.memory_mb:.2f} MB    CPU {self.cpu:.2f}%"


def export(input, out):
    Benchmark.read(input).write(out)


class HomeMemory(Enum):
    Mean = "mean"
    Median = "median"

    @classmethod
    def for_report(cls, data):
        return cls.Mean if data.platform in (None, "macos") else cls.Median

    def usage(self, samples):
        ensure(samples, "缺少首页 CPU 采样")
        values = [s.memory_mb for s in samples]
        total = 0.0
        for v in values:
            total += v
        return Usage(
            median(s.cpu for s in samples),
            total / len(values) if self == self.Mean else median(values),
        )

    def rounds_label(self, runs):
        if runs == 1:
            return "单轮实测"
        rounds = "三轮" if runs == 3 else f"{runs} 轮"
        return (
            f"首页静置内存取{rounds}平均值，其余指标取中位数"
            if self == self.Mean
            else f"各项取{rounds}中位数"
        )


@dataclass
class Summary:
    client: Client
    home: Usage
    daily: Usage
    four_k: Usage
    cold: float
    scroll: ScrollUsage | None
    name: str = ""
    color: str = ""
    tab: float | None = None


def usage(samples):
    ensure(samples, "缺少内存采样")
    return Usage(median(s.cpu for s in samples), median(s.memory_mb for s in samples))


def scroll_summary(samples):
    ensure(samples, "缺少首页滑动 CPU 采样")
    return ScrollUsage(
        *(
            median(getattr(s, k) for s in samples)
            for k in ("cpu", "memory_mb", "frame_p95_ms", "jank_percent")
        )
    )


def summarize(client, home_memory):
    scroll = scroll_summary(client.scroll) if client.scroll is not None else None
    return Summary(
        client,
        home_memory.usage(client.home),
        usage(client.daily),
        usage(client.four_k),
        median(client.cold_s),
        scroll,
        tab=median(client.tab_s),
    )


def memory_note(metric):
    return {
        "android_tree_pss_mb": "内存统计应用全部进程 TOTAL PSS（十进制 MB）",
        "pss_mb": "内存统计进程树 PSS（smaps_rollup，无法读取时回退 VmRSS，十进制 MB）",
        "rss_mb": "内存统计进程树 VmRSS（十进制 MB）",
    }.get(metric, "内存统计进程树的物理占用（十进制 MB）")


def format_change(base, now, pp, precision):
    delta = now - base
    d = clean(delta, 0.0005 if precision == 3 else 0.005)
    if pp and base < 1:
        return f"{d:+.2f} pp"
    text = f"{d:+.{precision}f}"
    return text if not base else text + f" ({clean(delta / base * 100, 0.05):+.1f}%)"


def playback_timing(data, client):
    return client.playback_timing or PlaybackTiming(HOME_SETTLE_SECS, data.seconds)


def rows(s):
    for name, group in (
        ("1080p 在线播放", s.daily),
        ("4K 在线播放", s.four_k),
        ("首页静置", s.home),
    ):
        yield name + " · CPU（%）", group.cpu, True, 2
        yield name + " · 内存（MB）", group.memory_mb, False, 2
    yield "启动耗时（s）", s.cold, False, 3
    yield "安装包（MB）", s.client.package_mb, False, 2


def conditions(data, c, pair):
    t = playback_timing(data, c)
    dm = ("均" if pair else "") + "关闭弹幕。" if c.danmaku_off_verified else ""
    window = ""
    if pair and c.four_k_window_px:
        window = "4K 播放器全屏，窗口 {}×{} px。".format(*c.four_k_window_px)
    elif data.window_size:
        window = (
            "屏幕分辨率" if pair and data.is_android() else "窗口尺寸"
        ) + " {}×{}。".format(*data.window_size)
    return f"\n## 测试条件\n\n- 1080p 播放 {data.daily}，4K 播放 {data.four_k}。统一使用 {escape(data.codec)}编码。{dm}{window}\n- 首页每轮预热 {HOME_SETTLE_SECS} 秒，采样 {data.seconds} 秒。播放每轮预热 {t.warmup} 秒，采样 {t.seconds} 秒。CPU 以单核满载为 100%，{memory_note(data.memory_metric)}。\n"


def render_single_markdown(data):
    c = data.validate_giligili()
    policy = HomeMemory.for_report(data)
    md = f"# Benchmark\n\n{escape(data.date)} · {escape(data.environment)} · GiliGili {escape(c.version)} · {policy.rounds_label(len(c.cold_s))}\n\n## 测试结果\n\n| 指标 | GiliGili |\n|:--|--:|\n| 版本 | {escape(c.version)} |\n"
    for label, v, _, p in rows(summarize(c, policy)):
        if v is not None:
            md += f"| {label} | {v:.{p}f} |\n"
    return md + conditions(data, c, False)


def debug(value):
    return "None" if value is None else f"Some({json.dumps(value, ensure_ascii=False)})"


def render_comparison(baseline, candidate, allow_env_diff=False):
    a, b = baseline, candidate
    try:
        x = a.validate_giligili()
    except ValueError as e:
        raise ValueError("基线数据无效") from e
    try:
        y = b.validate_giligili()
    except ValueError as e:
        raise ValueError("候选数据无效") from e
    t, u = playback_timing(a, x), playback_timing(b, y)
    ensure(
        (a.daily, a.four_k) == (b.daily, b.four_k),
        f"片源不一致：基线（{a.daily}, {a.four_k}）与候选（{b.daily}, {b.four_k}）不可直接对比",
    )
    ensure(a.codec == b.codec, f"视频编码不一致：基线 {a.codec} vs 候选 {b.codec}")
    ensure(
        a.seconds == b.seconds and t == u,
        f"采样时长或预热时间不一致：基线（首页 {a.seconds}s, 播放 {t.warmup}/{t.seconds}s）vs 候选（首页 {b.seconds}s, 播放 {u.warmup}/{u.seconds}s）",
    )
    ensure(x.danmaku_off_verified == y.danmaku_off_verified, "弹幕关闭状态校验不一致")
    ensure(
        len(x.cold_s) == len(y.cold_s),
        f"采样轮数不一致：基线 {len(x.cold_s)} 轮 vs 候选 {len(y.cold_s)} 轮",
    )
    ensure(
        bool(a.four_k_fullscreen) == bool(b.four_k_fullscreen),
        "4K 窗口与播放器全屏数据不可混用",
    )
    if not allow_env_diff:
        ensure(
            a.four_k_fullscreen == b.four_k_fullscreen
            and x.four_k_window_px == y.four_k_window_px,
            "4K 全屏显示参数不一致",
        )
        ensure(
            a.window_size == b.window_size,
            f"窗口尺寸不一致：{debug(a.window_size)} vs {debug(b.window_size)}",
        )
        ensure(
            a.environment == b.environment and a.memory_metric == b.memory_metric,
            f"测试环境或内存口径不一致：基线（{a.environment}, {debug(a.memory_metric)}）vs 候选（{b.environment}, {debug(b.memory_metric)}）；如需跨环境参考请传 --allow-env-diff",
        )
    policy = (
        HomeMemory.Mean
        if HomeMemory.for_report(a) == HomeMemory.for_report(b) == HomeMemory.Mean
        else HomeMemory.Median
    )
    base, cand = summarize(x, policy), summarize(y, policy)
    date = (
        escape(b.date) if a.date == b.date else f"{escape(a.date)} / {escape(b.date)}"
    )
    md = f"# 跨版本性能对比\n\n{date} · {escape(b.environment)} · {policy.rounds_label(len(x.cold_s))}\n\n| 指标 | {escape(x.version)} | {escape(y.version)} | 变化幅度 |\n|:--|--:|--:|--:|\n"
    for (label, v, pp, p), (_, w, _, _) in zip(rows(base), rows(cand)):
        if v is None and w is None:
            continue
        left = "—" if v is None else f"{v:.{p}f}"
        right = "—" if w is None else f"{w:.{p}f}"
        change = "—" if None in (v, w) else format_change(v, w, pp, p)
        md += f"| {label} | {left} | {right} | {change} |\n"
    if base.scroll and cand.scroll:
        for label, k in SCROLL:
            v, w = getattr(base.scroll, k), getattr(cand.scroll, k)
            change = (
                f"{clean(w - v):+.2f} pp"
                if k == "jank_percent"
                else format_change(v, w, k == "cpu", 2)
            )
            md += f"| 首页滑动 · {label} | {v:.2f} | {w:.2f} | {change} |\n"
    md += conditions(b, y, True)
    if allow_env_diff and a.environment != b.environment:
        md += f"- 基线环境：{escape(a.environment)}；候选环境：{escape(b.environment)}。\n"
    return md


SCROLL = (
    ("帧耗时 P95（ms）", "frame_p95_ms"),
    ("卡顿率（%）", "jank_percent"),
    ("CPU（%）", "cpu"),
    ("内存（MB）", "memory_mb"),
)
