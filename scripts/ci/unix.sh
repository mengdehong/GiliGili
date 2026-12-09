#!/usr/bin/env bash
set -euo pipefail

mode=$1
artifact=${2:-}
case $(uname -sm) in
    'Linux x86_64') target=x86_64-unknown-linux-gnu; bundle=linux ;;
    'Darwin arm64') target=aarch64-apple-darwin; bundle=macos ;;
    *) printf 'Unsupported build environment: %s\n' "$(uname -sm)" >&2; exit 2 ;;
esac

args=(--locked --profile dist --package giligili --bin giligili --target "$target")
if [[ "$mode" == check ]]; then
    exec cargo check "${args[@]}"
fi

messages=$(mktemp "$PWD/.ci-messages.XXXXXXXX")
trap 'rm -f -- "$messages"' EXIT
if ! cargo build "${args[@]}" --message-format=json-render-diagnostics > "$messages"; then
    jq -r 'select(.reason == "compiler-message") | .message.rendered // empty' "$messages" >&2
    exit 1
fi
binary=$(jq -ers 'first(.[] | select(.reason == "compiler-artifact" and .target.name == "giligili" and .executable)) | .executable' "$messages")
resources=$(jq -ers 'first(.[] | select(.reason == "compiler-artifact" and .target.name == "giligili" and .executable)).package_id as $package | first(.[] | select(.reason == "build-script-executed" and .package_id == $package)) | .out_dir' "$messages")
sh "scripts/$bundle/bundle.sh" "$binary" "$artifact" "$resources"
