"""Tests for scripts/compare-drc.py and CI DRC parity wiring (T2.576)."""
import importlib.util
import os
import re
import subprocess
import sys
import tomllib
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent


def load_compare_drc():
    spec = importlib.util.spec_from_file_location("compare_drc", ROOT / "scripts/compare-drc.py")
    mod = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(mod)
    return mod


def registered_check_ids():
    ids = set()
    for p in sorted((ROOT / "crates/ticad-drc/src/checks").glob("*.rs")):
        txt = p.read_text()
        for m in re.finditer(r'fn id\(&self\)\s*->\s*&\'static str\s*\{\s*"([^"]+)"', txt):
            ids.add(m.group(1))
    return ids


class DrcParityTest(unittest.TestCase):
    def test_drc_parity_covers_every_mapped_check(self):
        mod = load_compare_drc()
        self.assertTrue(hasattr(mod, "CHECK_MAP"), "compare-drc.py must define CHECK_MAP")
        self.assertTrue(hasattr(mod, "KICAD_LACKS"), "compare-drc.py must define KICAD_LACKS")
        self.assertTrue(
            hasattr(mod, "DELIBERATE_DIFFERENCES"),
            "compare-drc.py must define DELIBERATE_DIFFERENCES",
        )

        # Every registered check ID must be accounted for in CHECK_MAP, EXTERNAL_INPUT_CHECKS, or KICAD_LACKS.
        ext = getattr(mod, "EXTERNAL_INPUT_CHECKS", {})
        accounted = set(mod.CHECK_MAP.keys()) | set(ext.keys()) | set(mod.KICAD_LACKS.keys())
        reg_ids = registered_check_ids()
        missing = sorted(reg_ids - accounted)
        self.assertEqual(missing, [], f"unclassified ticad DRC checks: {missing}")

        # Verify compare-drc.py fails if a mapped type has no board exercising it.
        rc = mod.check_coverage({k: 0 for k in mod.mapped_kinds()})
        self.assertNotEqual(rc, 0, "check_coverage must fail when a mapped type is unexercised")

    def test_ci_parity_step_green_on_corpus_and_fixtures(self):
        ci_text = (ROOT / ".github/workflows/ci.yml").read_text()
        self.assertIn("scripts/parity-checks.sh drc", ci_text)
        self.assertIn("corpus and fixtures", ci_text)
        self.assertIn("--all-targets", ci_text)

        checks = tomllib.loads((ROOT / "tests/req_checks.toml").read_text())
        self.assertIn("REQ_RUL_086", checks)
        self.assertIn("scripts/compare-drc.py", checks["REQ_RUL_086"]["command"])

        target_dir = os.environ.get("CARGO_TARGET_DIR", str(ROOT / "target"))
        exe = Path(target_dir) / "release/examples/drc_json"
        if not exe.is_file():
            self.skipTest(f"drc_json binary not built at {exe}")
        if not (ROOT / "corpus/golden").exists():
            self.skipTest("corpus/golden not present")

        proc = subprocess.run(
            [sys.executable, str(ROOT / "scripts/compare-drc.py")],
            cwd=ROOT,
            capture_output=True,
            text=True,
        )
        self.assertEqual(proc.returncode, 0, f"compare-drc.py failed:\n{proc.stdout}\n{proc.stderr}")


if __name__ == "__main__":
    unittest.main()
