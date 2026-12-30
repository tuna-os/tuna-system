#!/usr/bin/env bash
# Draw the app's pages into a directory, headless: a virtual display, a private
# session bus and the scripted test helper. Nothing touches the machine.
# Usage: scripts/screenshots.sh OUTDIR   (after `cargo build --features mock`)
set -euo pipefail
out="$(realpath -m "${1:?usage: screenshots.sh OUTDIR}")"
root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
bin="${TARGET_DIR:-$root/target/debug}"
mkdir -p "$out"

run_scenario() { # scenario helper-flags...
	local scenario="$1"
	shift
	# A computer without the service: nothing owns the name on the bus.
	if [ "$scenario" = not-installed ]; then
		TUNA_SYSTEM_BUS=session timeout 200 "$bin/tuna-system" --screenshots "$out" --scenario "$scenario"
		return
	fi
	"$bin/tuna-system-mock-helper" "$@" &
	local helper=$!
	trap 'kill $helper 2>/dev/null || true' RETURN
	# Wait until the helper owns its name.
	for _ in $(seq 1 100); do
		gdbus call --session -d org.freedesktop.DBus -o /org/freedesktop/DBus \
			-m org.freedesktop.DBus.NameHasOwner org.tunaos.System1 2>/dev/null | grep -q true && break
		sleep 0.1
	done
	TUNA_SYSTEM_BUS=session timeout 200 "$bin/tuna-system" --screenshots "$out" --scenario "$scenario"
}

export -f run_scenario 2>/dev/null || true
export GDK_BACKEND=x11 GSK_RENDERER=cairo GTK_A11Y=none NO_AT_BRIDGE=1 ADW_DISABLE_PORTAL=1 GTK_USE_PORTAL=0
export XDG_DATA_DIRS="$root/data:${XDG_DATA_DIRS:-/usr/local/share:/usr/share}"
export LC_ALL=C.UTF-8
export TUNA_SYSTEM_ROOT="$root/tests/fixtures/root-bonito" XDG_CURRENT_DESKTOP=GNOME

for spec in "happy" "up-to-date --up-to-date" "offline --offline" "status-failure --status-failure" "not-installed" "not-image --no-bootc" "no-previous --no-previous" \
	"background --slow-install --notifications" "background-failure --slow-install --install-failure --notifications" \
	"background-dismissed --dismiss-install --notifications"; do
	# shellcheck disable=SC2086
	set -- $spec
	scenario="$1"
	shift
	xvfb-run -a -s "-screen 0 1100x800x24" \
		dbus-run-session -- bash -c "$(declare -f run_scenario); bin='$bin'; out='$out'; run_scenario $scenario $*"
done
ls -l "$out"
