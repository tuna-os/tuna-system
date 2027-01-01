"""Unit tests of check-renovate-automerge-policy.py."""

import json
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

SCRIPT = Path(__file__).resolve().parent.parent / "check-renovate-automerge-policy.py"


def exit_code(config: dict) -> int:
    with tempfile.TemporaryDirectory() as tmp:
        path = Path(tmp) / "renovate.json"
        path.write_text(json.dumps(config), encoding="utf-8")
        return subprocess.run(
            [sys.executable, "-B", str(SCRIPT), str(path)],
            capture_output=True,
            check=False,
        ).returncode


def broad_automerge_then(rule: dict) -> dict:
    return {
        "automerge": True,
        "packageRules": [
            {"matchUpdateTypes": ["major"], "automerge": False, **rule}
        ],
    }


class RenovatePolicyTest(unittest.TestCase):
    def assert_exit(self, expected: int, configs: list[dict]) -> None:
        for config in configs:
            with self.subTest(config=config):
                self.assertEqual(exit_code(config), expected)

    def test_plain_automerge_is_rejected(self):
        self.assert_exit(1, [{"automerge": True}])

    def test_nested_major_automerge_is_rejected(self):
        nested = {"major": {"automerge": True}}
        self.assert_exit(
            1,
            [
                nested,
                {"packageRules": [{"matchPackageNames": ["x"], **nested}]},
                {"packageRules": [nested]},
                # A flat "false" must not hide a nested "true".
                {"packageRules": [{"automerge": False, **nested}]},
                {**nested, "packageRules": [{"automerge": False}]},
            ],
        )

    def test_nested_false_does_not_hide_flat_automerge_of_a_rule(self):
        flat = {"automerge": True}
        nested = {"major": {"automerge": False}}
        scope = {"matchPackageNames": ["x"]}
        self.assert_exit(
            1,
            [
                {"packageRules": [{**flat, **nested}]},
                {"packageRules": [flat, nested]},
                {"packageRules": [nested, flat]},
                {"packageRules": [{**scope, **flat, **nested}]},
                {"packageRules": [{**scope, **flat}, nested]},
                {"packageRules": [flat, {**scope, **nested}]},
                {**nested, "packageRules": [flat]},
                # A scoped nested "false" does not clear a broad "true".
                {**flat, "packageRules": [{**scope, **nested}]},
            ],
        )

    def test_legacy_matcher_does_not_cancel_broad_automerge(self):
        legacy = [
            "paths",
            "languages",
            "baseBranchList",
            "managers",
            "datasources",
            "depTypeList",
            "packageName",
            "packageNames",
            "packagePattern",
            "packagePatterns",
            "sourceUrlPrefixes",
        ]
        self.assert_exit(
            1,
            [broad_automerge_then({key: ["y"]}) for key in legacy]
            + [
                {
                    "automerge": True,
                    "packageRules": [{"updateTypes": ["minor"], "automerge": False}],
                }
            ],
        )

    def test_scoped_rule_does_not_cancel_broad_automerge(self):
        self.assert_exit(
            1,
            [
                broad_automerge_then({"matchRepositories": ["x/y"]}),
                broad_automerge_then({"matchNewValue": "/^1/"}),
                broad_automerge_then({"excludePackageNames": ["x"]}),
            ],
        )

    def test_builtin_automerge_presets_are_rejected(self):
        major = {"matchUpdateTypes": ["major"]}
        configs = [{"extends": ["config:recommended", ":automergeAll"]}]
        for preset in [":automergeAll", ":automergeMajor"]:
            for extends in [[preset], preset, [f"default{preset}"], [f"{preset}()"]]:
                nested = {"extends": extends}
                configs += [
                    nested,
                    {"major": nested},
                    {"packageRules": [{**major, **nested}]},
                    {"packageRules": [{"major": nested}]},
                    {"packageRules": [{**nested, "major": {"automerge": False}}]},
                ]
        self.assert_exit(1, configs)

    def test_builtin_presets_with_automerging_package_rules_are_rejected(self):
        major = {"matchUpdateTypes": ["major"]}
        rejected = []
        accepted = []
        for preset in [":automergeLinters", ":automergeTesters", ":automergeTypes"]:
            nested = {"extends": [preset]}
            rejected += [
                nested,
                {"extends": f"default{preset}", "automerge": False},
                {"major": nested},
                {"packageRules": [{**major, **nested}]},
                {"packageRules": [{**major, "extends": f"default{preset}()"}]},
                {"packageRules": [{**nested, "automerge": False}]},
                {"packageRules": [{"major": nested}]},
                {"packageRules": [{**major, "major": nested}]},
            ]
            accepted += [
                {"minor": nested},
                {"packageRules": [{"matchUpdateTypes": ["minor"], **nested}]},
                {"packageRules": [{"matchUpdateTypes": ["minor"], "major": nested}]},
            ]
        self.assert_exit(1, rejected)
        self.assert_exit(0, accepted)

    def test_own_keys_override_builtin_presets(self):
        configs = []
        for preset in [":automergeAll", ":automergeMajor"]:
            off = {"extends": [preset], "automerge": False}
            configs += [
                off,
                {"extends": preset, "major": {"automerge": False}},
                {"extends": [preset], "packageRules": [{"automerge": False}]},
                {"packageRules": [off]},
            ]
        self.assert_exit(0, configs)

    def test_later_builtin_preset_overrides_an_earlier_one(self):
        on_off = [":automergeAll", ":automergeDisabled"]
        self.assert_exit(
            0,
            [
                {"extends": on_off},
                {"packageRules": [{"extends": on_off}]},
                {"automerge": True, "major": {"extends": ":automergeDisabled"}},
            ],
        )
        self.assert_exit(1, [{"extends": on_off[::-1]}])

    def test_compliant_configs_are_accepted(self):
        self.assert_exit(
            0,
            [
                {},
                {"minor": {"automerge": True}},
                {
                    "packageRules": [
                        {"matchUpdateTypes": ["minor"], "automerge": True}
                    ]
                },
                {
                    "packageRules": [
                        {
                            "matchUpdateTypes": ["minor"],
                            "major": {"automerge": True},
                        }
                    ]
                },
                broad_automerge_then({}),
                {"automerge": True, "major": {"automerge": False}},
                {
                    "automerge": True,
                    "packageRules": [{"major": {"automerge": False}}],
                },
            ],
        )


if __name__ == "__main__":
    unittest.main()
