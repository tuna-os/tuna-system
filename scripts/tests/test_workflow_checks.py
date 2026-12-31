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

    def test_any_line_at_column_zero_ends_the_block(self):
        for key in ('"on":', "'on':", "? on", "on :"):
            with self.subTest(key=key):
                workflow = f"permissions:\n{key}\n  push:\n"
                self.assertEqual(self.check(workflow), 1)

    def test_quoted_permissions_key_is_accepted(self):
        for key in ('"permissions"', "'permissions'"):
            with self.subTest(key=key):
                self.assertEqual(self.check(f"{key}: {{}}\njobs: {{}}\n"), 0)

    def test_missing_directory_is_reported_without_a_traceback(self):
        with tempfile.TemporaryDirectory() as directory:
            script = SCRIPTS / "check-workflow-permissions.py"
            result = subprocess.run(
                [sys.executable, str(script), str(Path(directory, "absent"))],
                capture_output=True,
                text=True,
                check=False,
            )
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("no such directory", result.stderr)
        self.assertNotIn("Traceback", result.stderr)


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

    def assert_exit(self, code, *workflows):
        for workflow in workflows:
            with self.subTest(workflow=workflow):
                self.assertEqual(
                    run("check-workflow-action-pins.py", workflow + "\n"), code
                )

    def test_doubled_single_quote_does_not_end_a_string(self):
        self.assert_exit(
            1,
            "- { name: 'a '' b ', uses: evil/x@main, id: 'y' }",
            "- { name: 'x '' ', uses: evil/x@main } # '",
        )
        self.assert_exit(0, "- run: 'echo ''{uses: x}'''")

    def test_quote_inside_a_plain_scalar_is_an_ordinary_character(self):
        self.assert_exit(
            1,
            "- { name: Build 'n test, uses: evil/x@main } # that's all",
            "- { name: Build 'n test, uses: evil/x@main, id: o' }",
            '- { name: a " b, uses: evil/x@main } # "',
            '- { name: a " b, uses: evil/x@main, id: o" }',
            "- { name: a:'b, uses: evil/x@main } # '",
        )

    def test_plain_block_value_is_not_searched(self):
        self.assert_exit(
            0,
            "- run: echo a, uses: b",
            "- run: jq -n '[{uses: 1}]'",
            "run: echo ${{ x }}, uses: b",
        )

    def test_flow_collection_behind_other_syntax_is_checked(self):
        self.assert_exit(
            1,
            "steps: [{ uses: evil/x@main }]",
            '"a: b": { uses: evil/x@main }',
            "- - { uses: evil/x@main }",
            "- &step { uses: evil/x@main }",
            "step: !!map { uses: evil/x@main }",
            "- - uses: evil/x@main",
            "- &step uses: evil/x@main",
            "- { ? uses : evil/x@main }",
            "- { &k uses: evil/x@main }",
        )

    def test_flow_collection_over_several_lines(self):
        self.assert_exit(
            1,
            "- {\n    name: a, uses: evil/x@main }",
            "- { name: a,\n    'b': c, uses: evil/x@main }",
            '- { name: "a\n    b", uses: evil/x@main }',
            "steps: [\n  { name: Build 'n test,\n    id: o', uses: evil/x@main } ]",
        )
        self.assert_exit(
            0,
            f"- {{\n    name: a, uses: evil/x@{SHA} }}",
            "- { name: a }\n- run: echo a, uses: b",
        )

    def test_comment_or_string_is_not_taken_for_a_block_key(self):
        self.assert_exit(
            0,
            "- name: a # note: { uses: evil/x@main }",
            "- run: 'x: { uses: evil/x@main }'",
            "- 'x: { uses: evil/x@main }'",
            "- &a 'x: { uses: evil/x@main }'",
        )

    def test_quoted_string_over_several_lines(self):
        self.assert_exit(
            1,
            '- { name: "a\n    ", uses: evil/x@main, id: "y" }',
            "- { name: 'a\n    ', uses: evil/x@main, id: 'y' }",
        )
        self.assert_exit(0, "- { name: 'a\n    { uses: evil/x@main }' }")

    def test_block_scalar_is_not_read_as_yaml(self):
        for header in ("|", ">-", "|2 # note"):
            script = f"- run: {header}\n    {{ echo a, '\n    {{ uses: b }}\n\n"
            self.assert_exit(0, script)
            # The block ends where the indentation does.
            self.assert_exit(
                1,
                script + "  env: { uses: evil/x@main }",
                script + "- { name: 'a', uses: evil/x@main }",
            )

    def test_value_on_the_next_line_is_flagged(self):
        self.assert_exit(
            1,
            "- uses:\n    evil/x@main",
            "- uses: # note\n    evil/x@main",
        )

    def test_key_on_a_continuation_line_of_a_flow_mapping(self):
        self.assert_exit(
            0,
            f"- {{\n    uses: a/b@{SHA} }}",
            f"- {{\n    uses: a/b@{SHA}, with: {{ b: c }} }}",
            '- { name: "a\n    uses: evil/x@main" }',
        )
        self.assert_exit(
            1,
            "- {\n    uses: ./x, with: { uses: evil/x@main } }",
            '- {\n    uses: ./a, name: "x\n    ", uses: evil/x@main }',
            '- { name: "a\n    uses: ./", uses: evil/x@main }',
        )

    def test_space_before_the_colon_of_a_quoted_key(self):
        self.assert_exit(
            1,
            '"steps" : [ { uses: evil/x@main } ]',
            "- 'a' : { uses: evil/x@main }",
        )
        self.assert_exit(0, '"run" : |\n  { uses: b }')

    def test_block_value_over_several_lines_is_not_read_as_yaml(self):
        # Each value holds text that looks like the start of a flow collection.
        values = (
            "a:\n- run: 'echo\n    {'",
            'a:\n- run: "echo\n\n    { \\"\n    "',
            "a:\n- run: echo\n\n    {a, '",
            "a:\n- run:\n    echo\n    [ '",
            "a:\n- run:\n    'echo\n    {'",
            "a:\n- - echo\n    { '",
            "a:\n- run: &x !!str echo\n    { '",
            "a:\n- run:\n    |\n    { '",
            "a:\n- |\n  { '",
            "--- |\n  { '\n---\na:",
        )
        for value in values:
            self.assert_exit(1, value + "\n- { uses: evil/x@main }")
            self.assert_exit(0, value + f"\n- {{ uses: evil/x@{SHA} }}")
        self.assert_exit(
            0,
            "- run: 'echo\n    { uses: evil/x@main }'",
            "- run: echo\n    { uses, evil }\n    [uses]",
            "- run: 'echo ''\n    { uses: evil/x@main }'",
        )

    def test_comment_ends_a_plain_value(self):
        self.assert_exit(
            1,
            "a:\n  - b # c\n  - { uses: evil/x@main }",
            "a: b\n # c\n { uses: evil/x@main }",
        )

    def test_flow_sequence_ends_a_value(self):
        self.assert_exit(0, f"steps: [ uses: evil/x@{SHA} ]")
        self.assert_exit(1, "steps: [ uses: evil/x@main ]")


if __name__ == "__main__":
    unittest.main()
