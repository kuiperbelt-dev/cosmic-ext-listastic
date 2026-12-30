name := 'cosmic-ext-listastic'
export APPID := 'dev.kuiperbelt.Listastic'
# The ID up to version 0.1.1, for the hidden entry in res/before.
old-id := 'io.github.prestonbrown.cosmic_ext_listastic'

rootdir := ''
prefix := '/usr'

base-dir := absolute_path(clean(rootdir / prefix))

cargo-target-dir := env('CARGO_TARGET_DIR', 'target')
bin-src := cargo-target-dir / 'release' / name
bin-dst := base-dir / 'bin' / name

desktop-src := 'res' / (APPID + '.desktop')
desktop-dst := base-dir / 'share' / 'applications' / (APPID + '.desktop')

metainfo-src := 'res' / (APPID + '.metainfo.xml')
metainfo-dst := base-dir / 'share' / 'metainfo' / (APPID + '.metainfo.xml')

old-desktop-dst := base-dir / 'share' / 'applications' / (old-id + '.desktop')

man-src := 'res' / name + '.1'
man-dst := base-dir / 'share' / 'man' / 'man1' / (name + '.1')

provider-src := 'res' / (APPID + '.search-provider.ini')
provider-dst := base-dir / 'share' / 'gnome-shell' / 'search-providers' / (APPID + '.search-provider.ini')
service-src := 'res' / (APPID + '.SearchProvider.service')
service-dst := base-dir / 'share' / 'dbus-1' / 'services' / (APPID + '.SearchProvider.service')

icon-src := 'res' / (APPID + '.svg')
icon-dst := base-dir / 'share' / 'icons' / 'hicolor' / 'scalable' / 'apps' / (APPID + '.svg')
icon-symbolic-src := 'res' / (APPID + '-symbolic.svg')
icon-symbolic-dst := base-dir / 'share' / 'icons' / 'hicolor' / 'symbolic' / 'apps' / (APPID + '-symbolic.svg')

default: build-release

clean:
    cargo clean

clean-vendor:
    rm -rf .cargo .cargo-vendor

build-debug *args:
    cargo build {{args}}

build-release *args: (build-debug '--release' args)

build-vendored *args: vendor (build-release '--frozen --offline' args)

test *args:
    env -u WAYLAND_DISPLAY -u DISPLAY -u DBUS_SESSION_BUS_ADDRESS cargo test --release --workspace {{args}}
    cd vendor/cosmic-ext-eds && env -u WAYLAND_DISPLAY -u DISPLAY -u DBUS_SESSION_BUS_ADDRESS CARGO_TARGET_DIR={{absolute_path(cargo-target-dir)}} cargo test --release -p cosmic-ext-alerts

fmt:
    cargo fmt --check

# Rewrites THIRD-PARTY-LICENSES.md and fails if a crate's license does not fit GPL-3.0-or-later.
third-party:
    scripts/gen-third-party.py > THIRD-PARTY-LICENSES.md

install:
    install -Dm0755 {{bin-src}} {{bin-dst}}
    install -Dm0644 {{desktop-src}} {{desktop-dst}}
    install -Dm0644 {{metainfo-src}} {{metainfo-dst}}
    install -Dm0644 {{'res' / 'before' / (old-id + '.desktop')}} {{old-desktop-dst}}
    install -Dm0644 {{man-src}} {{man-dst}}
    install -Dm0644 {{provider-src}} {{provider-dst}}
    install -Dm0644 {{service-src}} {{service-dst}}
    install -Dm0644 {{icon-src}} {{icon-dst}}
    install -Dm0644 {{icon-symbolic-src}} {{icon-symbolic-dst}}

uninstall:
    rm -f {{bin-dst}} {{desktop-dst}} {{old-desktop-dst}} {{metainfo-dst}} {{man-dst}} {{provider-dst}} {{service-dst}} {{icon-dst}} {{icon-symbolic-dst}}

vendor:
    #!/usr/bin/env bash
    set -euxo pipefail
    rm -rf .cargo .cargo-vendor
    mkdir -p .cargo
    cargo vendor --locked .cargo-vendor > .cargo/config.toml

# Builds the .deb via dpkg-buildpackage (runs `just install` through debian/rules)
package:
    #!/usr/bin/env bash
    set -euxo pipefail
    version="$(dpkg-parsechangelog -S Version)"
    arch="$(dpkg-architecture -q DEB_HOST_ARCH)"
    deb="../{{name}}_${version}_${arch}.deb"
    rm -f "${deb}"
    # The vendored sources would redirect every later cargo build in this checkout.
    trap 'rm -rf .cargo .cargo-vendor' EXIT
    dpkg-buildpackage -us -uc -b
    ls -lh "${deb}"
    echo "built ${deb}"
