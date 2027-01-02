import json
import os
import sys
import uuid
from contextlib import ExitStack
from datetime import datetime, timezone
from itertools import groupby
from pathlib import Path

from ..core import sha256_file
from ..core.process import private_file
from ..platform import interrupted
from ..report import ensure
from . import sample as sampling
from .adb import Device
from .frames import gpu_summary
from .parse import distribution


def directory(root, id):
    base = root
    for name in ("outputs", "mobile", "tmp", "measurements"):
        base = base / name
        ensure(not base.is_symlink(), "采样目录不能是符号链接")
        base.mkdir(mode=0o700, exist_ok=True)
    base.chmod(0o700)
    dest = base / id
    dest.mkdir(mode=0o700)
    return dest


def allocate():
    ensure(os.name == "posix", "私有测量报告需要 Unix 文件权限")
    id = datetime.now(timezone.utc).strftime("%Y%m%dT%H%M%SZ-") + uuid.uuid4().hex[-8:]
    return id, directory(Path("."), id)


def segment(rows):
    first = rows[0]
    stable = [r for r in rows if not r.get("state_changed")]
    sources = {r["cpu"]["source"] for r in stable}
    cpu = {
        k: distribution(
            r["cpu"]["single_core_percent"] for r in stable if r["cpu"]["source"] == k
        )
        for k in sorted(sources)
    }
    rates = [r["refresh"]["hz"] for r in stable if r["refresh"]["hz"] is not None]
    classified = [r["ui"] for r in stable if r["ui"]["deadline_classified_frames"]]
    frames = [r["ui"]["new_frames"] for r in rows if r["ui"]["new_frames"] is not None]
    data = first["state"].copy()
    data.update(
        process_generation=first["process_generation"],
        start_s=first["time_s"],
        end_s=rows[-1]["time_s"],
        sample_count=len(rows),
        cpu_single_core_percent=cpu,
        cpu_intervals_excluded_at_transition=len(rows) - len(stable),
        hwui_gpu=gpu_summary(rows),
        refresh_hz_range=[min(rates), max(rates)] if rates else None,
        ui_deadline_classified_frames=sum(
            u["deadline_classified_frames"] for u in classified
        ),
        ui_missed_deadline_frames=sum(u["missed_deadline_frames"] for u in classified)
        if classified
        else None,
        ui_frames_observed=sum(frames) if frames else None,
    )
    for key in ("pss_kib", "rss_kib"):
        data[key] = distribution(r["memory"].get(key) for r in rows)
    for key, metric in [
        ("hwui_gpu_bytes", "gpu_bytes"),
        ("attached_views", "attached_views"),
    ]:
        data[key] = distribution(r["ui"]["hwui"].get(metric) for r in rows)
    data["collection_ms"] = distribution(
        r.get("collection", {}).get("wall_ms") for r in rows
    )
    return data


def summarize(samples, starts):
    measured = samples[1:] if samples and samples[0].get("baseline") else samples
    segments = [
        segment(list(group))
        for _, group in groupby(
            measured, key=lambda r: (r["state"], r["process_generation"])
        )
    ]
    valid = [r for r in starts if r.get("valid_for_requested_kind")]
    home = [r["home"] for r in valid if r.get("home")]
    by_source = {
        source: {
            key: distribution(r.get(key) for r in home if r["source"] == source)
            for key in (
                "activity_setup_ms",
                "viewable_ms",
                "submitted_ms",
                "since_process_ms",
            )
        }
        for source in sorted({r["source"] for r in home})
    }
    return {
        "segments": segments,
        "startup_total_ms": distribution(r.get("total_ms") for r in valid),
        "startup_activity_ms": distribution(r.get("activity_ms") for r in valid),
        "startup_excluded": len(starts) - len(valid),
        "home_by_source": by_source,
    }


def append(file, value):
    file.write(
        json.dumps(value, ensure_ascii=False, separators=(",", ":")).encode() + b"\n"
    )
    file.flush()


def save_private(path, report, newline=False):
    with private_file(path) as file:
        file.write(
            json.dumps(report, ensure_ascii=False, indent=2, sort_keys=True).encode()
        )
        if newline:
            file.write(b"\n")
        file.flush()
        os.fsync(file.fileno())


def record(args, mode, conditions):
    from . import Info

    d = Device(args)
    info = Info.read(d)
    digest = sha256_file(__file__)
    id, folder = allocate()
    conditions.update(
        settle_s=args.settle, screen_modified=False, navigation_performed=False
    )
    report = {
        "schema": 1,
        "id": id,
        "started_utc": datetime.now(timezone.utc).isoformat(),
        "mode": mode,
        "scenario": args.scenario,
        "target": {
            "kind": "ace3" if args.ace3 else "avd",
            "model": info.label,
            "sdk": info.sdk,
            "cpu_count": info.cores,
        },
        "app": {"version": info.version, "version_code": info.code},
        "conditions": conditions,
        "samples": [],
        "startup": [],
        "collector": {"script_sha256": digest},
        "result": "in_progress",
    }
    journal = folder / "partial.jsonl"
    with ExitStack() as stack:
        progress = None
        if mode == "monitor":
            progress = stack.enter_context(private_file(journal))
            append(progress, report)
            print(f"正在记录私有测量 {id}", file=sys.stderr)
        try:
            if mode == "startup":
                sampling.startup(
                    d,
                    args.kind,
                    args.warm_mode,
                    args.runs,
                    args.settle,
                    report["startup"],
                )
            else:
                sampling.collect(
                    d,
                    args.profile,
                    conditions["duration_s"],
                    conditions["interval_s"],
                    report["samples"],
                    lambda r: append(progress, r) if progress else None,
                )
            report["result"] = "complete"
        finally:
            stack.close()
            if interrupted():
                report["result"] = "interrupted"
            elif report["result"] == "in_progress":
                report["result"] = "collector_failed"
            report["collector"] = {**d.collector(), "script_sha256": digest}
            report["summary"] = summarize(report["samples"], report["startup"])
            save_private(folder / "report.json", report, True)
            if progress:
                journal.unlink()
            print(f"已保存私有测量 {id}")


def startup(args):
    record(
        args,
        "startup",
        {
            "requested_start": args.kind,
            "profile": None,
            "warm_mode": args.warm_mode if args.kind == "warm" else None,
            "requested_runs": args.runs,
            "duration_s": None,
            "interval_s": None,
        },
    )


def sample(args, monitor):
    record(
        args,
        "monitor" if monitor else "sample",
        {
            "requested_start": None,
            "profile": args.profile,
            "warm_mode": None,
            "requested_runs": None,
            "duration_s": args.duration or (3600 if monitor else 30),
            "interval_s": args.interval or (5 if monitor else 1),
        },
    )
