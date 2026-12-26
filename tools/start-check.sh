#!/bin/bash
# The window's start against a task list whose server answers slowly, on a private EDS in vdesk: a first start with
# nothing kept, the next one, which draws what the first kept, and a start with no EDS at all. Times are printed.
#
#   tools/start-check.sh [SHOTDIR]    needs `cargo build --release`
#
# env: VINPUT = path of vinput.py (vinput-send.py beside it), THEMES (default "dark light"), DELAY (seconds, default 2) holds back every answer of
# the server. Coordinates are for a 1100x720 window. Nothing here touches the live desktop, session bus or data.
set -euo pipefail
HERE=$(cd "$(dirname "$0")" && pwd)
REPO=$(dirname "$HERE")
EDS=$REPO/vendor/cosmic-ext-eds
BIN=${BIN:-$REPO/target/release/cosmic-ext-listastic}
export VDESK_NAME=${VDESK_NAME:-listastic-start}
SHOTS=${1:-}
[ -z "$SHOTS" ] || { mkdir -p "$SHOTS"; SHOTS=$(cd "$SHOTS" && pwd); }
unset WAYLAND_DISPLAY DISPLAY DBUS_SESSION_BUS_ADDRESS
DELAY=${DELAY:-2}

say() { echo "$(date +%H:%M:%S.%3N) $*" >&2; }
die() { say "FAIL: $*"; exit 1; }
command -v vdesk > /dev/null || die "vdesk is not installed"
[ -x "$BIN" ] || die "build first: cargo build --release ($BIN)"
VINPUT=${VINPUT:-$REPO/tools/vinput.py}
[ -f "$VINPUT" ] || die "no vinput.py at $VINPUT"
[ -x "$EDS/tools/test-eds.sh" ] || die "no $EDS/tools/test-eds.sh"

WORK=$(mktemp -d "${TMPDIR:-/tmp}/listastic-start.XXXXXX")
PIDS=()
RIG=""
APP=""
cleanup() {
    local p
    for p in "${PIDS[@]}" $APP; do kill "$p" 2> /dev/null || true; done
    vdesk stop > /dev/null 2>&1 || true
    [ -z "$RIG" ] || "$EDS/tools/test-eds.sh" stop "$RIG" > /dev/null 2>&1 || true
    rm -rf "${WORK:?}"
}
trap cleanup EXIT

PASS=0
check() { # NAME COMMAND...
    local name=$1; shift
    if "$@"; then PASS=$((PASS + 1)); say "ok   $name"; else say "FAIL $name"; tail -20 "$LOG" >&2; exit 1; fi
}
shot() { [ -z "$SHOTS" ] || vdesk shot "$SHOTS/$1.png" > /dev/null; }
now_ms() { local t=${EPOCHREALTIME/[.,]/}; echo $((t / 1000)); }
logged() { grep -q -- "$1" "$LOG"; }
not_logged() { ! logged "$1"; }
wait_for() { local i; for ((i = 0; i < $2 * 10; i++)); do if "${@:3}"; then return 0; fi; sleep 0.1; done; return 1; }
wait_log() { wait_for "$1" "$2" logged "$1"; }
took() { sed -n "s/.*$1 after \([0-9]*\) ms.*/\1/p" "$LOG" | head -1; }
within() { [ -n "$1" ] && [ "$1" -le "$2" ]; }
mode_is() { [ "$(stat -c %a "$1")" = "$2" ]; }
vin() { printf '%s\n' "$@" | python3 -I "$(dirname "$VINPUT")/vinput-send.py" "$WORK/vinput.sock"; }
click() { vin "move $1 $2" "wait 0.2" "down" "wait 0.1" "up" "wait 0.5"; }

# A slow CalDAV server with one task list, "Far", and its source in the rig. Its tasks are due on the frozen day.
server() {
    rm -rf "${WORK:?}/far"
    mkdir -p "$WORK/far"
    local i
    for i in $(seq 12); do
        printf 'BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//rig//EN\r\nBEGIN:VTODO\r\nUID:far%s\r\nDTSTAMP:20270301T080000Z\r\nCREATED:20270301T080000Z\r\nSUMMARY:Server task %02d\r\nDUE;VALUE=DATE:20270310\r\nSTATUS:NEEDS-ACTION\r\nEND:VTODO\r\nEND:VCALENDAR\r\n' \
            "$i" "$i" > "$WORK/far/far$i.ics"
    done
    python3 -I "$EDS/tools/fake-caldav.py" --delay "$DELAY" --tasks "$WORK/far" > "$WORK/far.log" 2>&1 &
    PIDS+=("$!")
    wait_for 5 5 test -s "$WORK/far/port" || die "the server did not start"
    printf '[Data Source]\nDisplayName=Far\nEnabled=true\n\n[Task List]\nBackendName=caldav\nColor=#9141ac\n\n[WebDAV Backend]\nResourcePath=/cal/\n\n[Authentication]\nHost=127.0.0.1\nPort=%s\nMethod=none\n\n[Security]\nMethod=none\n\n[Offline]\nStaySynchronized=true\n' \
        "$(cat "$WORK/far/port")" > "$RIG/config/evolution/sources/far.source"
}
# What the server holds as finished, and whether a task of this title reached it.
server_done() { grep -lq "STATUS:COMPLETED" "$WORK"/far/*.ics 2> /dev/null; }
server_has() { grep -q "SUMMARY:$1" "$WORK"/far/*.ics 2> /dev/null; }
untouched() { ! server_done && ! server_has "$1"; }

# start LOG [VAR=value...]: launches the app and waits for its window. Sets WINDOW_MS, from launch to the window.
start() {
    LOG=$1; shift
    : > "$LOG"
    local mapped=$WORK/mapped t0 env=() line
    sleep 0.5
    rm -f "$mapped"
    ( SWAYSOCK=$SWAY timeout 30 swaymsg -t subscribe '["window"]' > /dev/null && now_ms > "$mapped" ) &
    sleep 0.3
    while IFS= read -r line; do env+=("$line"); done < <("$EDS/tools/test-eds.sh" env "$RIG")
    t0=$(now_ms)
    env -i PATH="$PATH" "${env[@]}" TZ=America/New_York LISTASTIC_NOW=2027-03-10T09:41 LISTASTIC_DATA_DIR="$RIG/data/listastic/lists" \
        WAYLAND_DISPLAY="$SOCK" COSMIC_DISABLE_DIRECT_SCANOUT=1 "$@" "$BIN" > "$LOG" 2>&1 &
    APP=$!
    wait_for 30 30 test -s "$mapped" || die "no window"
    WINDOW_MS=$(($(cat "$mapped") - t0))
}
stop_app() { kill "$APP" 2> /dev/null || true; wait "$APP" 2> /dev/null || true; APP=""; }
alive() { kill -0 "$APP" 2> /dev/null; }
# Under a fifth of one core over two seconds, so nothing goes round and round.
ticks() { awk '{ print $14 + $15 }' "/proc/$APP/stat"; }
idle() { local a; a=$(ticks); sleep 2; [ $(($(ticks) - a)) -lt $(($(getconf CLK_TCK) * 2 / 5)) ]; }

vdesk start 1100x720 > /dev/null 2>&1 || die "vdesk did not start"
venv=$XDG_RUNTIME_DIR/vdesk-$VDESK_NAME/env
SOCK=$XDG_RUNTIME_DIR/$(sed -n 's/^WAYLAND_DISPLAY=//p' "$venv")
SWAY=$(sed -n 's/^SWAYSOCK=//p' "$venv")
setsid python3 -I "$VINPUT" "$SOCK" 1100 720 --listen "$WORK/vinput.sock" > "$WORK/vinput.log" 2>&1 < /dev/null &
PIDS+=("$!")
wait_for 5 5 test -S "$WORK/vinput.sock" || die "vinput did not start"

# Positions in the window: the list Far in the sidebar, and the first check circle of the open list.
FAR=(${FAR_X:-80} ${FAR_Y:-392})
CIRCLE=(${CIRCLE_X:-336} ${CIRCLE_Y:-200})

for theme in ${THEMES:-dark light}; do
    [ -z "$RIG" ] || "$EDS/tools/test-eds.sh" stop "$RIG" > /dev/null 2>&1
    RIG=$("$EDS/tools/test-eds.sh" start 2> "$WORK/rig.log" | tail -1)
    mode=$RIG/config/cosmic/com.system76.CosmicTheme.Mode/v1
    mkdir -p "$mode"
    [ "$theme" = dark ] && echo -n true > "$mode/is_dark" || echo -n false > "$mode/is_dark"
    server
    sleep 4 # the registry lists it

    start "$WORK/first-$theme.log"
    say "first start ($theme): window up after $WINDOW_MS ms"
    sleep 0.8
    shot "start-1-first-$theme"
    check "a first start has no copy to draw ($theme)" not_logged "copy shown"
    check "the other lists are read without it ($theme)" wait_log "first list read" 5
    check "the server's list has not answered yet ($theme)" not_logged "all lists answered"
    check "every list answers ($theme)" wait_log "all lists answered" 90
    check "the server's tasks arrive ($theme)" wait_log "tasks: 12 from" 60
    check "a copy is written ($theme)" wait_log "copy saved: [0-9]* lists, 1[6-9] tasks" 30
    say "first start ($theme): store open after $(took 'store opened') ms, first list after $(took 'first list read') ms"
    cache=$RIG/cache/io.github.prestonbrown.cosmic_ext_listastic
    check "the copy's folder is the user's alone ($theme)" mode_is "$cache" 700
    check "the copy is the user's alone ($theme)" mode_is "$cache/shown.json" 600
    sleep 1
    shot "start-3-loaded-$theme"
    check "the window is at rest once everything is read ($theme)" idle
    stop_app

    "$EDS/tools/test-eds.sh" ctl "$RIG" eds-stop
    start "$WORK/second-$theme.log"
    sleep 0.2
    shot "start-2-second-at-once-$theme"
    say "second start ($theme): window up after $WINDOW_MS ms, copy drawn $(took 'copy shown') ms after the app began"
    check "the next start draws the copy within 300 ms ($theme)" within "$(took 'copy shown')" 300
    sleep 0.6
    shot "start-2-second-loading-$theme"
    # The server's list, still the copy: its circle does nothing and a new task stays in the field.
    click "${FAR[@]}"
    click "${CIRCLE[@]}"
    vin "chord ctrl+n" "wait 0.3" "text early bird" "wait 0.3" "key enter" "wait 0.8"
    shot "start-2-second-controls-off-$theme"
    check "the server had not answered when these were tried ($theme)" not_logged "all lists answered"
    check "every list answers again ($theme)" wait_log "all lists answered" 60
    # A write made against the slow server takes this long to reach it.
    sleep $((DELAY * 4))
    check "nothing was written while the list was unread ($theme)" untouched "early bird"
    shot "start-3-fresh-$theme"
    vin "key enter" "wait 0.5"
    check "the task typed while loading is still there to add ($theme)" wait_for 1 30 server_has "early bird"
    click "${CIRCLE[@]}"
    check "the circle works once the list is read ($theme)" wait_for 1 30 server_done
    check "the window stays up ($theme)" alive
    stop_app

    # No EDS: the lists are this computer's files, whatever was kept.
    start "$WORK/none-$theme.log" DBUS_SESSION_BUS_ADDRESS="unix:path=$WORK/no-bus"
    check "without EDS the window uses the files ($theme)" wait_log "Evolution Data Server is not available" 30
    sleep 1
    shot "start-4-no-eds-$theme"
    check "the window stays up without EDS ($theme)" alive
    stop_app
done
say "$PASS checks passed"
