#!/bin/sh
set -eu

if [ "$#" -ne 1 ]; then
    printf 'Usage: %s <build directory>\n' "$0" >&2
    exit 2
fi

script_dir=$(CDPATH='' cd -- "$(dirname -- "$0")" && pwd)
revision=b0841e8c4d156b8403dc1876c4cbd9011eb583f3
mkdir -p "$1"
build_dir=$(CDPATH='' cd -- "$1" && pwd)
source_dir="$build_dir/source"
if [ -e "$source_dir" ] || [ -e "$build_dir/build" ]; then
    printf 'Use a fresh libmpv build directory.\n' >&2
    exit 2
fi

origin=https://github.com/mpv-player/mpv.git
if [ -n "${GILIGILI_MPV_SOURCE:-}" ]; then
    origin=$GILIGILI_MPV_SOURCE
fi
git init -q "$source_dir"
git -C "$source_dir" fetch -q --depth 1 "$origin" "$revision"
git -C "$source_dir" checkout -q --detach "$revision"
git -C "$source_dir" apply "$script_dir/libmpv-videotoolbox.patch"

export SOURCE_DATE_EPOCH
SOURCE_DATE_EPOCH=$(git -C "$source_dir" show -s --format=%ct "$revision")
meson() {
    uvx --from meson==1.11.0 --with ninja==1.13.0 meson "$@"
}
meson setup "$build_dir/build" "$source_dir" \
    --buildtype=release -Dlibmpv=true -Dcplayer=false -Dgpl=false -Dbuild-date=false \
    -Dcocoa=enabled -Dgl=enabled -Dgl-cocoa=enabled -Dvideotoolbox-gl=enabled \
    -Dmanpage-build=disabled -Dhtml-build=disabled -Dpdf-build=disabled
meson compile -C "$build_dir/build"
library="$build_dir/build/libmpv.2.dylib"
test -f "$library"
nm -gU "$library" | awk '$NF == "_mpv_giligili_render_videotoolbox_v1" { found = 1 } END { exit !found }'
