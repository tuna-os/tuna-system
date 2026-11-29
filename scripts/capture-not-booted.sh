#!/usr/bin/env bash
# Capture the real `bootc status --json` of a container that is not booted.
# Usage: scripts/capture-not-booted.sh [image] > tests/fixtures/bootc/not-booted.json
set -euo pipefail
image="${1:-quay.io/almalinuxorg/almalinux-bootc:10-kitten}"
podman run --rm "$image" bootc status --json
echo
