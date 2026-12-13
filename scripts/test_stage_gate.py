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
        import tomllib

        repo_root = Path(__file__).resolve().parent.parent
        reqs_path = repo_root / "docs/plan/parts/stage2b.txt"
        reqs = [
            line.strip()
            for line in reqs_path.read_text().splitlines()
            if line.strip() and not line.strip().startswith("#")
        ]
        self.assertEqual(len(reqs), 312)
        stages = stage_gate.load_stages(repo_root / "docs/plan/stages.csv")
        rust_tags, py_tags = stage_gate.scan_tags(repo_root, stages)
        covered = {rid for ids in rust_tags.values() for rid in ids}
        covered.update(rid for ids in py_tags.values() for rid in ids)
        ck = repo_root / "tests/req_checks.toml"
        if ck.is_file():
            covered.update(tomllib.loads(ck.read_text()).keys())
        missing = [r for r in reqs if r not in covered]
        self.assertEqual(
            missing,
            [],
            msg=f"{len(missing)} Part B requirements have no tagged test or req_checks.toml entry: {missing}",
        )
        rc, out, err = gate(["2", "--reqs", str(reqs_path), "--list", "--root", str(repo_root)])
        self.assertEqual(rc, 0, msg=err)
        self.assertEqual(len(out.strip().splitlines()), 312)
        gate_report = (repo_root / "bench/stage2b-gate.txt").read_text()
        self.assertNotIn("Status: BLOCKED", gate_report)
        self.assertNotIn("NOT at all-pass", gate_report)
        self.assertNotIn("NOT MEASURED", gate_report)
        self.assertIn("summary: pass 312 of 312", gate_report)

    @staticmethod
    def _extract_fn_body(lines, start_idx):
        """Return the text inside the outer `{ ... }` of a Rust fn starting at `start_idx`."""
        text = "\n".join(lines[start_idx:])
        i = 0
        n = len(text)
        depth = 0
        body_start = None
        while i < n:
            ch = text[i]
            if ch == "/" and i + 1 < n and text[i + 1] == "/":
                nl = text.find("\n", i)
                i = n if nl == -1 else nl + 1
                continue
            if ch == "/" and i + 1 < n and text[i + 1] == "*":
                i += 2
                cdepth = 1
                while i < n and cdepth > 0:
                    if text[i] == "/" and i + 1 < n and text[i + 1] == "*":
                        cdepth += 1
                        i += 2
                    elif text[i] == "*" and i + 1 < n and text[i + 1] == "/":
                        cdepth -= 1
                        i += 2
                    else:
                        i += 1
                continue
            # Raw strings: r"...", r#"..."#, br"...", cr#"..."#, but not raw idents r#foo.
            if (ch == "r" or (ch in ("b", "c") and i + 1 < n and text[i + 1] == "r")) and (
                i == 0 or not (text[i - 1].isalnum() or text[i - 1] == "_")
            ):
                j = i + (2 if ch in ("b", "c") else 1)
                hashes = 0
                while j < n and text[j] == "#":
                    hashes += 1
                    j += 1
                if j < n and text[j] == '"':
                    i = j + 1
                    closing = '"' + ("#" * hashes)
                    end = text.find(closing, i)
                    i = n if end == -1 else end + len(closing)
                    continue
            if ch == '"':
                i += 1
                while i < n:
                    if text[i] == "\\" and i + 1 < n:
                        i += 2
                        continue
                    if text[i] == '"':
                        i += 1
                        break
                    i += 1
                continue
            # Char / byte literals ('{', '}', '\'', '\u{7b}'), but not lifetimes ('a, 'static).
            if ch == "'" and i + 1 < n:
                if text[i + 1] == "\\":
                    i += 2
                    if i < n:
                        i += 1
                    while i < n and text[i] != "'":
                        if text[i] == "\\" and i + 1 < n:
                            i += 2
                        else:
                            i += 1
                    if i < n:
                        i += 1
                    continue
                if i + 2 < n and text[i + 2] == "'" and text[i + 1] != "'":
                    i += 3
                    continue
            if ch == "{":
                if depth == 0:
                    body_start = i + 1
                depth += 1
            elif ch == "}":
                if depth > 0:
                    depth -= 1
                    if depth == 0 and body_start is not None:
                        return text[body_start:i]
            i += 1
        return None

    @staticmethod
    def _strip_comments_and_ws(code):
        import re

        code = re.sub(r"//[^\n]*", "", code)
        code = re.sub(r"/\*.*?\*/", "", code, flags=re.DOTALL)
        return re.sub(r"\s+", "", code)

    @classmethod
    def _has_assertion(cls, body, attrs, lines, depth=0):
        import re

        if any("should_panic" in attr for attr in attrs):
            return True
        code = re.sub(r"//[^\n]*", "", body)
        code = re.sub(r"/\*.*?\*/", "", code, flags=re.DOTALL)
        if re.search(
            r"\b(?:assert|assert_eq|assert_ne|debug_assert|debug_assert_eq|debug_assert_ne|panic|unreachable)\s*!",
            code,
        ):
            return True
        if depth >= 2:
            return False
        # Check same-file helper functions called from this body.
        called = set(re.findall(r"\b([a-z_][a-zA-Z0-9_]*)\s*\(", code))
        if not called:
            return False
        for idx, line in enumerate(lines):
            fm = stage_gate.RS_FN.match(line)
            if fm and fm.group(1) in called:
                helper_body = cls._extract_fn_body(lines, idx)
                if helper_body is not None and cls._has_assertion(helper_body, [], lines, depth + 1):
                    return True
        return False

    def test_extract_fn_body_handles_chars_raw_strings_lifetimes_and_comments(self):
        src = [
            "fn f<'a>(_x: &'a str) {",
            "    let a = '{';",
            "    let b = '}';",
            "    let c = '\\'';",
            '    let r1 = r#"} "{"#;',
            '    let r2 = r##"a"#b}c"##;',
            "    /* outer { /* inner } */ } */",
            "    assert!(a != b && c != r1.chars().next().unwrap() && !r2.is_empty());",
            "}",
            "fn after() {}",
        ]
        body = self._extract_fn_body(src, 0)
        self.assertIsNotNone(body)
        self.assertIn("assert!", body)
        self.assertNotIn("fn after", body)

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
        no_assert = []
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
                    body = self._extract_fn_body(lines, j) if j < len(lines) else None
                    if body is not None:
                        if not self._strip_comments_and_ws(body):
                            empty.append(f"{p.relative_to(repo_root)}:{j + 1}")
                        elif not self._has_assertion(body, attrs, lines):
                            no_assert.append(f"{p.relative_to(repo_root)}:{j + 1}")
        self.assertEqual(ignored, [], msg=f"ignored Part B tests: {ignored}")
        self.assertEqual(empty, [], msg=f"empty Part B tests: {empty}")
        self.assertEqual(no_assert, [], msg=f"Part B tests without assertions: {no_assert}")


if __name__ == "__main__":
    unittest.main()
