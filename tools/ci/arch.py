import fnmatch
import re
import tomllib
from pathlib import Path

WORKSPACES = (
    "Cargo.toml",
    "apps/mobile/Cargo.toml",
    "apps/mobile/mpv/Cargo.toml",
    "apps/tui/Cargo.toml",
    "apps/web/server/Cargo.toml",
    "apps/web/demo/Cargo.toml",
    "apps/web/nsh/Cargo.toml",
    "apps/web/gpui/Cargo.toml",
    "ui/nsh/widgets/Cargo.toml",
)

WORKSPACE_DEP_AUDIT = ("Cargo.toml", "apps/mobile/Cargo.toml")

REQUIRED_CLIPPY_DENY = (
    "expect_used",
    "panic",
    "todo",
    "unimplemented",
    "unwrap_used",
)

SHARED_CORE_FORBIDDEN = (
    "gpui*",
    "nsh-*",
    "ui-*",
    "adapter",
    "storage",
    "reqwest",
    "ureq",
    "hyper",
    "tokio-tungstenite",
    "rusqlite",
    "libmpv*",
    "tokio",
    "axum",
    "platform",
)

UI_FORBIDDEN = (
    "adapter",
    "storage",
    "reqwest",
    "ureq",
    "hyper",
    "tokio-tungstenite",
    "rusqlite",
    "libmpv*",
    "nsh-*",
)

GPUI_FEATURES = (
    "ui-account",
    "ui-comments",
    "ui-detail",
    "ui-downloads",
    "ui-dynamics",
    "ui-library",
    "ui-live",
    "ui-messages",
    "ui-search",
    "ui-settings",
)

MOBILE_NET_SQL_BANNED = (
    "reqwest",
    "ureq",
    "hyper",
    "tokio-tungstenite",
    "rusqlite",
)

STORAGE_OPTIONAL_ONLY = (
    "reqwest",
    "fontdb",
    "mp4-track",
    "zip",
    "roxmltree",
)

INTERNAL_CRATES = frozenset(
    (
        "adapter",
        "app-core",
        "app-ui",
        "danmaku-core",
        "desktop-components",
        "giligili",
        "giligili-android",
        "giligili-cli",
        "giligili-demo",
        "giligili-gpui-web",
        "giligili-nsh-web",
        "giligili-tui",
        "giligili-tvos",
        "giligili-web",
        "gili-mpv",
        "media-core",
        "media-mpv",
        "media-mpv-desktop",
        "media-output",
        "memory-allocator",
        "mobile-client",
        "native-overlay",
        "nsh-client",
        "platform",
        "storage",
        "ui-account",
        "ui-comments",
        "ui-core",
        "ui-detail",
        "ui-downloads",
        "ui-dynamics",
        "ui-kit",
        "ui-library",
        "ui-live",
        "ui-messages",
        "ui-model",
        "ui-nsh",
        "ui-nsh-widgets",
        "ui-search",
        "ui-settings",
    )
)

DECLARED_MEMBERS = frozenset(
    (
        "media-core",
        "app-core",
        "danmaku-core",
        "ui-model",
        "media-mpv",
        "storage",
        "adapter",
        "giligili",
        "giligili-cli",
        "desktop-components",
        "media-mpv-desktop",
        "media-output",
        "memory-allocator",
        "platform",
        "app-ui",
        "ui-core",
        "ui-kit",
        *GPUI_FEATURES,
        "giligili-android",
        "giligili-tvos",
        "mobile-client",
        "native-overlay",
        "nsh-client",
        "ui-nsh",
        "gili-mpv",
        "giligili-tui",
        "giligili-web",
        "giligili-demo",
        "giligili-nsh-web",
        "giligili-gpui-web",
        "ui-nsh-widgets",
    )
)

SHARED_INTERNAL_ALLOWED = {
    "media-core": (),
    "app-core": ("media-core",),
    "danmaku-core": ("app-core", "media-core"),
    "ui-model": ("app-core", "media-core"),
    "media-mpv": ("media-core",),
    "storage": ("app-core", "media-core"),
    "adapter": ("app-core", "media-core"),
}

MOBILE_INTERNAL_ALLOWED = {
    "giligili-android": ("mobile-client", "ui-nsh", "native-overlay", "storage"),
    "giligili-tvos": ("mobile-client", "ui-nsh", "native-overlay", "storage"),
    "mobile-client": (
        "adapter",
        "app-core",
        "ui-model",
        "danmaku-core",
        "media-core",
        "nsh-client",
        "storage",
    ),
    "native-overlay": ("danmaku-core", "media-core"),
    "nsh-client": ("app-core", "danmaku-core", "media-core", "ui-model"),
    "ui-nsh": (
        "app-core",
        "media-core",
        "nsh-client",
        "ui-model",
        "ui-nsh-widgets",
    ),
}

LOCKFILE_FORBIDDEN = {
    "Cargo.lock": ("nsh-*",),
    "apps/mobile/Cargo.lock": ("gpui*", "libmpv*"),
    "apps/mobile/mpv/Cargo.lock": (
        "gpui*",
        "nsh-*",
        "adapter",
        "storage",
        "reqwest",
        "rusqlite",
    ),
    "apps/tui/Cargo.lock": ("gpui*",),
    "apps/web/server/Cargo.lock": (
        "native-tls",
        "openssl",
        "openssl-sys",
        "hyper-tls",
        "tokio-native-tls",
        "gpui*",
        "nsh-*",
        "libmpv*",
        "adapter",
        "cosmic-text",
        "mp4-track",
        "zip",
        "image",
        "resvg",
    ),
    "apps/web/demo/Cargo.lock": (
        "gpui*",
        "nsh-*",
        "adapter",
        "storage",
        "reqwest",
        "rusqlite",
        "libmpv*",
        "native-tls",
        "openssl*",
    ),
    "apps/web/nsh/Cargo.lock": (
        "gpui*",
        "adapter",
        "storage",
        "reqwest",
        "rusqlite",
        "libmpv*",
        "native-tls",
        "openssl*",
    ),
    "apps/web/gpui/Cargo.lock": (
        "nsh-*",
        "adapter",
        "storage",
        "rusqlite",
        "libmpv*",
        "native-tls",
        "openssl-sys",
    ),
}

LOCK_NAME_RE = re.compile(r'^name = "([^"]+)"$', re.MULTILINE)


def load_toml(path):
    with path.open("rb") as stream:
        return tomllib.load(stream)


def matches_any(name, patterns):
    return any(fnmatch.fnmatchcase(name, pattern) for pattern in patterns)


def iter_deps(data):
    sections = (
        ("normal", "dependencies"),
        ("dev", "dev-dependencies"),
        ("build", "build-dependencies"),
    )
    for kind, section in sections:
        for name, spec in data.get(section, {}).items():
            yield kind, name, spec
    for target in data.get("target", {}).values():
        for kind, section in sections:
            for name, spec in target.get(section, {}).items():
                yield kind, name, spec


def dep_package_name(name, spec):
    if isinstance(spec, dict) and isinstance(spec.get("package"), str):
        return spec["package"]
    return name


def rust_channel(root):
    toolchain = root / "rust-toolchain.toml"
    if not toolchain.is_file():
        return None
    data = load_toml(toolchain)
    return data.get("toolchain", {}).get("channel")


def expand_members(ws_path, ws_data):
    base = ws_path.parent
    members = []
    seen = set()
    raw_members = ws_data.get("workspace", {}).get("members")
    if raw_members is None:
        if "package" in ws_data:
            return [ws_path]
        return []
    for entry in raw_members:
        matches = [base] if entry == "." else sorted(base.glob(entry))
        for candidate in matches:
            manifest = candidate / "Cargo.toml"
            if manifest.is_file():
                resolved = manifest.resolve()
                if resolved not in seen:
                    seen.add(resolved)
                    members.append(manifest)
    return members


def check_package_hygiene(rel_manifest, ws_data, pkg_data, channel, errors):
    pkg = pkg_data.get("package")
    if not pkg:
        return
    name = pkg["name"]
    ws_pkg = ws_data.get("workspace", {}).get("package", {})

    edition = pkg.get("edition")
    if isinstance(edition, dict) and edition.get("workspace"):
        edition = ws_pkg.get("edition")
    if edition != "2024":
        errors.append(
            f'{rel_manifest} ({name}): expected edition = "2024", got {edition!r}'
        )

    if channel is not None:
        rust_ver = pkg.get("rust-version")
        if isinstance(rust_ver, dict) and rust_ver.get("workspace"):
            rust_ver = ws_pkg.get("rust-version")
        if rust_ver != channel:
            errors.append(
                f"{rel_manifest} ({name}): expected rust-version = {channel!r}, got {rust_ver!r}"
            )

    lints = pkg_data.get("lints", {})
    if isinstance(lints, dict) and lints.get("workspace"):
        clippy = ws_data.get("workspace", {}).get("lints", {}).get("clippy", {})
    elif isinstance(lints, dict):
        clippy = lints.get("clippy", {})
    else:
        clippy = {}
    missing = [lint for lint in REQUIRED_CLIPPY_DENY if clippy.get(lint) != "deny"]
    if missing:
        errors.append(
            f"{rel_manifest} ({name}): missing clippy deny lints: {', '.join(missing)}"
        )


def check_member_boundary(rel_manifest, pkg_data, errors):
    pkg = pkg_data.get("package")
    if not pkg:
        return
    name = pkg["name"]
    if name not in DECLARED_MEMBERS:
        errors.append(f"{rel_manifest}: undeclared workspace member {name}")
        return

    deps = list(iter_deps(pkg_data))

    if name in SHARED_INTERNAL_ALLOWED:
        allowed = SHARED_INTERNAL_ALLOWED[name]
        for kind, raw_name, spec in deps:
            dep = dep_package_name(raw_name, spec)
            if dep in INTERNAL_CRATES and dep not in allowed:
                errors.append(
                    f"{rel_manifest} ({name}): forbidden internal dependency {dep}"
                )
            if name in ("media-core", "app-core", "danmaku-core", "ui-model"):
                if matches_any(dep, SHARED_CORE_FORBIDDEN):
                    errors.append(
                        f"{rel_manifest} ({name}): forbidden dependency {dep}"
                    )
            elif name == "media-mpv":
                if matches_any(
                    dep,
                    (
                        "gpui*",
                        "nsh-*",
                        "adapter",
                        "storage",
                        "reqwest",
                        "rusqlite",
                        "app-core",
                    ),
                ):
                    errors.append(
                        f"{rel_manifest} ({name}): forbidden dependency {dep}"
                    )
            elif name == "storage":
                if matches_any(
                    dep, ("gpui*", "nsh-*", "adapter", "libmpv*", "cosmic-text")
                ):
                    errors.append(
                        f"{rel_manifest} ({name}): forbidden dependency {dep}"
                    )
                if kind == "normal" and dep in STORAGE_OPTIONAL_ONLY:
                    is_optional = isinstance(spec, dict) and bool(spec.get("optional"))
                    if not is_optional:
                        errors.append(
                            f"{rel_manifest} ({name}): dependency {dep} must be optional"
                        )
            elif name == "adapter" and matches_any(
                dep, ("gpui*", "nsh-*", "storage", "libmpv*")
            ):
                errors.append(f"{rel_manifest} ({name}): forbidden dependency {dep}")

    if name in ("ui-core", "ui-kit"):
        for kind, raw_name, spec in deps:
            dep = dep_package_name(raw_name, spec)
            if dep == "app-ui" or dep in GPUI_FEATURES:
                errors.append(f"{rel_manifest} ({name}): must not depend on {dep}")

    if name == "app-ui" or name in ("ui-core", "ui-kit") or name in GPUI_FEATURES:
        for kind, raw_name, spec in deps:
            if kind != "normal":
                continue
            dep = dep_package_name(raw_name, spec)
            if matches_any(dep, UI_FORBIDDEN):
                errors.append(f"{rel_manifest} ({name}): forbidden UI dependency {dep}")

    if name == "giligili-cli":
        for kind, raw_name, spec in deps:
            if (
                kind == "normal"
                and dep_package_name(raw_name, spec) == "storage"
                and not (
                    isinstance(spec, dict) and spec.get("default-features") is False
                )
            ):
                errors.append(
                    f"{rel_manifest} ({name}): storage dependency must set default-features = false"
                )

    if name in MOBILE_INTERNAL_ALLOWED:
        allowed = MOBILE_INTERNAL_ALLOWED[name]
        for kind, raw_name, spec in deps:
            dep = dep_package_name(raw_name, spec)
            if dep != "nsh-client" and dep.startswith("nsh-"):
                if name not in ("giligili-android", "giligili-tvos", "ui-nsh"):
                    errors.append(f"{rel_manifest} ({name}): must not depend on {dep}")
            elif dep in INTERNAL_CRATES:
                if name == "ui-nsh" and dep == "mobile-client":
                    if kind != "dev":
                        errors.append(
                            f"{rel_manifest} ({name}): mobile-client allowed only in dev-dependencies"
                        )
                elif dep not in allowed:
                    errors.append(
                        f"{rel_manifest} ({name}): forbidden mobile dependency {dep}"
                    )
            if kind != "dev" and dep in MOBILE_NET_SQL_BANNED:
                errors.append(
                    f"{rel_manifest} ({name}): must access {dep} through a port"
                )

    if name == "ui-nsh-widgets":
        for kind, raw_name, spec in deps:
            dep = dep_package_name(raw_name, spec)
            if (dep in INTERNAL_CRATES or dep.startswith("nsh-")) and dep != "nsh-core":
                errors.append(
                    f"{rel_manifest} ({name}): forbidden widget dependency {dep}"
                )

    if name == "giligili-web":
        for kind, raw_name, spec in deps:
            dep = dep_package_name(raw_name, spec)
            if (
                kind == "normal"
                and dep == "storage"
                and not (
                    isinstance(spec, dict) and spec.get("default-features") is False
                )
            ):
                errors.append(
                    f"{rel_manifest} ({name}): storage dependency must set default-features = false"
                )
            if matches_any(
                dep,
                (
                    "adapter",
                    "gpui*",
                    "nsh-*",
                    "libmpv*",
                    "cosmic-text",
                    "mp4-track",
                    "zip",
                    "image",
                    "resvg",
                    "native-tls",
                    "openssl*",
                ),
            ):
                errors.append(
                    f"{rel_manifest} ({name}): forbidden web-server dependency {dep}"
                )

    if name == "giligili-gpui-web":
        for kind, raw_name, spec in deps:
            if (
                dep_package_name(raw_name, spec) == "gpui-kit"
                and isinstance(spec, dict)
                and "x11" in spec.get("features", ())
            ):
                errors.append(
                    f'{rel_manifest} ({name}): gpui-kit features must not include "x11"'
                )


def check_unused_workspace_deps(rel_ws, ws_data, member_datas, errors):
    ws_deps = set(ws_data.get("workspace", {}).get("dependencies", {}).keys())
    if not ws_deps:
        return
    used = set()
    for pkg_data in member_datas:
        for _, raw_name, spec in iter_deps(pkg_data):
            if isinstance(spec, dict) and spec.get("workspace"):
                used.add(raw_name)
    for unused in sorted(ws_deps - used):
        errors.append(f"{rel_ws}: unused [workspace.dependencies] entry {unused}")


def check_lockfiles(root, errors):
    for rel_lock, patterns in LOCKFILE_FORBIDDEN.items():
        lock_path = root / rel_lock
        if not lock_path.is_file():
            continue
        names = set(LOCK_NAME_RE.findall(lock_path.read_text(encoding="utf-8")))
        for name in sorted(names):
            if matches_any(name, patterns):
                errors.append(f"{rel_lock}: forbidden transitive dependency {name}")


def check(root=Path(".")):
    root = Path(root)
    channel = rust_channel(root)
    errors = []

    for rel_ws in WORKSPACES:
        ws_path = root / rel_ws
        if not ws_path.is_file():
            continue
        ws_data = load_toml(ws_path)
        resolver = ws_data.get("workspace", {}).get("resolver")
        if resolver != "3":
            errors.append(
                f'{rel_ws}: expected workspace resolver = "3", got {resolver!r}'
            )

        member_paths = expand_members(ws_path, ws_data)
        member_datas = []
        for member_path in member_paths:
            rel_member = member_path.resolve().relative_to(root.resolve()).as_posix()
            pkg_data = (
                ws_data
                if member_path.resolve() == ws_path.resolve()
                else load_toml(member_path)
            )
            member_datas.append(pkg_data)
            check_package_hygiene(rel_member, ws_data, pkg_data, channel, errors)
            check_member_boundary(rel_member, pkg_data, errors)

        if rel_ws in WORKSPACE_DEP_AUDIT:
            check_unused_workspace_deps(rel_ws, ws_data, member_datas, errors)

    check_lockfiles(root, errors)
    return errors


def run(root=Path(".")):
    errors = check(root)
    if errors:
        raise ValueError(
            "Architecture violations:\n" + "\n".join(f"  - {e}" for e in errors)
        )
    print("architecture ok")
