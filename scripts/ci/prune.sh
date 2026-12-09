#!/usr/bin/env bash
set -euo pipefail

action=$1
days=$2
scope=$3

prune_path() {
    local path=$1 timestamp=$2 age=$3
    [[ -d "$path" && ! -L "$path" ]] || return 0
    if [[ "$age" != 0 && -z $(find "$timestamp" -prune -mtime "+$((age - 1))" -print) ]]; then return 0; fi
    printf '[%s] %s\n' "$action" "$path"
    if [[ "$action" == apply ]]; then rm -rf -- "$path"; fi
}

prune_target() {
    local target=$1 marker="$1/.ci-last-used"
    if [[ ! -f "$marker" || -L "$marker" ]]; then marker=$target; fi
    prune_path "$target" "$marker" "$days"
}

prune_jobs() {
    local root=$1 pattern=$2 age=$3 job
    for job in "$root"/*; do
        if [[ ${job##*/} =~ $pattern ]]; then prune_path "$job" "$job" "$age"; fi
    done
}

prune_client_jobs() {
    local job
    for job in "$1"/job.*; do
        [[ ${job##*/} =~ ^job\.[A-Za-z0-9]{8}$ && -d "$job" && ! -L "$job" ]] || continue
        if [[ ! -f "$job/.lock" ]]; then
            if [[ "$days" == 0 ]]; then prune_path "$job" "$job" 1; else prune_path "$job" "$job" "$days"; fi
            continue
        fi
        [[ ! -L "$job/.lock" ]] || continue
        (
            exec 8< "$job/.lock" || exit 0
            if [[ $(uname -s) == Darwin ]]; then lockf -s -t 0 8 || exit 0; else flock -n 8 || exit 0; fi
            prune_path "$job" "$job" "$days"
        )
    done
}

case "$scope" in
    target) prune_target "$4" ;;
    jobs) prune_jobs "$4" '^job\.[A-Za-z0-9]{8}$' "$days" ;;
    client) prune_client_jobs "$4" ;;
    macos)
        prune_target "$HOME/.cache/giligili-ci/target"
        prune_jobs "$HOME" '^giligili-ci\.[A-Za-z0-9]{8}$' "$4"
        ;;
    *) exit 2 ;;
esac
