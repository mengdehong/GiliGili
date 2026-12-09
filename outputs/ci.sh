#!/usr/bin/env bash
set -euo pipefail

cd -- "$(dirname -- "$0")/.."
host=${GILIGILI_CI_HOST:-arch-desktop}
remote="bash \"\$HOME/.local/share/giligili-ci/host.sh\""
outputs_dir="$PWD/outputs"
local_jobs="$outputs_dir/builds/.ci-jobs"
pc_run() {
    if [[ "$host" == local ]]; then bash -c "$1"; else ssh -T -o BatchMode=yes "$host" "$1"; fi
}

if [[ $# == 1 && $1 == deploy ]]; then
    COPYFILE_DISABLE=1 tar --no-xattrs -C scripts/ci -czf - Dockerfile host.sh run.sh unix.sh prune.sh prune-windows.ps1 | pc_run "
        set -e
        state=\"\$HOME/.local/share/giligili-ci\"
        umask 077
        mkdir -p \"\$state\"
        stage=\$(mktemp -d \"\$state/deploy.XXXXXXXX\")
        trap 'rm -rf -- \"\$stage\"' EXIT
        tar -xzf - -C \"\$stage\"
        docker build -t giligili-ci-local:latest \"\$stage\"
        install -m 700 \"\$stage/host.sh\" \"\$stage/host.run\"
        mv -f -- \"\$stage/prune.sh\" \"\$state/prune.sh\"
        mv -f -- \"\$stage/host.run\" \"\$state/host.sh\"
    "
    exit
fi

if [[ $# == 1 && $1 == status ]]; then
    pc_run "$remote status"
    exit
fi

if [[ $# == 4 && $1 == register ]]; then
    case "$2" in windows|macos) ;; *) exit 2 ;; esac
    if [[ ! "$3" =~ ^[A-Za-z0-9._:-]+$ || ! "$4" =~ ^[A-Za-z0-9._-]+$ ]]; then exit 2; fi
    pc_run "$remote register $2 $3 $4"
    exit
fi

if [[ ${1:-} == prune ]]; then
    shift
    selected=all
    case ${1:-} in linux|windows|macos|all) selected=$1; shift ;; esac
    action=preview
    cache_days=30
    job_days=1
    while [[ $# -gt 0 ]]; do
        case "$1" in
            --apply) action=apply; shift ;;
            --cache-days|--job-days)
                if [[ ! "${2:-}" =~ ^(0|[1-9][0-9]{0,3})$ ]]; then
                    printf '%s 需要一个非负整数天数。\n' "$1" >&2
                    exit 2
                fi
                if [[ "$1" == --cache-days ]]; then cache_days=$2; else job_days=$2; fi
                shift 2
                ;;
            *) printf '未知清理选项：%s\n' "$1" >&2; exit 2 ;;
        esac
    done
    if [[ "$selected" == all ]]; then runners=(linux windows macos); else runners=("$selected"); fi
    failed=0
    bash scripts/ci/prune.sh "$action" "$job_days" client "$local_jobs" || failed=1
    for runner in "${runners[@]}"; do
        printf '[prune] %s %s，缓存 %s 天，任务残留 %s 天\n' "$runner" "$action" "$cache_days" "$job_days"
        pc_run "$remote $runner prune $action $cache_days $job_days" </dev/null || failed=1
    done
    exit "$failed"
fi

if [[ $# != 2 || ( "$1" != check && "$1" != build ) ]]; then
    printf '用法：%s {build|check} {linux|windows|macos|all}\n      %s prune [linux|windows|macos|all] [--apply] [--cache-days N] [--job-days N]\n      %s register {windows|macos} HOST USER < HOST_PUBLIC_KEY\n      %s {deploy|status}\n' "$0" "$0" "$0" "$0" >&2
    exit 2
fi
mode=$1
case "$2" in
    linux|windows|macos) runners=("$2") ;;
    all) runners=(linux windows macos) ;;
    *) printf '未知构建环境：%s\n' "$2" >&2; exit 2 ;;
esac

mkdir -p -- "$local_jobs"
staging=$(mktemp -d "$local_jobs/job.XXXXXXXX")
trap 'rm -rf -- "$staging"' EXIT
exec 8> "$staging/.lock"
if [[ $(uname -s) == Darwin ]]; then lockf -s 8; else flock 8; fi
git ls-files -z --cached --others --exclude-standard -- . ':!outputs' |
    while IFS= read -r -d '' path; do
        if [[ -f "$path" || -L "$path" ]]; then printf '%s\0' "$path"; fi
    done | COPYFILE_DISABLE=1 tar -czf "$staging/source.tar.gz" --no-xattrs --no-recursion --null -T -

failed=0
for runner in "${runners[@]}"; do
    printf '[%s] %s\n' "$mode" "$runner" >&2
    if ! pc_run "$remote $runner $mode" < "$staging/source.tar.gz" > "$staging/result"; then
        printf '[%s] %s 失败。\n' "$mode" "$runner" >&2
        failed=1
        continue
    fi
    if [[ "$mode" == build && "$runner" == windows ]]; then
        dir="$outputs_dir/windows"
        exec 3< "$staging/result"
        IFS= read -r file <&3
        if [[ ! "$file" =~ ^giligili-[a-zA-Z0-9.-]+$ ]]; then
            printf 'CI 返回了无效的产物文件名。\n' >&2
            exit 1
        fi
        mkdir -p -- "$dir"
        cat <&3 > "$staging/$file"
        exec 3<&-
        test -s "$staging/$file"
        install -m 755 "$staging/$file" "$dir/.$file.temporary.$$"
        mv -f -- "$dir/.$file.temporary.$$" "$dir/$file"
        printf '%s\n' "$dir/$file"
    elif [[ "$mode" == check ]]; then
        printf '[check] %s 通过。\n' "$runner"
    fi
done
exit "$failed"
