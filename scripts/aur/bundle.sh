#!/usr/bin/env bash
set -euo pipefail

syncdeps_only=false
if [[ ${1:-} == --syncdeps-only ]]; then
    syncdeps_only=true
    shift
fi

if [[ $# -ne 4 || ! $1 =~ ^https://github\.com/[a-zA-Z0-9_.-]+/[a-zA-Z0-9_.-]+$ || ! $2 =~ ^[a-f0-9]{40}$ || ! $3 =~ ^[0-9][a-zA-Z0-9.+-]*$ ]]; then
    printf 'Usage: %s [--syncdeps-only] <GitHub repository URL> <commit SHA> <version> <existing output directory>\n' "$0" >&2
    exit 2
fi

script_dir=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)
output=$(cd -- "$4" && pwd)
pkgver=${3/-/}
pkgver=${pkgver//-/.}
staging=$(mktemp -d)
trap 'rm -rf -- "$staging"' EXIT
cd "$staging"

sed -e "s|@url@|$1|g" -e "s|@commit@|$2|g" -e "s|@version@|$pkgver|g" \
    "$script_dir/PKGBUILD" > PKGBUILD
if "$syncdeps_only"; then
    makepkg --syncdeps --noconfirm --nobuild --noextract
    exit
fi

makepkg --printsrcinfo > .SRCINFO
makepkg --syncdeps --noconfirm

mv -- ./*.pkg.tar.zst "$output/"
tar -czf "$output/giligili-aur.tar.gz" PKGBUILD .SRCINFO
