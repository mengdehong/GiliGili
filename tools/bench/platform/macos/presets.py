import os
from pathlib import Path

from ...core import TargetName

PRESETS = {
    TargetName.Giligili: ("GiliGili.app", "io.github.wenmou.giligili"),
    TargetName.Bilibili: ("哔哩哔哩.app", "com.bilibili.bilibiliPC"),
    TargetName.Chrome: ("Google Chrome.app", "com.google.Chrome"),
    TargetName.Safari: ("Safari.app", "com.apple.Safari"),
    TargetName.Piliplus: ("PiliPlus.app", "com.example.piliplus"),
}
INSTALLED_PRESETS = tuple(PRESETS)


def resolve(platform, name, path=None):
    if path is not None:
        return platform.inspect_target(name, path, None)
    if name == TargetName.Custom:
        raise ValueError("custom requires --target-override custom=PATH")
    bundle, identifier = PRESETS[name]
    roots = [Path("/Applications"), Path("/System/Applications")]
    if "HOME" in os.environ:
        roots.append(Path(os.environ["HOME"]) / "Applications")
    for root in roots:
        if (root / bundle).is_dir():
            return platform.inspect_target(name, root / bundle, identifier)
    raise ValueError(f"{bundle} not found in system or user Applications")


def resolve_targets(platform, names, paths=()):
    overrides = {}
    for name, path in paths:
        if name not in names:
            raise ValueError(f"--target-override provided for unselected target {name}")
        if name in overrides:
            raise ValueError(f"duplicate --target-override for {name}")
        overrides[name] = path
    targets = []
    for name in names:
        try:
            target = resolve(platform, name, overrides.get(name))
        except (OSError, ValueError) as e:
            raise ValueError(f"resolve target {name}") from e
        if any(
            t.name == name
            or t.executable == target.executable
            or t.bundle_id is not None
            and t.bundle_id == target.bundle_id
            for t in targets
        ):
            raise ValueError(f"{name} duplicates an earlier target")
        targets.append(target)
    return targets
