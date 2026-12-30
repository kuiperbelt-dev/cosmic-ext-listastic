#!/bin/bash
# The tests that need a private Evolution Data Server (the rig lives in vendor/cosmic-ext-eds). `cargo test` does not run them.
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/.."
export CCACHE_DISABLE=1
exec cargo test --features rig --test dates_rig --test eds_rig --test offline_rig --test search_rig --test series_rig --test writes_rig "$@" -- --test-threads=1
