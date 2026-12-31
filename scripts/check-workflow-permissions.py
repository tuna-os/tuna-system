#!/usr/bin/env python3
"""Check that every GitHub Actions workflow declares a top-level permissions block.

tuna-os/.github#155: a workflow with no top-level `permissions:` block inherits
the repository's configured default token scope, which is almost always broader
than the jobs actually need. This script flags those workflows so the least
privilege baseline is enforced in CI.

It is intentionally dependency-free: it parses just enough YAML structure
(top-level mapping keys and their indentation) to answer one question -- does
this file declare a `permissions:` value at the top level? -- so it runs on
GitHub's ubuntu runners without a `pip install` step. `permissions: {}`
counts: it grants no scopes, the strictest declaration there is.

Usage:
    python3 check-workflow-permissions.py .github/workflows [--json] [--quiet]

Exit code is 0 when every workflow is compliant, 1 when one is not, and 2 when
the directory does not exist.
"""
from __future__ import annotations

import argparse
import json
import re
import sys
from pathlib import Path

PERMISSIONS_KEY = re.compile(r"""^(["']?)permissions\1:\s*(.*)$""")
DOC_SEPARATOR = re.compile(r"^---\s*$")


def _iter_documents(text):
    """Split a YAML stream into document bodies on top-level --- / ... separators."""
    current = []
    for line in text.splitlines():
        if DOC_SEPARATOR.match(line):
            yield "\n".join(current)
            current = []
        else:
            current.append(line)
    yield "\n".join(current)


def _has_content(document):
    """Return True if `document` has a line that is not blank or a comment."""
    return any(
        line.strip() and not line.lstrip().startswith("#")
        for line in document.splitlines()
    )


def _has_top_level_permissions(document):
    """Return True if `document` declares a top-level `permissions:` value.

    The key must have an inline value (`permissions: read-all`, or
    `permissions: {}`, which revokes every scope) or at least one child scope
    entry (an indented, non-comment line). A key present only as a comment, or
    a bare `permissions:` with no scopes under it, does not count.
    """
    in_permissions = False
    has_child = False
    for raw in document.splitlines():
        if not raw.strip() or raw.lstrip().startswith("#"):
            # Blank or comment: neither a child scope nor a block terminator.
            continue
        indent = len(raw) - len(raw.lstrip(" "))
        if indent == 0:
            # Any content at column 0, however it is spelled, ends the block.
            if in_permissions:
                return has_child
            match = PERMISSIONS_KEY.match(raw)
            if match:
                in_permissions = True
                inline = match.group(2).strip()
                if inline.startswith("#"):
                    inline = ""
                # An inline value declares intent: a scalar such as
                # "permissions: read-all", or "permissions: {}", which grants
                # no scopes at all.
                has_child = bool(inline)
            continue
        # indent > 0: a child line inside the permissions block.
        if in_permissions:
            has_child = True
    return has_child


def check_file(path):
    """Return a list of violation strings for one workflow file."""
    violations = []
    text = path.read_text(encoding="utf-8")
    # A leading `---` leaves an empty chunk before it, which is no document.
    documents = [d for d in _iter_documents(text) if _has_content(d)]
    # A file with no real document declares nothing, so it is still checked.
    for document in documents or [""]:
        if not _has_top_level_permissions(document):
            violations.append(f"{path}: missing top-level `permissions:` block")
    return violations


def find_workflow_files(directory):
    """Return the .yml and .yaml files directly inside `directory`, sorted."""
    return sorted(list(directory.glob("*.yml")) + list(directory.glob("*.yaml")))


def main(argv=None):
    parser = argparse.ArgumentParser(
        description="Flag workflows missing a top-level `permissions:` block."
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
    args = parser.parse_args(argv)

    if not args.directory.is_dir():
        print(f"{args.directory}: no such directory", file=sys.stderr)
        return 2

    violations = []
    for path in find_workflow_files(args.directory):
        violations.extend(check_file(path))

    if args.json:
        print(json.dumps({"violations": violations}))
        return 1 if violations else 0

    if not args.quiet:
        if violations:
            print(
                "❌ {} workflow(s) missing an explicit top-level permissions block:".format(
                    len(violations)
                )
            )
            for violation in violations:
                print(f"  • {violation}")
            print()
            print("Add a top-level `permissions:` block declaring the least privilege")
            print("each workflow needs, e.g.:")
            print("  permissions:")
            print("    contents: read")
        else:
            print("✅ All workflows declare an explicit top-level permissions block.")

    return 1 if violations else 0


if __name__ == "__main__":
    sys.exit(main())
