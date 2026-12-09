#!/usr/bin/env bash
set -euo pipefail

runner=$1
mode=$2

if [[ "$mode" == prune ]]; then
    action=$3
    cache_days=$4
    job_days=$5
elif [[ "$mode" == check || "$mode" == build ]]; then
    artifact=$3
else
    exit 2
fi

if [[ "$runner" == linux ]]; then
    if [[ "$mode" == prune ]]; then exec bash /ci/prune.sh "$action" "$cache_days" target /ci-cache/target; fi
    mkdir -p /build
    tar -xzf /job/source.tar.gz -C /build
    cd /build
    touch /target/.ci-last-used
    bash /ci/unix.sh "$mode" "/job/$artifact"
    if [[ "$mode" == build ]]; then chmod 644 -- "/job/$artifact"; fi
    exit
fi

guest="$(cat /runner/user)@$CI_RUNNER_ADDRESS"
options=(-i /job/identity.pub -o IdentitiesOnly=yes -o BatchMode=yes -o ConnectTimeout=10
    -o "HostKeyAlias=giligili-ci-$runner" -o UserKnownHostsFile=/runner/host.pub
    -o StrictHostKeyChecking=yes)

windows_command() {
    local encoded
    encoded=$(printf '%s\n%s' "\$ErrorActionPreference = 'Stop'; \$ProgressPreference = 'SilentlyContinue'; [Console]::OutputEncoding = [Text.Encoding]::UTF8" "$1" |
        iconv -t UTF-16LE | base64 | tr -d '\n')
    ssh -T "${options[@]}" "$guest" powershell.exe -NoProfile -NonInteractive -OutputFormat Text -ExecutionPolicy Bypass -EncodedCommand "$encoded"
}

macos_lock='mkdir -p "$HOME/.cache/giligili-ci" && lockf -k'
macos_lock_path="\"\$HOME/.cache/giligili-ci/worker.lock\""
if [[ "$mode" == prune ]]; then
    if [[ "$runner" == windows ]]; then
        windows_command "\$Action = '$action'; \$CacheDays = $cache_days; \$JobDays = $job_days
$(cat /ci/prune-windows.ps1)"
    elif ssh -T "${options[@]}" "$guest" "$macos_lock -s -t 0 $macos_lock_path bash -s -- '$action' '$cache_days' macos '$job_days'" < /ci/prune.sh; then
        exit 0
    else
        result=$?
        if [[ "$result" != 75 ]]; then exit "$result"; fi
        printf 'Skipped: macOS build is active.\n'
    fi
    exit
fi

case "$runner" in
    windows)
        job="giligili-ci-$(tr -d '-' < /proc/sys/kernel/random/uuid)"
        for attempt in 1 2 3; do
            if windows_command "New-Item -ItemType Directory -Force -Path \"\$HOME/$job\" | Out-Null"; then
                break
            else
                status=$?
            fi
            if [[ "$status" != 255 || "$attempt" == 3 ]]; then exit "$status"; fi
            printf 'Win11 SSH 连接中断，3 秒后重试。\n' >&2
            sleep 3
        done
        ;;
    macos)
        job=$(ssh -T "${options[@]}" "$guest" 'cd "$HOME" && mktemp -d giligili-ci.XXXXXXXX')
        ;;
esac
if [[ ! "$job" =~ ^giligili-ci[.-][a-zA-Z0-9]+$ ]]; then
    printf 'Invalid job directory returned by %s.\n' "$runner" >&2
    exit 1
fi

cleanup() {
    if [[ "$runner" == windows ]]; then
        windows_command "Remove-Item -LiteralPath \"\$HOME/$job\" -Recurse -Force" || true
    else
        ssh -T "${options[@]}" "$guest" "rm -rf -- \"\$HOME/$job\"" || true
    fi
}
trap cleanup EXIT
scp "${options[@]}" /job/source.tar.gz "$guest:$job/source.tar.gz"

if [[ "$runner" == windows ]]; then
    windows_args="-OutputPath \"\$HOME/$job/$artifact\""
    if [[ "$mode" == build ]]; then
        guest_artifact="$CI_ARTIFACT_DIR/$artifact"
    else
        windows_args=-Check
    fi
    windows_command "
\$source = Join-Path \$env:LOCALAPPDATA 'GiliGiliBuild/source'
if (Test-Path -LiteralPath \$source) { Remove-Item -LiteralPath \$source -Recurse -Force }
New-Item -ItemType Directory -Path \$source | Out-Null
tar.exe -xzf \"\$HOME/$job/source.tar.gz\" -C \$source
if (\$LASTEXITCODE -ne 0) { throw 'Source extraction failed.' }
Set-Location -LiteralPath \$source
& ./scripts/windows/build.ps1 $windows_args
if ('$mode' -eq 'build') {
    \$installer = Join-Path \$HOME '$job/$artifact'
    \$destination = Join-Path \$HOME '$CI_ARTIFACT_DIR/$artifact'
    New-Item -ItemType Directory -Force -Path (Split-Path -Parent \$destination) | Out-Null
    if (Test-Path -LiteralPath \$destination) {
        [IO.File]::Replace(\$installer, \$destination, (Join-Path \$HOME '$job/previous-installer.exe'))
    } else {
        [IO.File]::Move(\$installer, \$destination)
    }
    Write-Output \"Windows installer: \$destination\"
}
"
else
    ssh -T "${options[@]}" "$guest" "$macos_lock $macos_lock_path bash -s -- '$job' '$mode' '$artifact' '$CI_ARTIFACT_DIR'" <<'EOF'
set -e
job=$1
mode=$2
artifact=$3
artifact_dir="$HOME/$4"
export PATH="/opt/homebrew/bin:$HOME/.cargo/bin:$PATH"
export CARGO_TARGET_DIR="$HOME/.cache/giligili-ci/target"
mkdir -p -- "$CARGO_TARGET_DIR"
touch "$CARGO_TARGET_DIR/.ci-last-used"
source_dir="$HOME/.cache/giligili-ci/source"
rm -rf -- "$source_dir"
mkdir -p -- "$source_dir"
tar -xzf "$HOME/$job/source.tar.gz" -C "$source_dir"
cd "$source_dir"
bash scripts/ci/unix.sh "$mode" "$HOME/$job/$artifact"
if [[ "$mode" == build ]]; then
    mkdir -p -- "$artifact_dir"
    mv -f -- "$HOME/$job/$artifact" "$artifact_dir/$artifact"
    printf 'macOS installer: %s\n' "$artifact_dir/$artifact"
fi
EOF
fi

if [[ "$mode" == build && "$runner" == windows ]]; then
    scp "${options[@]}" "$guest:$guest_artifact" "/job/$artifact"
    chmod 644 -- "/job/$artifact"
fi
