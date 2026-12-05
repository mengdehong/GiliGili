#!/usr/bin/env bash
set -euo pipefail

if [[ $# -ne 4 || ! $1 =~ ^https://github\.com/[a-zA-Z0-9_.-]+/[a-zA-Z0-9_.-]+$ || ! $2 =~ ^[0-9][a-zA-Z0-9.+-]*$ || ! -f $3 ]]; then
    printf 'Usage: %s <GitHub repository URL> <version> <path to giligili-arch-x64.pkg.tar.zst> <existing output directory>\n' "$0" >&2
    exit 2
fi

script_dir=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)
output=$(cd -- "$4" && pwd)
pkgver=${2/-/}
pkgver=${pkgver//-/.}
tag_version=$2
if [[ $tag_version == "$pkgver" ]]; then
    tag_version="\$pkgver"
fi
package_info=$(bsdtar -xOf "$3" .PKGINFO)
if [[ $(awk '$1 == "pkgname" && $2 == "=" {print $3}' <<< "$package_info") != giligili ||
      $(awk '$1 == "pkgver" && $2 == "=" {print $3}' <<< "$package_info") != "$pkgver"-* ]]; then
    printf 'Expected a giligili %s package\n' "$pkgver" >&2
    exit 1
fi
dependencies=$(awk -v quote="'" '/^depend = / {
    dependency = substr($0, 10)
    if (dependency !~ /^[[:alnum:]@._+][[:alnum:]@._+:<=>-]*$/) exit 1
    if (dependency ~ /[<=>]/) dependency = quote dependency quote
    printf "%s%s", separator, dependency
    separator = " "
}' <<< "$package_info")
checksum=$(sha256sum < "$3")
staging=$(mktemp -d)
trap 'rm -rf -- "$staging"' EXIT
cd "$staging"

sed -e "s|@url@|$1|g" -e "s|@version@|$pkgver|g" -e "s|@tag_version@|$tag_version|g" \
    -e "s|@depends@|$dependencies|g" -e "s|@sha256@|${checksum%% *}|g" "$script_dir/PKGBUILD.bin" > PKGBUILD
makepkg --printsrcinfo > .SRCINFO
tar -czf "$output/giligili-bin-aur.tar.gz" PKGBUILD .SRCINFO
