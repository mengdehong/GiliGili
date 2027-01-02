import json
from contextlib import ExitStack
from copy import deepcopy
from dataclasses import dataclass
from pathlib import Path

from .. import core
from ..core import media, metrics
from ..platform import check_interrupted
from ..report import ensure
from ..report.perf import (
    PerfStore,
    Record,
    Round,
    Scene,
    Suite,
    save,
    selected_scenes,
    validate_report,
)


@dataclass
class Plan:
    scene: Scene
    runs: int
    video: media.Video | None
    warmup: float
    sample_seconds: float


def package_bytes(path):
    if path.is_file():
        return path.stat().st_size
    return sum(package_bytes(p) for p in path.iterdir() if not p.is_symlink())


def run(options, default_profile, version, conditions, package, measure):
    profile = core.validate_profile(
        options.profile if options.profile is not None else default_profile
    )
    store = PerfStore.default_root()
    try:
        commit = core.git_commit()
    except (RuntimeError, OSError):
        commit = "unknown"
    stamp = core.now_timestamp()
    current = {}
    for scene in selected_scenes(Suite.Core, options.only):
        check_interrupted()
        spec = scene.spec()
        ensure(not spec.worker_scenario, f"移动端暂不支持扩展场景：{scene}")
        cond = deepcopy(conditions)
        if scene == Scene.Package:
            if not package and not options.only:
                continue
            ensure(package, "缺少安装包")
            size = package_bytes(Path(package))
            ensure(size > 0, "安装包为空")
            rounds = [Round({"Installer MB": metrics.megabytes(size)})]
        else:
            idle = scene == Scene.Idle
            warmup = (
                options.warmup
                if options.warmup is not None
                else (10.0 if idle else 5.0)
            )
            seconds = options.sample_seconds or (20.0 if idle else 15.0)
            if scene in (Scene.Idle, Scene.Hd, Scene.Uhd):
                cond.update(warmup_s=warmup, sample_s=seconds)
            runs = options.runs or (5 if scene in (Scene.Startup, Scene.Opening) else 3)
            with ExitStack() as stack:
                video = None
                if size := spec.fixture_size:
                    store.root.mkdir(parents=True, exist_ok=True)
                    video = stack.enter_context(media.serve(store.root, size))
                    cond.update(
                        sha256=core.sha256_file(store.root / f"{size}.mp4"),
                        video=f"{size} 30fps AVC",
                    )
                try:
                    rounds = measure(Plan(scene, runs, video, warmup, seconds), cond)
                except (ValueError, RuntimeError, OSError) as e:
                    raise RuntimeError(str(scene)) from e
                ensure(len(rounds) == runs, "未完成全部采样轮次")
        current[scene.value] = Record(version, commit, stamp, cond, rounds)
    validate_report(current)
    path = options.out or store.latest_path(profile)
    if path == Path("-"):
        print(
            json.dumps(
                core.json_value(dict(sorted(current.items()))),
                ensure_ascii=False,
                indent=2,
                allow_nan=False,
            )
        )
    else:
        save(path, current)
        print(f"已保存 {profile} · {path}")
