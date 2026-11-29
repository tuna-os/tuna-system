#!/usr/bin/env bash
# Run the real helper against a real system bus, a real polkit daemon and a
# real bootc, inside a bootc image container. The container is not a booted
# system, so bootc says so. This proves the parts that a fake cannot:
#   - the helper claims its name on a real bus,
#   - root passes polkit and gets bootc's own status text,
#   - bootc's own refusal reaches the caller as an error,
#   - a caller with no session is refused (polkit says no, bootc never runs).
# It does not prove a real update or a go back; that needs a booted system.
#
# Usage: scripts/container-smoke.sh TARBALL [IMAGE]
set -euo pipefail
tarball="$(realpath "${1:?usage: container-smoke.sh TARBALL [IMAGE]}")"
image="${2:-quay.io/almalinuxorg/almalinux-bootc:10-kitten}"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
mkdir "$work/pk"
tar -xzf "$tarball" -C "$work/pk"

cat >"$work/smoke.sh" <<'INNER'
set -eu
dnf -y -q install dbus-daemon >/dev/null
getent passwd polkitd >/dev/null || useradd -r -s /sbin/nologin polkitd
getent passwd dbus >/dev/null || useradd -r dbus
cp -r /pk/usr/* /usr/
mkdir -p /run/dbus
dbus-daemon --system --fork --nopidfile
/usr/lib/polkit-1/polkitd --no-debug &
sleep 2
# The container has no systemd, so D-Bus cannot activate the helper: start it.
/usr/libexec/tuna-system-helper &
sleep 1
call() { busctl --system call org.tunaos.System1 /org/tunaos/System1 org.tunaos.System1 "$@" 2>&1; }
as_nobody() { setpriv --reuid=65534 --regid=65534 --clear-groups "$@"; }
fail=0
check() { # name, output, pattern
	if printf '%s' "$2" | grep -q -- "$3"; then echo "PASS $1"; else echo "FAIL $1: $2"; fail=1; fi
}
out="$(call GetStatus)"
echo "root GetStatus -> $out" | cut -c1-240
check "root reads the status" "$out" 'org.containers.bootc/v1'
out="$(call CheckForUpdate || true)"
echo "root CheckForUpdate -> $out"
check "bootc's own refusal reaches the caller" "$out" 'requires a booted host system'
out="$(call GoBack || true)"
echo "root GoBack -> $out"
check "go back is refused on a machine that is not booted" "$out" 'requires a booted host system'
out="$(as_nobody busctl --system call org.tunaos.System1 /org/tunaos/System1 org.tunaos.System1 GetStatus 2>&1 || true)"
echo "nobody GetStatus -> $out"
check "a caller with no session is refused" "$out" 'not authorized'
out="$(as_nobody busctl --system call org.tunaos.System1 /org/tunaos/System1 org.tunaos.System1 GoBack 2>&1 || true)"
echo "nobody GoBack -> $out"
check "a caller with no session cannot go back" "$out" 'not authorized'
exit $fail
INNER

podman run --rm --privileged -v "$work/pk:/pk:ro" -v "$work/smoke.sh:/smoke.sh:ro" "$image" bash /smoke.sh
