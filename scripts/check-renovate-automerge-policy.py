#!/usr/bin/env python3
"""Fail if a repo's renovate.json would automerge a major update.

Org policy (tuna-os/.github#12): minor/patch/pin/pinDigest/digest updates may
automerge once CI is green. major updates always need human review before
merge.

Minor was moved out of the blocked set deliberately, not by erosion: it is the
bulk of the fleet's dependency traffic, and holding it for review produced a
review queue nobody read, which is its own failure mode. Major stays blocked
because that is the class both incidents below were actually about.

This is deliberately conservative, not a full Renovate rule-matching engine:
it ignores matchDatasources/matchPackageNames/matchManagers scoping and
treats any packageRule whose matchUpdateTypes includes (or omits, meaning
"all") "major" or "minor" as applying org-wide. That can flag a rule that,
in practice, only ever matches one specific low-risk package (a false
positive a human then has to look at) -- but it can never silently miss a
real gate bypass by being too narrow. For a security gate, erring toward
"flag more, let a human confirm" is the correct default; erring the other
way is exactly the class of incident this script exists to catch (see
tuna-os/tunaOS#1612, tuna-os/tunaOS#1636).

Usage:
    check-renovate-automerge-policy.py [path/to/renovate.json]

Exit codes:
    0  compliant (no rule automerges major)
    1  violation found (or the file could not be parsed)
"""

from __future__ import annotations

import json
import sys

RISKY_TYPES = {"major"}

# Old matcher names that Renovate still migrates to match* keys.
LEGACY_MATCHERS = {
    "baseBranchList",
    "datasources",
    "depTypeList",
    "languages",
    "managers",
    "packageName",
    "packageNames",
    "packagePattern",
    "packagePatterns",
    "paths",
    "sourceUrlPrefixes",
    "updateTypes",
}


def is_scoped(rule: dict) -> bool:
    """Whether a packageRule is narrowed by more than matchUpdateTypes.

    Such a rule can only clear a violation *for what it matches*, so it must
    never cancel a broader violation an earlier rule introduced. (Seen on
    protota's pre-fix renovate.json: a narrow fedora-image-only rule with
    automerge: false for "major" hid an earlier "automerge everything" rule.)
    Any match*/exclude* key counts, so an unknown matcher errs towards flagging.
    So do the legacy names, updateTypes included.
    """
    return any(
        key in LEGACY_MATCHERS
        or (key.startswith(("match", "exclude")) and key != "matchUpdateTypes")
        for key in rule
    )


# Built-in presets that set the flat "automerge" key. Other presets, remote ones
# included, are not resolved.
PRESETS = {
    ":automergeAll": {"automerge": True},
    ":automergeMajor": {"automerge": True},
    ":automergeDisabled": {"automerge": False},
}

# Built-in presets that add a package-scoped packageRule with automerge on, for
# every update type.
SCOPED_PRESETS = {":automergeLinters", ":automergeTesters", ":automergeTypes"}


def preset_names(settings: dict) -> list[str]:
    """Return what settings extends, without "default" prefix or parameters."""
    extends = settings.get("extends", [])
    # Renovate accepts a single string in place of a list.
    if isinstance(extends, str):
        extends = [extends]
    return [name.removeprefix("default").partition("(")[0] for name in extends]


def scoped_presets(settings: dict, update_type: str) -> list[str]:
    """Return the SCOPED_PRESETS that apply to update_type through settings.

    They are looked for in what settings and its update_type object extend.
    Their package rules beat the "automerge" of the object that extends them,
    so no other key clears them.
    """
    return [
        name
        for source in (settings, settings.get(update_type, {}))
        for name in preset_names(source)
        if name in SCOPED_PRESETS
    ]


def expand(settings: dict) -> dict:
    """Return settings with the PRESETS it extends merged underneath them.

    As in Renovate, a later preset overrides an earlier one, and the object's
    own keys override what it extends.
    """
    merged = {}
    for name in preset_names(settings):
        merged.update(PRESETS.get(name, {}))
    for key, value in settings.items():
        merged[key] = expand(value) if key in RISKY_TYPES else value
    return merged


def check(config: dict) -> list[str]:
    """Return a list of human-readable violation descriptions, empty if none."""
    violations = {}  # risky type -> description of the rule that caused it
    # A scoped rule's violation is never cleared, so report these at once.
    for t in RISKY_TYPES:
        for name in scoped_presets(config, t):
            violations[frozenset([t])] = f"preset {name}"
    config = expand(config)

    # Renovate applies packageRules, merges the update type's object
    # ("major": {...}) over the result, then applies packageRules again. So:
    #   1. a flat "automerge" from any rule beats every nested one;
    #   2. a nested one beats only the top-level flat "automerge".
    # Only *unscoped* settings take part in this chain; scoped rules are
    # judged on their own -- see is_scoped above for why. A nested "true" is
    # reported at once and nothing clears it, which errs towards flagging.
    top_state = {t: bool(config.get("automerge", False)) for t in RISKY_TYPES}
    rule_state = {}  # risky type -> (flat value, label) of the last rule

    for t in RISKY_TYPES:
        nested = config.get(t, {}).get("automerge")
        if nested:
            violations[frozenset([t])] = f"top-level {t}.automerge"
        elif nested is not None:
            top_state[t] = False

    for i, rule in enumerate(map(expand, config.get("packageRules", []))):
        match_types = rule.get("matchUpdateTypes")
        # No matchUpdateTypes at all means the rule applies to every update
        # type, major included.
        applies_to = RISKY_TYPES if match_types is None else RISKY_TYPES & set(match_types)
        label = f"packageRules[{i}]" + (
            f" ({rule['description']!r})" if rule.get("description") else ""
        )
        scoped = is_scoped(rule)
        if scoped:
            label += " (package-scoped)"

        for t in applies_to:
            for name in scoped_presets(rule, t):
                violations.setdefault(frozenset([t]), f"{label} preset {name}")
            flat = rule.get("automerge")
            nested = rule.get(t, {}).get("automerge")
            # A scoped rule only ever adds a violation of its own; it never
            # clears a broader one.
            if nested or (scoped and flat):
                violations.setdefault(frozenset([t]), label)
            if scoped:
                continue
            if flat is not None:
                rule_state[t] = (bool(flat), label)
            if nested is not None and not nested:
                top_state[t] = False

    for t in sorted(RISKY_TYPES):
        automerge, source = rule_state.get(t, (top_state[t], "top-level automerge"))
        if automerge:
            violations[frozenset([t])] = source

    out = []
    for types, source in violations.items():
        for t in sorted(types):
            out.append(
                f"'{t}' updates would automerge, set by {source} "
                f"-- org policy (tuna-os/.github#12) requires human review "
                f"for major updates."
            )
    return out


def main() -> int:
    path = sys.argv[1] if len(sys.argv) > 1 else "renovate.json"
    try:
        with open(path, encoding="utf-8") as f:
            config = json.load(f)
    except (OSError, json.JSONDecodeError) as e:
        print(f"ERROR: could not read/parse {path}: {e}", file=sys.stderr)
        return 1

    violations = check(config)
    if violations:
        print(f"FAIL: {path} violates the org automerge policy:", file=sys.stderr)
        for v in violations:
            print(f"  - {v}", file=sys.stderr)
        return 1

    print(f"OK: {path} does not automerge major updates.")
    return 0


if __name__ == "__main__":
    sys.exit(main())
