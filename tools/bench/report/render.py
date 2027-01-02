import html
import os
import subprocess
import sys
from pathlib import Path

from ..core.metrics import median
from . import ensure
from .showcase import (
    ANDROID_CLIENTS,
    DESKTOP_CLIENTS,
    HOME_SETTLE_SECS,
    SCROLL,
    HomeMemory,
    PlaybackTiming,
    playback_timing,
    rows,
    summarize,
    usage,
)

ASSETS = Path(__file__).parent


def asset(name):
    return (ASSETS / name).read_bytes().decode()


def escape(s):
    return (
        html.escape(s, quote=False)
        .replace("|", "&#124;")
        .replace("\n", " ")
        .replace("\r", " ")
    )


def number(n):
    return str(n).removesuffix(".0")


def build_summaries(data, order):
    result = []
    for target, label, color in order:
        c = next((c for c in data.clients if c.name == target), None)
        ensure(c, f"缺少 {target} 数据")
        summary = summarize(c, HomeMemory.for_report(data))
        summary.name = label
        summary.color = color
        result.append(summary)
    return result


def timing_description(data):
    home = PlaybackTiming(HOME_SETTLE_SECS, data.seconds)
    times = [playback_timing(data, c) for c in data.clients]
    first = times[0]
    text = f"首页每轮预热 {home.warmup} 秒，采样 {home.seconds} 秒。"
    if any(t != first for t in times):
        for c, t in zip(data.clients, times):
            text += f"{c.name} 播放预热 {t.warmup} 秒，采样 {t.seconds} 秒。"
        return text, "各端播放计时不同，结果仅供参考。"
    if first == home:
        return text.replace("首页", "首页与播放场景"), ""
    return text + f"播放每轮预热 {first.warmup} 秒，采样 {first.seconds} 秒。", ""


def bar(name, color, values, scale, label):
    track = "track paired" if len(values) > 1 else "track"
    bars = "".join(f"<i style='width:{v / scale * 100:.4f}%'></i>" for v in values)
    return f"<div class='row' style='--color:{color}'><span>{name}</span><div class='{track}'>{bars}</div><strong>{label}</strong></div>"


def panel(clients, title, values, floor, android, precision=2, chart_title=None):
    startup = precision == 3 and not android
    tabs = [s.tab if startup else None for s in clients]
    scale = max([floor] + [v for v in values + tabs if v is not None])
    attr = "" if android else " class='startup'" if startup else " class=''"
    md = f"| {title} |"
    chart = f"<section{attr}><h2>{chart_title or title}</h2>"
    for c, v, t in zip(clients, values, tabs):
        if v is None:
            md += " — |"
            continue
        numbers = [v] if t is None else [t, v]
        label = "/".join(f"{n:.{precision}f}" for n in numbers)
        md += f" {label} |"
        chart += bar(c.name, c.color, numbers, scale, label)
    return md + "\n", chart + "</section>"


def main_report(data, android):
    clients = build_summaries(data, ANDROID_CLIENTS if android else DESKTOP_CLIENTS)
    first = clients[0].client
    version = f" · GiliGili {first.version}"
    env = (
        escape(data.environment.removesuffix(version))
        + escape(version)
        + " · "
        + HomeMemory.for_report(data).rounds_label(len(first.cold_s))
    )
    title = "Android Benchmark" if android else "Benchmark"
    md = f"# {title}\n\n{escape(data.date)} · {env}\n\n![{title}](screenshot/benchmark.png)\n\n## 测试结果\n\n| 指标 |"
    md += (
        "".join(f" {s.name} |" for s in clients)
        + "\n|:--|"
        + "--:|" * len(clients)
        + "\n| 版本 |"
        + "".join(f" {escape(s.client.version)} |" for s in clients)
        + "\n"
    )
    chart = f"<!doctype html><meta charset=utf-8><style>{asset('chart.css')}</style><h1>{title}</h1><main>"
    cpu = max(
        [80 if android else 90] + [v.cpu for c in clients for v in (c.daily, c.four_k)]
    )
    mb = max(
        [1000 if android else 1100]
        + [v.memory_mb for c in clients for v in (c.daily, c.four_k)]
    )
    for group, floor in zip(
        zip(*(rows(c) for c in clients)), (cpu, mb, cpu, mb, 10, 600, 1, 200)
    ):
        label, _, _, precision = group[0]
        values = [row[1] for row in group]
        if all(v is None for v in values):
            continue
        if not android and data.four_k_fullscreen:
            label = label.replace("4K 在线播放", "4K 全屏播放")
        line, section = panel(clients, label, values, floor, android, precision)
        md += line
        chart += section
    verified = all(s.client.danmaku_off_verified for s in clients)
    if verified:
        chart += "<div class='playback-frame'><span>关闭弹幕</span></div>"
    count = "三端" if android else "四端"
    video = f"1080p 播放 {data.daily}，4K 播放 {data.four_k}。{count}统一使用 {escape(data.codec)}编码。"
    return (
        clients,
        env,
        video,
        count + "均关闭弹幕。" if verified else "",
        md,
        chart + "</main>",
    )


def desktop_report(data):
    clients, env, video, danmaku, md, chart = main_report(data, False)
    first = clients[0]
    if screen := data.four_k_fullscreen:
        video = f"1080p 窗口播放（{data.daily}），4K 播放器全屏（{data.four_k}）。统一使用 {escape(data.codec)}。"
        size = first.client.four_k_window_px
        if size and all(c.client.four_k_window_px == size for c in clients):
            video += f"全屏窗口 {size[0]}×{size[1]} px，{number(screen.scale)}×"
            if screen.refresh_hz is not None:
                video += f"，{number(screen.refresh_hz)} Hz"
            video += "。"
    dm_note = ""
    if dm := first.client.danmaku:
        off, on = usage(dm.off), usage(dm.on)
        count = median(dm.counts)
        ensure(count is not None, "缺少弹幕计数")
        chart += "<main class='danmaku'>"
        for title, a, b, floor in (
            ("CPU（%）", off.cpu, on.cpu, 60),
            ("内存（MB）", off.memory_mb, on.memory_mb, 360),
        ):
            chart += f"<section><h2>{title}</h2>"
            for label, color, v in (
                ("关闭弹幕", "#B3DEFF", a),
                ("开启弹幕", first.color, b),
            ):
                chart += bar(label, color, [v], max(a, b, floor), f"{v:.2f}")
            chart += "</section>"
        chart += f"<div class='playback-frame'><span>GiliGili · 1080p 高密度弹幕 · {dm.seconds} 秒 {number(count)} 条</span></div></main>"
        dm_note = f"<p><b>弹幕测试</b><span>{escape(dm.video)} · {dm.start_s}–{dm.start_s + dm.seconds} 秒 · {escape(dm.conditions)}</span></p>"
    chrome = next((s for s in clients if s.tab is not None), None)
    ensure(chrome, "缺少 Chrome 启动耗时")
    extensions = (
        "扩展已禁用"
        if data.chrome_extensions is None
        else f"第三方扩展为 {data.chrome_extensions}"
    )
    note = f"使用已登录的独立配置，{extensions}。新开标签页用时 {chrome.tab:.3f} 秒，冷启动用时 {chrome.cold:.3f} 秒。"
    conditions, warning = timing_description(data)
    chart += f"<aside><p><b>测试环境</b><span>{env}</span></p><p><b>在线播放</b><span>{video}{warning}</span></p>{dm_note}<p><b>Chrome</b><span>{note}</span></p></aside>"
    md += f"\n## 测试条件\n\n- {video}{danmaku}\n- {conditions}{warning}CPU 以单核满载为 100%，内存统计进程树的物理占用。\n- Chrome {note}\n"
    return md, chart


def android_report(data):
    clients, env, video, danmaku, md, chart = main_report(data, True)
    scroll = all(c.scroll for c in clients)
    note = ""
    if scroll:
        chart += "<main class='scroll'>"
        for (label, k), floor in zip(SCROLL, (16.7, 5, 80, 600)):
            line, section = panel(
                clients,
                "首页滑动 · " + label,
                [getattr(c.scroll, k) for c in clients],
                floor,
                True,
                chart_title=label,
            )
            md += line
            chart += section
        chart += "<div class='playback-frame'><span>首页滑动</span></div></main>"
        note = "<p><b>首页滑动</b><span>三端执行相同首页连续滑动手势，统计帧耗时 P95、卡顿率、CPU 与全部进程 PSS 内存。</span></p>"
    conditions, warning = timing_description(data)
    stats = f"{conditions}{warning}CPU 以单核满载为 100%，内存统计应用全部进程 TOTAL PSS（十进制 MB）。"
    chart += f"<aside><p><b>测试环境</b><span>{env}</span></p><p><b>在线播放</b><span>{video}{danmaku}{warning}</span></p>{note}<p><b>统计口径</b><span>{stats}</span></p></aside>"
    md += f"\n## 测试条件\n\n- {video}{danmaku}\n- {stats}\n"
    if scroll:
        md += "- 首页滑动在三端首页执行相同连续滑动手势，通过 `dumpsys gfxinfo framestats` 统计帧耗时 P95 与卡顿率。\n"
    return md, chart, 1260 if scroll else 860


def find_chrome():
    if custom := os.getenv("GILIGILI_BENCH_CHROME"):
        ensure(
            Path(custom).is_file(), f"GILIGILI_BENCH_CHROME 指向的文件不存在：{custom}"
        )
        return Path(custom)
    if sys.platform == "darwin":
        from ..platform.macos import Macos

        return Macos().resolve("chrome").executable
    candidates = (
        [
            "chrome.exe",
            "msedge.exe",
            r"C:\Program Files\Google\Chrome\Application\chrome.exe",
            r"C:\Program Files (x86)\Google\Chrome\Application\chrome.exe",
            r"C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe",
        ]
        if os.name == "nt"
        else [
            "google-chrome-stable",
            "google-chrome",
            "chromium",
            "chromium-browser",
            "/usr/bin/google-chrome-stable",
            "/usr/bin/google-chrome",
            "/usr/bin/chromium",
        ]
    )
    for name in candidates:
        for directory in os.get_exec_path():
            path = Path(directory) / name
            if path.is_file():
                return path
    raise RuntimeError(
        "未找到可用的 Chrome/Chromium 浏览器用于导出 PNG，可设置 GILIGILI_BENCH_CHROME 指定路径"
    )


def run_chrome(cmd, timeout):
    try:
        return subprocess.run(
            cmd,
            check=False,
            capture_output=True,
            stdin=subprocess.DEVNULL,
            timeout=timeout,
        )
    except subprocess.TimeoutExpired as e:
        raise TimeoutError(f"导出 PNG 超时（{int(timeout)}s）") from e
    except OSError as e:
        raise OSError("启动 Chrome 失败") from e


def screenshot(directory, html, height):
    chrome = find_chrome()
    root = Path(directory).resolve(strict=True)
    page = root / "chart.html"
    png = root / "benchmark.png"
    page.write_bytes(html.encode())
    output = run_chrome(
        [
            chrome,
            "--headless",
            "--hide-scrollbars",
            "--no-first-run",
            "--disable-background-networking",
            "--disable-extensions",
            "--disable-sync",
            "--disable-gpu",
            "--force-device-scale-factor=2",
            f"--window-size=1160,{height}",
            f"--user-data-dir={root / 'profile'}",
            f"--screenshot={png}",
            page.as_uri(),
        ],
        30,
    )
    ensure(
        not output.returncode and png.is_file(),
        f"导出 PNG 失败（exit status: {output.returncode}）：{output.stderr.decode(errors='replace').strip()}",
    )
