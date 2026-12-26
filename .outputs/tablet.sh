#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")/.."
export PATH="/opt/homebrew/bin:/usr/local/bin:$PATH"
url=http://127.0.0.1:18089/
label=io.giligili.tablet-review
logs="$PWD/.mobile/tmp/logs"
remote=(ssh -T -o BatchMode=yes -o ConnectTimeout=8 -o ServerAliveInterval=30 pc)

if (( $# > 1 )) || [[ $# == 1 && $1 != release ]]; then
    echo "用法: $0 [release]" >&2
    exit 2
fi

update_release() (
    echo "[同步] 正在同步本机工作区的移动端源码…"
    local archive build
    archive=$(mktemp)
    trap 'rm -f -- "$archive"' EXIT
    git ls-files -z --cached --others --exclude-standard -- \
        Cargo.toml .cargo/config.toml apps/android apps/mobile apps/tvos assets patches/nsh \
        scripts/ci scripts/mobile/dev scripts/mobile/nsh.rev shared tools/ci ui/nsh vendor/libmpv2-sys |
        while IFS= read -r -d '' file; do
            if [[ -f $file || -L $file ]]; then printf '%s\0' "$file"; fi
        done | COPYFILE_DISABLE=1 tar -cnf "$archive" --no-xattrs --null -T -

    build=$(cat <<'BUILD'
set -euo pipefail
umask 077
root="$HOME/.cache/giligili-tablet"
mkdir -p "$root/src"
exec 9>"$root/release.lock"
flock -n 9 || { echo "另一个平板更新正在进行中。" >&2; exit 75; }
stage=$(mktemp -d "$root/incoming.XXXXXX")
trap 'rm -rf -- "$stage"' EXIT
tar -xf - -C "$stage"
cd "$root/src"
rsync -rlpc --delete --exclude=/.mobile --exclude=/apps/android/.gradle --exclude=/dist "$stage/" ./
if [[ ! -e .mobile ]]; then ln -s "$HOME/Projects/GiliGili/.mobile" .mobile; fi

echo "[构建] 正在构建 Android x86_64 release…"
GILIGILI_TABLET_PREVIEW=1 scripts/mobile/dev build release x86_64
serial=emulator-5588
apk=dist/GiliGili-release-x86_64.apk
if [[ $(scripts/mobile/dev run adb -s "$serial" shell getprop ro.boot.qemu.avd_name) != GiliGiliTablet ]]; then
    echo "未找到 GiliGiliTablet，已取消安装。" >&2
    exit 1
fi
echo "[安装] 正在覆盖安装并启动 GiliGili…"
if ! result=$(scripts/mobile/dev install "$serial" "$apk" 2>&1); then
    echo "$result" >&2
    if [[ $result == *INSTALL_FAILED_UPDATE_INCOMPATIBLE* ]]; then
        echo "已安装版本的签名不兼容，已保留原应用和数据。请检查构建机上的签名配置。" >&2
        exit 65
    fi
    exit 1
fi
echo "$result"
echo "[校验] 正在比对已安装的 APK…"
installed=$(scripts/mobile/dev run adb -s "$serial" shell 'pm path io.github.giligili | sed -n "s/^package://p" | xargs sha256sum')
if [[ ${installed%% *} != "$(sha256sum "$apk" | cut -d' ' -f1)" ]]; then
    echo "平板上的 APK 与本次构建不一致。" >&2
    exit 1
fi
echo "平板 release 已更新，APK 校验通过。"
BUILD
    )
    "${remote[@]}" "$build" < "$archive"
)

echo "正在检查 pc 上的平板模拟器和串流服务…"
"${remote[@]}" bash -se -- "${1:-open}" <<'REMOTE'
set -euo pipefail
cd ~/Projects/GiliGili
serial=emulator-5588
web="$HOME/.local/share/phoneconfig/ace3/ws-scrcpy/dist"
config="$XDG_RUNTIME_DIR/giligili-tablet-web.yaml"

if ! systemctl --user is-active --quiet giligili-tablet-avd &&
   ! scripts/mobile/dev run adb devices | grep "^${serial}[[:space:]]" >/dev/null; then
    echo "正在启动 GiliGiliTablet…"
    systemd-run --user --collect --unit=giligili-tablet-avd --working-directory="$PWD" \
        "$PWD/scripts/mobile/dev" avd tablet
fi
timeout 150 scripts/mobile/dev wait "$serial" 120 || {
    echo "模拟器未就绪，请检查 pc 上的 giligili-tablet-avd 日志。" >&2
    exit 1
}
if ! scripts/mobile/dev run adb -s "$serial" emu avd name | tr -d '\r' | grep -x GiliGiliTablet >/dev/null; then
    echo "$serial 不是 GiliGiliTablet，已停止启动。" >&2
    exit 1
fi

if ! systemctl --user is-active --quiet giligili-tablet-web; then
    printf '%s\n' 'server:' '  - secure: false' '    host: 127.0.0.1' '    port: 18088' > "$config"
    systemd-run --user --collect --unit=giligili-tablet-web --working-directory="$web" \
        --setenv="WS_SCRCPY_CONFIG=$config" --setenv="WS_SCRCPY_ADB_SERIAL=$serial" \
        --setenv=ADB_PORT=5097 --setenv=ANDROID_ADB_SERVER_PORT=5097 --setenv=ADB_SERVER_SOCKET=tcp:localhost:5097 \
        --setenv="PATH=$PWD/.mobile/toolchains/sdk/platform-tools:/usr/bin:/bin" /usr/bin/node index.js
fi

if [[ $1 == open ]] && ! scripts/mobile/dev run adb -s "$serial" shell -n dumpsys window | grep 'mCurrentFocus=.*io.github.giligili/' >/dev/null; then
    scripts/mobile/dev run adb -s "$serial" shell -n am start -W -n io.github.giligili/com.longbridge.nsh.MainActivity
fi
REMOTE

if [[ ${1-} == release ]]; then
    update_release
    if [[ ${GILIGILI_TABLET_WEB:-0} == 1 ]]; then exit 0; fi
fi

ready() {
    curl --noproxy '*' -fs --max-time 2 "$1" | grep -F "$2" >/dev/null
}

echo "正在连接本机验收台…"
if ! ready http://127.0.0.1:18088/ 'WS scrcpy' && ! ssh -S "/tmp/giligili-tablet-18088-$UID.sock" -O check pc 2>/dev/null; then
    ssh -o BatchMode=yes -o ConnectTimeout=8 -o ExitOnForwardFailure=yes \
        -o ServerAliveInterval=30 -o ServerAliveCountMax=3 -M -S "/tmp/giligili-tablet-18088-$UID.sock" \
        -fNT -L 127.0.0.1:18088:127.0.0.1:18088 pc
fi
if ! ready "$url" '平板验收 · GiliGili' && ! launchctl list "$label" >/dev/null 2>&1; then
    mkdir -p "$logs"
    launchctl submit -l "$label" -o "$logs/tablet-review.log" -e "$logs/tablet-review-error.log" \
        -- "$(command -v node)" "$PWD/scripts/mobile/tablet/server.mjs" pc
fi

for _ in {1..30}; do
    if ready http://127.0.0.1:18088/ 'WS scrcpy' && ready "$url" '平板验收 · GiliGili'; then
        echo "平板验收台已就绪 $url"
        open -a "Google Chrome" "$url"
        exit 0
    fi
    sleep 0.5
done
echo "验收台未就绪，请检查 pc 的 giligili-tablet-web 服务和 $logs/tablet-review-error.log。" >&2
exit 1
