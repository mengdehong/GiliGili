import json
import re
import sys
import time
from contextlib import suppress
from dataclasses import dataclass
from datetime import UTC, datetime
from pathlib import Path
from xml.etree import ElementTree

from ..core import git_commit, json_value
from ..core.metrics import median
from ..core.process import sleep
from ..report import ensure
from ..report.android import (
    FlowConditions,
    FlowMetrics,
    FlowReport,
    FlowRound,
    MemorySnapshot,
    read_flow_report,
    render_flow_comparison,
    render_flow_single_markdown,
)
from . import parse
from .adb import DUMP, FOCUS, PACKAGE, Device


@dataclass
class Rect:
    x1: int
    y1: int
    x2: int
    y2: int
    clickable: bool

    def center(self):
        return (self.x1 + self.x2) // 2, (self.y1 + self.y2) // 2

    def height(self):
        return max(0, self.y2 - self.y1)


ALIASES = {
    ("player-playback", "播放"): "player-play",
    ("player-sound", "取消静音"): "player-unmute",
    ("player-fullscreen-toggle", "进入全屏"): "player-fullscreen",
    ("player-fullscreen-toggle", "退出全屏"): "player-collapse",
}


def visible_nodes(raw):
    start = raw.find("<hierarchy")
    end = raw.find("</hierarchy>", start)
    ensure(0 <= start < end, "ui_missing")
    try:
        root = ElementTree.fromstring(raw[start : end + 12])
    except ElementTree.ParseError:
        raise ValueError("ui_unreadable") from None
    card = 0
    for node in root.iter("node"):
        if node.get("package") != PACKAGE or node.get("enabled") != "true":
            continue
        m = re.fullmatch(
            r"\[([0-9]+),([0-9]+)\]\[([0-9]+),([0-9]+)\]", node.get("bounds", "")
        )
        if not m:
            continue
        a, b, c, d = map(int, m.groups())
        if not (a < c <= 16384 and b < d <= 16384):
            continue
        name = node.get("resource-id", "")
        if name == "video-card":
            name = f"video-card-{card}"
            card += 1
        if name:
            yield (
                ALIASES.get((name, node.get("content-desc")), name),
                Rect(a, b, c, d, node.get("clickable") == "true"),
            )


def parse_controls(raw):
    out = {}
    for key, rect in visible_nodes(raw):
        if key not in out or (rect.clickable and not out[key].clickable):
            out[key] = rect
    return out


def round2(v):
    return round(v * 100) / 100


def bytes_to_mb(n):
    return round2(n / 1e6) if n is not None else None


def kib_to_mb(n):
    return bytes_to_mb(n * 1024) if n is not None else None


def compute_effective_mb(pss_mb, graphics_pss_mb, bitmap_nonmalloced_mb, gpu_image_mb):
    return (
        round2(pss_mb + (bitmap_nonmalloced_mb or 0) + (gpu_image_mb or 0))
        if graphics_pss_mb == 0
        else pss_mb
    )


def parse_snapshot(meminfo, gfxinfo=None):
    m = parse.parse_memory(meminfo)
    b = parse.parse_bitmap_memory(meminfo)
    pss = kib_to_mb(m["pss_kib"])
    ensure(pss is not None, "缺少 TOTAL PSS 内存读数")
    graphics = kib_to_mb(m["graphics_pss_kib"])
    non = kib_to_mb(b["nonmalloced_kib"])
    gpu = bytes_to_mb(parse.parse_gpu_image_bytes(gfxinfo or ""))
    return MemorySnapshot(
        pss,
        compute_effective_mb(pss, graphics, non, gpu),
        kib_to_mb(m["rss_kib"]),
        kib_to_mb(m["native_heap_pss_kib"]),
        kib_to_mb(m["java_heap_pss_kib"]),
        graphics,
        kib_to_mb(b["malloced_kib"]),
        non,
        kib_to_mb(b["total_kib"]),
        b["total_count"],
        gpu,
        m["views"],
    )


def image_memory_mb(s):
    return s.bitmap_total_mb if s.bitmap_total_mb is not None else s.gpu_image_mb or 0


def summarize_core_metrics(rounds):
    ensure(len(rounds) >= 2, "至少需要 2 轮页面流转数据才能计算多轮净增量")

    def mid(key):
        return round2(median(getattr(r, key) for r in rounds))

    return FlowMetrics(
        round2(max(r.scroll_peak_mb for r in rounds)),
        mid("fullscreen_image_mb"),
        mid("fullscreen_resident_mb"),
        mid("background_mb"),
        round2(rounds[-1].background_mb - rounds[0].background_mb),
    )


def select_video_card(controls, screen_h, round):
    cards = []
    for name, rect in controls.items():
        if (
            name.startswith("video-card-")
            and (index := parse.uint(name[11:], 32)) is not None
            and screen_h * 14 // 100 <= rect.center()[1] <= screen_h * 86 // 100
            and rect.height() >= 80
        ):
            cards.append((index, name, rect))
    if cards:
        return sorted(cards)[max(0, round - 1) % len(cards)][1:]


def fullscreen_visible(nodes):
    return bool(
        {"player-exit-fullscreen", "tv-fullscreen-bottom-bar", "player-collapse"}
        & nodes.keys()
    )


def has_card(nodes):
    return any(k.startswith("video-card-") for k in nodes)


@dataclass
class Runner:
    device: Device
    pid: int
    width: int
    height: int
    label: str

    def guard_process(self):
        self.device.verify()
        ensure(self.device.pid() == self.pid, "测试期间应用进程已重启或退出")

    def guard_foreground(self):
        from . import focused

        self.guard_process()
        ensure(focused(self.device.capture(FOCUS)), "测试期间前台窗口已切换")

    def key(self, code):
        self.guard_process()
        self.device.capture(["shell", "input", "keyevent", code])

    def pause(self):
        with suppress(ValueError, RuntimeError):
            self.key("127")

    def tap(self, x, y):
        self.guard_foreground()
        self.device.capture(["shell", "input", "tap", str(x), str(y)])

    def swipe(self, start, end, ms):
        self.guard_foreground()
        x = str(self.width // 2)
        self.device.capture(
            [
                "shell",
                "input",
                "swipe",
                x,
                str(self.height * start // 100),
                x,
                str(self.height * end // 100),
                str(ms),
            ]
        )

    def dump_controls(self):
        self.guard_foreground()
        return parse_controls(self.device.capture(DUMP))

    def try_controls(self):
        with suppress(ValueError, RuntimeError):
            return self.dump_controls()
        return {}

    def wait_controls(self, timeout, predicate):
        deadline = time.monotonic() + timeout
        while time.monotonic() < deadline:
            nodes = self.try_controls()
            if predicate(nodes):
                return nodes
            sleep(0.4)
        raise ValueError("等待目标界面控件超时")

    def snapshot(self, include_gfx=True):
        self.guard_process()
        mem = self.device.read(["shell", "dumpsys", "meminfo", PACKAGE])
        gfx = (
            self.device.read(["shell", "dumpsys", "gfxinfo", PACKAGE, "framestats"])
            if include_gfx
            else None
        )
        return parse_snapshot(mem, gfx)

    def fast_scroll(self, count, samples):
        for i in range(1, count + 1):
            self.swipe(76, 24, 200)
            sleep(0.35)
            if i % 2 == 0 or i == count:
                samples.append(self.snapshot())

    def ensure_home_feed(self):
        for _ in range(4):
            nodes = self.try_controls()
            if not nodes or "detail" in nodes or fullscreen_visible(nodes):
                self.pause()
                sleep(0.25)
                if nodes:
                    self.key("4")
                else:
                    with suppress(ValueError, RuntimeError):
                        self.key("4")
                sleep(0.9)
            elif has_card(nodes):
                return nodes
            elif "rail-home" in nodes:
                self.tap(*nodes["rail-home"].center())
                sleep(0.9)
        return self.wait_controls(15, lambda n: has_card(n) and "detail" not in n)

    def enter_fullscreen(self):
        for attempt in range(4):
            self.pause()
            sleep(0.35)
            n = self.try_controls()
            if fullscreen_visible(n):
                return
            if button := n.get("player-fullscreen") or n.get("more-enter-full"):
                self.tap(*button.center())
                self.wait_controls(5, fullscreen_visible)
                return
            if (
                button := n.get("player-more")
                or n.get("player")
                or n.get("detail-player-surface")
            ):
                self.tap(*button.center())
                sleep(0.4 if "player-more" in n else 0.45)
            elif attempt < 3:
                self.tap(self.width // 2, self.height * 18 // 100)
                sleep(0.45)
        raise ValueError("未能在详情页进入全屏")

    def snapshots(self, count):
        samples = [self.snapshot()]
        for _ in range(count - 1):
            sleep(0.8)
            samples.append(self.snapshot())
        return samples

    def run_round(self, i, args):
        nodes = self.ensure_home_feed()
        scroll = []
        primary = 0 if i % 2 else 1
        secondary = (0, 1, 5)[i % 3]
        for step, tab in enumerate((primary, secondary)):
            if step:
                nodes = self.dump_controls()
            button = nodes.get(f"home-tab-{tab}") or (
                nodes.get("home-tab-1") if step else None
            )
            if button:
                self.tap(*button.center())
                sleep(0.9)
            self.fast_scroll(args.swipes_per_tab, scroll)
        sleep(0.4)
        feed = self.wait_controls(10, lambda n: select_video_card(n, self.height, i))
        self.tap(*select_video_card(feed, self.height, i)[1].center())
        sleep(1.8)
        self.swipe(84, 46, 240)
        sleep(0.8)
        self.enter_fullscreen()
        self.key("126")
        sleep(args.fullscreen_settle)
        full = self.snapshots(3)
        self.pause()
        sleep(0.3)
        self.key("4")
        sleep(0.8)
        self.key("4")
        sleep(1)
        back = self.ensure_home_feed()
        mine = (
            "rail-account"
            if self.label in ("GiliGiliTablet", "GiliGiliTV")
            else "nav-mine"
        )
        if account := back.get(mine) or back.get("nav-mine"):
            self.tap(*account.center())
            sleep(0.8)
            if home := self.try_controls().get("rail-home"):
                self.tap(*home.center())
                sleep(1.2)
        returned = self.snapshot()
        self.key("3")
        sleep(args.background_settle)
        self.guard_process()
        self.snapshot(False)
        sleep(1)
        bg = self.snapshots(2)
        if i < args.rounds:
            self.device.start(False)
            sleep(1.2)
            self.guard_foreground()
        return FlowRound(
            i,
            round2(max(s.effective_mb for s in scroll)),
            round2(median(map(image_memory_mb, full))),
            round2(median(s.effective_mb for s in full)),
            returned.effective_mb,
            round2(median(s.effective_mb for s in bg)),
            scroll,
            full,
            returned,
            bg,
        )


def commit_label():
    try:
        return git_commit()
    except (RuntimeError, OSError):
        return "unknown"


def run(args):
    d = Device(args)
    label = d.verify()
    sdk = parse.uint(d.read(["shell", "getprop", "ro.build.version.sdk"]).strip(), 32)
    w, h = parse.parse_display_size(d.read(["shell", "wm", "size"])) or (1080, 2400)
    version = parse.parse_any_version(d.read(["shell", "dumpsys", "package", PACKAGE]))
    d.stop()
    d.verify()
    d.wake_screen()
    d.start(False)
    pid = d.pid()
    ensure(pid, "应用启动后未找到进程 PID")
    runner = Runner(d, pid, w, h, label)
    runner.wait_controls(20, has_card)
    sleep(1)
    rounds = []
    for i in range(1, args.rounds + 1):
        print(f"flow · 第 {i}/{args.rounds} 轮", file=sys.stderr)
        rounds.append(runner.run_round(i, args))
    commit = commit_label()
    metric = (
        "pss_plus_uncounted_graphics_mb"
        if all(s.graphics_pss_mb == 0 for r in rounds for s in r.fullscreen_samples)
        else "pss_mb"
    )
    conditions = FlowConditions(
        label,
        sdk,
        [w, h],
        args.rounds,
        args.swipes_per_tab,
        args.fullscreen_settle,
        args.background_settle,
        metric,
        "native_allocations_bitmap_mb",
    )
    report = FlowReport(
        1,
        args.label or version or commit[:8],
        version,
        commit,
        datetime.now(UTC).astimezone().strftime("%Y-%m-%d %H:%M:%S"),
        conditions,
        summarize_core_metrics(rounds),
        rounds,
    )
    if args.out:
        text = json.dumps(json_value(report), ensure_ascii=False, indent=2)
        if str(args.out) == "-":
            print(text)
            return
        out = Path(args.out)
        out.parent.mkdir(parents=True, exist_ok=True)
        out.write_text(text + "\n", encoding="utf8")
    print(
        render_flow_comparison(read_flow_report(args.compare), report)
        if args.compare
        else render_flow_single_markdown(report),
        end="",
    )
