#!/usr/bin/env python3
"""The polkit policy and the helper must name the same actions.

Every action that the helper asks polkit about must be in the policy file, and
the policy must hold no action that the helper never asks about. A mismatch is
a call that polkit refuses for ever (a missing action) or a dead rule (an
extra one).
"""
import re
import sys
import xml.etree.ElementTree as ET
from pathlib import Path

root = Path(__file__).resolve().parent.parent
dbus_rs = (root / "crates/core/src/dbus.rs").read_text()
in_code = set(re.findall(r'pub const [A-Z_]+: &str = "(org\.tunaos\.System1\.[a-z-]+)";', dbus_rs))
policy = ET.parse(root / "data/org.tunaos.System1.policy").getroot()
in_policy = {a.get("id") for a in policy.iter("action")}

problems = []
for missing in sorted(in_code - in_policy):
    problems.append(f"the helper asks about {missing}, the policy does not define it")
for extra in sorted(in_policy - in_code):
    problems.append(f"the policy defines {extra}, the helper never asks about it")
for action in policy.iter("action"):
    defaults = action.find("defaults")
    for key in ("allow_any", "allow_inactive", "allow_active"):
        value = defaults.findtext(key) if defaults is not None else None
        if value == "yes" and key == "allow_any":
            problems.append(f"{action.get('id')}: allow_any must never be yes")
if problems:
    print("\n".join(problems), file=sys.stderr)
    sys.exit(1)
print(f"ok: {len(in_code)} polkit actions match")
