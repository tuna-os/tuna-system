#!/bin/sh
set -eu

# Runs offline when the app is installed. The tarball holds one directory,
# tuna-system/, with bin/ and share/.
cd "${EXTRA_ROOT:-/app/extra}"

[ -f tuna-system.tar.xz ] || { echo "missing extra-data: tuna-system.tar.xz" >&2; exit 1; }

rm -rf tuna-system
# --no-same-owner: a system-wide install runs this as root without the
# capability to change an owner.
bsdtar --no-same-owner -xf tuna-system.tar.xz
[ -x tuna-system/bin/tuna-system ] || { echo "tuna-system/bin/tuna-system is missing" >&2; exit 1; }
rm -f tuna-system.tar.xz
