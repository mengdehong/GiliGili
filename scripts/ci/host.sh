#!/usr/bin/env bash
set -euo pipefail

state=$(cd -- "$(dirname -- "$0")" && pwd)
image=giligili-ci-local:latest
artifact_dir=Downloads/GiliGili

if [[ ${1:-} == register && $# == 4 ]]; then
    case "$2" in windows|macos) ;; *) exit 2 ;; esac
    if [[ ! "$3" =~ ^[A-Za-z0-9._:-]+$ || ! "$4" =~ ^[A-Za-z0-9._-]+$ ]]; then exit 2; fi
    read -r key_type key_data _
    printf '%s %s\n' "$key_type" "$key_data" | ssh-keygen -lf -
    umask 077
    registration="$state/runners/$2"
    mkdir -p "$registration"
    printf '%s\n' "$3" > "$registration/host"
    printf '%s\n' "$4" > "$registration/user"
    printf 'giligili-ci-%s %s %s\n' "$2" "$key_type" "$key_data" > "$registration/host.pub"
    exit
fi

if [[ ${1:-} == status && $# == 1 ]]; then
    docker image inspect "$image" --format 'linux: {{.Id}}'
    for runner in windows macos; do
        if [[ -s "$state/runners/$runner/host.pub" && -s "$state/runners/$runner/user" && -s "$state/runners/$runner/host" ]]; then
            printf '%s: %s@%s\n' "$runner" "$(cat "$state/runners/$runner/user")" "$(cat "$state/runners/$runner/host")"
        else
            printf '%s: unregistered\n' "$runner"
        fi
    done
    exit
fi

if [[ $# == 5 && $2 == prune ]]; then
    if [[ ( "$3" != apply && "$3" != preview ) || ! "$4" =~ ^(0|[1-9][0-9]{0,3})$ || ! "$5" =~ ^(0|[1-9][0-9]{0,3})$ ]]; then exit 2; fi
elif [[ $# != 2 || ( "$2" != check && "$2" != build ) ]]; then
    printf 'Usage: %s {linux|windows|macos} {check|build|prune}\n' "$0" >&2
    exit 2
fi
runner=$1
mode=$2
case "$runner" in
    linux) artifact=giligili-linux-x64.AppImage ;;
    windows) artifact=giligili-windows-x64.exe ;;
    macos) artifact=giligili-macos-arm64.dmg ;;
    *) exit 2 ;;
esac

umask 077
exec 9> "$state/$runner.lock"
job_root="$state/jobs/$runner"
if [[ "$mode" == prune ]]; then
    if ! flock -n 9; then printf 'Skipped: %s CI job is active.\n' "$runner"; exit; fi
    action=$3
    job_days=$5
    containers=$(docker container ls -aq --filter "label=io.giligili.ci.state=$state" --filter "label=io.giligili.ci.runner=$runner")
    cutoff=$(( $(date +%s) - job_days * 86400 ))
    expired=()
    while IFS= read -r container; do
        if [[ -z "$container" ]]; then continue; fi
        record=$(docker container inspect --format '{{.State.Status}} {{.State.FinishedAt}} {{.Created}} {{index .Config.Labels "io.giligili.ci.runner"}} {{index .Config.Labels "io.giligili.ci.state"}}' "$container") || exit 1
        read -r status finished created owner_runner owner_state <<< "$record"
        if [[ "$owner_runner" != "$runner" || "$owner_state" != "$state" ]]; then continue; fi
        timestamp=$created
        case "$status" in
            created) ;;
            exited|dead) if [[ "$finished" != 0001-* ]]; then timestamp=$finished; fi ;;
            *) printf 'Skipped: %s CI container %s is %s.\n' "$runner" "$container" "$status"; exit ;;
        esac
        if [[ $(date -d "$timestamp" +%s) -le "$cutoff" ]]; then expired+=("$container"); fi
    done <<< "$containers"
    for container in "${expired[@]}"; do
        printf '[%s] Docker container %s\n' "$action" "$container"
        if [[ "$action" == apply ]]; then docker container rm "$container" >/dev/null; fi
    done
    bash "$state/prune.sh" "$action" "$job_days" jobs "$job_root"
else
    flock 9
fi

mkdir -p "$job_root"
job=$(mktemp -d "$job_root/job.XXXXXXXX")
trap 'rm -rf -- "$job"' EXIT
if [[ "$mode" != prune ]]; then cat > "$job/source.tar.gz"; fi
options=(--rm --pull=never --label "io.giligili.ci.state=$state" --label "io.giligili.ci.runner=$runner"
    --env "CI_ARTIFACT_DIR=$artifact_dir"
    --mount "type=bind,source=$job,target=/job")

if [[ "$runner" == linux ]]; then
    mkdir -p "$state/cache"
    options+=(--mount "type=bind,source=$state/cache,target=/ci-cache"
        --env CARGO_HOME=/ci-cache --env CARGO_TARGET_DIR=/target --env CARGO_BUILD_JOBS=2)
    if [[ "$mode" == prune ]]; then
        options+=(--network none)
    else
        mkdir -p "$state/cache/target"
        options+=(--mount "type=bind,source=$state/cache/target,target=/target")
    fi
else
    registration="$state/runners/$runner"
    for field in user host host.pub; do
        if [[ ! -s "$registration/$field" ]]; then
            printf 'Runner is not registered: %s\n' "$runner" >&2
            exit 1
        fi
    done
    address=$(cat "$registration/host")
    if [[ "$runner" == windows ]]; then
        vm=$address
        address=$(
            for source in arp lease; do
                ip=$(virsh --connect qemu:///system domifaddr "$vm" --source "$source" | awk '$3 == "ipv4" {sub(/\/.*/, "", $4); print $4; exit}')
                if [[ -n "$ip" ]]; then printf '%s\n' "$ip"; break; fi
            done
        )
        if [[ -z "$address" ]]; then printf 'No IPv4 address for %s. Check that the VM is running.\n' "$vm" >&2; exit 1; fi
    fi
    identity=${GILIGILI_CI_IDENTITY:-$HOME/.ssh/personal_primary_key}
    install -m 600 "$identity.pub" "$job/identity.pub"
    options+=(--network host --mount "type=bind,source=$registration,target=/runner,readonly"
        --env "CI_RUNNER_ADDRESS=$address" --env SSH_AUTH_SOCK=/job/agent.sock)
fi

command=(docker run "${options[@]}" "$image" "$@" "$artifact")
if [[ "$runner" != linux ]]; then
    command=(ssh-agent -a "$job/agent.sock" bash -c '
        set -e
        ssh-add -q -H "$1" -h "$2" "$3"
        shift 3
        exec "$@"
    ' giligili-ci "$registration/host.pub" "giligili-ci-$runner" "$identity" "${command[@]}")
fi
"${command[@]}" >&2
if [[ "$mode" == build && "$runner" == windows ]]; then
    test -s "$job/$artifact"
    printf '%s\n' "$artifact"
    cat "$job/$artifact"
elif [[ "$mode" == build && "$runner" == linux ]]; then
    destination="$HOME/$artifact_dir/$artifact"
    mkdir -p -- "$HOME/$artifact_dir"
    install -m 755 "$job/$artifact" "$job/published"
    mv -f -- "$job/published" "$destination"
    printf 'Linux installer: %s\n' "$destination" >&2
fi
