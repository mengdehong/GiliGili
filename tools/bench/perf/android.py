import math
from pathlib import Path

from ..core import app_version, process
from ..report import ensure
from ..report.perf import Round, Scene
from . import mobile


def resolve_apk(apk, device):
    def available(p):
        return p.is_file() and p.stat().st_size > 0

    if apk is not None:
        ensure(available(apk), "APK 不存在或为空")
        return apk
    variant = "tv" if device == "GiliGiliTV" else "release"
    for kind, abi in (
        (variant, "arm64-v8a"),
        (variant, "universal"),
        (variant, "x86_64"),
        ("debug", "arm64-v8a"),
        ("debug", "x86_64"),
    ):
        path = Path(f"dist/GiliGili-{kind}-{abi}.apk")
        if available(path):
            return path


def measure(d, args, plan):
    from .. import android

    rows = []
    if plan.scene == Scene.Startup:
        android.sample.startup(d, "cold", "recreate", 1, args.settle, rows)
        ensure(
            rows and rows[0].get("valid_for_requested_kind") is True, "冷启动条件不符"
        )
        latency = (rows[0].get("home") or {}).get("submitted_ms")
        if latency is None:
            latency = rows[0].get("total_ms")
        ensure(latency is not None, "缺少冷启动耗时")
        return Round({"Window ms": float(latency)})
    if plan.scene == Scene.Idle:
        d.stop()
        d.start(False)
    elif plan.scene in (Scene.Hd, Scene.Uhd, Scene.Opening):
        ensure(plan.video, "缺少测试视频")
        latency = android.playback(
            d,
            args.playback_url,
            args.out == Path("-"),
            args.wait_playback,
            plan.video.url,
            plan.scene == Scene.Opening,
        )
        if latency is not None:
            return Round({"Media to frame ms": float(latency)})
    elif plan.scene == Scene.Package:
        raise ValueError("安装包无需设备采样")
    else:
        raise ValueError(f"移动端暂不支持扩展场景：{plan.scene}")
    process.sleep(plan.warmup)
    android.sample.collect(
        d, "passive", plan.sample_seconds, args.interval, rows, lambda _: None
    )
    return android.aggregate(rows)


def run(args):
    from .. import android

    ensure(
        args.playback_url is None or android.adb.allowed_url(args.playback_url),
        "拒绝非许可播放地址",
    )
    d = android.Device(android.Target(args.serial, args.ace3, args.adb_port))
    info = android.Info.read(d)
    package = resolve_apk(args.apk, info.label)
    hz = d.refresh().get("hz")
    conditions = {
        "target": info.label,
        "sdk": info.sdk,
        "cpu_count": info.cores,
        "engine": args.engine,
        "refresh_hz": math.floor(hz * 10 + 0.5) / 10 if hz is not None else None,
        "memory_metric": "pss_mb",
        "thermal_gate": args.max_thermal,
    }

    def collect(plan, _):
        def rounds():
            results = []
            for i in range(plan.runs):
                if i:
                    process.sleep(args.cooldown)
                android.cool_down(d, args.max_thermal, args.thermal_wait)
                results.append(measure(d, args, plan))
            return results

        return d.reverse(plan.video.port, rounds) if plan.video else rounds()

    mobile.run(
        args,
        info.profile(args.engine),
        info.version or app_version(),
        conditions,
        package,
        collect,
    )
