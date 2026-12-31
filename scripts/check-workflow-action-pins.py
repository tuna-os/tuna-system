#!/usr/bin/env python3
"""Check that every GitHub Actions workflow pins its references to commit SHAs.

tuna-os/.github#285 (supply-chain hardening): a `uses:` reference that points at
a mutable ref -- a branch (`@main`, `@master`, ...) or a version tag (`@v7.0.1`,
...) -- runs whatever code exists at that ref on the day CI runs. For third-party
actions that means an upstream maintainer (or an attacker who took over the
repo) can change the pinned commit between the PR and the run. For the org's own
reusable actions and workflows it means a push to tuna-os/.github main cascades
into every consumer repo that references it.

The only ref that is safe is an immutable 40-character commit SHA. This script
flags every `uses:` whose ref is anything else (a `docker://` image needs a
`@sha256:` digest; only a `./` path may have no ref), so the org's existing practice of
pinning third-party actions (cde723d) is enforced going forward and the
self-referential internal actions are caught too.

A workflow directory may instead hold an `actions.lock` written by
`gh actions-lock` (https://gh.io/actions-lockfile). The lockfile pins each
`owner/repo@ref` that a workflow uses to a commit SHA, and the runner enforces
that commit. A tag or branch ref is therefore accepted when that workflow's
lockfile entry lists it. Reusable workflow calls
(`owner/repo/.github/workflows/x.yml@ref`) are not covered by a lockfile and
still need a SHA. `gh actions-lock --verify` checks that the lockfile itself is
current and trustworthy; this script only checks coverage.

It is intentionally dependency-free: it scans plain text for `uses` keys so it
runs on the ubuntu runner without a `pip install`. It does not parse YAML. It
finds the key in block style, and in flow collections that start a value, also
over several lines. It ignores one inside a comment or a quoted string. It
ignores one inside a block scalar or a plain block-style value, also on the
following lines, unless a line there starts with the key.

Usage:
    python3 check-workflow-action-pins.py .github/workflows [--json] [--quiet]

Exit code is 0 when every reference is pinned to a SHA or locked, 1 otherwise.
"""
from __future__ import annotations

import argparse
import json
import re
import sys
from pathlib import Path

# The `uses` key: bare or quoted, with optional space before the colon.
USES_KEY = r"""(?:uses|"uses"|'uses')\s*:"""
# A YAML anchor or tag, which may stand before a key or a value.
PROPERTIES = r"(?:[&!][^\s,\[\]{}]*\s+)*"
# What may stand before a block-style key or value: list and complex-key marks.
MARKS = r"^\s*(?:[-?:](?:\s+|$))*"
MARKS_RE = re.compile(MARKS)
# A block-style key, optionally as a list item (`- uses:`), capturing the value.
# An empty one is flagged: the value on a following line is not read.
USES_RE = re.compile(rf"{MARKS}{PROPERTIES}{USES_KEY}\s*(?P<value>.*?)\s*$")
# A quoted string. A single-quoted one escapes its quote by doubling it.
QUOTED = r"""(?:"(?:\\.|[^"\\])*"|'(?:''|[^'])*'(?!'))"""
# The rest of a quoted string that an earlier line opened.
STRING_END_RE = {
    '"': re.compile(r'''(?:\\.|[^"\\])*"'''),
    "'": re.compile(r"""(?:''|[^'])*'(?!')"""),
}
# A plain block-style key. It holds no `: ` or comment, and it does not start
# like a quoted string, a collection, a list mark, an anchor or a tag.
PLAIN_KEY = r"""(?![-?]\s)[^\s\[{'"#&!](?:(?!:\s|\s#).)*"""
# A block-style key and its colon.
KEY_RE = re.compile(rf"{PROPERTIES}(?:{QUOTED}\s*|{PLAIN_KEY}):(?=\s|$)")
# The space, anchors and tags before a value.
VALUE_PREFIX_RE = re.compile(r"\s*(?:[&!][^\s,\[\]{}]*(?:\s+|$))*")
# The header of a block scalar (`|`, `>-`, ...).
BLOCK_SCALAR_RE = re.compile(r"[|>][-+0-9]*\s*(?:#.*)?$")
# The start or end of a document.
DOCUMENT_RE = re.compile(r"^(?:---|\.\.\.)(?=\s|$)")
# The `uses` key inside a flow collection.
FLOW_USES_RE = re.compile(USES_KEY)
# Its value, which ends at `,`, `}` or `]`.
FLOW_VALUE_RE = re.compile(rf"\s*(?P<value>{QUOTED}|[^,}}\]]*)")
# The other tokens of a flow collection.
FLOW_TOKEN_RE = re.compile(
    rf"""(?P<space>\s+)|(?P<comment>(?<!\S)#.*)|(?P<open>[\[{{])|(?P<close>[\]}}])"""
    rf"""|(?P<separator>,|[?:](?!\S))|(?P<property>[&!][^\s,\[\]{{}}]*)"""
    rf"""|(?P<quoted>{QUOTED})(?P<colon>\s*:)?|(?P<plain>[^\s,\[\]{{}}:]+|:)"""
)
# An immutable ref is a full 40-character lowercase hex commit SHA.
SHA_RE = re.compile(r"^[0-9a-f]{40}$")
# A container image is immutable only when it is named by its digest.
DOCKER_DIGEST_RE = re.compile(r"^docker://[^@]+@sha256:[0-9a-f]{64}$")
# A ref is everything after the `@` in a `uses:` value.
REF_RE = re.compile(r"@(?P<ref>.+)$")
# The lockfile that `gh actions-lock` writes next to the workflows.
LOCKFILE_NAME = "actions.lock"
# A workflow key in the lockfile's `workflows:` map, e.g.
# `    '.github/workflows/ci.yml':` or `    '.github/workflows/ci.yml': []`.
LOCK_WORKFLOW_RE = re.compile(r"""^\s+(['"]?)(?P<path>[^'"]+)\1:\s*(?:\[\])?\s*$""")
# A dependency listed under a workflow key, e.g. `        - 'actions/checkout@v7.0.1'`.
LOCK_DEP_RE = re.compile(r"""^\s+-\s+(['"]?)(?P<dep>[^'"]+)\1\s*$""")


def _strip_inline_comment(value):
    """Drop a YAML inline comment from a `uses:` value.

    The reference ends before the first ` #`; anything after is a human note
    (e.g. `# v7.0.1`), not part of the ref. A value that starts with `#` has no
    reference at all.
    """
    if value.lstrip().startswith("#"):
        return ""
    hash_index = value.find(" #")
    return value[:hash_index] if hash_index != -1 else value


def _unquote(value):
    """Strip surrounding space and one pair of matching quotes from a value."""
    value = value.strip()
    if len(value) >= 2 and value[0] == value[-1] and value[0] in "'\"":
        return value[1:-1]
    return value


def _extract_ref(value):
    """Return the ref part of a `uses:` value, or None if it has no `@`."""
    match = REF_RE.search(value)
    return match.group("ref") if match else None


def _lock_key(value):
    """Return the lockfile key (`owner/repo@ref`) for a `uses:` value, or None.

    A lockfile records actions by repository, so a subdirectory action such as
    `github/codeql-action/upload-sarif@v4` is locked as `github/codeql-action@v4`.
    Owner and repository names are case-insensitive; refs are not. A reusable
    workflow call has no lockfile entry, so it gets no key.
    """
    name, _, ref = value.strip().rpartition("@")
    parts = name.split("/")
    if len(parts) < 2 or "/.github/workflows/" in f"/{name}":
        return None
    return f"{parts[0]}/{parts[1]}".lower() + "@" + ref


def load_lockfile(directory):
    """Return {workflow file name: set of locked `owner/repo@ref`} for a directory.

    Reads `directory/actions.lock`, if present, and returns an empty mapping
    otherwise. Only the top-level `workflows:` map is read; it lists, per
    workflow, every action reference that the lockfile pins.
    """
    lockfile = Path(directory) / LOCKFILE_NAME
    if not lockfile.is_file():
        return {}
    locked = {}
    current = None
    in_workflows = False
    for line in lockfile.read_text(encoding="utf-8").splitlines():
        if not line.strip() or line.lstrip().startswith("#"):
            continue
        if not line[0].isspace():
            in_workflows = line.rstrip() == "workflows:"
            current = None
            continue
        if not in_workflows:
            continue
        dep = LOCK_DEP_RE.match(line)
        if dep is not None:
            if current is not None:
                key = _lock_key(dep.group("dep"))
                if key is not None:
                    current.add(key)
            continue
        workflow = LOCK_WORKFLOW_RE.match(line)
        if workflow is not None:
            current = locked.setdefault(Path(workflow.group("path")).name, set())
    return locked


def check_uses_value(value, self_repo=None, locked=frozenset()):
    """Return a violation string for one `uses:` value, or None if pinned.

    A reference into `self_repo` (the repository being checked, e.g.
    `tuna-os/.github/.github/actions/<name>@main` inside tuna-os/.github) is
    exempt: it resolves to the same tree whose workflows are being run, so a
    SHA pin adds no trust boundary and only lets the reference go stale.

    `locked` holds the `owner/repo@ref` keys that this workflow's lockfile
    entry pins; a tag or branch reference listed there is compliant.
    """
    value = _unquote(_strip_inline_comment(value))
    # A relative reference (`./.github/...`) is part of the current tree.
    if value.startswith("./"):
        return None
    if value.startswith("docker://"):
        if DOCKER_DIGEST_RE.match(value):
            return None
        return (
            f"uses reference `{value}` is not pinned to an image digest -- "
            f"use `docker://image@sha256:<digest>`"
        )
    ref = _extract_ref(value)
    if ref is None:
        return f"uses reference `{value}` has no ref -- use a 40-character commit SHA"
    if SHA_RE.match(ref):
        return None
    if self_repo and value.lower().startswith(self_repo.lower() + "/"):
        return None
    if _lock_key(value) in locked:
        return None
    return (
        f"uses reference `{value}` is pinned to mutable ref `@{ref}` -- "
        f"use a 40-character commit SHA or lock it with `gh actions-lock`"
    )


def _scan_flow(line, position, depth, at_start):
    """Scan flow-collection text for `uses` keys.

    `depth` counts the open brackets, and `at_start` says whether a key or value
    can start here. Return the values found, both states after the line, and the
    quote of a string that is still open there.
    """
    values = []
    while position < len(line):
        if at_start:
            key = FLOW_USES_RE.match(line, position)
            if key is not None:
                # The value is scanned next, so an open string in it is seen.
                position = key.end()
                values.append(FLOW_VALUE_RE.match(line, position).group("value"))
                continue
        elif line[position] in "'\"":
            # Inside a scalar, a quote is an ordinary character.
            position += 1
            continue
        token = FLOW_TOKEN_RE.match(line, position)
        if at_start and token.lastgroup == "plain" and line[position] in "'\"":
            return values, depth, at_start, line[position]
        position = token.end()
        kind = token.lastgroup
        if kind == "comment":
            break
        if kind == "open":
            depth += 1
            at_start = True
        elif kind == "close":
            depth -= 1
            at_start = False
            if depth <= 0:
                break
        elif kind in ("separator", "colon"):
            # `colon` ends a quoted key, which needs no space after it.
            at_start = True
        elif kind in ("quoted", "plain"):
            at_start = False
    return values, depth, at_start, ""


def find_uses_values(lines):
    """Return the value of every `uses` key in the lines of one workflow.

    A block-style value that is a plain, quoted or block scalar is not searched
    for flow keys, also where it continues on following lines. A flow collection
    may continue over several lines.
    """
    values = []
    depth, at_start, quote = 0, True, ""
    # An open block or plain scalar goes on while lines are indented past this.
    scalar_indent, in_block = None, False
    # The column of the last key or list mark whose value is on a later line.
    pending = -1
    for line in lines:
        if DOCUMENT_RE.match(line):
            depth, quote, scalar_indent, pending = 0, "", None, -1
            line = "   " + line[3:]
        text = line.lstrip()
        position = 0
        if quote:
            end = STRING_END_RE[quote].match(line)
            if end is None:
                continue
            quote, position = "", end.end()
            if depth <= 0:
                continue
            # In a flow collection the string may be a key.
            at_start = line[position:].lstrip().startswith(":")
        elif depth <= 0:
            block = USES_RE.match(line)
            if block is not None:
                values.append(block.group("value"))
            if scalar_indent is not None:
                # A comment ends a plain scalar, but is text in a block scalar.
                if not text or (
                    len(line) - len(text) > scalar_indent
                    and (in_block or not text.startswith("#"))
                ):
                    if not in_block and re.search(r"\s#", line):
                        scalar_indent = None
                    continue
                scalar_indent = None
            if not text or text.startswith("#"):
                continue
            marks = MARKS_RE.match(line).end()
            key = KEY_RE.match(line, marks)
            # The column that the lines of this value are indented past.
            if key is not None:
                parent, position = marks, key.end()
            else:
                mark = line[:marks].rstrip()
                parent, position = len(mark) - 1 if mark else pending, marks
            position = VALUE_PREFIX_RE.match(line, position).end()
            value = line[position:]
            if not value or value.startswith("#"):
                pending = parent
                continue
            if value[0] not in "[{":
                if BLOCK_SCALAR_RE.match(value):
                    scalar_indent, in_block = parent, True
                elif value[0] in "'\"":
                    if not re.match(QUOTED, value):
                        quote = value[0]
                elif not re.search(r"\s#", value):
                    scalar_indent, in_block = parent, False
                continue
            depth, at_start = 0, True
        found, depth, at_start, quote = _scan_flow(line, position, depth, at_start)
        values.extend(found)
    return values


def check_file(path, self_repo=None):
    """Return a list of violation strings for one workflow file.

    References that the `actions.lock` beside the file pins for this workflow
    are accepted.
    """
    locked = load_lockfile(path.parent).get(path.name, frozenset())
    violations = []
    for value in find_uses_values(path.read_text(encoding="utf-8").splitlines()):
        violation = check_uses_value(value, self_repo, locked)
        if violation is not None:
            violations.append(violation)
    return violations


def find_workflow_files(directory):
    """Return the .yml and .yaml files directly inside `directory`, sorted."""
    return sorted(list(directory.glob("*.yml")) + list(directory.glob("*.yaml")))


def main(argv=None):
    parser = argparse.ArgumentParser(
        description="Flag GitHub Actions references that are not pinned to a commit SHA or locked in actions.lock."
    )
    parser.add_argument(
        "directory",
        type=Path,
        help="Directory to scan for workflow files (e.g. .github/workflows).",
    )
    parser.add_argument(
        "--json",
        action="store_true",
        help="Emit machine-readable JSON instead of human-readable text.",
    )
    parser.add_argument(
        "--quiet",
        action="store_true",
        help="Emit no output; exit code alone reports the result.",
    )
    parser.add_argument(
        "--self-repo",
        metavar="OWNER/REPO",
        help="Exempt references into this repository (the one being checked).",
    )
    args = parser.parse_args(argv)

    if not args.directory.is_dir():
        print(f"{args.directory}: no such directory", file=sys.stderr)
        return 2

    violations = []
    for path in find_workflow_files(args.directory):
        violations.extend(check_file(path, args.self_repo))

    if args.json:
        print(json.dumps({"violations": violations}))
        return 1 if violations else 0

    if not args.quiet:
        if violations:
            print(
                "❌ {} GitHub Actions reference(s) not pinned to a commit SHA or locked:".format(
                    len(violations)
                )
            )
            for violation in violations:
                print(f"  • {violation}")
            print()
            print("Pin each reference to the immutable 40-character SHA of the commit")
            print("you want to run, e.g.:")
            print("  uses: actions/checkout@3d3c42e5aac5ba805825da76410c181273ba90b1")
            print("or run `gh actions-lock` to lock action references in actions.lock.")
        else:
            print("✅ All GitHub Actions references are pinned to commit SHAs or locked.")

    return 1 if violations else 0


if __name__ == "__main__":
    sys.exit(main())
