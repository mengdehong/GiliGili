#!/bin/sh
set -eu

if [ "$#" -ne 3 ] && [ "$#" -ne 4 ]; then
    printf 'Usage: %s <giligili executable> <DMG path> <Cargo build output directory> [app destination]\n' "$0" >&2
    exit 2
fi
if [ "$2" = - ] && [ "$#" -ne 4 ]; then
    printf 'An app destination is required without a DMG.\n' >&2
    exit 2
fi
if [ "$#" -eq 4 ] && [ -e "$4" ]; then
    printf 'App destination already exists.\n' >&2
    exit 2
fi

script_dir=$(CDPATH='' cd -- "$(dirname -- "$0")" && pwd)
version=$(cat "$3/release-version")
bundle_version=${version%%[-+]*}
staging=$(mktemp -d)
trap 'rm -rf -- "$staging"' EXIT
app="$staging/GiliGili.app"
contents="$app/Contents"
mkdir -p "$contents/MacOS" "$contents/Resources"
install -m 755 "$1" "$contents/MacOS/giligili"
cp "$script_dir/Info.plist" "$contents/Info.plist"
/usr/libexec/PlistBuddy \
    -c "Add :CFBundleShortVersionString string $bundle_version" \
    -c "Add :CFBundleVersion string $bundle_version" \
    "$contents/Info.plist"
iconutil -c icns "$3/GiliGili.iconset" -o "$contents/Resources/GiliGili.icns"
if [ -n "${GILIGILI_PATCHED_LIBMPV:-}" ]; then
    libmpv="$GILIGILI_PATCHED_LIBMPV"
else
    sh "$script_dir/build-libmpv.sh" "$staging/libmpv"
    libmpv="$staging/libmpv/build/libmpv.2.dylib"
fi
nm -gU "$libmpv" | awk '$NF == "_mpv_giligili_render_videotoolbox_v1" { found = 1 } END { exit !found }'
mkdir -p "$contents/Frameworks"
bundled_mpv="$contents/Frameworks/libmpv.2.dylib"
install -m 755 "$libmpv" "$bundled_mpv"
install_name_tool -id '@executable_path/../Frameworks/libmpv.2.dylib' "$bundled_mpv"
dylibbundler -b -ns -x "$bundled_mpv" -x "$contents/MacOS/giligili" \
    -d "$contents/Frameworks/" -p '@executable_path/../Frameworks/'
for library in "$contents"/Frameworks/*.dylib; do
    otool -l "$library" | awk '
        $1 == "cmd" { rpath = ($2 == "LC_RPATH") }
        rpath && $1 == "path" {
            path = substr($0, index($0, "path ") + 5)
            sub(/ \(offset [0-9]+\)$/, "", path)
            if (seen[path]++) print path
        }
    ' | while IFS= read -r path; do
        install_name_tool -delete_rpath "$path" "$library"
    done
    codesign --force --sign - "$library"
done
nm -gU "$contents/Frameworks/libmpv.2.dylib" | awk '$NF == "_mpv_giligili_render_videotoolbox_v1" { found = 1 } END { exit !found }'
codesign --force --sign - "$app"
codesign --verify --deep --strict "$app"

if [ "$2" != - ]; then
    uvx dmgbuild@2.0.0 -s "$script_dir/installer.py" -D "staging=$staging" GiliGili "$2"
fi
if [ "$#" -eq 4 ]; then
    mv "$app" "$4"
    codesign --verify --deep --strict "$4"
fi
