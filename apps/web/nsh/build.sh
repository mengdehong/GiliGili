#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT_DIR="$(cd "$SCRIPT_DIR/../../.." && pwd)"
DIST_DIR="$SCRIPT_DIR/dist"
NSH_WEB_DIR="$ROOT_DIR/outputs/mobile/build/sources/nsh-runtime/crates/nsh-platform-web/web"

if [[ ! -f "$NSH_WEB_DIR/nsh.js" ]]; then
  echo "Missing nsh.js at $NSH_WEB_DIR/nsh.js" >&2
  exit 1
fi

if ! command -v wasm-bindgen >/dev/null 2>&1; then
  echo "Missing wasm-bindgen CLI in PATH" >&2
  exit 1
fi

export RUSTFLAGS="${RUSTFLAGS:+$RUSTFLAGS }-C link-arg=-zstack-size=8388608 --cfg getrandom_backend=\"custom\""

cargo build \
  --manifest-path "$SCRIPT_DIR/Cargo.toml" \
  --target wasm32-unknown-unknown \
  --release

TARGET_DIR="$(
  python3 -c 'import json, subprocess, sys
meta = json.loads(subprocess.check_output(["cargo", "metadata", "--manifest-path", sys.argv[1], "--format-version", "1", "--no-deps"]))
print(meta["target_directory"])' "$SCRIPT_DIR/Cargo.toml"
)"

RAW_WASM="$TARGET_DIR/wasm32-unknown-unknown/release/giligili_nsh.wasm"
if [[ ! -f "$RAW_WASM" ]]; then
  echo "Expected compiled Wasm binary at $RAW_WASM" >&2
  exit 1
fi

TMP_BG="$(mktemp -d)"
cleanup() {
  rm -rf "$TMP_BG"
}
trap cleanup EXIT

wasm-bindgen \
  --target web \
  --no-typescript \
  --omit-default-module-path \
  --out-dir "$TMP_BG" \
  --out-name giligili-nsh \
  "$RAW_WASM"

rm -rf "$DIST_DIR"
mkdir -p "$DIST_DIR"

python3 - "$TMP_BG/giligili-nsh.js" "$DIST_DIR/nsh-bindgen.js" <<'PY'
import pathlib
import re
import sys

src = pathlib.Path(sys.argv[1]).read_text(encoding="utf-8")
if "function __wbg_get_imports(" not in src or "function __wbg_finalize_init(" not in src:
    raise SystemExit("Unexpected wasm-bindgen glue structure")

host_block = """const __giligiliTextDecoder = new TextDecoder();
const __giligiliTextEncoder = new TextEncoder();
let __giligiliLastReply = new Uint8Array(0);

function __giligiliEncodeReply(obj) {
    __giligiliLastReply = __giligiliTextEncoder.encode(JSON.stringify(obj));
    return __giligiliLastReply.byteLength;
}

const __giligiliHost = {
    giligili_bili_request(ptr, len) {
        try {
            if (!wasm || !wasm.memory) {
                return __giligiliEncodeReply({ ok: false, status: 0, body: "", error: "Wasm memory unavailable" });
            }
            const reqJson = __giligiliTextDecoder.decode(new Uint8Array(wasm.memory.buffer, ptr, len));
            const req = JSON.parse(reqJson);
            const base = String(req.apiBase || "/bili-api").replace(/\\/+$/, "");
            const xhr = new XMLHttpRequest();
            xhr.open("POST", `${base}/proxy`, false);
            xhr.setRequestHeader("Content-Type", "application/json");
            xhr.send(reqJson);
            if (xhr.status >= 200 && xhr.status < 300 && xhr.responseText) {
                __giligiliLastReply = __giligiliTextEncoder.encode(xhr.responseText);
                return __giligiliLastReply.byteLength;
            }
            return __giligiliEncodeReply({
                ok: false,
                status: xhr.status || 0,
                body: xhr.responseText || "",
                error: `Proxy HTTP ${xhr.status || 0}`,
            });
        } catch (err) {
            return __giligiliEncodeReply({
                ok: false,
                status: 0,
                body: "",
                error: String(err && err.message ? err.message : err),
            });
        }
    },
    giligili_bili_read(outPtr, outLen) {
        if (!wasm || !wasm.memory || outLen <= 0) return;
        const dest = new Uint8Array(wasm.memory.buffer, outPtr, outLen);
        dest.set(__giligiliLastReply.subarray(0, Math.min(outLen, __giligiliLastReply.byteLength)));
    },
};
"""

out_lines = [host_block]
pattern = re.compile(r'^import\s+\*\s+as\s+([A-Za-z0-9_$]+)\s+from\s+["\']([^"\']+)["\']\s*;?\s*$')
for line in src.splitlines():
    m = pattern.match(line.strip())
    if m and not m.group(2).startswith((".", "/")):
        binding, mod_name = m.group(1), m.group(2)
        if mod_name == "giligili_host":
            out_lines.append(f"const {binding} = __giligiliHost;")
        else:
            out_lines.append(f"const {binding} = {{}};")
    else:
        out_lines.append(line)

out_lines.append("export { __wbg_get_imports as __nsh_imports, __wbg_finalize_init as __nsh_finalize };")
pathlib.Path(sys.argv[2]).write_text("\n".join(out_lines) + "\n", encoding="utf-8")
PY

if [[ -d "$TMP_BG/snippets" ]]; then
  cp -a "$TMP_BG/snippets" "$DIST_DIR/snippets"
fi

wasm_opt_supported() {
  command -v wasm-opt >/dev/null 2>&1 || return 1
  local ver
  ver="$(wasm-opt --version 2>/dev/null | grep -oE '[0-9]+' | head -n 1 || true)"
  [[ -n "$ver" && "$ver" -ge 120 ]]
}

BG_WASM="$TMP_BG/giligili-nsh_bg.wasm"
if wasm_opt_supported; then
  wasm-opt -Oz \
    --enable-reference-types \
    --enable-bulk-memory \
    --enable-nontrapping-float-to-int \
    --enable-sign-ext \
    --enable-mutable-globals \
    --enable-multivalue \
    "$BG_WASM" \
    -o "$DIST_DIR/giligili-nsh.wasm"
else
  python3 - "$BG_WASM" "$DIST_DIR/giligili-nsh.wasm" <<'PY'
import pathlib
import sys

data = pathlib.Path(sys.argv[1]).read_bytes()
if data[:8] != b"\x00asm\x01\x00\x00\x00":
    raise SystemExit("Invalid Wasm header")

def read_leb_u32(buf, pos):
    result = 0
    shift = 0
    while True:
        byte = buf[pos]
        pos += 1
        result |= (byte & 0x7F) << shift
        if (byte & 0x80) == 0:
            return result, pos
        shift += 7

out = bytearray(data[:8])
pos = 8
n = len(data)
while pos < n:
    sec_start = pos
    sec_id = data[pos]
    pos += 1
    sec_len, payload_start = read_leb_u32(data, pos)
    sec_end = payload_start + sec_len
    if sec_id == 0:
        name_len, name_start = read_leb_u32(data, payload_start)
        sec_name = data[name_start:name_start + name_len].decode("utf-8", errors="replace")
        if sec_name in ("name", "producers") or sec_name.startswith(".debug"):
            pos = sec_end
            continue
    out.extend(data[sec_start:sec_end])
    pos = sec_end

pathlib.Path(sys.argv[2]).write_bytes(bytes(out))
PY
fi

cp "$NSH_WEB_DIR/nsh.js" "$DIST_DIR/nsh.js"
cp "$SCRIPT_DIR/web/giligili-nsh-host.js" "$DIST_DIR/giligili-nsh-host.js"
cp "$SCRIPT_DIR/web/index.html" "$DIST_DIR/index.html"
chmod 0644 "$DIST_DIR/giligili-nsh.wasm" "$DIST_DIR/nsh.js" "$DIST_DIR/nsh-bindgen.js" "$DIST_DIR/giligili-nsh-host.js" "$DIST_DIR/index.html"

if command -v node >/dev/null 2>&1; then
  node - "$DIST_DIR/giligili-nsh.wasm" <<'JS'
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

for file in giligili-nsh.wasm nsh.js nsh-bindgen.js giligili-nsh-host.js index.html; do
  raw_bytes="$(wc -c < "$DIST_DIR/$file" | tr -d ' ')"
  gz_bytes="$(gzip -c "$DIST_DIR/$file" | wc -c | tr -d ' ')"
  printf "[nsh-web] %-22s raw=%10s B   gzip=%10s B\n" "$file" "$raw_bytes" "$gz_bytes"
done
