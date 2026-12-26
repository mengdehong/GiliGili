#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")/.."
export PATH="/opt/homebrew/bin:/usr/local/bin:$PATH"
url=http://127.0.0.1:18089/
label=io.giligili.tablet-review
logs="$PWD/.mobile/tmp/logs"

echo "正在检查 pc 上的平板模拟器和串流服务…"
ssh -T -o BatchMode=yes -o ConnectTimeout=8 pc bash -se <<'REMOTE'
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

if ! scripts/mobile/dev run adb -s "$serial" shell -n dumpsys window | grep 'mCurrentFocus=.*io.github.giligili/' >/dev/null; then
    scripts/mobile/dev run adb -s "$serial" shell -n am start -W -n io.github.giligili/com.longbridge.nsh.MainActivity
fi
REMOTE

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
