#!/bin/bash
# Drives the real window in a virtual desktop: Ctrl+N, a typed line, Enter, then checks the saved .ics file.
# Needs a release build. Uses a scratch data folder; never touches the live desktop or the real data folder.
set -euo pipefail
HERE=$(cd "$(dirname "$0")" && pwd)
BIN=${BIN:-$(dirname "$HERE")/target/release/cosmic-ext-listastic}
[ -x "$BIN" ] || { echo "FAIL: build first" >&2; exit 1; }
export VDESK_NAME=listastic-e2e
WORK=$(mktemp -d "${TMPDIR:-/tmp}/listastic-e2e.XXXXXX")
PID=""
cleanup() { [ -z "$PID" ] || kill "$PID" 2> /dev/null || true; vdesk stop > /dev/null 2>&1 || true; rm -rf "$WORK"; }
trap cleanup EXIT
say() { echo "$(date +%H:%M:%S.%3N) $*" >&2; }
vdesk start 1100x720 > /dev/null 2>&1
ENVF=$XDG_RUNTIME_DIR/vdesk-$VDESK_NAME/env
SOCK=$XDG_RUNTIME_DIR/$(sed -n 's/^WAYLAND_DISPLAY=//p' "$ENVF")
BUS=$(sed -n 's/^DBUS_SESSION_BUS_ADDRESS=//p' "$ENVF")
mkdir -p "$WORK/home" "$WORK/data"
env -i PATH="$PATH" HOME="$WORK/home" XDG_CONFIG_HOME="$WORK/home/.config" XDG_RUNTIME_DIR="$XDG_RUNTIME_DIR" \
    WAYLAND_DISPLAY="$SOCK" DBUS_SESSION_BUS_ADDRESS="$BUS" LISTASTIC_DATA_DIR="$WORK/data" \
    KUIPERBELT_LOG=stderr LISTASTIC_NOW=2026-12-21T08:00 "$BIN" --files > "$WORK/app.log" 2>&1 &
PID=$!
for _ in $(seq 100); do grep -q started "$WORK/app.log" && break; sleep 0.1; done
sleep 1.5
vdesk sh wtype -M ctrl -k n -m ctrl > /dev/null; sleep 0.5
vdesk type "buy milk tomorrow 9am !! *" > /dev/null; sleep 0.5
vdesk key Return > /dev/null; sleep 1
f=$(ls "$WORK"/data/*/*.ics 2> /dev/null | head -1 || true)
[ -n "$f" ] || { say "FAIL: no reminder file was written"; cat "$WORK/app.log" >&2; exit 1; }
for want in "SUMMARY:buy milk" "DUE:20261222T090000" "PRIORITY:5" "X-PINNED:true"; do
    grep -q "^$want" "$f" || { say "FAIL: $want missing"; cat "$f" >&2; exit 1; }
done
say "PASS: Ctrl+N, typed line and Enter saved a reminder"
