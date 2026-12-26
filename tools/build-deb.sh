#!/usr/bin/env bash
# Builds both packages, the app and the alerts service, and leaves them in dist/. The release workflow and
# the container check in tools/check-deb-local.sh both run this on Ubuntu 24.04, so a package built on a
# developer machine (newer glibc) is never what ships.
# Needs root or sudo, and a Rust toolchain new enough for edition 2024 on PATH.
# `tools/build-deb.sh deps` installs only the packages the build and the tests need.
set -euo pipefail
cd "$(dirname "$0")/.."

SUDO=""
[ "$(id -u)" = 0 ] || SUDO="sudo"

# debian/control lists rust-all, which on Ubuntu 24.04 is too old for edition 2024.
# The rustup toolchain stands in for it, so the other Build-Depends are installed by name
# and dpkg-buildpackage runs with -d.
$SUDO apt-get update
$SUDO env DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends \
    build-essential ca-certificates debhelper dpkg-dev fakeroot git just \
    libecal-2.0-3 libedataserver-1.2-27t64 libglib2.0-dev \
    libxkbcommon-dev pkg-config python3 tzdata

[ "${1:-}" != deps ] || exit 0

cargo --version
rm -rf dist
mkdir dist
# Each package build vendors the crates and points cargo at them, which must not outlive it.
trap 'rm -rf .cargo .cargo-vendor vendor/cosmic-ext-eds/.cargo vendor/cosmic-ext-eds/.cargo-vendor' EXIT
dpkg-buildpackage -us -uc -b -d
rm -rf .cargo .cargo-vendor
(cd vendor/cosmic-ext-eds && dpkg-buildpackage -us -uc -b -d)
mv ../cosmic-ext-listastic_*.deb vendor/cosmic-ext-alerts_*.deb dist/
ls -l dist
