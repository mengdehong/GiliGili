import hashlib
import json
import subprocess
import sys
from dataclasses import replace
from pathlib import Path

from .version import MAX_U64, PLATFORMS, ReleaseVersion, platform, unsigned

GITHUB = Path(__file__).resolve().parents[2] / ".github"
PACKAGES = {
    "android": {
        "giligili-android-tv.apk": "android-tv-arm64-v8a-apk",
        "giligili-android.apk": "android-arm64-v8a-apk",
    },
    "desktop": {
        "giligili-arch-x64.pkg.tar.zst": "arch-x64-pkg",
        "giligili-linux-arm64.AppImage": "linux-arm64-appimage",
        "giligili-linux-x64.AppImage": "linux-x64-appimage",
        "giligili-linux-x64.flatpak": "linux-x64-flatpak",
        "giligili-macos-arm64.dmg": "macos-arm64-dmg",
        "giligili-macos-x64.dmg": "macos-x64-dmg",
        "giligili-windows-arm64.exe": "windows-arm64-exe",
        "giligili-windows-arm64.portable.zip": "windows-arm64-portable",
        "giligili-windows-x64.exe": "windows-x64-exe",
        "giligili-windows-x64.portable.zip": "windows-x64-portable",
    },
    "ios": {
        "giligili-ios-arm64.app.zip": "ios-arm64-app",
        "giligili-ios-arm64.ipa": "ios-arm64-ipa",
    },
    "tvos": {
        "giligili-tvos-arm64.app.zip": "tvos-arm64-app",
        "giligili-tvos-arm64.ipa": "tvos-arm64-ipa",
    },
}


def options(command, args, allowed):
    args = iter(args)
    for key in args:
        if not key.startswith("--") or key[2:] not in allowed:
            raise ValueError(f"Unknown {command} argument: {key}")
        if key == "--releases":
            yield "releases", read_releases()
            continue
        value = next(args, None)
        if value is None:
            suffix = (
                " value" if command == "preview-plan" and key != "--platforms" else ""
            )
            raise ValueError(f"Missing {key}{suffix}")
        yield key[2:], value


def require(values, *keys):
    for key in keys:
        if key not in values:
            raise ValueError(f"Missing --{key}")


def platforms(text):
    return {platform(p.strip()) for p in text.split(",") if p.strip()}


def read_releases():
    data = json.load(sys.stdin)
    if not isinstance(data, list):
        raise TypeError("Expected a JSON array of releases")
    return data


def preview_version(tag):
    if isinstance(tag, str) and tag.startswith("v"):
        try:
            version = ReleaseVersion.parse(tag[1:])
        except ValueError:
            return None
        if version.preview:
            return version


def published_previews(releases):
    for item in releases:
        if (
            isinstance(item, dict)
            and item.get("prerelease") is True
            and item.get("draft") is False
        ) and (version := preview_version(item.get("tag_name"))):
            yield version, item


def preview_tags(releases):
    previews = dict(published_previews(releases))
    tags = {}
    for version in sorted(previews):
        assets = previews[version].get("assets")
        if not isinstance(assets, list):
            continue
        for asset in assets:
            if isinstance(asset, dict) and asset.get("state") == "uploaded":
                for name in PLATFORMS:
                    if asset.get("name") == f"giligili-build-{name}.json":
                        tags[name] = f"v{version}"
    return tags


def print_tags():
    print(
        json.dumps(preview_tags(read_releases()), sort_keys=True, separators=(",", ":"))
    )


def stale_previews(releases, current):
    keep = set(preview_tags(releases).values())
    return [
        f"v{v}"
        for v, _ in published_previews(releases)
        if v < current and f"v{v}" not in keep
    ]


def print_stale(tag):
    current = preview_version(tag)
    if not current:
        raise ValueError("Invalid current preview tag")
    for name in stale_previews(read_releases(), current):
        print(name)


def preview_base(tag, target=None):
    if not tag.startswith("v"):
        raise ValueError(f"Stable tag must start with v: {tag}")
    stable = ReleaseVersion.parse(tag[1:])
    if stable.preview:
        raise ValueError(f"Stable tag must not be a preview: {tag}")
    base = ReleaseVersion.parse(((target or "").strip() or "0.2.0").removeprefix("v"))
    if base.preview or not base.unified:
        raise ValueError(f"Invalid preview target: {base}")
    if base > stable:
        return base
    if stable.patch == MAX_U64:
        raise ValueError("Patch overflow")
    return replace(stable, patch=stable.patch + 1)


def plan_preview(base, releases, tags, head_tags):
    head = set(head_tags.splitlines())
    previous = 0
    for version, item in published_previews(releases):
        if version > base:
            print(
                f"Skipping previews for {base}: v{version} is already published.",
                file=sys.stderr,
            )
            return None
        if version.core == base.core:
            if item["tag_name"] in head:
                print(f"Already published v{version} for this commit.", file=sys.stderr)
                return None
            previous = max(previous, version.preview)
    pinned = max(
        (
            v.preview
            for tag in tags.splitlines()
            if (v := preview_version(tag)) and v.core == base.core
        ),
        default=0,
    )
    if pinned > previous and f"v{base}-preview.{pinned}" in head:
        return replace(base, preview=pinned)
    number = max(previous, pinned) + 1
    if number > MAX_U64:
        raise ValueError("Preview number overflow")
    return replace(base, preview=number)


def preview_platforms(requested):
    selected = platforms(requested) | {"desktop", "android"}
    return ",".join(p for p in PLATFORMS if p in selected)


def preview_plan(args):
    values = dict(
        options("preview-plan", args, {"stable", "target", "platforms", "releases"})
    )
    require(values, "stable")
    base = preview_base(values["stable"], values.get("target"))

    def tags(*flags):
        return subprocess.check_output(
            ["git", "tag", *flags, "--list", f"v{base}-preview.*"],
            stderr=subprocess.PIPE,
        ).decode()

    version = plan_preview(
        base, values.get("releases", []), tags(), tags("--points-at", "HEAD")
    )
    if version:
        print("platforms=" + preview_platforms(values.get("platforms", "")))
        print(f"version={version}\ntag=v{version}")


def build_manifest(
    name, channel, version, tag, build, repo, published_at, assets_dir, existing=None
):
    platform(name)
    if channel not in {"stable", "preview"}:
        raise ValueError(f"Unknown channel: {channel}")
    parsed = ReleaseVersion.parse(version)
    if bool(parsed.preview) != (channel == "preview"):
        raise ValueError(f"Version {version} does not match channel {channel}")
    if tag != f"v{version}":
        raise ValueError(f"Tag {tag} does not match version {version}")
    if build <= 0:
        raise ValueError("Build number must be positive")
    if not published_at:
        raise ValueError("published_at timestamp must not be empty")
    if existing and existing.is_file():
        prev = json.loads(existing.read_bytes())
        if not isinstance(prev, dict) or not isinstance(prev.get("version"), str):
            raise ValueError("Existing manifest missing version")
        old = ReleaseVersion.parse(prev["version"])
        number = prev.get("build")
        if type(number) is not int or not 0 <= number <= MAX_U64:
            raise ValueError("Existing manifest missing build")
        if (parsed, build) < (old, number):
            raise ValueError(
                f"Refusing to downgrade {name} {channel} manifest from {old} (build {number}) to {version} (build {build})"
            )
    packages = {}
    base = f"https://github.com/{repo}/releases"
    for path in assets_dir.iterdir():
        key = PACKAGES[name].get(path.name)
        if key and path.is_file():
            with path.open("rb") as stream:
                digest = hashlib.file_digest(stream, "sha256").hexdigest()
                size = path.stat().st_size
            if not size:
                raise ValueError(f"Empty asset: {path}")
            packages[key] = {
                "name": path.name,
                "url": f"{base}/download/{tag}/{path.name}",
                "size": size,
                "sha256": digest,
            }
    if not packages:
        raise ValueError(f"No matching release assets found for {name} in {assets_dir}")
    if name in {"desktop", "android"}:
        for installer in (
            (GITHUB / f"{name}-installers").read_text(encoding="utf-8").splitlines()
        ):
            required = [installer]
            if installer.endswith(".exe"):
                required.append(installer[:-4] + ".portable.zip")
            for file in required:
                if file not in PACKAGES[name]:
                    raise ValueError(f"Unknown package {file}")
                if PACKAGES[name][file] not in packages:
                    raise ValueError(f"Missing required package {file}")
    return {
        "schema": 1,
        "platform": name,
        "channel": channel,
        "version": version,
        "tag": tag,
        "build": build,
        "published_at": published_at,
        "notes_url": f"{base}/tag/{tag}",
        "packages": packages,
    }


def write_result(text, output):
    if output is None:
        print(text)
    else:
        Path(output).write_bytes((text + "\n").encode())


def manifest(args):
    required = (
        "platform",
        "channel",
        "version",
        "tag",
        "build",
        "repo",
        "published-at",
        "assets-dir",
    )
    values = dict(options("manifest", args, (*required, "existing", "output")))
    require(values, *required)
    result = build_manifest(
        values["platform"],
        values["channel"],
        values["version"],
        values["tag"],
        unsigned(values["build"]),
        values["repo"],
        values["published-at"],
        Path(values["assets-dir"]),
        Path(values["existing"]) if "existing" in values else None,
    )
    if "output" in values:
        Path(values["output"]).parent.mkdir(parents=True, exist_ok=True)
    write_result(
        json.dumps(result, indent=2, ensure_ascii=False, sort_keys=True),
        values.get("output"),
    )


def collect_commits(base, head):
    try:
        raw = subprocess.check_output(
            [
                "git",
                "log",
                "--no-merges",
                "--name-only",
                "--format=%x1e%s%x1f",
                f"{base}..{head}",
            ],
            stderr=subprocess.PIPE,
        )
    except (OSError, subprocess.CalledProcessError):
        return []
    commits = []
    for entry in raw.decode(errors="replace").split("\x1e"):
        subject, sep, files = entry.partition("\x1f")
        if sep and subject.strip():
            commits.append(
                (subject.strip(), [p.strip() for p in files.splitlines() if p.strip()])
            )
    return commits


def buckets(paths):
    result = set()
    for path in paths:
        if path.startswith("shared/") or path == "Cargo.toml":
            return {"shared"}
        if path.startswith(
            ("apps/desktop/", "ui/gpui/", "scripts/desktop/", "vendor/gpui-component/")
        ):
            result.add("desktop")
        elif path.startswith("apps/android/") or path == "scripts/mobile/dev":
            result.add("android")
        elif path.startswith("apps/tvos/") or path == "scripts/mobile/tvos":
            result.add("apple")
        elif path.startswith(
            ("apps/mobile/", "ui/nsh/", "patches/nsh/", "assets/brand/mobile/")
        ):
            result.update(("android", "apple"))
    return result


DESKTOP_ROWS = [
    ("macos-arm64", "macOS", "Apple Silicon"),
    ("macos-x64", "macOS", "Intel"),
    ("windows-x64", "Windows", "x64"),
    ("windows-arm64", "Windows", "ARM64"),
    ("linux-x64", "Linux", "x64"),
    ("linux-arm64", "Linux", "ARM64"),
    ("arch-x64", "Arch Linux", "x64"),
]
LABELS = {
    "dmg": "下载安装包 (.dmg)",
    "exe": "独立安装包 (.exe)",
    "portable.zip": "便携版 (.zip)",
    "flatpak": "Flatpak",
    "pkg.tar.zst": "二进制包",
}


def render_release_notes(tag, repo, selected, assets_dir, commits, preview_commit=None):
    lines = []
    if preview_commit is not None:
        lines.extend([f"预览版可能存在尚未解决的问题。提交 `{preview_commit}`", ""])
    titles = {
        "shared": "通用",
        "desktop": "Desktop",
        "android": "Android / Android TV",
        "apple": "iOS / tvOS",
    }
    sections = {key: [] for key in titles}
    enabled = selected | {"shared"}
    if selected & {"ios", "tvos"}:
        enabled.add("apple")
    for subject, paths in commits:
        for key in buckets(paths) & enabled:
            sections[key].append("- " + subject)
    for key, items in sections.items():
        if items:
            lines.extend(["### " + titles[key], *items, ""])
    present = sorted(p.name for p in assets_dir.iterdir() if p.is_file())
    base = f"https://github.com/{repo}/releases/download/{tag}"
    rows = []

    def row(label, arch, links):
        if links:
            rows.append(f"| **{label}** | {arch} | {' · '.join(links)} |")

    if "desktop" in selected:
        for target, label, arch in DESKTOP_ROWS:
            links = []
            if target == "windows-x64" and preview_commit is None:
                links.append(
                    "[Microsoft Store](https://apps.microsoft.com/detail/9nwjwfppwdzq)"
                )
            prefix = f"giligili-{target}."
            for file in present:
                if file.startswith(prefix):
                    ext = file[len(prefix) :]
                    links.append(f"[{LABELS.get(ext, ext)}]({base}/{file})")
            if target == "arch-x64" and links:
                links.insert(
                    0, "[AUR](https://aur.archlinux.org/packages/giligili-bin)"
                )
            row(label, arch, links)
    if "android" in selected:
        for file, device in [
            ("giligili-android.apk", "Android 手机 / 平板"),
            ("giligili-android-tv.apk", "Android TV"),
        ]:
            if file in present:
                row(device, "ARM64", [f"[安装包 (.apk)]({base}/{file})"])
    for name, label in [("ios", "iOS"), ("tvos", "tvOS")]:
        if name in selected:
            links = []
            for ext, title in [
                ("ipa", "安装包 (.ipa)"),
                ("app.zip", "未签名应用包 (.app.zip)"),
            ]:
                file = f"giligili-{name}-arm64.{ext}"
                if file in present:
                    links.append(f"[{title}]({base}/{file})")
            row(label, "ARM64", links)
    if rows:
        lines.extend(
            [
                "### 下载安装",
                "",
                "| 平台 | 架构 | 下载 |",
                "| :--- | :--- | :--- |",
                *rows,
            ]
        )
    return "\n".join(lines).rstrip()


def release_notes(args):
    values = {}
    selected = set()
    for key, value in options(
        "release-notes",
        args,
        {
            "tag",
            "repo",
            "platforms",
            "assets-dir",
            "base",
            "head",
            "preview-commit",
            "output",
        },
    ):
        if key == "platforms":
            selected.update(platforms(value))
        elif value or key not in {"base", "preview-commit"}:
            values[key] = value
    if not selected:
        raise ValueError("Specify at least one platform")
    require(values, "tag", "repo", "assets-dir")
    commits = (
        collect_commits(values["base"], values.get("head", "HEAD"))
        if "base" in values
        else []
    )
    notes = render_release_notes(
        values["tag"],
        values["repo"],
        selected,
        Path(values["assets-dir"]),
        commits,
        values.get("preview-commit"),
    )
    write_result(notes, values.get("output"))
