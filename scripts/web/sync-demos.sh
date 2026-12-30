#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
OUT_BASE="$ROOT_DIR/website/public/demo"
MEDIA_BASE="/demo-media"
EXISTING_MANIFEST=""

SKIP_BUILD=0
STRICT=0
HASHED=0
TARGETS=()

while (($# > 0)); do
  case "$1" in
    --)
      shift
      ;;
    --skip-build)
      SKIP_BUILD=1
      shift
      ;;
    --strict)
      STRICT=1
      shift
      ;;
    --hashed)
      HASHED=1
      shift
      ;;
    --out)
      if (($# < 2)); then
        echo "Missing directory after --out" >&2
        exit 1
      fi
      OUT_BASE="$2"
      shift 2
      ;;
    --media-base)
      if (($# < 2)); then
        echo "Missing value after --media-base" >&2
        exit 1
      fi
      MEDIA_BASE="$2"
      shift 2
      ;;
    --existing-manifest)
      if (($# < 2)); then
        echo "Missing file after --existing-manifest" >&2
        exit 1
      fi
      EXISTING_MANIFEST="$2"
      shift 2
      ;;
    --only)
      if (($# < 2)); then
        echo "Missing target after --only (expected nsh or gpui)" >&2
        exit 1
      fi
      TARGETS+=("$2")
      shift 2
      ;;
    nsh|gpui)
      TARGETS+=("$1")
      shift
      ;;
    *)
      echo "Unknown option: $1" >&2
      exit 1
      ;;
  esac
done

if ((${#TARGETS[@]} == 0)); then
  TARGETS=(nsh gpui)
fi

mkdir -p "$OUT_BASE"

should_sync() {
  local needle="$1"
  local item
  for item in "${TARGETS[@]}"; do
    if [[ "$item" == "$needle" ]]; then
      return 0
    fi
  done
  return 1
}

compute_dir_hash() {
  python3 - "$1" <<'PY'
import hashlib
import sys
from pathlib import Path

target_dir = Path(sys.argv[1])
files = sorted(
    p for p in target_dir.rglob("*") if p.is_file() and not p.name.startswith(".")
)
hasher = hashlib.sha256()
for file_path in files:
    rel = file_path.relative_to(target_dir).as_posix()
    hasher.update(rel.encode("utf-8"))
    hasher.update(b"\0")
    hasher.update(hashlib.sha256(file_path.read_bytes()).digest())
print(hasher.hexdigest()[:12])
PY
}

SYNCED_TARGETS=()

sync_target() {
  local target="$1"
  local src_dir="$ROOT_DIR/apps/web/$target"
  local build_script="$src_dir/build.sh"
  local dist_dir="$src_dir/dist"
  local dest_dir="$OUT_BASE/$target"

  if ! should_sync "$target"; then
    return 0
  fi

  if ((SKIP_BUILD == 0)) && [[ -f "$build_script" ]]; then
    echo "[sync-demos] Building $target via apps/web/$target/build.sh ..."
    (cd "$src_dir" && bash "$build_script")
  fi

  if [[ -d "$dist_dir" ]] && [[ -n "$(ls -A "$dist_dir" 2>/dev/null || true)" ]]; then
    rm -rf "$dest_dir"
    if ((HASHED == 1)); then
      local digest
      digest="$(compute_dir_hash "$dist_dir")"
      mkdir -p "$dest_dir/$digest"
      cp -a "$dist_dir"/. "$dest_dir/$digest"/
      echo "[sync-demos] Synced apps/web/$target/dist -> $dest_dir/$digest"
    else
      mkdir -p "$dest_dir"
      cp -a "$dist_dir"/. "$dest_dir"/
      echo "[sync-demos] Synced apps/web/$target/dist -> $dest_dir"
    fi
    SYNCED_TARGETS+=("$target")
  else
    if ((STRICT == 1)); then
      echo "[sync-demos] Error: missing dist artifacts for $target at $dist_dir" >&2
      exit 1
    fi
    echo "[sync-demos] Skipping $target (no dist artifacts at apps/web/$target/dist yet)"
  fi
}

sync_target nsh
sync_target gpui

SYNCED_CSV="$(IFS=,; echo "${SYNCED_TARGETS[*]}")"

python3 - "$OUT_BASE" "$HASHED" "$MEDIA_BASE" "$EXISTING_MANIFEST" "$SYNCED_CSV" <<'PY'
import hashlib
import json
import sys
from datetime import datetime, timezone
from pathlib import Path

out_base = Path(sys.argv[1])
hashed = sys.argv[2] == "1"
media_base = sys.argv[3]
existing_manifest_path = Path(sys.argv[4]) if sys.argv[4] else None
synced_targets = {item for item in sys.argv[5].split(",") if item}

candidates = {
    "nsh": [
        "giligili-nsh-host.js",
        "host.js",
        "index.js",
        "nsh.js",
    ],
    "gpui": [
        "giligili-gpui-host.js",
        "host.js",
        "index.js",
        "giligili-gpui.js",
    ],
}

existing_targets = {}
if existing_manifest_path and existing_manifest_path.is_file():
    try:
        loaded = json.loads(existing_manifest_path.read_text(encoding="utf-8"))
        if isinstance(loaded.get("targets"), dict):
            existing_targets = loaded["targets"]
    except (OSError, ValueError):
        existing_targets = {}

targets = {}

for name, preferred in candidates.items():
    if existing_targets and name not in synced_targets and name in existing_targets:
        targets[name] = existing_targets[name]
        continue

    target_root = out_base / name
    if not target_root.is_dir():
        targets[name] = {
            "available": False,
            "hash": None,
            "entry": None,
            "wasmBytes": 0,
            "totalBytes": 0,
            "files": [],
        }
        continue

    subdir_name = None
    scan_dir = target_root
    if hashed:
        subdirs = sorted(p for p in target_root.iterdir() if p.is_dir() and not p.name.startswith("."))
        if subdirs:
            scan_dir = subdirs[0]
            subdir_name = scan_dir.name

    files = sorted(
        p for p in scan_dir.rglob("*") if p.is_file() and not p.name.startswith(".")
    )
    if not files:
        targets[name] = {
            "available": False,
            "hash": None,
            "entry": None,
            "wasmBytes": 0,
            "totalBytes": 0,
            "files": [],
        }
        continue

    hasher = hashlib.sha256()
    rel_files = []
    wasm_bytes = 0
    total_bytes = 0
    for file_path in files:
        rel = file_path.relative_to(scan_dir).as_posix()
        data = file_path.read_bytes()
        size = len(data)
        total_bytes += size
        if rel.endswith(".wasm"):
            wasm_bytes += size
        hasher.update(rel.encode("utf-8"))
        hasher.update(b"\0")
        hasher.update(hashlib.sha256(data).digest())
        rel_files.append(rel)

    digest = subdir_name or hasher.hexdigest()[:12]
    entry_rel = next((item for item in preferred if item in rel_files), None)
    if entry_rel is None:
        js_files = [f for f in rel_files if f.endswith(".js") or f.endswith(".mjs")]
        entry_rel = js_files[0] if js_files else None

    if entry_rel is None:
        entry_url = None
    elif hashed:
        entry_url = f"/demo/{name}/{digest}/{entry_rel}"
    else:
        entry_url = f"/demo/{name}/{entry_rel}"

    targets[name] = {
        "available": entry_url is not None,
        "hash": digest,
        "entry": entry_url,
        "wasmBytes": wasm_bytes,
        "totalBytes": total_bytes,
        "files": rel_files,
    }

manifest = {
    "generatedAt": datetime.now(timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ"),
    "mediaBaseUrl": media_base,
    "targets": targets,
}

manifest_path = out_base / "manifest.json"
manifest_path.write_text(json.dumps(manifest, indent=2) + "\n", encoding="utf-8")
print(f"[sync-demos] Wrote {manifest_path}")
PY
