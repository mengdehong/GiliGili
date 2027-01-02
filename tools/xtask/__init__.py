import re
from pathlib import Path

import tomllib

ROOT = Path(__file__).resolve().parents[2]
SCRIPTS = ROOT / "scripts/desktop"


def ensure(condition, message):
    if not condition:
        raise ValueError(message)


def workspace_version(manifest):
    return tomllib.loads(manifest.decode())["workspace"]["package"]["version"]


def version_parts(version, *, stable=False):
    number = r"(0|[1-9][0-9]*)"
    suffix = r"(?:-([0-9a-zA-Z-]+(?:\.[0-9a-zA-Z-]+)*))?(?:\+[0-9a-zA-Z-]+(?:\.[0-9a-zA-Z-]+)*)?"
    match = re.fullmatch(r"\.".join([number] * 3) + suffix, version)
    ensure(match, "Invalid semantic version")
    if stable:
        ensure(not re.search(r"[-+]", version), "Expected a stable release tag")
    if match[4]:
        for part in match[4].split("."):
            ensure(not re.match(r"0[0-9]+$", part), "Invalid semantic version")
    parts = tuple(map(int, match.groups()[:3]))
    ensure(max(parts) < 2**64, "Invalid semantic version")
    return parts
