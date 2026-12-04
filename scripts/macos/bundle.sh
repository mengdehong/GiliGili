#!/bin/sh
set -eu

if [ "$#" -ne 3 ]; then
    printf 'Usage: %s <giligili executable> <DMG path> <Cargo build output directory>\n' "$0" >&2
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
dylibbundler -b -cd -ns -x "$contents/MacOS/giligili" \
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
codesign --force --sign - "$app"
codesign --verify --deep --strict "$app"

ln -s /Applications "$staging/Applications"
hdiutil create -ov -volname GiliGili -srcfolder "$staging" -format UDZO "$2"
