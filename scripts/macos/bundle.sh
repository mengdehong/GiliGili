#!/bin/sh
set -eu

if [ "$#" -ne 2 ]; then
    printf 'Usage: %s <giligili executable> <GiliGili.app path>\n' "$0" >&2
    exit 2
fi

script_dir=$(CDPATH='' cd -- "$(dirname -- "$0")" && pwd)
contents="$2/Contents"
mkdir -p "$contents/MacOS"
install -m 755 "$1" "$contents/MacOS/giligili"
cp "$script_dir/Info.plist" "$contents/Info.plist"
codesign --force --sign - "$2"
