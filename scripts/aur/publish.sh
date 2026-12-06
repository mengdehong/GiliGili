#!/usr/bin/env bash
set -euo pipefail

fail() {
    printf '%s\n' "$*" >&2
    exit 1
}

dry_run=false
if [[ ${1:-} == --dry-run ]]; then
    dry_run=true
    shift
fi

[[ $# == 4 && $1 =~ ^[a-zA-Z0-9_.-]+/[a-zA-Z0-9_.-]+$ && $2 =~ ^v[0-9]+\.[0-9]+\.[0-9]+$ && $3 =~ ^[a-f0-9]{40}$ ]] ||
    fail "Usage: $0 [--dry-run] <owner/repository> <stable release tag> <commit SHA> <release assets directory>"

repo=$1
tag=$2
commit=$3
assets=$4
version=${tag#v}
binary=giligili-arch-x64.pkg.tar.zst
binary_digest=$(sha256sum < "$assets/$binary")
binary_digest=${binary_digest%% *}

staging=$(mktemp -d)
trap 'rm -rf -- "$staging"' EXIT

srcinfo() {
    awk -v field="$1" '$1 == field && $2 == "=" {print substr($0, index($0, " = ") + 3); count++}
        END {if (count != 1) exit 1}' "$2"
}

package_version() {
    local pkgver pkgrel epoch
    pkgver=$(srcinfo pkgver "$1") || return 1
    pkgrel=$(srcinfo pkgrel "$1") || return 1
    epoch=$(awk '$1 == "epoch" && $2 == "=" {print $3}' "$1")
    [[ -z $epoch ]] || pkgver=$epoch:$pkgver
    printf '%s-%s\n' "$pkgver" "$pkgrel"
}

declare -A bundles=(
    [giligili]=giligili-aur.tar.gz
    [giligili-bin]=giligili-bin-aur.tar.gz
)
packages=(giligili giligili-bin)
updates=()

for package in "${packages[@]}"; do
    recipe=$staging/recipe/$package
    archive=$assets/${bundles[$package]}
    mkdir -p "$recipe"
    [[ $(tar -tzf "$archive" | LC_ALL=C sort) == $'.SRCINFO\nPKGBUILD' ]] || fail "Unexpected archive entries for $package"
    tar -xOzf "$archive" PKGBUILD > "$recipe/PKGBUILD"
    tar -xOzf "$archive" .SRCINFO > "$recipe/.SRCINFO"

    metadata=$recipe/.SRCINFO
    [[ $(srcinfo pkgbase "$metadata") == "$package" &&
       $(srcinfo pkgname "$metadata") == "$package" &&
       $(srcinfo pkgver "$metadata") == "$version" ]] || fail "Unexpected package name or version for $package"

    source=$(srcinfo source "$metadata")
    case $package in
        giligili)
            [[ $source == "giligili::git+https://github.com/$repo.git#commit=$commit" ]] ||
                fail "$package does not use release commit $commit"
            ;;
        giligili-bin)
            [[ $source == *"::https://github.com/$repo/releases/download/$tag/$binary" &&
               $(srcinfo sha256sums "$metadata") == "$binary_digest" ]] ||
                fail "$package does not match the published binary"
            ;;
    esac

    remote=ssh://aur@aur.archlinux.org/$package.git
    if "$dry_run"; then
        remote=https://aur.archlinux.org/$package.git
    fi
    checkout=$staging/checkout/$package
    git clone --quiet --branch master --single-branch "$remote" "$checkout"
    current=$(package_version "$checkout/.SRCINFO")
    incoming=$(package_version "$metadata")
    comparison=$(vercmp "$current" "$incoming")

    if ((comparison > 0)); then
        printf 'Keeping %s %s instead of downgrading to %s\n' "$package" "$current" "$incoming"
    elif ((comparison == 0)); then
        if ! cmp -s "$recipe/PKGBUILD" "$checkout/PKGBUILD" || ! cmp -s "$metadata" "$checkout/.SRCINFO"; then
            fail "$package $incoming already exists with different packaging"
        fi
        printf '%s %s is already published\n' "$package" "$incoming"
    else
        updates+=("$package")
        printf '%s can update from %s to %s\n' "$package" "$current" "$incoming"
    fi
done

if "$dry_run"; then
    exit 0
fi

for package in "${updates[@]}"; do
    checkout=$staging/checkout/$package
    cp "$staging/recipe/$package/PKGBUILD" "$staging/recipe/$package/.SRCINFO" "$checkout/"
    git -C "$checkout" add -- PKGBUILD .SRCINFO
    git -C "$checkout" -c user.name='github-actions[bot]' -c 'user.email=41898282+github-actions[bot]@users.noreply.github.com' \
        commit -m "Update $package to $(package_version "$checkout/.SRCINFO")"
    git -C "$checkout" push origin HEAD:refs/heads/master
    published=$(git -C "$checkout" ls-remote --exit-code origin refs/heads/master)
    [[ ${published%%$'\t'*} == "$(git -C "$checkout" rev-parse HEAD)" ]] || fail "$package remote does not match the pushed commit"
done
