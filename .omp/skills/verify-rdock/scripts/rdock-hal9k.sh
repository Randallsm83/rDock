#!/bin/sh
# Drive rDock on hal9k-win from the Mac checkout.
#   rdock-hal9k.sh stage            ship this checkout's working tree + helper scripts to %TEMP%\verify-rdock\stage
#   rdock-hal9k.sh build            stage, then cargo build --release on hal9k-win (ssh, no desktop)
#   rdock-hal9k.sh doctor           read-only report: console unlocked?, desktop lease, commits, built exe, running docks
#   rdock-hal9k.sh prove [feature]  drive one run in the console session (launch-click | hot-reload | all), pull evidence
#   rdock-hal9k.sh cleanup          delete tasks, stop our docks by PID, release our lease, remove %TEMP%\verify-rdock
# Env: RDOCK_HOST (default hal9k-win), RDOCK_LEASE_OWNER (default verify-rdock; use your agent name),
#      RDOCK_LEASE_WAIT_MINUTES (default 30), RDOCK_DRIVE_TIMEOUT (seconds, default 180), XDG_STATE_HOME,
#      RDOCK_HOLD_SECONDS (test hook, default 0: the console helper stalls this long with the dock up; proves the timeout stop path).
set -eu
HOST=${RDOCK_HOST:-hal9k-win}
OWNER=${RDOCK_LEASE_OWNER:-verify-rdock}
HERE=$(cd "$(dirname "$0")" && pwd)
REPO=$(git -C "$HERE" rev-parse --show-toplevel)
STATE=${XDG_STATE_HOME:-$HOME/.local/state}/verify-rdock
mkdir -p "$STATE/runs"

wtemp() { ssh -o BatchMode=yes "$HOST" "echo %TEMP%" | tr -d '\r'; }               # C:\Users\ranmil\AppData\Local\Temp
scp_path() { printf '/%s' "$(wtemp | tr '\\' '/')/verify-rdock"; }                  # /C:/Users/ranmil/AppData/Local/Temp/verify-rdock
remote() { ssh -o BatchMode=yes "$HOST" "pwsh -NoProfile -NonInteractive -ExecutionPolicy Bypass -File %TEMP%\\verify-rdock\\stage\\scripts\\rdock-remote.ps1 $*"; }
ship_scripts() {  # doctor/prove/cleanup need only the two .ps1 helpers on the remote side
    ssh -o BatchMode=yes "$HOST" "if not exist %TEMP%\\verify-rdock\\stage\\scripts mkdir %TEMP%\\verify-rdock\\stage\\scripts"
    scp -q "$HERE/rdock-remote.ps1" "$HERE/rdock-console.ps1" "$HOST:$(scp_path)/stage/scripts/"
}

stage() {
    tmp=$(mktemp -d)
    mkdir -p "$tmp/stage/src" "$tmp/stage/scripts"
    (cd "$REPO" && git ls-files -co --exclude-standard -- Cargo.toml Cargo.lock src bench | tar -cf - -T -) | tar -xf - -C "$tmp/stage/src"
    cp "$HERE/rdock-remote.ps1" "$HERE/rdock-console.ps1" "$tmp/stage/scripts/"
    {
        echo "mac_head=$(git -C "$REPO" rev-parse HEAD)"
        echo "mac_source_dirty=$(git -C "$REPO" status --porcelain -- Cargo.toml Cargo.lock src bench | tr '\n' ';')"
        echo "staged_at=$(date -u +%Y-%m-%dT%H:%M:%SZ)"
    } > "$tmp/stage/build-info.txt"
    (cd "$tmp" && tar -cf stage.tar stage)
    ssh -o BatchMode=yes "$HOST" "(if exist %TEMP%\\verify-rdock\\stage rmdir /s /q %TEMP%\\verify-rdock\\stage) & (if not exist %TEMP%\\verify-rdock mkdir %TEMP%\\verify-rdock)"
    scp -q "$tmp/stage.tar" "$HOST:$(scp_path)/stage.tar"
    ssh -o BatchMode=yes "$HOST" "cd /d %TEMP%\\verify-rdock && tar -xf stage.tar && del stage.tar && type stage\\build-info.txt"
    rm -rf "$tmp"
}

cmd=${1:-}
case "$cmd" in
stage) stage ;;
build) stage && remote -Action build ;;
doctor) ship_scripts && remote -Action doctor ;;
prove)
    feature=${2:-launch-click}
    run=$(date +%Y%m%d-%H%M%S)-$feature
    ship_scripts
    rc=0
    remote -Action drive -RunId "$run" -Feature "$feature" -LeaseOwner "$OWNER" \
        -LeaseWaitMinutes "${RDOCK_LEASE_WAIT_MINUTES:-30}" -DriveTimeoutSeconds "${RDOCK_DRIVE_TIMEOUT:-180}" \
        -HoldSeconds "${RDOCK_HOLD_SECONDS:-0}" || rc=$?
    scp -rq "$HOST:$(scp_path)/runs/$run" "$STATE/runs/" || echo "evidence pull failed for $run" >&2
    echo "evidence: $STATE/runs/$run (rc=$rc)"
    exit "$rc"
    ;;
cleanup) ship_scripts && remote -Action cleanup -LeaseOwner "$OWNER" ;;
*) sed -n '2,9p' "$0"; exit 2 ;;
esac
