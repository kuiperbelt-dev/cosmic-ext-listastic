#!/bin/bash
# Screenshots of the window in a virtual desktop (vdesk), dark and light, with made-up demo data.
#
#   [SIZE=2200x1440 SCALE=2 CORNERS=square] tools/screenshots.sh OUTDIR [SCENE...]    scenes: today list-detail quick-add quick-add-google paste-list row-edit list-drawer section-new section-edit
#                                               settings shortcuts about first-run no-lists search search-none long lists (none = all)
#
# Needs a release build. Nothing here touches the live desktop: the app gets its own Wayland socket, an empty HOME
# and a frozen clock (Monday 2026-12-21, 8:00 AM).
set -euo pipefail
HERE=$(cd "$(dirname "$0")" && pwd)
REPO=$(dirname "$HERE")
BIN=${BIN:-$REPO/target/release/cosmic-ext-listastic}
OUT=${1:?usage: screenshots.sh OUTDIR [SCENE...]}
shift || true
SCENES=${*:-today list-detail quick-add quick-add-google paste-list row-edit list-drawer section-new section-edit settings shortcuts about first-run no-lists search search-none long}
SIZE=${SIZE:-1100x720}
SCALE=${SCALE:-1}
[ -x "$BIN" ] || { echo "build first: cargo build --release" >&2; exit 1; }
mkdir -p "$OUT"
OUT=$(cd "$OUT" && pwd)
export VDESK_NAME=${VDESK_NAME:-listastic-shots}
WORK=$(mktemp -d "${TMPDIR:-/tmp}/listastic-shots.XXXXXX")
APP_PID=""
cleanup() {
    [ -z "$APP_PID" ] || kill "$APP_PID" 2> /dev/null || true
    vdesk stop > /dev/null 2>&1 || true
    rm -rf "$WORK"
}
trap cleanup EXIT

for theme in dark light; do
    vdesk start "$SIZE" > /dev/null 2>&1 || { echo "vdesk did not start" >&2; exit 1; }
    vdesk sh swaymsg -q output '*' scale "$SCALE"
    SOCK=$XDG_RUNTIME_DIR/$(sed -n 's/^WAYLAND_DISPLAY=//p' "$XDG_RUNTIME_DIR/vdesk-$VDESK_NAME/env")
    BUS=$(sed -n 's/^DBUS_SESSION_BUS_ADDRESS=//p' "$XDG_RUNTIME_DIR/vdesk-$VDESK_NAME/env")
    mkdir -p "$WORK/home/.config/cosmic/com.system76.CosmicTheme.Mode/v1"
    [ "$theme" = dark ] && v=true || v=false
    echo -n "$v" > "$WORK/home/.config/cosmic/com.system76.CosmicTheme.Mode/v1/is_dark"
    echo -n false > "$WORK/home/.config/cosmic/com.system76.CosmicTheme.Mode/v1/auto_switch"
    if [ "${CORNERS:-}" = square ]; then
        radii="radius_0: (0.0, 0.0, 0.0, 0.0)"
        for size in xs s m l xl; do radii+=", radius_$size: (2.0, 2.0, 2.0, 2.0)"; done
        for c in Dark Light; do
            mkdir -p "$WORK/home/.config/cosmic/com.system76.CosmicTheme.$c/v1"
            echo -n "($radii)" > "$WORK/home/.config/cosmic/com.system76.CosmicTheme.$c/v1/corner_radii"
        done
    fi
    for scene in $SCENES; do
        env -i PATH="$PATH" HOME="$WORK/home" XDG_CONFIG_HOME="$WORK/home/.config" XDG_RUNTIME_DIR="$XDG_RUNTIME_DIR" \
            WAYLAND_DISPLAY="$SOCK" DBUS_SESSION_BUS_ADDRESS="$BUS" COSMIC_DISABLE_DIRECT_SCANOUT=1 KUIPERBELT_LOG=stderr LISTASTIC_NOW=2026-12-21T08:00 LANG=en_US.UTF-8 \
            LISTASTIC_SCENE="$scene" "$BIN" --demo > "$WORK/app.log" 2>&1 &
        APP_PID=$!
        for _ in $(seq 100); do grep -q started "$WORK/app.log" && break; sleep 0.1; done
        sleep 1.5
        vdesk shot "$OUT/$scene-$theme.png" > /dev/null
        kill "$APP_PID" 2> /dev/null || true
        wait "$APP_PID" 2> /dev/null || true
        APP_PID=""
    done
    vdesk stop > /dev/null 2>&1 || true
done
echo "screenshots in $OUT"
