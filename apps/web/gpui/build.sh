#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT_DIR="$(cd "$SCRIPT_DIR/../../.." && pwd)"
PATCHED_GPUI="$SCRIPT_DIR/target/patched-gpui"
GPUI_REV="18afa42672223319508ddae84655fbf24c0caefb"
DIST_DIR="$SCRIPT_DIR/dist"
TARGET_WASM="$SCRIPT_DIR/target/wasm32-unknown-unknown/release/giligili_gpui_web.wasm"

prepare_patched_gpui() {
  local stamp="$PATCHED_GPUI/.stamp"
  if [[ -f "$stamp" ]] && [[ "$(cat "$stamp")" == "$GPUI_REV-v5" ]]; then
    return 0
  fi

  local cargo_home="${CARGO_HOME:-$HOME/.cargo}"
  local gpui_git_dir=""
  for candidate in "$cargo_home"/git/db/gpui-* "$cargo_home"/git/checkouts/gpui-*/*; do
    if [[ -d "$candidate" ]] && git -C "$candidate" cat-file -e "${GPUI_REV}^{commit}" 2>/dev/null; then
      gpui_git_dir="$candidate"
      break
    fi
  done

  if [[ -z "$gpui_git_dir" ]]; then
    cargo fetch --manifest-path "$ROOT_DIR/Cargo.toml" --locked
    for candidate in "$cargo_home"/git/db/gpui-* "$cargo_home"/git/checkouts/gpui-*/*; do
      if [[ -d "$candidate" ]] && git -C "$candidate" cat-file -e "${GPUI_REV}^{commit}" 2>/dev/null; then
        gpui_git_dir="$candidate"
        break
      fi
    done
  fi

  if [[ -z "$gpui_git_dir" ]]; then
    echo "Unable to locate mengdehong/gpui revision $GPUI_REV in Cargo cache" >&2
    exit 1
  fi

  rm -rf "$PATCHED_GPUI"
  mkdir -p "$PATCHED_GPUI"
  git -C "$gpui_git_dir" archive "$GPUI_REV" Cargo.toml README.md crates | tar -x -C "$PATCHED_GPUI"

  python3 - "$PATCHED_GPUI" <<'PY'
import sys
from pathlib import Path

root = Path(sys.argv[1])

scroll = root / "crates/gpui/src/scroll_acceleration.rs"
text = scroll.read_text(encoding="utf-8")
scroll.write_text(text.replace("use scheduler::Instant;", "use gpui_scheduler::Instant;", 1), encoding="utf-8")

vframe = root / "crates/gpui_video_frame/src/lib.rs"
vtext = vframe.read_text(encoding="utf-8")
vtext = vtext.replace("fn fmt(&self, f: &mut std::fmt::Formatter<'_>)", "fn fmt(&self, _f: &mut std::fmt::Formatter<'_>)", 1)
vframe.write_text(vtext.replace("match self {\n", "match *self {\n", 1), encoding="utf-8")

wrenderer = root / "crates/gpui_renderer_wgpu/src/wgpu_renderer.rs"
wtext = wrenderer.read_text(encoding="utf-8")
wrenderer.write_text(
    wtext.replace(
        '        #[cfg(not(target_os = "linux"))]\n        self.resources()\n            .queue\n            .submit(std::iter::once(encoder.finish()))\n            .context("frame submission did not start")?;',
        '        #[cfg(not(target_os = "linux"))]\n        let _ = self\n            .resources()\n            .queue\n            .submit(std::iter::once(encoder.finish()));',
        1,
    ),
    encoding="utf-8",
)

for manifest in (root / "crates").rglob("Cargo.toml"):
    rel_root = Path(*([".."] * (len(manifest.parent.relative_to(root).parts)))).as_posix()
    mtext = manifest.read_text(encoding="utf-8")
    if "[package]" in mtext and 'workspace = "' not in mtext:
        mtext = mtext.replace("[package]\n", f'[package]\nworkspace = "{rel_root}"\n', 1)
        manifest.write_text(mtext, encoding="utf-8")
PY

  printf '%s' "$GPUI_REV-v5" > "$stamp"
}

cd "$SCRIPT_DIR"
prepare_patched_gpui

if [[ "${1:-}" == "--prepare-only" ]]; then
  exit 0
fi

cargo build --release --target wasm32-unknown-unknown

rm -rf "$DIST_DIR"
mkdir -p "$DIST_DIR"

wasm-bindgen \
  --target web \
  --out-dir "$DIST_DIR" \
  --out-name giligili-gpui \
  "$TARGET_WASM"

rm -f "$DIST_DIR/giligili-gpui.d.ts" "$DIST_DIR/giligili-gpui_bg.wasm.d.ts"

wasm_opt_supported() {
  command -v wasm-opt >/dev/null 2>&1 || return 1
  local ver
  ver="$(wasm-opt --version 2>/dev/null | grep -oE '[0-9]+' | head -n 1 || true)"
  [[ -n "$ver" && "$ver" -ge 120 ]]
}

if wasm_opt_supported; then
  wasm-opt -Oz \
    --enable-reference-types \
    --enable-bulk-memory \
    --enable-nontrapping-float-to-int \
    --enable-sign-ext \
    --enable-mutable-globals \
    --enable-multivalue \
    "$DIST_DIR/giligili-gpui_bg.wasm" \
    -o "$DIST_DIR/giligili-gpui_bg.wasm"
else
  python3 - "$DIST_DIR/giligili-gpui_bg.wasm" <<'PY'
import sys
from pathlib import Path

wasm_path = Path(sys.argv[1])
data = wasm_path.read_bytes()
if len(data) >= 8 and data[:4] == b"\x00asm":
    out = bytearray(data[:8])
    pos = 8
    n = len(data)
    while pos < n:
        sec_start = pos
        sec_id = data[pos]
        pos += 1
        shift = 0
        sec_len = 0
        while True:
            b = data[pos]
            pos += 1
            sec_len |= (b & 0x7F) << shift
            if (b & 0x80) == 0:
                break
            shift += 7
        sec_end = pos + sec_len
        if sec_id == 0:
            name_pos = pos
            nshift = 0
            name_len = 0
            while True:
                b = data[name_pos]
                name_pos += 1
                name_len |= (b & 0x7F) << nshift
                if (b & 0x80) == 0:
                    break
                nshift += 7
            sec_name = data[name_pos:name_pos + name_len].decode("utf-8", "replace")
            if sec_name in ("name", "producers") or sec_name.startswith(".debug"):
                pos = sec_end
                continue
        out.extend(data[sec_start:sec_end])
        pos = sec_end
    wasm_path.write_bytes(bytes(out))
PY
fi

cp "$SCRIPT_DIR/host/giligili-gpui-host.js" "$DIST_DIR/giligili-gpui-host.js"
cp "$SCRIPT_DIR/host/index.html" "$DIST_DIR/index.html"

if command -v node >/dev/null 2>&1; then
  node - "$DIST_DIR/giligili-gpui_bg.wasm" <<'JS'
const fs = require("fs");
const mod = new WebAssembly.Module(fs.readFileSync(process.argv[2]));
const stub = {};
for (const imp of WebAssembly.Module.imports(mod)) {
  stub[imp.module] = stub[imp.module] || {};
  if (imp.kind === "function") stub[imp.module][imp.name] = () => {};
  else if (imp.kind === "memory") stub[imp.module][imp.name] = new WebAssembly.Memory({ initial: 1 });
  else if (imp.kind === "table") stub[imp.module][imp.name] = new WebAssembly.Table({ initial: 1, element: "anyfunc" });
}
const inst = new WebAssembly.Instance(mod, stub);
const tbl = inst.exports.__wbindgen_externrefs;
if (tbl) {
  const off = tbl.grow(4);
  tbl.set(off, undefined);
  tbl.set(off + 1, { ok: true });
}
JS
fi

RAW_BYTES="$(wc -c < "$DIST_DIR/giligili-gpui_bg.wasm" | tr -d ' ')"
GZIP_BYTES="$(gzip -c -9 "$DIST_DIR/giligili-gpui_bg.wasm" | wc -c | tr -d ' ')"
echo "[giligili-gpui-web] raw=${RAW_BYTES} bytes, gzip=${GZIP_BYTES} bytes"
