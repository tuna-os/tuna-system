"""package-helper.sh must pack the helper that its own cargo build wrote."""

import os
import shutil
import subprocess
import tarfile
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]

# Stands in for cargo, so the test needs no musl toolchain. Like cargo, it takes
# --target-dir first, then CARGO_TARGET_DIR, then target/ beside the manifest.
STUB_CARGO = """#!/usr/bin/env bash
set -euo pipefail
dir="${CARGO_TARGET_DIR:-}"
while [ "$#" -gt 0 ]; do
	case "$1" in
	--target-dir) dir="$2"; shift ;;
	--target) target="$2"; shift ;;
	--manifest-path) manifest="$2"; shift ;;
	esac
	shift
done
dir="${dir:-$(dirname "$manifest")/target}"
mkdir -p "$dir/$target/release"
printf fresh >"$dir/$target/release/tuna-system-helper"
"""


class PackageHelperTest(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.tmp = Path(tmp.name)
        self.repo = self.tmp / "repo"
        (self.repo / "scripts").mkdir(parents=True)
        shutil.copy2(ROOT / "scripts/package-helper.sh", self.repo / "scripts")
        shutil.copy2(ROOT / "Cargo.toml", self.repo)
        shutil.copytree(ROOT / "data", self.repo / "data")
        cargo = self.tmp / "bin/cargo"
        cargo.parent.mkdir()
        cargo.write_text(STUB_CARGO)
        cargo.chmod(0o755)

    def packed_helper(self, **extra_env):
        env = {k: v for k, v in os.environ.items() if k != "CARGO_TARGET_DIR"}
        env["PATH"] = f"{self.tmp / 'bin'}{os.pathsep}{env['PATH']}"
        env.update(extra_env)
        out = self.tmp / "out"
        run = subprocess.run(
            [self.repo / "scripts/package-helper.sh", out, "0.0.0"],
            env=env,
            capture_output=True,
            text=True,
        )
        self.assertEqual(run.returncode, 0, run.stderr)
        (tarball,) = out.glob("*.tar.gz")
        with tarfile.open(tarball) as tar:
            return tar.extractfile("usr/libexec/tuna-system-helper").read()

    def test_target_dir_from_environment_beats_stale_helper(self):
        arch = os.uname().machine
        stale = self.repo / f"target/{arch}-unknown-linux-musl/release"
        stale.mkdir(parents=True)
        (stale / "tuna-system-helper").write_text("stale")
        packed = self.packed_helper(CARGO_TARGET_DIR=str(self.tmp / "elsewhere"))
        self.assertEqual(packed, b"fresh")

    def test_default_target_dir(self):
        self.assertEqual(self.packed_helper(), b"fresh")


if __name__ == "__main__":
    unittest.main()
