#!/usr/bin/env bash
# Pack the root helper and the files that go with it into one tarball for an
# image build. The helper is a static musl program, so one build runs on every
# base (EL10, Fedora, Debian, Ubuntu, Arch, openSUSE).
#
# Usage: scripts/package-helper.sh OUTDIR [VERSION]
# Writes OUTDIR/tuna-system-helper-VERSION-ARCH.tar.gz and a .sha256 file.
# Nothing is published from here.
set -euo pipefail
root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
out="$(realpath -m "${1:?usage: package-helper.sh OUTDIR [VERSION]}")"
version="${2:-$(sed -n 's/^version = "\(.*\)"/\1/p' "$root/Cargo.toml" | head -1)}"
arch="$(uname -m)"
target="${arch}-unknown-linux-musl"
# One directory for the build and the install, so an old helper is never packed.
# The flag also wins over a target directory from cargo configuration.
target_dir="$(realpath -m "${CARGO_TARGET_DIR:-$root/target}")"

cargo build --release --locked --manifest-path "$root/Cargo.toml" \
	--target-dir "$target_dir" --target "$target" -p tuna-system-helper

stage="$(mktemp -d)"
trap 'rm -rf "$stage"' EXIT
install -Dm755 "$target_dir/$target/release/tuna-system-helper" "$stage/usr/libexec/tuna-system-helper"
install -Dm644 "$root/data/org.tunaos.System1.service" "$stage/usr/share/dbus-1/system-services/org.tunaos.System1.service"
install -Dm644 "$root/data/org.tunaos.System1.conf" "$stage/usr/share/dbus-1/system.d/org.tunaos.System1.conf"
install -Dm644 "$root/data/org.tunaos.System1.policy" "$stage/usr/share/polkit-1/actions/org.tunaos.System1.policy"
install -Dm644 "$root/data/tuna-system-helper.service" "$stage/usr/lib/systemd/system/tuna-system-helper.service"

mkdir -p "$out"
name="tuna-system-helper-${version}-${arch}.tar.gz"
# Fixed owner, order and time, so the same input gives the same bytes.
tar --sort=name --owner=0 --group=0 --numeric-owner --mtime='2026-01-01 00:00:00 UTC' \
	-C "$stage" -czf "$out/$name" usr
(cd "$out" && sha256sum "$name" >"$name.sha256" && cat "$name.sha256")
tar -tzf "$out/$name"
