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
        (d / k).parent.mkdir(parents=True, exist_ok=True)
        (d / k).write_text(v)
    return ["--root", str(d), "--test-cmd", "cat out.txt", "--python-test-cmd", "cat pyout.txt"]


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

    def test_bare_name_collision_with_another_file_is_an_error(self):
        with tempfile.TemporaryDirectory() as d:
            a = fixture(d, [("REQ_A_001", "roundtrip")], [("roundtrip", "ok")],
                        extra_files={"crates/b/src/lib.rs": "#[test]\nfn roundtrip() {}\n"})
            rc, out, err = gate(["1"] + a)
        self.assertEqual(rc, 2)
        self.assertIn("roundtrip", err)
        self.assertIn("ambiguous", err)
        self.assertNotIn("pass", out)

    def test_should_panic_line_is_matched(self):
        with tempfile.TemporaryDirectory() as d:
            a = fixture(d, [("REQ_A_001", "boom")], [])
            (Path(d) / "out.txt").write_text("test boom - should panic ... ok\n")
            rc, out, _ = gate(["1", "--only", "REQ_A_001"] + a)
        self.assertEqual(rc, 0)
        self.assertIn("REQ_A_001       pass", out)

    def test_only_outside_set_is_an_error(self):
        with tempfile.TemporaryDirectory() as d:
            a = fixture(d, [("REQ_A_001", "t1")], [("t1", "ok")],
                        extra_files={"list.txt": "REQ_A_001\n"})
            rc, out, err = gate(["1", "--only", "REQ_B_001"] + a)
            self.assertEqual(rc, 2)
            self.assertIn("REQ_B_001", err)
            rc, out, err = gate(["1", "--only", "REQ_A_002", "--reqs", str(Path(d) / "list.txt")] + a)
            self.assertEqual(rc, 2)
            self.assertIn("REQ_A_002", err)

    def test_empty_requirement_set_is_an_error(self):
        with tempfile.TemporaryDirectory() as d:
            a = fixture(d, [("REQ_A_001", "t1")], [("t1", "ok")],
                        extra_files={"empty.txt": "# nothing\n\n"})
            rc, _, err = gate(["1", "--reqs", str(Path(d) / "empty.txt")] + a)
            self.assertEqual(rc, 2)
            self.assertIn("no requirements", err)
            rc, _, err = gate(["0"] + a)
            self.assertEqual(rc, 2)
            self.assertIn("no requirements", err)

    def test_tag_not_attached_to_a_test_is_an_error(self):
        cases = {
            "blank": TAG + "REQ_A_001\n\n#[test]\nfn t() {}\n",
            "tokio": TAG + "REQ_A_001\n#[tokio::test]\nasync fn t() {}\n",
            "gap": TAG + "REQ_A_001\n#[test]\n\nfn t() {}\n",
            "unknown": TAG + "REQ_Z_999\n\n#[test]\nfn t() {}\n",
            "eof": TAG + "REQ_A_001\n",
        }
        for name, src in cases.items():
            with self.subTest(name), tempfile.TemporaryDirectory() as d:
                a = fixture(d, [], [], extra_files={"crates/c/tests/t.rs": src})
                rc, _, err = gate(["1"] + a)
                self.assertEqual(rc, 2)
                self.assertIn("t.rs:1", err)

    def test_python_tagged_tests_pass_fail_and_skipped(self):
        py = ("# " + "req: REQ_A_001\ndef test_p1(): pass\n\n"
              "# " + "req: REQ_A_002\ndef test_p2(): pass\n\n"
              "# " + "req: REQ_A_003\ndef test_p3(): pass\n\n")
        with tempfile.TemporaryDirectory() as d:
            a = fixture(d, [], [], extra_files={
                "scripts/test_x.py": py,
                "pyout.txt": "test_p1 (test_x.T.test_p1) ... ok\n"
                             "test_p2 (test_x.T.test_p2) ... FAIL\n"
                             "test_p3 (test_x.T.test_p3) ... skipped 'no'\n"})
            rc, out, _ = gate(["1"] + a)
        self.assertEqual(rc, 1)
        self.assertIn("REQ_A_001       pass", out)
        self.assertIn("REQ_A_002       fail", out)
        self.assertIn("REQ_A_003       missing", out)

    def test_python_docstring_two_line_form_is_parsed(self):
        py = "# " + "req: REQ_A_001\ndef test_doc(): pass\n"
        with tempfile.TemporaryDirectory() as d:
            a = fixture(d, [], [], extra_files={
                "scripts/test_x.py": py,
                "pyout.txt": "test_doc (test_x.T.test_doc)\nDoes a thing. ... ok\n"})
            rc, out, _ = gate(["1", "--only", "REQ_A_001"] + a)
        self.assertEqual(rc, 0)
        self.assertIn("REQ_A_001       pass", out)

    def test_python_name_collision_is_an_error(self):
        py = "# " + "req: REQ_A_001\ndef test_dup(): pass\n"
        with tempfile.TemporaryDirectory() as d:
            a = fixture(d, [], [], extra_files={"scripts/test_x.py": py,
                                                "scripts/test_y.py": "def test_dup(): pass\n"})
            rc, _, err = gate(["1"] + a)
        self.assertEqual(rc, 2)
        self.assertIn("ambiguous", err)

    def test_no_run_reports_not_run_and_exits_one(self):
        with tempfile.TemporaryDirectory() as d:
            a = fixture(d, [("REQ_A_001", "t1")], [("t1", "ok")])
            rc, out, _ = gate(["1", "--only", "REQ_A_001", "--no-run"] + a)
        self.assertEqual(rc, 1)
        self.assertIn("REQ_A_001       not run", out)

    def test_req_checks_unknown_id_is_an_error(self):
        with tempfile.TemporaryDirectory() as d:
            a = fixture(d, [], [], checks='[REQ_Z_999]\ncommand = "exit 0"\n')
            rc, _, err = gate(["1"] + a)
        self.assertEqual(rc, 2)
        self.assertIn("REQ_Z_999", err)

    def test_failing_test_command_prints_status_and_stderr_tail(self):
        with tempfile.TemporaryDirectory() as d:
            a = fixture(d, [("REQ_A_001", "t1")], [])
            a[a.index("--test-cmd") + 1] = "echo 'error[E0425]: broken build' >&2; exit 101"
            rc, out, err = gate(["1", "--only", "REQ_A_001"] + a)
        self.assertEqual(rc, 1)
        self.assertIn("REQ_A_001       missing", out)
        self.assertIn("101", err)
        self.assertIn("broken build", err)

    def test_stage_gate_part_b_reports_312_pass(self):
        repo_root = Path(__file__).resolve().parent.parent
        reqs = [
            line.strip()
            for line in (repo_root / "docs/plan/parts/stage2b.txt").read_text().splitlines()
            if line.strip() and not line.strip().startswith("#")
        ]
        self.assertEqual(len(reqs), 312)
        csv_rows = ["requirement,stage,architecture_items,title"] + [
            f"{r},2,ARCH_CORE_010,req" for r in reqs
        ]
        tests = [(r, f"t_{r.lower()}") for r in reqs]
        results = [(f"t_{r.lower()}", "ok") for r in reqs]
        with tempfile.TemporaryDirectory() as d:
            a = fixture(
                d,
                tests,
                results,
                extra_files={
                    "docs/plan/stages.csv": "\n".join(csv_rows) + "\n",
                    "docs/plan/parts/stage2b.txt": "\n".join(reqs) + "\n",
                },
            )
            rc, out, err = gate(
                ["2", "--reqs", str(Path(d) / "docs/plan/parts/stage2b.txt")] + a
            )
        self.assertEqual(rc, 0, msg=err)
        self.assertIn("summary: pass 312 of 312", out)

    def test_no_part_b_requirement_test_is_ignored_or_empty(self):
        import re

        repo_root = Path(__file__).resolve().parent.parent
        reqs = {
            line.strip()
            for line in (repo_root / "docs/plan/parts/stage2b.txt").read_text().splitlines()
            if line.strip() and not line.strip().startswith("#")
        }
        ignored = []
        empty = []
        for top in ("crates", "apps"):
            base = repo_root / top
            for p in sorted(base.rglob("*.rs")) if base.is_dir() else []:
                lines = p.read_text(errors="replace").splitlines()
                for i, line in enumerate(lines):
                    m = stage_gate.RS_TAG.match(line)
                    if not m:
                        continue
                    ids = [t for t in re.split(r"[,\s]+", m.group(1)) if t]
                    if not any(r in reqs for r in ids):
                        continue
                    j = i + 1
                    attrs = []
                    while j < len(lines) and lines[j].lstrip().startswith("#["):
                        attrs.append(lines[j].strip())
                        j += 1
                    if any("ignore" in attr for attr in attrs):
                        ignored.append(f"{p.relative_to(repo_root)}:{j + 1}")
                    if j < len(lines) and re.search(r"\{\s*\}\s*$", lines[j]):
                        empty.append(f"{p.relative_to(repo_root)}:{j + 1}")
        self.assertEqual(ignored, [], msg=f"ignored Part B tests: {ignored}")
        self.assertEqual(empty, [], msg=f"empty Part B tests: {empty}")


if __name__ == "__main__":
    unittest.main()
