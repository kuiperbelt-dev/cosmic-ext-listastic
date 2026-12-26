#!/bin/bash
# A private Evolution Data Server for tests and screenshots. Nothing here touches the user's own
# session, calendars, accounts or keyring.
#
# What it starts, all inside one scratch folder (calendar-rig-XXXXXX under $TMPDIR or /tmp):
#   - a D-Bus daemon from its own --config-file: its own socket, and no service folders but ours,
#     which name only the EDS source registry and calendar factory (no prompter, no GOA, no keyring)
#   - EDS itself, started by that bus on first use, with HOME and XDG_* inside the scratch folder
#   - calendars on the local backend with made-up events in March 2027 (see `seed`)
#
# Commands (`start` prints the bus address first, and the scratch folder on its last line):
#   test-eds.sh check                  fail, naming what to install, unless every tool is present
#   test-eds.sh start [--empty] [--account]
#                                      start everything; --empty seeds no calendars; --account makes the
#                                      seeded account one of a fake Online Accounts (tools/fake-goa.py)
#   test-eds.sh env DIR                the scratch folder's environment as VAR=value lines
#   test-eds.sh ctl DIR COMMAND        eds-stop (SIGTERM), eds-kill (SIGKILL), pids,
#                                      attention true|false (the fake account needs a new sign-in),
#                                      exec PROGRAM ARGS... (run a program in the rig's environment)
#   test-eds.sh stop DIR               stop every process by pid and delete the scratch folder
#   test-eds.sh run [--empty] -- PROGRAM ARGS...
#                                      start, run PROGRAM with the private environment, stop
#   test-eds.sh test [cargo test args] the eds-calendar crate's rig tests (each starts its own rig, about
#                                      8 minutes); RIG_ALL=1 runs the failure tests on every kind of edit
#   test-eds.sh test-alerts [args]     the alert service's rig tests (a few minutes: one waits out a snooze)
#

# ACCOUNT_NAME sets the seeded account's name. HOME and every XDG folder are inside the scratch folder.
# KEEP=1 leaves the folder after `stop` and `run`.
set -euo pipefail

HERE=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
REPO=$(dirname "$HERE")
REAL_HOME=$(getent passwd "$(id -u)" | cut -d: -f6)
REAL_UID=$(id -u)
LIBEXEC=/usr/libexec
MARKER=.calendar-rig-scratch

ts() { date +%H:%M:%S.%3N; }
say() { echo "$(ts) rig: $*" >&2; }
die() { echo "$(ts) rig: $*" >&2; exit 1; }

doc_mounted() { grep -q " /run/user/$REAL_UID/doc " /proc/self/mountinfo; }
# The Flatpak document portal's mount belongs to the live session; a lost mount breaks every Flatpak.
DOC_WAS_MOUNTED=0
doc_check() {
    if [ "$DOC_WAS_MOUNTED" = 1 ] && ! doc_mounted; then
        die "/run/user/$REAL_UID/doc is no longer mounted: stop and report this"
    fi
}
doc_note() { if doc_mounted; then DOC_WAS_MOUNTED=1; fi; }

check_tools() {
    local missing=0
    need() { echo "missing: $1. Install: $2" >&2; missing=1; }
    command -v dbus-daemon >/dev/null || need dbus-daemon "sudo apt install dbus-daemon"
    command -v pgrep >/dev/null || need pgrep "sudo apt install procps"
    [ -x $LIBEXEC/evolution-source-registry ] || need evolution-source-registry "sudo apt install evolution-data-server"
    [ -x $LIBEXEC/evolution-calendar-factory ] || need evolution-calendar-factory "sudo apt install evolution-data-server"
    [ -x $LIBEXEC/evolution-calendar-factory-subprocess ] || need evolution-calendar-factory-subprocess "sudo apt install evolution-data-server"
    [ "$missing" = 0 ] || exit 1
}

# What the made-up servers need besides. Without it one of them breaks off in the middle of a request, which
# looks like a fault of EDS.
check_python() {
    local missing=0
    need_python() { python3 -c "$1" 2>/dev/null || { echo "missing: $2. Install: sudo apt install $3" >&2; missing=1; }; }
    need_python 'import dateutil.rrule' "Python's dateutil" python3-dateutil
    need_python 'from gi.repository import Gio' "Python's gi" python3-gi
    need_python 'import zoneinfo; zoneinfo.ZoneInfo("America/New_York")' "the time zones" tzdata
    [ "$missing" = 0 ] || exit 1
}

# ---------------------------------------------------------------------------------------------
# Scratch folder safety

scratch_ok() {
    local d=$1 real
    [ -n "$d" ] && [ -d "$d" ] || die "no scratch folder: '$d'"
    real=$(cd "$d" && pwd -P)
    case "$real" in
        */calendar-rig-??????*) ;;
        *) die "refusing: $real is not a calendar-rig-* folder" ;;
    esac
    [ -f "$real/$MARKER" ] || die "refusing: $real has no $MARKER"
    case "$REAL_HOME/" in
        "$real"/*) die "refusing: the scratch folder contains the real home" ;;
    esac
    [ "$real" != "$REAL_HOME" ] || die "refusing: the scratch folder is the real home"
    echo "$real"
}

# Prints the private environment, one VAR=value per line.
env_lines() {
    local d=$1
    cat <<EOF
EDS_RIG_DIR=$d
HOME=$d/home
XDG_CONFIG_HOME=$d/config
XDG_DATA_HOME=$d/data
XDG_CACHE_HOME=$d/cache
XDG_STATE_HOME=$d/state
XDG_RUNTIME_DIR=$d/run
TMPDIR=$d/tmp
DBUS_SESSION_BUS_ADDRESS=unix:path=$d/run/bus
DBUS_SYSTEM_BUS_ADDRESS=unix:path=$d/no-system-bus
GSETTINGS_BACKEND=memory
GIO_USE_VFS=local
GVFS_DISABLE_FUSE=1
NO_AT_BRIDGE=1
LANG=C.UTF-8
EOF
}

# Stops if the private bus could be the live one or the folders are not scratch.
guard_env() {
    local d=$1 line k v
    while IFS= read -r line; do
        k=${line%%=*}; v=${line#*=}
        case "$k" in
            HOME|XDG_*|TMPDIR) case "$v" in "$d"/*) ;; *) die "refusing: $k=$v is outside the scratch folder" ;; esac ;;
        esac
    done < <(env_lines "$d")
    local bus="unix:path=$d/run/bus"
    case "$bus" in
        *"/run/user/"*) die "refusing: the bus address looks like the live one: $bus" ;;
    esac
    [ "$bus" != "${REAL_BUS:-}" ] || die "refusing: the bus address is the live one"
    [ "$d/home" != "$REAL_HOME" ] || die "refusing: HOME is the real home"
    say "bus $bus"
}

run_in_env() {
    local d=$1; shift
    local args=() line
    while IFS= read -r line; do args+=("$line"); done < <(env_lines "$d")
    env -i PATH="$PATH" CARGO_HOME="${CARGO_HOME:-$REAL_HOME/.cargo}" RUSTUP_HOME="${RUSTUP_HOME:-$REAL_HOME/.rustup}" \
        "${args[@]}" "$@"
}

# ---------------------------------------------------------------------------------------------
# Processes

descendants() {
    local kid
    for kid in $(pgrep -P "$1" 2>/dev/null || true); do
        echo "$kid"
        descendants "$kid"
    done
}

alive() { kill -0 "$1" 2>/dev/null; }

kill_pids() { # SIGNAL PID...
    local sig=$1; shift
    local p
    for p in "$@"; do kill "-$sig" "$p" 2>/dev/null || true; done
}

wait_gone() { # seconds PID...
    local limit=$1; shift
    local i p any
    for ((i = 0; i < limit * 20; i++)); do
        any=0
        for p in "$@"; do if alive "$p"; then any=1; fi; done
        [ "$any" = 0 ] && return 0
        sleep 0.05
    done
    return 1
}

# The processes the bus started: the services that run-service recorded, and everything below them.
eds_pids() {
    local f p
    for f in "$1"/pids/evolution-*; do
        [ -f "$f" ] || continue
        p=$(cat "$f")
        if [ -n "$p" ] && alive "$p"; then
            echo "$p"
            descendants "$p"
        fi
    done
}

stop_eds() { # DIR SIGNAL
    local pids
    pids=$(eds_pids "$1")
    [ -n "$pids" ] || return 0
    # shellcheck disable=SC2086
    kill_pids "$2" $pids
    # shellcheck disable=SC2086
    wait_gone 10 $pids || { kill_pids KILL $pids; wait_gone 5 $pids || true; }
}

# ---------------------------------------------------------------------------------------------
# Fixture: made-up calendars and task lists in March 2027. Times are America/New_York.

source_file() { # UID NAME PARENT SECTION COLOR ORDER [ENABLED]
    {
        echo "[Data Source]"
        echo "DisplayName=$2"
        echo "Enabled=${7:-true}"
        [ -n "$3" ] && echo "Parent=$3"
        echo
        echo "[$4]"
        echo "BackendName=local"
        [ -n "$5" ] && echo "Color=$5"
        echo "Order=$6"
    } >"$XDG_CONFIG_HOME/evolution/sources/$1.source"
}

ics() { # UID BODY...: writes calendar.ics for a source
    local dir=$XDG_DATA_HOME/evolution/calendar/$1
    mkdir -p "$dir"
    {
        printf 'BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//rig//EN\r\n'
        shift
        printf '%b' "$*"
        printf 'END:VCALENDAR\r\n'
    } >"$dir/calendar.ics"
}

seed() {
    local NY=';TZID=America/New_York'
    printf '[Data Source]\nDisplayName=%s\nEnabled=true\n' "${ACCOUNT_NAME:-river@example.test}" >"$XDG_CONFIG_HOME/evolution/sources/rig-acct.source"
    source_file rig-work "Work" rig-acct Calendar '#E66100' 1
    source_file rig-family "Family" rig-acct Calendar '#33d17a' 2
    source_file rig-off "Hidden" rig-acct Calendar '#9141ac' 3 false
    source_file rig-holidays "Holidays" rig-acct Calendar '#3584e4' 4
    source_file rig-chores "Chores" rig-acct "Task List" '#f6d32d' 5
    source_file rig-errands "Errands" rig-acct "Task List" '#c061cb' 6

    ics rig-work \
"BEGIN:VEVENT\r\nUID:standup\r\nSUMMARY:Standup\r\nDTSTART$NY:20270301T090000\r\nDTEND$NY:20270301T091500\r\nRRULE:FREQ=WEEKLY;BYDAY=MO,TU,WE,TH,FR\r\nEXDATE$NY:20270303T090000\r\nATTENDEE;CN=Priya Nand;PARTSTAT=ACCEPTED:mailto:priya@example.test\r\nBEGIN:VALARM\r\nACTION:DISPLAY\r\nTRIGGER:-PT5M\r\nEND:VALARM\r\nEND:VEVENT\r\n\
BEGIN:VEVENT\r\nUID:standup\r\nRECURRENCE-ID$NY:20270304T090000\r\nSUMMARY:Standup\r\nDTSTART$NY:20270304T100000\r\nDTEND$NY:20270304T101500\r\nEND:VEVENT\r\n\
BEGIN:VEVENT\r\nUID:review\r\nSUMMARY:Quarterly design review\r\nLOCATION:Harbor Room\r\nDESCRIPTION:Agenda: Q2 roadmap\\, sidebar redesign.\r\nDTSTART$NY:20270311T100000\r\nDTEND$NY:20270311T113000\r\nORGANIZER;CN=Tomas Reyes:mailto:tomas@example.test\r\nATTENDEE;CN=Tomas Reyes;PARTSTAT=ACCEPTED:mailto:tomas@example.test\r\nATTENDEE;CN=Priya Nand;PARTSTAT=ACCEPTED:mailto:priya@example.test\r\nATTENDEE;CN=Lena Holt;PARTSTAT=TENTATIVE:mailto:lena@example.test\r\nATTENDEE;PARTSTAT=NEEDS-ACTION:mailto:river@example.test\r\nX-GOOGLE-CONFERENCE:https://meet.example.test/qdr-4821\r\nBEGIN:VALARM\r\nACTION:DISPLAY\r\nTRIGGER:-PT15M\r\nEND:VALARM\r\nEND:VEVENT\r\n"
    ics rig-family \
"BEGIN:VEVENT\r\nUID:dinner\r\nSUMMARY:Family dinner\r\nDTSTART$NY:20270307T170000\r\nDTEND$NY:20270307T190000\r\nEND:VEVENT\r\n\
BEGIN:VEVENT\r\nUID:break\r\nSUMMARY:Spring break\r\nDTSTART;VALUE=DATE:20270308\r\nDTEND;VALUE=DATE:20270311\r\nEND:VEVENT\r\n"
    ics rig-off \
"BEGIN:VEVENT\r\nUID:secret\r\nSUMMARY:Hidden calendar event\r\nDTSTART$NY:20270309T130000\r\nDTEND$NY:20270309T140000\r\nEND:VEVENT\r\n"
    ics rig-holidays \
"BEGIN:VEVENT\r\nUID:patrick\r\nSUMMARY:Spring festival\r\nDTSTART;VALUE=DATE:20270317\r\nDTEND;VALUE=DATE:20270318\r\nEND:VEVENT\r\n"
    chmod 0444 "$XDG_DATA_HOME/evolution/calendar/rig-holidays/calendar.ics"
    # The registry creates the "Personal" calendar itself; its events live in the "system" folder.
    ics system \
"BEGIN:VEVENT\r\nUID:dentist\r\nSUMMARY:Dentist\r\nDTSTART$NY:20270309T110000\r\nDTEND$NY:20270309T120000\r\nEND:VEVENT\r\n"
}

# UID BODY...: writes tasks.ics for a task list source
todos() {
    local dir=$XDG_DATA_HOME/evolution/tasks/$1
    mkdir -p "$dir"
    {
        printf 'BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//rig//EN\r\n'
        shift
        printf '%b' "$*"
        printf 'END:VCALENDAR\r\n'
    } >"$dir/tasks.ics"
}

seed_tasks() {
    local NY=";TZID=America/New_York"
    todos rig-chores \
"BEGIN:VTODO\r\nUID:dishes\r\nDTSTAMP:20270301T080000Z\r\nSUMMARY:Do the dishes\r\nDUE;VALUE=DATE:20270305\r\nSTATUS:NEEDS-ACTION\r\nX-PINNED:true\r\nEND:VTODO\r\n\
BEGIN:VTODO\r\nUID:trip\r\nDTSTAMP:20270301T080000Z\r\nSUMMARY:Plan the trip\r\nDESCRIPTION:Ask Dana about dates.\r\nPRIORITY:1\r\nCATEGORIES:travel\r\nX-FUTURE-APP:keep-me\r\nX-COSMIC-LISTASTIC-SECTION:Planning\r\nSTATUS:NEEDS-ACTION\r\nEND:VTODO\r\n\
BEGIN:VTODO\r\nUID:flights\r\nDTSTAMP:20270301T080000Z\r\nSUMMARY:Book flights\r\nRELATED-TO:trip\r\nSTATUS:COMPLETED\r\nCOMPLETED:20270302T120000Z\r\nPERCENT-COMPLETE:100\r\nEND:VTODO\r\n\
BEGIN:VTODO\r\nUID:bill\r\nDTSTAMP:20270301T080000Z\r\nSUMMARY:Pay the water bill\r\nDUE$NY:20270310T090000\r\nRRULE:FREQ=MONTHLY\r\nSTATUS:NEEDS-ACTION\r\nBEGIN:VALARM\r\nACTION:DISPLAY\r\nTRIGGER;RELATED=END:-PT30M\r\nEND:VALARM\r\nEND:VTODO\r\n"
    todos rig-errands \
"BEGIN:VTODO\r\nUID:post\r\nDTSTAMP:20270301T080000Z\r\nSUMMARY:Post the parcel\r\nSTATUS:NEEDS-ACTION\r\nEND:VTODO\r\n"
}

write_services() {
    local d=$1 svc name exe
    for svc in "Sources5 evolution-source-registry" "Calendar8 evolution-calendar-factory"; do
        name=${svc%% *}; exe=${svc##* }
        cat >"$d/services/org.gnome.evolution.dataserver.$name.service" <<EOF
[D-BUS Service]
Name=org.gnome.evolution.dataserver.$name
Exec=$d/bin/run-service $exe $LIBEXEC/$exe
EOF
    done
}

# Turns the seeded account into the fake Online Accounts' account "rig_goa".
seed_account() {
    printf '\n[Collection]\nBackendName=none\nCalendarEnabled=true\n\n[GNOME Online Accounts]\nAccountId=rig_goa\n' \
        >>"$XDG_CONFIG_HOME/evolution/sources/rig-acct.source"
}

start_goa() { # DIR
    local d=$1 args=() line i
    while IFS= read -r line; do args+=("$line"); done < <(env_lines "$d")
    nohup setsid env -i PATH="$PATH" ACCOUNT_NAME="${ACCOUNT_NAME:-}" "${args[@]}" \
        python3 -I -W ignore "$HERE/fake-goa.py" rig_goa=Google >"$d/fake-goa.log" 2>&1 </dev/null &
    echo $! >"$d/pids/fake-goa"
    for ((i = 0; i < 100; i++)); do grep -q ready "$d/fake-goa.log" && return 0; sleep 0.05; done
    { cat "$d/fake-goa.log" >&2; say "the fake Online Accounts did not start"; return 1; }
}

cmd_start() {
    local empty=0 account=0
    while [ $# -gt 0 ]; do
        case "$1" in
            --empty) empty=1; shift ;;
            --account) account=1; shift ;;
            *) die "unknown start option $1" ;;
        esac
    done
    check_tools
    doc_note
    local base=${TMPDIR:-/tmp}
    local d
    d=$(mktemp -d "$base/calendar-rig-XXXXXX")
    : >"$d/$MARKER"
    chmod 700 "$d"
    d=$(scratch_ok "$d")
    REAL_BUS=${DBUS_SESSION_BUS_ADDRESS:-}
    guard_env "$d"

    mkdir -p "$d"/{home,config/evolution/sources,data,cache,state,run,tmp,bin,services,pids}
    chmod 700 "$d/run"

    cat >"$d/bus.conf" <<EOF
<!DOCTYPE busconfig PUBLIC "-//freedesktop//DTD D-Bus Bus Configuration 1.0//EN"
 "http://www.freedesktop.org/standards/dbus/1.0/busconfig.dtd">
<busconfig>
  <type>session</type>
  <listen>unix:path=$d/run/bus</listen>
  <auth>EXTERNAL</auth>
  <servicedir>$d/services</servicedir>
  <policy context="default">
    <allow send_destination="*" eavesdrop="true"/>
    <allow eavesdrop="true"/>
    <allow own="*"/>
  </policy>
</busconfig>
EOF
    cat >"$d/bin/run-service" <<'EOF'
#!/bin/sh
# Records the pid, then becomes the service.
echo $$ > "$EDS_RIG_DIR/pids/$1"
shift
exec "$@"
EOF
    chmod +x "$d/bin/run-service"
    write_services "$d"

    if [ "$empty" = 0 ]; then
        export XDG_CONFIG_HOME=$d/config XDG_DATA_HOME=$d/data
        seed
        seed_tasks
        [ "$account" = 0 ] || seed_account
    fi

    local args=() line
    while IFS= read -r line; do args+=("$line"); done < <(env_lines "$d")
    nohup setsid env -i PATH="$PATH" "${args[@]}" \
        dbus-daemon --config-file="$d/bus.conf" --nofork --nopidfile >"$d/dbus-daemon.log" 2>&1 </dev/null &
    echo $! >"$d/pids/dbus-daemon"
    local i
    for ((i = 0; i < 100; i++)); do [ -S "$d/run/bus" ] && break; sleep 0.05; done
    [ -S "$d/run/bus" ] || die "the private bus did not start; see $d/dbus-daemon.log"

    [ "$account" = 0 ] || start_goa "$d" || { cmd_stop "$d"; exit 1; }

    # Wake the registry and the factory so the first read does not pay for their start.
    run_in_env "$d" busctl --user call org.gnome.evolution.dataserver.Sources5 \
        /org/gnome/evolution/dataserver/SourceManager org.freedesktop.DBus.Peer Ping >/dev/null 2>&1 || true
    doc_check
    say "started"
    echo "$d"
}

cmd_ctl() {
    local d
    d=$(scratch_ok "$1"); shift
    case "$1" in
        eds-stop) stop_eds "$d" TERM ;;
        eds-kill) stop_eds "$d" KILL ;;
        exec) shift; run_in_env "$d" "$@" ;;
        attention)
            run_in_env "$d" busctl --user call org.gnome.OnlineAccounts /org/cosmic_ext/FakeGoa \
                org.cosmic_ext.FakeGoa SetAttention sb rig_goa "$2" ;;
        pids)
            local f
            for f in "$d"/pids/*; do echo "$(basename "$f") $(cat "$f")"; done
            eds_pids "$d" ;;
        *) die "unknown ctl command $1" ;;
    esac
}

cmd_stop() {
    local d
    d=$(scratch_ok "$1")
    local pids=() f p
    pids+=($(eds_pids "$d"))
    for f in "$d"/pids/*; do
        [ -f "$f" ] || continue
        p=$(cat "$f")
        [ -n "$p" ] && pids+=("$p")
    done
    pids+=($(eds_pids "$d"))
    if [ ${#pids[@]} -gt 0 ]; then
        kill_pids TERM "${pids[@]}"
        wait_gone 8 "${pids[@]}" || { kill_pids KILL "${pids[@]}"; wait_gone 5 "${pids[@]}" || true; }
    fi
    if [ "${KEEP:-0}" != 1 ]; then
        # scratch_ok has checked the name and the marker. A read-only calendar file needs its folder writable.
        chmod -R u+w "$d" 2>/dev/null || true
        rm -rf -- "$d"
    fi
    doc_check
}

cmd_run() {
    local start_args=()
    while [ $# -gt 0 ] && [ "$1" != -- ]; do start_args+=("$1"); shift; done
    [ "${1:-}" = -- ] || die "usage: run [--empty] -- PROGRAM ARGS..."
    shift
    [ $# -gt 0 ] || die "no program given"
    local out d
    out=$(cmd_start "${start_args[@]}")
    d=$(echo "$out" | tail -n 1)
    trap 'cmd_stop "$d"' EXIT
    local rc=0
    run_in_env "$d" "$@" || rc=$?
    exit $rc
}

cmd_test() {
    check_tools
    check_python
    cd "$REPO"
    # cargo and the rigs it starts keep the real HOME; every rig makes its own scratch folder.
    cargo test -p eds-calendar --features rig --test rig --test rig_tasks --test rig_task_writes --test rig_following --test rig_undo --test rig_series --test rig_safe --test rig_kept --test rig_others --test rig_reset --test rig_spread --test rig_waiting --test rig_half --test rig_move --test rig_rules --test rig_invite --test rig_watch --test rig_health --test rig_color --test rig_evolution --test rig_slow --test rig_lost "$@" -- --test-threads=1
}

cmd_test_alerts() {
    check_tools
    check_python
    cd "$REPO"
    cargo test -p cosmic-ext-alerts --features rig --test rig_alerts "$@" -- --test-threads=3
}

case "${1:-}" in
    check) check_tools; check_python; say "all tools present" ;;
    start) shift; cmd_start "$@" ;;
    env) shift; d=$(scratch_ok "$1"); env_lines "$d" ;;
    ctl) shift; cmd_ctl "$@" ;;
    stop) shift; cmd_stop "$1" ;;
    run) shift; cmd_run "$@" ;;
    test) shift; cmd_test "$@" ;;
    test-alerts) shift; cmd_test_alerts "$@" ;;
    *) sed -n '2,25p' "${BASH_SOURCE[0]}" | sed 's/^# \{0,1\}//'; exit 2 ;;
esac
