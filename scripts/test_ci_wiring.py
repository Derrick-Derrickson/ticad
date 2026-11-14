"""Lint of the CI workflow and tests/req_checks.toml (T1.016)."""
import re
import shlex
import shutil
import tomllib
import unittest
from pathlib import Path

import yaml

ROOT = Path(__file__).resolve().parent.parent


def workflow():
    return yaml.safe_load((ROOT / ".github/workflows/ci.yml").read_text())


class CiWiring(unittest.TestCase):
    def test_gate_ci_report_is_uploaded(self):
        wf = workflow()
        on = wf.get("on", wf.get(True))
        for ev in ("push", "pull_request"):
            self.assertIn(ev, on)
            cfg = on[ev] or {}
            self.assertNotIn("paths", cfg, "a path filter could skip the gate")
            self.assertNotIn("paths-ignore", cfg)
        job = wf["jobs"]["stage-gate"]
        self.assertNotIn("if", job)
        self.assertFalse(job.get("continue-on-error", False), "a malformed tag must fail the job")
        steps = job["steps"]
        gate = [s for s in steps if "scripts/stage_gate.py" in s.get("run", "")]
        self.assertEqual(len(gate), 1)
        self.assertIn("--list", gate[0]["run"])
        self.assertFalse(gate[0].get("continue-on-error", False))
        self.assertEqual(gate[0].get("shell"), "bash", "bash -eo pipefail so the script's status counts")
        report = re.search(r"tee (\S+)", gate[0]["run"]).group(1)
        up = [s for s in steps if str(s.get("uses", "")).startswith("actions/upload-artifact")]
        self.assertEqual(len(up), 1)
        self.assertEqual(up[0]["with"]["path"], report)
        self.assertEqual(up[0].get("if"), "always()")

    def test_req_checks_commands_exist(self):
        checks = tomllib.loads((ROOT / "tests/req_checks.toml").read_text())
        self.assertTrue(checks)
        for rid, ent in checks.items():
            for part in re.split(r"&&|\|\||[|;]", ent["command"]):
                words = shlex.split(part)
                if not words:
                    continue
                exe = words[0]
                ok = ((ROOT / exe).is_file() or shutil.which(exe) is not None
                      or exe.startswith("target/release/"))  # built by the build step
                self.assertTrue(ok, f"{rid}: {exe} does not resolve")
                if (ROOT / exe).is_file():
                    self.assertTrue((ROOT / exe).stat().st_mode & 0o111, f"{rid}: {exe} not executable")
                    sub = re.search(r"parity-checks\.sh (\w+)", part)
                    if sub:
                        self.assertIn(sub.group(1) + ")", (ROOT / exe).read_text())

    def test_ci_runs_parity_steps_through_the_script(self):
        text = (ROOT / ".github/workflows/ci.yml").read_text()
        for k in ("replay", "drc", "pos"):
            self.assertIn(f"scripts/parity-checks.sh {k}", text)


if __name__ == "__main__":
    unittest.main()
