#!/usr/bin/env python3
import argparse
import gzip
import hashlib
import io
import json
import shutil
import subprocess
import tarfile
from datetime import datetime, timezone
from pathlib import Path

COMPRESSIBLE_SUFFIXES = {
    ".css",
    ".html",
    ".js",
    ".json",
    ".mjs",
    ".svg",
    ".txt",
    ".xml",
}
SKIP_PREFIXES = ("demo/", "demo-media/")
MIN_COMPRESS_BYTES = 256


def compress_zstd(data: bytes) -> bytes | None:
    if shutil.which("zstd") is None:
        return None
    result = subprocess.run(
        ["zstd", "-19", "-q", "--stdout"],
        input=data,
        capture_output=True,
        check=True,
    )
    return result.stdout


def add_bytes(archive: tarfile.TarFile, arcname: str, data: bytes, mode: int = 0o644) -> None:
    info = tarfile.TarInfo(name=arcname)
    info.size = len(data)
    info.mode = mode
    info.mtime = 0
    info.uid = 0
    info.gid = 0
    info.uname = ""
    info.gname = ""
    archive.addfile(info, io.BytesIO(data))


def collect_entries(dist_template: Path, release_py: Path) -> list[tuple[str, bytes]]:
    index_html = dist_template / "index.html"
    demo_host = dist_template / "demo-host.html"
    if not index_html.is_file():
        raise SystemExit(f"Missing publish template: {index_html}")
    if not demo_host.is_file():
        raise SystemExit(f"Missing demo host page: {demo_host}")
    if not release_py.is_file():
        raise SystemExit(f"Missing release publisher script: {release_py}")

    template_text = index_html.read_text(encoding="utf-8")
    if "@VERSION@" not in template_text or "@SOURCES@" not in template_text:
        raise SystemExit("Template index.html is missing publish placeholders")

    entries: list[tuple[str, bytes]] = [
        ("template/index.html", index_html.read_bytes()),
        ("template/release.py", release_py.read_bytes()),
    ]

    files = sorted(
        p for p in dist_template.rglob("*") if p.is_file() and not p.name.startswith(".")
    )
    for path in files:
        rel = path.relative_to(dist_template).as_posix()
        if rel == "index.html" or rel.startswith(SKIP_PREFIXES):
            continue
        data = path.read_bytes()
        entries.append((f"site/{rel}", data))
        if path.suffix.lower() in COMPRESSIBLE_SUFFIXES and len(data) >= MIN_COMPRESS_BYTES:
            gz_data = gzip.compress(data, compresslevel=9, mtime=0)
            if len(gz_data) < len(data):
                entries.append((f"site/{rel}.gz", gz_data))
            zst_data = compress_zstd(data)
            if zst_data is not None and len(zst_data) < len(data):
                entries.append((f"site/{rel}.zst", zst_data))

    entries.sort(key=lambda item: item[0])
    return entries


def build_bundle(
    dist_template: Path,
    release_py: Path,
    out_dir: Path,
    commit: str,
    public_origin: str,
    bundle_prefix: str,
) -> dict:
    entries = collect_entries(dist_template, release_py)

    content_hash = hashlib.sha256()
    for name, data in entries:
        content_hash.update(name.encode("utf-8"))
        content_hash.update(b"\0")
        content_hash.update(hashlib.sha256(data).digest())

    short_commit = "".join(ch for ch in commit.lower() if ch in "0123456789abcdef")[:12] or "local"
    bundle_name = f"site-{short_commit}-{content_hash.hexdigest()[:12]}.tar.gz"
    out_dir.mkdir(parents=True, exist_ok=True)
    bundle_path = out_dir / bundle_name

    raw_tar = io.BytesIO()
    with tarfile.open(fileobj=raw_tar, mode="w") as archive:
        for name, data in entries:
            add_bytes(archive, name, data)

    gz_bytes = gzip.compress(raw_tar.getvalue(), compresslevel=9, mtime=0)
    bundle_path.write_bytes(gz_bytes)

    bundle_sha256 = hashlib.sha256(gz_bytes).hexdigest()
    origin = public_origin.rstrip("/")
    prefix = bundle_prefix.strip("/")
    manifest = {
        "schema": 1,
        "commit": commit,
        "generatedAt": datetime.now(timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ"),
        "bundle": bundle_name,
        "url": f"{origin}/{prefix}/{bundle_name}",
        "sha256": bundle_sha256,
        "size": len(gz_bytes),
    }
    (out_dir / "latest.json").write_text(json.dumps(manifest, indent=2) + "\n", encoding="utf-8")
    return manifest


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--dist-template", required=True, type=Path)
    parser.add_argument("--release-py", required=True, type=Path)
    parser.add_argument("--out-dir", required=True, type=Path)
    parser.add_argument("--commit", required=True)
    parser.add_argument("--public-origin", required=True)
    parser.add_argument("--bundle-prefix", default="website/site/bundles")
    args = parser.parse_args()

    manifest = build_bundle(
        dist_template=args.dist_template,
        release_py=args.release_py,
        out_dir=args.out_dir,
        commit=args.commit,
        public_origin=args.public_origin,
        bundle_prefix=args.bundle_prefix,
    )
    print(json.dumps(manifest))


if __name__ == "__main__":
    main()
