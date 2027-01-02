#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT_DIR="$(cd "$SCRIPT_DIR/../.." && pwd)"
APP_DIR="$ROOT_DIR/apps/web/nsh"

SKIP_WASM=0
BUILT_WASM=0
CHECK_ONLY=0
REQUIRE_WASM_BUILD=0

usage() {
  cat <<'EOF'
Usage: scripts/web/check-nsh.sh [options]

Options:
  --skip-wasm           Skip Wasm32 check/build step
  --use-built-wasm      Test with an existing WebAssembly bundle embedded in the server
  --check-only          Run cargo check --target wasm32-unknown-unknown instead of build.sh
  --require-wasm-build  Fail if wasm-bindgen, wasm-opt >= 120, or pinned NSH runtime is missing
  -h, --help            Show this help
EOF
}

while (($# > 0)); do
  case "$1" in
    --skip-wasm)
      SKIP_WASM=1
      shift
      ;;
    --use-built-wasm)
      SKIP_WASM=1
      BUILT_WASM=1
      shift
      ;;
    --check-only)
      CHECK_ONLY=1
      shift
      ;;
    --require-wasm-build)
      REQUIRE_WASM_BUILD=1
      shift
      ;;
    -h|--help)
      usage
      exit 0
      ;;
    *)
      echo "Unknown option: $1" >&2
      usage >&2
      exit 1
      ;;
  esac
done

if ! command -v node >/dev/null 2>&1; then
  echo "[check-nsh] Missing node (>= 22 required)" >&2
  exit 1
fi
NODE_MAJOR="$(node -p 'process.versions.node.split(".")[0]' 2>/dev/null || echo 0)"
if ! [[ "$NODE_MAJOR" =~ ^[0-9]+$ ]] || (( NODE_MAJOR < 22 )); then
  echo "[check-nsh] Node.js >= 22 is required (found $(node -v 2>/dev/null || echo unknown))" >&2
  exit 1
fi

echo "[check-nsh] 0/4 Running architecture, web formatting, and clippy checks..."
"$ROOT_DIR/scripts/ci" arch
"$ROOT_DIR/scripts/ci" web fmt
"$ROOT_DIR/scripts/ci" web clippy

echo "[check-nsh] 1/4 Running host unit tests..."
cargo test --manifest-path "$APP_DIR/Cargo.toml"

if (( SKIP_WASM == 0 )); then
  if (( CHECK_ONLY == 0 && REQUIRE_WASM_BUILD == 0 )) && ! bash "$APP_DIR/build.sh" --check-tools; then
    echo "[check-nsh] Full Wasm toolchain unavailable; falling back to wasm32 cargo check..."
    CHECK_ONLY=1
  fi
  if (( CHECK_ONLY == 1 )); then
    echo "[check-nsh] 2/4 Running wasm32 cargo check..."
    RUSTFLAGS="${RUSTFLAGS:+$RUSTFLAGS }--cfg getrandom_backend=\"custom\"" \
      cargo check --manifest-path "$APP_DIR/Cargo.toml" --target wasm32-unknown-unknown
  else
    echo "[check-nsh] 2/4 Building NSH WebAssembly bundle via apps/web/nsh/build.sh..."
    bash "$APP_DIR/build.sh"
    BUILT_WASM=1
  fi
elif (( BUILT_WASM )); then
  echo "[check-nsh] 2/4 Using existing WebAssembly bundle."
  test -s "$APP_DIR/dist/giligili-nsh.wasm"
else
  echo "[check-nsh] 2/4 Skipping Wasm32 check/build (--skip-wasm)."
fi

echo "[check-nsh] 3/4 Running Rust server tests..."
SERVER_ARGS=(--locked --manifest-path "$APP_DIR/../server/Cargo.toml")
if (( BUILT_WASM )); then
  SERVER_ARGS+=(--features embedded)
fi
cargo test "${SERVER_ARGS[@]}"
echo "[check-nsh] 4/4 Running browser media module tests..."
node --test "$APP_DIR/web/media-modules.test.mjs"

echo "[check-nsh] All checks passed."
