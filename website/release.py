import json
import re
import sys
from datetime import datetime
from http.client import HTTPException
from pathlib import Path
from urllib.request import Request, urlopen
from zoneinfo import ZoneInfo

MIRRORS = [
    ("直连", "https://orange.giligili.wenmou.top:8443"),
    ("Cloudflare", "https://giligili.wenmou.ccwu.cc"),
]


def write_changed(path, content):
    if path.exists() and path.read_text() == content:
        return
    path.parent.mkdir(parents=True, exist_ok=True)
    staged = path.with_name("." + path.name + ".next")
    staged.write_text(content)
    staged.replace(path)


def desktop_release(required):
    api = "https://api.github.com/repos/mengdehong/GiliGili/releases"
    with urlopen(f"{api}/latest", timeout=20) as response:
        latest_release = json.load(response)
    if required.issubset(asset["name"] for asset in latest_release["assets"]):
        return latest_release

    with urlopen(f"{api}?per_page=100", timeout=20) as response:
        releases = json.load(response)
    for release in releases:
        if release["draft"] or release["prerelease"]:
            continue
        if required.issubset(asset["name"] for asset in release["assets"]):
            return release
    raise ValueError("No stable desktop release found")


def resolve_release(template):
    packages = set(re.findall(r"@SIZE:([\w.-]+)@", template))
    optional = set(re.findall(r"@OPTIONAL:([\w.-]+)@", template))
    required = packages - optional
    if not required or "@VERSION@" not in template or "@SOURCES@" not in template:
        raise ValueError("Expected the Astro release template")
    release = desktop_release(required)
    version = release["tag_name"]
    if not re.fullmatch(r"v[0-9][0-9A-Za-z.+-]*", version):
        raise ValueError(f"Unexpected release tag: {version}")

    assets = {asset["name"]: asset for asset in release["assets"]}
    names = sorted(packages.intersection(assets))
    resolved = {}
    for name in names:
        asset = assets[name]
        digest = re.fullmatch(r"sha256:([0-9a-f]{64})", asset["digest"] or "")
        if not digest or not 0 < asset["size"] <= 1024**3:
            raise ValueError(f"Incomplete release asset: {name}")
        if asset.get("state") not in (None, "uploaded"):
            raise ValueError(f"Incomplete release asset: {name}")
        resolved[name] = (asset["size"], digest[1])
    return version, resolved, release["published_at"]


def latest(template_path=None):
    path = Path(template_path) if template_path is not None else Path(__file__).with_name("index.html")
    template = path.read_text()
    if "@SIZE:" in template and "@VERSION@" in template:
        version, packages, published = resolve_release(template)
        return template, version, packages, published
    required = set(re.findall(r'data-asset="([\w.-]+)"', template))
    if not required:
        raise ValueError("Missing download links")
    release = desktop_release(required)
    version = release["tag_name"]
    if not re.fullmatch(r"v[0-9][0-9A-Za-z.+-]*", version):
        raise ValueError(f"Unexpected release tag: {version}")
    assets = {asset["name"]: asset for asset in release["assets"]}
    packages = {}
    for name in sorted(required):
        asset = assets[name]
        digest = re.fullmatch(r"sha256:([0-9a-f]{64})", asset["digest"] or "")
        if not digest or not 0 < asset["size"] <= 1024**3:
            raise ValueError(f"Incomplete release asset: {name}")
        if asset.get("state") not in (None, "uploaded"):
            raise ValueError(f"Incomplete release asset: {name}")
        packages[name] = (asset["size"], digest[1])
    return template, version, packages, release["published_at"]


def ready(mirror, packages):
    for name, (size, _) in packages.items():
        request = Request(f"{mirror}/{name}", headers={
            "User-Agent": "GiliGili-Release-Publisher/1.0",
            "Range": "bytes=0-0", "Referer": "https://giligili.wenmou.top/",
        })
        with urlopen(request, timeout=8) as response:
            if response.status == 206:
                valid = response.headers.get("Content-Range") == f"bytes 0-0/{size}"
            else:
                valid = response.status == 200 and response.headers.get("Content-Length") == str(size)
            if not valid or not response.read(1):
                return False
    return True


def publish(site, template):
    version, packages, published = resolve_release(template)
    sources = []
    for label, origin in MIRRORS:
        base = f"{origin}/releases/{version}"
        try:
            if ready(base, packages):
                sources.append((label, base))
        except (OSError, HTTPException) as error:
            print(f"Mirror unavailable: {base} ({type(error).__name__})", file=sys.stderr)
    if not sources:
        raise ValueError(f"Mirror is not ready for {version}")

    sources.append(("GitHub Releases", f"https://github.com/mengdehong/GiliGili/releases/download/{version}"))
    buttons = "".join(
        f'<button data-source="{base}/" aria-pressed="{str(index == 0).lower()}">{label}</button>'
        for index, (label, base) in enumerate(sources)
    )
    mirror = sources[0][1]

    template = re.sub(
        r"@OPTIONAL:([\w.-]+)@(.*?)@END@",
        lambda match: match[2] if match[1] in packages else "",
        template,
        flags=re.DOTALL,
    )
    date = datetime.fromisoformat(published).astimezone(ZoneInfo("Asia/Shanghai")).date()
    html = (
        template.replace("@VERSION@", version)
        .replace("@DATE@", str(date))
        .replace("@MIRROR@", mirror)
        .replace("@SOURCES@", buttons)
    )
    checksums = []
    for name, (size, digest) in packages.items():
        html = html.replace(f"@SIZE:{name}@", f"{size / (1024 * 1024):.1f}")
        checksums.append(f"{digest}  {name}\n")

    manifest = site / "releases" / version / "SHA256SUMS"
    index = site / "index.html"
    sums = "".join(checksums)
    if index.exists() and index.read_text() == html and manifest.exists() and manifest.read_text() == sums:
        return

    write_changed(manifest, sums)
    write_changed(index, html)


if __name__ == "__main__":
    publish(Path(sys.argv[1]), Path(__file__).with_name("index.html").read_text())
