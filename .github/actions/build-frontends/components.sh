set -euo pipefail

cache=target/components
if [[ $RUNNER_ENVIRONMENT == self-hosted ]]; then
  targets="${CARGO_TARGET_DIR:-$(dirname "$RUNNER_TEMP")/giligili-ci-cache}/frontends/$RUST_TARGET"
  cache="$targets/components"
fi

valid_package() {
  local dir=$1 name=$2 key=$3 saved pin digest
  [[ -s "$dir/$name" && -s "$dir/pin" ]] || return 1
  read -r saved pin < "$dir/pin" || return 1
  [[ $saved == "$key" && $pin == "$name:"* ]] || return 1
  [[ ${pin#*:} =~ ^[A-Za-z0-9+/]{43}=:[0-9a-f]{64}:([0-9]+):[0-9a-f]{64}$ ]] || return 1
  [[ $(wc -c < "$dir/$name") -eq ${BASH_REMATCH[1]} ]] || return 1
  if [[ $RUNNER_OS == macOS ]]; then
    digest=$(shasum -a 256 "$dir/$name") || return 1
  else
    digest=$(sha256sum "$dir/$name") || return 1
  fi
  [[ ${digest%% *} == "${pin##*:}" ]]
}

if [[ $1 == restore ]]; then
  for mode in tui web; do
    key=$TUI_KEY
    if [[ $mode == web ]]; then key=$WEB_KEY; fi
    hit=false
    if valid_package "$cache/$mode" "${ARTIFACT_NAME%.*}-$mode.ggf" "$key"; then
      hit=true
    fi
    echo "$mode=$hit" >> "$GITHUB_OUTPUT"
  done
  exit 0
fi

build() {
  local mode=$1 jobs=$2 workspace=$3 started=$SECONDS
  shift 3
  local target="$workspace/target"
  if [[ $RUNNER_ENVIRONMENT == self-hosted ]]; then target="$targets/$mode"; fi
  echo "Building $mode (jobs=$jobs)"
  cargo build --locked --release --target "$RUST_TARGET" --target-dir "$target" --jobs "$jobs" \
    --manifest-path "$workspace/Cargo.toml" "$@" --message-format=json-render-diagnostics > "$RUNNER_TEMP/$mode.json" || return $?
  echo "Built $mode in $((SECONDS - started))s"
}

if [[ $REUSE_TUI != true && $REUSE_WEB != true ]] && (( CARGO_BUILD_JOBS > 1 )); then
  build tui "$((CARGO_BUILD_JOBS - 1))" apps/tui &
  tui_pid=$!
  status=0
  build web 1 apps/web/server --features embedded || status=$?
  wait "$tui_pid" || status=$?
  (( status == 0 )) || exit "$status"
else
  if [[ $REUSE_TUI != true ]]; then build tui "$CARGO_BUILD_JOBS" apps/tui; fi
  if [[ $REUSE_WEB != true ]]; then build web "$CARGO_BUILD_JOBS" apps/web/server --features embedded; fi
fi

mkdir -p dist
package() {
  local mode=$1 upper=$2 key=$3 reuse=$4 binary pin
  local name="${ARTIFACT_NAME%.*}-$mode.ggf" dir="$cache/$mode"
  if [[ $reuse == true ]]; then
    echo "Reusing $name"
    read -r _ pin < "$dir/pin"
  else
    binary=$(jq -ers --arg bin "giligili-$mode" 'first(.[] | select(.reason == "compiler-artifact" and .target.name == $bin and .executable) | .executable)' \
      "$RUNNER_TEMP/$mode.json" | tr -d '\r')
    if [[ $RUNNER_OS == macOS ]]; then
      codesign --force --sign - "$binary"
      codesign --verify --strict "$binary"
    fi
    mkdir -p "$dir"
    local packaging=(scripts/packaging)
    if [[ $RUNNER_OS == Windows ]]; then packaging=(python -B -m tools.packaging); fi
    pin=$("${packaging[@]}" pack-frontend "$binary" "$dir/$name" | tr -d '\r')
    echo "$key $pin" > "$dir/pin"
    valid_package "$dir" "$name" "$key"
  fi
  cp "$dir/$name" "dist/$name"
  echo "$mode=$pin" >> "$GITHUB_OUTPUT"
  echo "GILIGILI_${upper}_COMPONENT=$pin" >> "$GITHUB_ENV"
  echo "${upper}_PACKAGE=$name" >> "$GITHUB_ENV"
}

package tui TUI "$TUI_KEY" "$REUSE_TUI"
package web WEB "$WEB_KEY" "$REUSE_WEB"
