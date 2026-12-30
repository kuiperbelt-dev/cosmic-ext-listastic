name := 'cosmic-ext-alerts'
export APPID := 'dev.kuiperbelt.Alerts'
# The ID of the releases before, which their apps still ask the bus to start.
old-appid := 'io.github.prestonbrown.cosmic_ext_alerts'

rootdir := ''
prefix := '/usr'

base-dir := absolute_path(clean(rootdir / prefix))
etc-dir := absolute_path(clean(rootdir / 'etc'))

cargo-target-dir := env('CARGO_TARGET_DIR', 'target')
res := name / 'res'

bin-dst := base-dir / 'bin' / name
unit-dst := base-dir / 'lib' / 'systemd' / 'user' / (name + '.service')
dbus-dst := base-dir / 'share' / 'dbus-1' / 'services' / (APPID + '.service')
old-dbus-dst := base-dir / 'share' / 'dbus-1' / 'services' / (old-appid + '.service')
man-dst := base-dir / 'share' / 'man' / 'man1' / (name + '.1')
autostart-dst := etc-dir / 'xdg' / 'autostart' / (APPID + '.desktop')

default: build-release

clean:
    cargo clean

build-release *args:
    cargo build --release -p {{name}} {{args}}

build-vendored *args: vendor (build-release '--frozen --offline' args)

test *args:
    #!/usr/bin/env bash
    set -euo pipefail
    unset WAYLAND_DISPLAY DISPLAY DBUS_SESSION_BUS_ADDRESS
    export CARGO_TARGET_DIR={{absolute_path(cargo-target-dir)}}
    cargo test --workspace {{args}}
    for crate in contacts-core eds-contacts; do cargo test --manifest-path $crate/Cargo.toml {{args}}; done

fmt:
    cargo fmt --check

# Rewrites THIRD-PARTY-LICENSES.md and fails if a crate's license does not fit GPL-3.0-or-later.
third-party:
    scripts/gen-third-party.py > THIRD-PARTY-LICENSES.md

install:
    install -Dm0755 {{cargo-target-dir / 'release' / name}} {{bin-dst}}
    install -Dm0644 {{res / (name + '.service')}} {{unit-dst}}
    install -Dm0644 {{res / (APPID + '.service')}} {{dbus-dst}}
    install -Dm0644 {{res / (old-appid + '.service')}} {{old-dbus-dst}}
    install -Dm0644 {{res / (APPID + '.desktop')}} {{autostart-dst}}
    install -Dm0644 {{res / (name + '.1')}} {{man-dst}}

uninstall:
    rm -f {{bin-dst}} {{unit-dst}} {{dbus-dst}} {{old-dbus-dst}} {{man-dst}} {{autostart-dst}}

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
