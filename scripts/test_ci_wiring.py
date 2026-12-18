"""Lint of the CI workflow and tests/req_checks.toml (T1.016)."""
import os
import re
import shlex
import shutil
import subprocess
import tempfile
import tomllib
import unittest
from pathlib import Path

import yaml

ROOT = Path(__file__).resolve().parent.parent


def workflow():
    return yaml.safe_load((ROOT / ".github/workflows/ci.yml").read_text())


def pr_workflow():
    return yaml.safe_load((ROOT / ".github/workflows/pr-ci.yml").read_text())


def run_scale_step(run, stub_rc):
    """Runs a workflow step's shell with scripts/scale_check.sh replaced by a stub that exits
    `stub_rc`. Everything lives in a temporary directory, removed when the call returns."""
    with tempfile.TemporaryDirectory() as tmp:
        tmpdir = Path(tmp)
        (tmpdir / "scripts").mkdir()
        stub = tmpdir / "scripts/scale_check.sh"
        stub.write_text(f"#!/bin/sh\nexit {stub_rc}\n")
        stub.chmod(0o755)
        summary = tmpdir / "summary.md"
        env = {**os.environ, "GITHUB_STEP_SUMMARY": str(summary)}
        proc = subprocess.run(["bash", "-e", "-c", run.replace("${{ runner.temp }}", tmp)],
                              cwd=tmp, env=env, capture_output=True, text=True, timeout=60)
        text = summary.read_text() if summary.exists() else ""
        return proc, text


class CiWiring(unittest.TestCase):
    def test_ci_runs_only_for_run_ci_or_by_hand(self):
        # ci.yml runs only when called (pr-ci.yml) or by hand; its jobs carry no condition, since
        # a job skipped by a condition reports success and would satisfy a required check.
        wf = workflow()
        on = wf.get("on", wf.get(True))
        self.assertEqual(set(on), {"workflow_call", "workflow_dispatch"})
        for name, job in wf["jobs"].items():
            if name == "test":
                # The aggregating job runs always (never skipped) and checks its needs itself.
                self.assertEqual(job.get("if"), "always()")
                first = job["steps"][0]["run"]
                for need in job["needs"]:
                    self.assertIn(f'test "${{{{ needs.{need}.result }}}}" = success', first)
                continue
            self.assertNotIn("if", job, f"job {name} must not be skippable by a condition")
        pr = pr_workflow()
        pr_on = pr.get("on", pr.get(True))
        self.assertEqual(pr_on, {"pull_request": {"types": ["labeled"]}})
        self.assertEqual(list(pr["jobs"]), ["ci"])
        job = pr["jobs"]["ci"]
        self.assertEqual(job["if"], "github.event.label.name == 'run-ci'")
        self.assertEqual(job["uses"], "./.github/workflows/ci.yml")
        self.assertIn("github.event.label.name", pr["concurrency"]["group"])

    def test_gate_ci_report_is_uploaded(self):
        wf = workflow()
        on = wf.get("on", wf.get(True))
        # CI runs when pr-ci.yml calls it (run-ci label on a pull request), or by hand.
        self.assertIn("workflow_dispatch", on)
        for ev, cfg in on.items():
            cfg = cfg or {}
            self.assertNotIn("paths", cfg, "a path filter could skip the gate")
            self.assertNotIn("paths-ignore", cfg)
        job = wf["jobs"]["stage-gate"]
        # The gate runs whenever CI runs, with no condition of its own.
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

    def test_enforcing_stage_gate_in_test_job(self):
        wf = workflow()
        job = wf["jobs"]["test"]
        self.assertFalse(job.get("continue-on-error", False))
        steps = job["steps"]
        gate = [s for s in steps if "scripts/stage_gate.py" in s.get("run", "")]
        self.assertEqual(len(gate), 1)
        run = gate[0]["run"]
        self.assertNotIn("--list", run, "test job must run the enforcing gate, not --list")
        self.assertFalse(gate[0].get("continue-on-error", False))
        self.assertEqual(gate[0].get("shell"), "bash", "bash -eo pipefail so the script's status counts")
        self.assertIn("--reqs", run)
        self.assertIn("REQ_UI_293", run, "hosted runner excludes REQ_UI_293 explicitly (measured by scale.yml)")
        # The gate reads the shards' combined output instead of running the suite again.
        out = re.search(r"--test-cmd 'cat (\S+)'", run).group(1)
        combine = [st for st in steps if f"> {out}" in st.get("run", "")]
        self.assertEqual(len(combine), 1, "exactly one step writes the test output the gate reads")
        self.assertLess(steps.index(combine[0]), steps.index(gate[0]))
        # Lints, parity and packaging are required only through `checks` being in needs, and a
        # needed job that may continue on error would report success to needs.*.result.
        self.assertEqual(set(job["needs"]), {"test-shard", "checks"})
        for need in job["needs"]:
            self.assertFalse(wf["jobs"][need].get("continue-on-error", False), f"{need} must not continue on error")
        shard = wf["jobs"]["test-shard"]
        shards = shard["strategy"]["matrix"]["shard"]
        self.assertFalse(shard["strategy"].get("fail-fast", True), "every shard runs to the end")
        for n in shards:
            self.assertIn(f"test-output-{n}.txt", combine[0]["run"])
        tests = [st for st in shard["steps"] if "scripts/ci_shards.py run" in st.get("run", "")]
        self.assertEqual(len(tests), 1)
        trun = tests[0]["run"]
        self.assertEqual(tests[0].get("shell"), "bash", "bash -o pipefail so a failing test fails the step")
        self.assertIn("tee test-output-${{ matrix.shard }}.txt", trun)
        # Only stdout goes to the file: stderr lines (cargo progress) could split a libtest line.
        self.assertNotIn("2>&1", trun)
        import importlib.util
        spec = importlib.util.spec_from_file_location("ci_shards", ROOT / "scripts/ci_shards.py")
        cs = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(cs)
        self.assertEqual(sorted(shards), list(range(1, cs.LAST + 1)))
        for n in shards:
            for c in cs.commands(n):
                for flag in ("cargo test", "--release", "--features ticad-script/python", "--no-fail-fast"):
                    self.assertIn(flag, " ".join(c))
        self.assertIn("--workspace", " ".join(cs.commands(cs.LAST)[0]), "the last shard is the rest of the workspace")
        report = re.search(r"tee (\S+)", run).group(1)
        up = [s for s in steps
              if str(s.get("uses", "")).startswith("actions/upload-artifact")
              and s.get("with", {}).get("path") == report]
        self.assertEqual(len(up), 1)
        self.assertEqual(up[0].get("if"), "always()")

        # actions/upload-artifact@v4 forbids duplicate artifact names in the same workflow run.
        names = [s["with"]["name"]
                 for j in wf["jobs"].values()
                 for s in j.get("steps", [])
                 if str(s.get("uses", "")).startswith("actions/upload-artifact")]
        self.assertEqual(len(names), len(set(names)), f"duplicate upload-artifact names: {names}")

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
        # Identity job: hosted runner, no timing, never waits (run by hand at stage gates).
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

        # Scaling workflow: on request only, on the performance machine.
        scale_text = (ROOT / ".github/workflows/scale.yml").read_text()
        scale = yaml.safe_load(scale_text)
        on = scale.get("on", scale.get(True))
        self.assertIn("workflow_dispatch", on)
        self.assertNotIn("pull_request", on)
        for cfg in on.values():
            self.assertNotIn("paths", cfg or {})
        job = scale["jobs"]["scaling"]
        self.assertIn("self-hosted", job["runs-on"])
        self.assertFalse(job.get("continue-on-error", False), "the scaling bound is enforced (T1.149)")
        scale_run = "\n".join(s.get("run", "") for s in job["steps"])
        self.assertIn("scripts/scale_check.sh", scale_run)
        script = (ROOT / "scripts/scale_check.sh").read_text()
        self.assertIn('--threads "1..$P" --pin-physical --max-serial 0.10', script)
        self.assertIn('--wait-quiet "$WAIT_S" --quiet-cpu 20 --quiet-gpu 101 --quiet-run-queue 6', script)
        self.assertIn("--settle 20 --quiet-attempts 5", script)
        self.assertNotIn("--min-speedup 5", script, "the bound is the serial fraction, not a 5x speed-up")
        self.assertIn("77", script, "exit 3 (not quiet in time) maps to not measured")

        # The quiet-machine wait is explicit: the workflow's SCALE_WAIT_S is the value the script
        # uses (its default must match), and the job limit leaves a margin for the build, the
        # reference board and the measurement.
        check_steps = [s for s in job["steps"] if "scripts/scale_check.sh" in s.get("run", "")]
        self.assertEqual(len(check_steps), 1)
        wait_s = int(check_steps[0]["env"]["SCALE_WAIT_S"])
        default = re.search(r"SCALE_WAIT_S:-(\d+)", script)
        self.assertIsNotNone(default, "scale_check.sh names its default wait")
        self.assertEqual(int(default.group(1)), wait_s, "script default and workflow wait agree")
        margin_s = job["timeout-minutes"] * 60 - wait_s
        self.assertGreaterEqual(margin_s, 60 * 60,
                                "the job limit must leave at least 60 min beyond the quiet wait")
        self.assertIn("nice -n 10 cargo build", "\n".join(s.get("run", "") for s in job["steps"]),
                      "the build yields the CPU to the CFD jobs on this machine")

        # Exit 77 (not quiet in time) is not measured: the step succeeds, marks it visibly and
        # writes it to the job summary. Any other failure still fails the step. The step's own
        # shell runs against stub scripts in a temporary directory, removed on exit.
        for stub_rc, ok in ((0, True), (77, True), (1, False), (2, False)):
            with self.subTest(exit_code=stub_rc):
                proc, summary = run_scale_step(check_steps[0]["run"], stub_rc)
                if ok:
                    self.assertEqual(proc.returncode, 0, proc.stderr)
                else:
                    self.assertNotEqual(proc.returncode, 0)
                    self.assertEqual(proc.returncode, stub_rc)
                self.assertEqual("NOT MEASURED" in summary, stub_rc == 77)
                self.assertEqual("::warning::scale check NOT MEASURED" in proc.stdout, stub_rc == 77)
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
