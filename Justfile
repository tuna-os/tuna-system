# TunaOS System task surface. `just check` is what CI runs.
set shell := ["bash", "-euo", "pipefail", "-c"]

default:
    @just --list

# The command CI invokes.
check: fmt-check lint test script-test data-check

fmt:
    cargo fmt --all

fmt-check:
    cargo fmt --all -- --check

lint:
    cargo clippy --workspace --all-targets --features tuna-system-helper/mock -- -D warnings

# Unit tests of the data layer and the helper, with the scripted test helper.
test:
    cargo test --workspace --features tuna-system-helper/mock

# Unit tests of the workflow policy scripts.
script-test:
    python3 -B -m unittest discover -s scripts/tests

# Fuzz both external-input parsers for a bounded run.
fuzz:
    cd crates/core && tmpdir=$(mktemp -d) && trap 'rm -rf "$tmpdir"' EXIT && \
        mkdir -p "$tmpdir/osrelease" "$tmpdir/bootc_host" && \
        cp fuzz/corpus/osrelease/* "$tmpdir/osrelease/" && \
        cp fuzz/corpus/bootc_host/*.json "$tmpdir/bootc_host/" && \
        cargo +nightly fuzz run osrelease "$tmpdir/osrelease" -- -max_total_time=60 && \
        cargo +nightly fuzz run bootc_host "$tmpdir/bootc_host" -- -max_total_time=60

# Mutation testing for the headless core and helper crates.
mutants:
    cargo mutants -p tuna-system-core -p tuna-system-helper

# Files that the system reads: desktop entry, metainfo, D-Bus and polkit policy.
data-check:
    desktop-file-validate data/org.tunaos.System.desktop
    appstreamcli validate --no-net data/org.tunaos.System.metainfo.xml
    xmllint --noout data/org.tunaos.System.metainfo.xml data/org.tunaos.System1.policy data/org.tunaos.System1.conf
    python3 scripts/check-polkit-actions.py
    python3 scripts/check-helper-unit.py

build:
    cargo build --release --workspace

# Pictures of every page, headless. Needs xvfb-run, dbus-run-session and gdbus.
screenshots out="target/screenshots":
    cargo build --features tuna-system-helper/mock -p tuna-system-helper -p tuna-system
    scripts/screenshots.sh {{out}}

# Run the app against the scripted test helper, with a window.
demo:
    cargo build --features tuna-system-helper/mock -p tuna-system-helper -p tuna-system
    XDG_DATA_DIRS="$PWD/data:${XDG_DATA_DIRS:-/usr/local/share:/usr/share}" TUNA_SYSTEM_ROOT="$PWD/tests/fixtures/root-bonito" \
        dbus-run-session -- bash -c 'target/debug/tuna-system-mock-helper & sleep 1; TUNA_SYSTEM_BUS=session target/debug/tuna-system'
