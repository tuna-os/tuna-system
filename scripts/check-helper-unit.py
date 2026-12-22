#!/usr/bin/env python3
"""The unit file must let bootc write SELinux labels.

On a booted TunaOS image, an update that brings a new SELinux type fails when
the helper runs in the default domain of a service. A container or a test
helper cannot show that, so this checks the setting that a virtual machine
proved. The leading "-" is part of it: without it, the helper cannot start on
a system whose policy has no unconfined_t.
"""
import sys
from pathlib import Path

unit = Path(__file__).resolve().parent.parent / "data/tuna-system-helper.service"
WANTED = "-system_u:unconfined_r:unconfined_t:s0"

section = None
found = []
for line in unit.read_text().splitlines():
    line = line.strip()
    if line.startswith("["):
        section = line
    elif section == "[Service]" and line.startswith("SELinuxContext="):
        found.append(line.partition("=")[2])
if found != [WANTED]:
    print(f"{unit.name}: SELinuxContext must be {WANTED}, found {found or 'none'}", file=sys.stderr)
    sys.exit(1)
print("ok: the helper may start bootc with the right to label files")
