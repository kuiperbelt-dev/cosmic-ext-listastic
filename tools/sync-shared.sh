#!/usr/bin/env bash
# Refreshes vendor/cosmic-ext-eds, the copy of the code this app shares with others, from the checkout
# beside this repository. The copy is never edited by hand: change the source, commit there, run this.
#
#   tools/sync-shared.sh           copy the source's HEAD commit into vendor/ and rewrite vendor/README.md
#   tools/sync-shared.sh --check   fail, listing the files, when the copy differs from that commit
#
# vendor/search-provider is one crate of Jotmark's repository, taken at the commit named below.
#
# EDS_REPO and PROVIDER_REPO name the checkouts; by default the folders beside this one. Only committed files are
# copied. A missing checkout is a failure in both modes.
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/.."
EDS_REPO=${EDS_REPO:-../cosmic-ext-eds}
PROVIDER_REPO=${PROVIDER_REPO:-../cosmic-ext-jotmark}
PROVIDER_COMMIT=e77539e400712abe4384a0f199fdfbeb76cae86a

# What the app and the alerts package need from the shared repository.
EDS_PATHS=(.gitignore Cargo.toml Cargo.lock LICENSE THIRD-PARTY-LICENSES.md justfile debian
    scripts/gen-third-party.py tools/test-eds.sh tools/fake-caldav.py tools/fake-goa.py eds-calendar account-bar mini-month anchored cosmic-ext-alerts
    vendor)
COPIES=(vendor/cosmic-ext-eds vendor/search-provider)

die() { echo "sync-shared: $*" >&2; exit 1; }

mode=${1:-sync}
[ "$mode" = sync ] || [ "$mode" = --check ] || die "usage: tools/sync-shared.sh [--check]"
git -C "$EDS_REPO" rev-parse --verify -q HEAD > /dev/null || die "no checkout at $EDS_REPO"
git -C "$PROVIDER_REPO" rev-parse --verify -q "$PROVIDER_COMMIT^{commit}" > /dev/null ||
    die "no commit $PROVIDER_COMMIT in $PROVIDER_REPO"

stage=$(mktemp -d)
trap 'rm -rf "${stage:?}"' EXIT
mkdir -p "$stage/vendor/cosmic-ext-eds"
git -C "$EDS_REPO" archive HEAD -- "${EDS_PATHS[@]}" | tar -x -C "$stage/vendor/cosmic-ext-eds"
mkdir -p "$stage/vendor/search-provider"
git -C "$PROVIDER_REPO" archive "$PROVIDER_COMMIT" crates/search-provider |
    tar -x -C "$stage/vendor/search-provider" --strip-components=2

mode_of() { if [ -x "$1" ]; then echo x; else echo -; fi; }
files() { (cd "$1" && find "${COPIES[@]}" -type f | LC_ALL=C sort); }

if [ "$mode" = --check ]; then
    # Build output in the copy is ignored by git, so it is not part of the comparison.
    here=$(git ls-files -co --exclude-standard -- "${COPIES[@]}" | LC_ALL=C sort |
        while IFS= read -r f; do [ ! -f "$f" ] || printf '%s\n' "$f"; done)
    status=0
    while IFS= read -r f; do
        [ -n "$f" ] || continue
        echo "differs: $f" >&2
        status=1
    done < <(
        LC_ALL=C comm -3 <(files "$stage") <(printf '%s\n' "$here") | tr -d '\t'
        LC_ALL=C comm -12 <(files "$stage") <(printf '%s\n' "$here") | while IFS= read -r f; do
            cmp -s "$stage/$f" "$f" && [ "$(mode_of "$stage/$f")" = "$(mode_of "$f")" ] || echo "$f"
        done
    )
    [ "$status" = 0 ] || die "vendor/ does not match the sources; run tools/sync-shared.sh"
    echo "vendor/ matches the sources"
    exit 0
fi

rm -rf "${COPIES[@]}"
mkdir -p vendor
cp -a "$stage/vendor/cosmic-ext-eds" "$stage/vendor/search-provider" vendor/
cat > vendor/README.md <<EOF2
# Code carried in this repository

Do not edit \`cosmic-ext-eds/\` or \`search-provider/\` here. They are copies of code shared with other apps,
the first from https://github.com/kuiperbelt-dev/cosmic-ext-eds, made by \`tools/sync-shared.sh\`;
\`tools/sync-shared.sh --check\` fails when one differs from its source.

| Folder | What it is | Source commit | License |
|---|---|---|---|
| \`cosmic-ext-eds/eds-calendar\` | Evolution Data Server over D-Bus | cosmic-ext-eds $(git -C "$EDS_REPO" rev-parse HEAD) | GPL-3.0-or-later |
| \`cosmic-ext-eds/cosmic-ext-alerts\` | the alerts package, with its packaging in \`cosmic-ext-eds/debian\` | the same | GPL-3.0-or-later |
| \`cosmic-ext-eds/account-bar\` | the warning bar and mark for an online account that is not working | the same | GPL-3.0-or-later |
| \`cosmic-ext-eds/mini-month\` | the small month of the sidebar and of the date picker | the same | GPL-3.0-or-later |
| \`cosmic-ext-eds/anchored\` | the card beside the thing it belongs to | the same | GPL-3.0-or-later |
| \`search-provider/\` | answers searches over D-Bus, from https://github.com/kuiperbelt-dev/cosmic-ext-jotmark | cosmic-ext-jotmark $PROVIDER_COMMIT | GPL-3.0-or-later |
| \`cosmic-ext-parts/\` | menus, drawer, sidebar, search box and empty page shared by the apps, its commit in \`SOURCE\` | not synced | GPL-3.0-or-later |
| \`cosmic-ext-cloud/\`, \`cosmic-ext-cloud-view/\` | sign-in, keyring, Google Drive, WebDAV and their part of the window, their commit in \`SOURCE\` | not synced | GPL-3.0-or-later |
| \`iced_graphics/\` | libcosmic's renderer crate with two changes, see its \`PATCH.md\` | not synced | MIT |

The time zone table in \`cosmic-ext-eds/eds-calendar/src/winzones.rs\` comes from Unicode CLDR
(Unicode License v3).
EOF2
echo "vendor/ refreshed"
