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

    def test_scale_jobs_present_in_workflows(self):
        # Identity job: every push and pull request, hosted runner, no timing, never waits.
        jobs = workflow()["jobs"]
        ident = [j for j in jobs.values()
                 if any("--identity-only" in s.get("run", "") for s in j.get("steps", []))]
        self.assertEqual(len(ident), 1, "exactly one identity job in ci.yml")
        ident_run = "\n".join(s.get("run", "") for s in ident[0]["steps"])
        self.assertIn("bench refboard", ident_run)
        self.assertIn("bench scale", ident_run)
        self.assertIn("--identity-only --threads 1,2,8 --check", ident_run)
        self.assertNotIn("--wait-quiet", ident_run)
        self.assertNotIn("--min-speedup", ident_run)
        self.assertNotIn("self-hosted", str(ident[0].get("runs-on")))

        # Scaling workflow: main and on request only, on the performance machine.
        scale_text = (ROOT / ".github/workflows/scale.yml").read_text()
        scale = yaml.safe_load(scale_text)
        on = scale.get("on", scale.get(True))
        self.assertIn("workflow_dispatch", on)
        self.assertEqual(on["push"]["branches"], ["main"])
        self.assertNotIn("pull_request", on)
        self.assertNotIn("paths", on["push"])
        job = scale["jobs"]["scaling"]
        self.assertIn("self-hosted", job["runs-on"])
        self.assertGreater(job["timeout-minutes"], 12 * 60,
                           "the job limit must outlast the default 12 h quiet-machine wait")
        self.assertTrue(job.get("continue-on-error"), "reports without failing until T1.149")
        scale_run = "\n".join(s.get("run", "") for s in job["steps"])
        self.assertIn("scripts/scale_check.sh", scale_run)
        script = (ROOT / "scripts/scale_check.sh").read_text()
        self.assertIn("--threads 1,2,4,8 --check --min-speedup 5 --wait-quiet", script)
        self.assertIn("77", script, "exit 3 (not quiet in time) maps to not measured")
        for word in ("pkill", "killall", "kill "):
            self.assertNotIn(word, script + scale_text, "the job signals no process")

        # The reference board is generated outside the repository and never committed.
        self.assertIn("${{ runner.temp }}/refboard.kicad_pcb", ident_run)
        self.assertIn("${{ runner.temp }}/refboard.kicad_pcb", scale_run)
        checks = tomllib.loads((ROOT / "tests/req_checks.toml").read_text())
        self.assertIn("REQ_UI_293", checks)
        self.assertIn("scripts/scale_check.sh", checks["REQ_UI_293"]["command"])


if __name__ == "__main__":
    unittest.main()
