#!/bin/sh
set -eu

if [ "$#" -ne 3 ]; then
    printf 'Usage: %s <giligili executable> <AppImage path> <Cargo build output directory>\n' "$0" >&2
    exit 2
fi

script_dir=$(CDPATH='' cd -- "$(dirname -- "$0")" && pwd)
root="$script_dir/../.."
version=$(cat "$3/release-version")
work_dir=$(mktemp -d)
trap 'rm -rf -- "$work_dir"' EXIT
app_dir="$work_dir/GiliGili.AppDir"
linuxdeploy="$work_dir/linuxdeploy"
appimagetool="$work_dir/appimagetool"
runtime="$work_dir/runtime-x86_64"
patchelf_archive="$work_dir/patchelf.tar.gz"

download() {
    curl --fail --location --silent --show-error --retry 3 --output "$1" "$2"
    printf '%s  %s\n' "$3" "$1" | sha256sum --check
}

download "$linuxdeploy" \
    https://github.com/linuxdeploy/linuxdeploy/releases/download/1-alpha-20251107-1/linuxdeploy-x86_64.AppImage \
    c20cd71e3a4e3b80c3483cef793cda3f4e990aca14014d23c544ca3ce1270b4d
download "$appimagetool" \
    https://github.com/AppImage/appimagetool/releases/download/1.9.1/appimagetool-x86_64.AppImage \
    ed4ce84f0d9caff66f50bcca6ff6f35aae54ce8135408b3fa33abfc3cb384eb0
download "$runtime" \
    https://github.com/AppImage/type2-runtime/releases/download/20251108/runtime-x86_64 \
    2fca8b443c92510f1483a883f60061ad09b46b978b2631c807cd873a47ec260d
download "$patchelf_archive" \
    https://github.com/NixOS/patchelf/releases/download/0.19.3/patchelf-0.19.3-x86_64.tar.gz \
    38861b171079e440b25ac86483284f690d0ee7921dba98b0c8fe04a9b0a11667
tar -xf "$patchelf_archive" -C "$work_dir" ./bin/patchelf
chmod +x "$linuxdeploy" "$appimagetool"

webkit_dir="$(pkg-config --variable=libdir webkit2gtk-4.1)/webkit2gtk-4.1"
mkdir -p "$app_dir$webkit_dir"
cp -R "$webkit_dir"/WebKit* "$webkit_dir/injected-bundle" "$app_dir$webkit_dir/"
install -Dm644 "$root/crates/app-ui/assets/iconoir/LICENSE" "$app_dir/usr/share/licenses/iconoir/LICENSE"

desktop_file="$work_dir/giligili.desktop"
cp "$script_dir/giligili.desktop" "$desktop_file"
printf 'X-AppImage-Version=%s\n' "$version" >> "$desktop_file"

export APPIMAGE_EXTRACT_AND_RUN=1 NO_STRIP=1 PATCHELF="$work_dir/bin/patchelf"
"$linuxdeploy" --appdir "$app_dir" \
    --executable "$1" --deploy-deps-only "$app_dir$webkit_dir" \
    --desktop-file "$desktop_file" \
    --icon-file "$root/logo.svg" --icon-filename giligili \
    --custom-apprun "$script_dir/AppRun"

webkit_lib="$app_dir/usr/lib/libwebkit2gtk-4.1.so.0"
webkit_relative_dir="usr/${webkit_dir#/usr}"
test "${#webkit_relative_dir}" -eq "${#webkit_dir}"
grep -aqF "$webkit_dir" "$webkit_lib"
LC_ALL=C sed -i "s|$webkit_dir|$webkit_relative_dir|g" "$webkit_lib"
grep -aqF "$webkit_relative_dir" "$webkit_lib"

ARCH=x86_64 "$appimagetool" --runtime-file "$runtime" \
    --mksquashfs-opt -processors --mksquashfs-opt 2 "$app_dir" "$2"
test -x "$2"
