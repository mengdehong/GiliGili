import shutil
import sys
import tempfile
from pathlib import Path

from ..core.metrics import median
from . import decode, ensure, perf
from .render import asset, escape, number, screenshot

CPU = ("CPU %", "CPU（%）")
MEMORY = ("Memory MB", "内存（MB）")
GPU = (
    ("Memory MB", "进程内存（MB）"),
    ("Scratch MB", "中间纹理（MB）"),
    ("GPU ms", "每帧 GPU 耗时（ms）"),
)
PANELS = (
    (
        "mixed-danmaku",
        "万条混合弹幕",
        (CPU, MEMORY, ("Overlay FPS", "弹幕重绘（FPS）")),
    ),
    ("comments", "万条评论滚动", (CPU, MEMORY, ("CPU ms/step", "每步 CPU 耗时（ms）"))),
    ("sr-general", "通用超分 · 质量（ArtCNN C4F16）", GPU),
    ("sr-anime", "番剧超分 · 质量（Anime4K M）", GPU),
)


def value(record, key):
    n = median(perf.values(record, key))
    ensure(n is not None, f"专项报告缺少 {key}")
    ensure(n >= 0, f"无效的 {key}")
    return n


def article(key, title, old, new):
    change = (
        "持平"
        if f"{old:.2f}" == f"{new:.2f}"
        else "—"
        if not old
        else f"{(new - old) / old * 100:+.2f}%".replace("-", "−")
    )
    improved = new > old if key == "Overlay FPS" else new < old
    css = "improved" if improved and old > 0 and change != "持平" else ""
    html = f"<article><h3>{title}<em class='{css}'>{change}</em></h3>"
    for row, n in (("old", old), ("new", new)):
        width = n / max(old, new, sys.float_info.epsilon) * 100
        label = f"{n:.2f}"
        i = label.find(".")
        if i > 3:
            label = label[: i - 3] + "," + label[i - 3 :]
        html += f"<div class='row {row}'><div class='track'><i style='width:{width:.4f}%'></i></div><strong>{label}</strong></div>"
    return html + "</article>"


def chart(base, candidate):
    base, candidate = decode(perf.Report, base), decode(perf.Report, candidate)
    perf.validate_report(base)
    perf.validate_report(candidate)
    a, b = base.get("mixed-danmaku"), candidate.get("mixed-danmaku")
    ensure(a and b, "缺少混合弹幕专项")
    runs = len(a.rounds)
    env = a.conditions.get("environment") if isinstance(a.conditions, dict) else None
    body = ""
    for name, title, metrics in PANELS:
        x, y = base.get(name), candidate.get(name)
        ensure(x, f"基线缺少 {name}")
        ensure(y, f"候选缺少 {name}")
        ensure(
            perf.same_conditions(x.conditions, y.conditions), f"{name} 两版测试条件不同"
        )
        for record, ref in ((x, a), (y, b)):
            c = record.conditions
            ensure(
                record.version == ref.version
                and record.commit == ref.commit
                and len(record.rounds) == runs
                and isinstance(c, dict)
                and perf.same_conditions(c.get("environment"), env)
                and c.get("power") == "AC"
                and type(c.get("fixture")) is int
                and c["fixture"] == 1,
                f"{name} 版本、轮数或测试条件与合成图不符",
            )
        body += f"<section class='special'><h2>{title}</h2>"
        for key, label in metrics:
            body += article(key, label, value(x, key), value(y, key))
        body += "</section>"
    ensure(isinstance(env, dict) and isinstance(env.get("chip"), str), "缺少芯片型号")
    ensure(
        type(env.get("memory_bytes")) is int and 0 <= env["memory_bytes"] < 2**64,
        "缺少内存容量",
    )
    ensure(isinstance(env.get("os_version"), str), "缺少系统版本")
    return asset("special.html").format(
        common=asset("chart.css"),
        css=asset("special.css"),
        old=escape(a.version),
        new=escape(b.version),
        chip=escape(env["chip"]),
        gb=env["memory_bytes"] >> 30,
        os=escape(env["os_version"]),
        before=number(value(a, "Drawn cues")),
        after=number(value(b, "Drawn cues")),
        runs=runs,
        body=body,
    )


def export(base, candidate, directory):
    html = chart(base, candidate)
    directory = Path(directory)
    with tempfile.TemporaryDirectory() as tmp:
        screenshot(tmp, html, 1011)
        directory.mkdir(parents=True, exist_ok=True)
        (directory / "benchmark-combined.html").write_bytes(html.encode())
        png = directory / "benchmark-combined.png"
        shutil.copy(Path(tmp) / "benchmark.png", png)
        print(png)
