"""Tests for the workflow policy scripts, run as CI runs them: on a directory."""
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

SCRIPTS = Path(__file__).resolve().parent.parent
SHA = "3d3c42e5aac5ba805825da76410c181273ba90b1"
DIGEST = "0123456789abcdef" * 4


def run(script, workflow):
    """Return the exit code of `script` for a directory holding one workflow."""
    with tempfile.TemporaryDirectory() as directory:
        Path(directory, "w.yml").write_text(workflow, encoding="utf-8")
        return subprocess.run(
            [sys.executable, str(SCRIPTS / script), directory, "--quiet"],
            check=False,
        ).returncode


class PermissionsTest(unittest.TestCase):
    def check(self, workflow):
        return run("check-workflow-permissions.py", workflow)

    def test_comment_is_not_a_permissions_value(self):
        self.assertEqual(self.check("permissions: # todo\njobs: {}\n"), 1)

    def test_value_followed_by_comment_is_accepted(self):
        self.assertEqual(self.check("permissions: {} # none\njobs: {}\n"), 0)

    def test_leading_document_separator_is_accepted(self):
        workflow = "# note\n\n---\npermissions:\n  contents: read\n"
        self.assertEqual(self.check(workflow), 0)

    def test_file_without_a_real_document_is_flagged(self):
        for workflow in ("", "---\n", "# note\n---\n\n# note\n"):
            with self.subTest(workflow=workflow):
                self.assertEqual(self.check(workflow), 1)

    def test_every_real_document_is_checked(self):
        workflow = "---\npermissions: {}\n---\njobs: {}\n"
        self.assertEqual(self.check(workflow), 1)


class ActionPinsTest(unittest.TestCase):
    def check(self, value):
        return run("check-workflow-action-pins.py", f"      - uses: {value}\n")

    def test_docker_tag_is_flagged(self):
        for value in (
            "docker://alpine:latest",
            "docker://alpine",
            f"docker://alpine@{SHA}",
        ):
            with self.subTest(value=value):
                self.assertEqual(self.check(value), 1)

    def test_docker_digest_is_accepted(self):
        self.assertEqual(self.check(f"docker://alpine@sha256:{DIGEST}"), 0)

    def test_quoted_sha_is_accepted(self):
        for value in (
            f'"actions/checkout@{SHA}"',
            f"'actions/checkout@{SHA}' # v7",
        ):
            with self.subTest(value=value):
                self.assertEqual(self.check(value), 0)

    def test_quoted_tag_is_flagged(self):
        self.assertEqual(self.check('"actions/checkout@v7"'), 1)

    def test_only_a_relative_path_may_omit_the_ref(self):
        self.assertEqual(self.check("./.github/actions/setup"), 0)
        self.assertEqual(self.check('"./.github/actions/setup"'), 0)
        self.assertEqual(self.check("actions/checkout"), 1)

    # `{}` stands for the reference.
    SPELLINGS = (
        "- {{ uses: {} }}",
        "- {{ name: a, uses: {} }}",
        "- {{ uses: {}, with: {{ b: c }} }}",
        "- {{uses: {}}}",
        '- {{ "uses":"{}" }}',
        "- {{ name: 'it''s', 'uses': '{}' }} # note",
        '- "uses": {}',
        "- 'uses': {}",
        "- uses : {}",
    )

    def test_every_spelling_of_the_key_is_checked(self):
        for spelling in self.SPELLINGS:
            for ref, code in (("main", 1), (SHA, 0)):
                line = spelling.format(f"evil/x@{ref}")
                with self.subTest(line=line):
                    self.assertEqual(
                        run("check-workflow-action-pins.py", f"      {line}\n"), code
                    )

    def test_every_flow_mapping_on_a_line_is_checked(self):
        line = f"    steps: [{{ uses: a/b@{SHA} }}, {{ uses: a/b@main }}]\n"
        self.assertEqual(run("check-workflow-action-pins.py", line), 1)

    def test_spellings_in_comments_and_strings_are_ignored(self):
        for line in (
            "# - { uses: evil/x@main }",
            "- name: a # { uses: evil/x@main }",
            '# "uses": evil/x@main',
            '- run: "echo { uses: evil/x@main }"',
            "- run: jq '{uses: .a}'",
        ):
            with self.subTest(line=line):
                self.assertEqual(
                    run("check-workflow-action-pins.py", f"      {line}\n"), 0
                )


if __name__ == "__main__":
    unittest.main()
