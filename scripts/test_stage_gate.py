"""Tests for stage_gate.py. Fixtures are built in temp dirs; the cargo run is replaced by a command
that prints cargo-style result lines. Tags are assembled in code so this file holds no real tag."""
import contextlib
import io
import os
import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import stage_gate  # noqa: E402

TAG = "// " + "req: "
CSV = """requirement,stage,architecture_items,title
REQ_A_001,1,X,a
REQ_A_002,1,X,b
REQ_A_003,1,X,c
REQ_B_001,2,X,later
"""


def rust_src(tests):
    out = ""
    for tag, name in tests:
        out += (TAG + tag + "\n" if tag else "") + "#[test]\nfn " + name + "() {}\n\n"
    return out


def fixture(d, tests, results, extra_files=None, checks=None):
    d = Path(d)
    (d / "docs/plan").mkdir(parents=True)
    (d / "docs/plan/stages.csv").write_text(CSV)
    (d / "crates/c/tests").mkdir(parents=True)
    (d / "crates/c/tests/t.rs").write_text(rust_src(tests))
    (d / "out.txt").write_text("".join(f"test {n} ... {r}\n" for n, r in results))
    if checks is not None:
        (d / "tests").mkdir()
        (d / "tests/req_checks.toml").write_text(checks)
    for k, v in (extra_files or {}).items():
        (d / k).write_text(v)
    return ["--root", str(d), "--test-cmd", "cat out.txt"]


def gate(args):
    buf, err = io.StringIO(), io.StringIO()
    with contextlib.redirect_stdout(buf), contextlib.redirect_stderr(err):
        rc = stage_gate.main(args)
    return rc, buf.getvalue(), err.getvalue()


class StageGate(unittest.TestCase):
    def test_gate_reports_pass_fail_missing(self):
        with tempfile.TemporaryDirectory() as d:
            a = fixture(d, [("REQ_A_001", "t_pass"), ("REQ_A_002", "t_fail"), (None, "untagged")],
                        [("t_pass", "ok"), ("t_fail", "FAILED"), ("untagged", "ok")])
            rc, out, _ = gate(["1"] + a)
        self.assertEqual(rc, 1)
        self.assertIn("REQ_A_001       pass", out)
        self.assertIn("REQ_A_002       fail", out)
        self.assertIn("REQ_A_003       missing", out)
        self.assertNotIn("REQ_B_001", out)
        self.assertEqual(out.splitlines()[:3], sorted(out.splitlines()[:3]))

    def test_all_pass_exits_zero_and_ignored_or_uncompiled_is_missing(self):
        with tempfile.TemporaryDirectory() as d:
            a = fixture(d, [("REQ_A_001", "t1"), ("REQ_A_002", "t_ign"), ("REQ_A_003", "t_gone")],
                        [("t1", "ok"), ("t_ign", "ignored")])
            rc, out, _ = gate(["1"] + a)
            self.assertEqual(rc, 1)
            self.assertIn("REQ_A_002       missing", out)
            self.assertIn("REQ_A_003       missing", out)
            rc, out, _ = gate(["1", "--only", "REQ_A_001"] + a)
            self.assertEqual(rc, 0)

    def test_tag_with_two_ids_counts_for_both(self):
        with tempfile.TemporaryDirectory() as d:
            a = fixture(d, [("REQ_A_001, REQ_A_002", "both"), ("REQ_A_003", "t3")],
                        [("both", "ok"), ("t3", "ok")])
            rc, out, _ = gate(["1"] + a)
        self.assertEqual(rc, 0)
        self.assertIn("REQ_A_001       pass", out)
        self.assertIn("REQ_A_002       pass", out)

    def test_tag_with_unknown_id_is_rejected(self):
        with tempfile.TemporaryDirectory() as d:
            a = fixture(d, [("REQ_Z_999", "t")], [("t", "ok")])
            rc, _, err = gate(["1"] + a)
        self.assertEqual(rc, 2)
        self.assertIn("REQ_Z_999", err)

    def test_gate_reads_req_checks(self):
        checks = ('[REQ_A_001]\ncommand = "exit 0"\n[REQ_A_002]\ncommand = "exit 3"\n'
                  '[REQ_A_003]\ncommand = "exit 77"\n')
        with tempfile.TemporaryDirectory() as d:
            a = fixture(d, [], [], checks=checks)
            rc, out, _ = gate(["1"] + a)
        self.assertEqual(rc, 1)
        self.assertIn("REQ_A_001       pass", out)
        self.assertIn("REQ_A_002       fail", out)
        self.assertIn("REQ_A_003       not measured", out)

    def test_gate_reqs_file_restricts_report_and_exit_status(self):
        with tempfile.TemporaryDirectory() as d:
            a = fixture(d, [("REQ_A_001", "t1"), ("REQ_A_002", "t2")], [("t1", "ok"), ("t2", "FAILED")],
                        extra_files={"list.txt": "REQ_A_001\n"})
            rc, out, _ = gate(["1", "--reqs", str(Path(d) / "list.txt")] + a)
        self.assertEqual(rc, 0)
        self.assertIn("REQ_A_001", out)
        self.assertNotIn("REQ_A_002", out)

    def test_gate_reqs_file_rejects_id_of_a_later_stage(self):
        with tempfile.TemporaryDirectory() as d:
            a = fixture(d, [("REQ_A_001", "t1")], [("t1", "ok")],
                        extra_files={"list.txt": "REQ_A_001\nREQ_B_001\n"})
            rc, _, err = gate(["1", "--reqs", str(Path(d) / "list.txt")] + a)
        self.assertEqual(rc, 2)
        self.assertIn("REQ_B_001", err)

    def test_list_does_not_run(self):
        with tempfile.TemporaryDirectory() as d:
            a = fixture(d, [("REQ_A_001", "t1")], [])
            rc, out, _ = gate(["1", "--list"] + a)
        self.assertEqual(rc, 0)
        self.assertIn("REQ_A_001  t1", out)


if __name__ == "__main__":
    unittest.main()
