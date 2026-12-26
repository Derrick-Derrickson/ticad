"""Tests for scripts/uig_matrix.py (T5.017)."""
import contextlib
import csv
import io
import os
import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import uig_matrix  # noqa: E402

ROOT = Path(__file__).resolve().parent.parent
SCREENS = "screen_id,kind,source_module,owning_task\npanel.layers,panel,layers.rs,T5.061\n"


def run(root, *args):
    out, err = io.StringIO(), io.StringIO()
    with contextlib.redirect_stdout(out), contextlib.redirect_stderr(err):
        rc = uig_matrix.main(["--root", str(root), *args])
    return rc, out.getvalue() + err.getvalue()


def matrix(root):
    with open(root / uig_matrix.MATRIX, newline="", encoding="utf-8") as f:
        return list(csv.DictReader(f))


def save(root, rows):
    with open(root / uig_matrix.MATRIX, "w", newline="", encoding="utf-8") as f:
        writer = csv.DictWriter(f, uig_matrix.COLUMNS, lineterminator="\n")
        writer.writeheader()
        writer.writerows(rows)


class UigMatrixTest(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        self.put(uig_matrix.GUIDE, (ROOT / uig_matrix.GUIDE).read_text(encoding="utf-8"))
        self.put(uig_matrix.SCREENS, SCREENS)

    def put(self, rel, text):
        path = self.root / rel
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(text, encoding="utf-8")

    def filled(self):
        """A generated matrix with every row passed with evidence."""
        rc, out = run(self.root)
        self.assertEqual(rc, 0, out)
        rows = matrix(self.root)
        for row in rows:
            row.update(status="pass", evidence="some_test")
        save(self.root, rows)
        return rows

    def assert_check_fails(self, rows, expected):
        save(self.root, rows)
        rc, out = run(self.root, "--check")
        self.assertEqual(rc, 1, out)
        self.assertIn(expected, out)

    def test_uig_matrix_lists_all_140_rules(self):
        rc, out = run(self.root)
        self.assertEqual(rc, 0, out)
        rows = matrix(self.root)
        self.assertEqual(sorted(r["rule"] for r in rows), [f"UIG-{n:03}" for n in range(1, 141)])
        for row in rows:
            kinds = row["check"].split("+")
            self.assertTrue(set(kinds) <= {"review", "test", "lint", "measure"}, row)
            self.assertEqual((row["screen"], row["task"]), ("panel.layers", "T5.061"))
        checks = {r["rule"]: r["check"] for r in rows}
        self.assertEqual(checks["UIG-002"], "lint")
        self.assertEqual(checks["UIG-043"], "measure")
        self.assertEqual(checks["UIG-008"], "lint+review")
        # A second kind that follows a parenthesised example.
        self.assertEqual(checks["UIG-118"], "lint+review")

    def test_rules_are_listed_without_a_catalogue_but_do_not_pass(self):
        (self.root / uig_matrix.SCREENS).unlink()
        rows = self.filled()
        self.assertEqual(len(rows), 140)
        self.assertEqual({r["screen"] for r in rows}, {""})
        rc, out = run(self.root, "--check")
        self.assertEqual(rc, 1, out)
        self.assertIn("screen is empty", out)

    def test_uig_matrix_check_fails_on_empty_cell(self):
        rows = self.filled()
        rc, out = run(self.root, "--check")
        self.assertEqual(rc, 0, out)
        for column, expected in [("status", "status is empty"), ("task", "task is empty"),
                                 ("evidence", "pass without evidence")]:
            bad = [dict(r) for r in rows]
            bad[3][column] = "  "
            self.assert_check_fails(bad, f"UIG-004 panel.layers: {expected}")
        for status, expected in [("fail", "fail"), ("ok", "unknown status")]:
            bad = [dict(r) for r in rows]
            bad[3]["status"] = status
            self.assert_check_fails(bad, f"UIG-004 panel.layers: {expected}")

    def test_uig_matrix_rejects_not_applicable_without_reason(self):
        rows = self.filled()
        rows[0].update(status="not applicable", evidence="", reason="")
        self.assert_check_fails(rows, "UIG-001 panel.layers: not applicable without a reason")
        rows[0]["reason"] = "the panel has no canvas"
        save(self.root, rows)
        rc, out = run(self.root, "--check")
        self.assertEqual(rc, 0, out)

    def test_check_fails_on_missing_stale_or_duplicate_rows(self):
        rows = self.filled()
        self.assert_check_fails(rows[:-1], "UIG-140 panel.layers: row is missing")
        self.assert_check_fails(rows + [rows[0]], "UIG-001 panel.layers: duplicate row")
        self.assert_check_fails(rows + [dict(rows[0], screen="gone")], "UIG-001 gone: no such")
        self.assert_check_fails([dict(rows[0], check="test")] + rows[1:], "check kind")

    def test_check_does_not_write_and_fails_without_a_matrix(self):
        rc, out = run(self.root, "--check")
        self.assertEqual(rc, 1, out)
        self.assertFalse((self.root / uig_matrix.MATRIX).exists())

    def test_update_keeps_filled_cells_and_adds_new_screens(self):
        before = self.filled()
        before[0].update(status="not applicable", reason="no canvas", evidence="shot.png",
                         task="T5.099")
        save(self.root, before)
        self.put(uig_matrix.SCREENS, SCREENS + "dialog.new,dialog,new.rs,T5.070\n")
        rc, out = run(self.root)
        self.assertEqual(rc, 0, out)
        rows = matrix(self.root)
        self.assertEqual(len(rows), 280)
        self.assertEqual(rows[:140], before)
        added = {(r["screen"], r["status"], r["task"]) for r in rows[140:]}
        self.assertEqual(added, {("dialog.new", "", "T5.070")})

    def test_update_drops_stale_rows_and_prints_what_was_filled_in(self):
        rows = self.filled()
        save(self.root, rows + [dict(rows[0], screen="gone", status="", evidence="old.png")])
        rc, out = run(self.root)
        self.assertEqual(rc, 0, out)
        self.assertIn("dropped UIG-001 gone (old.png)", out)
        self.assertEqual(matrix(self.root), rows)

    def test_reads_a_matrix_saved_with_a_byte_order_mark(self):
        self.filled()
        path = self.root / uig_matrix.MATRIX
        path.write_bytes(b"\xef\xbb\xbf" + path.read_bytes().replace(b"\n", b"\r\n"))
        rc, out = run(self.root, "--check")
        self.assertEqual(rc, 0, out)

    def test_a_file_that_is_not_utf8_is_reported_without_a_traceback(self):
        self.filled()
        (self.root / uig_matrix.MATRIX).write_bytes(b"\xff\xfe")
        for args in ([], ["--check"]):
            rc, out = run(self.root, *args)
            self.assertEqual(rc, 1, out)
            self.assertIn("uig_matrix: ", out)

    def test_update_refuses_to_drop_screen_rows_without_a_catalogue(self):
        self.filled()
        (self.root / uig_matrix.SCREENS).unlink()
        before = (self.root / uig_matrix.MATRIX).read_text(encoding="utf-8")
        rc, out = run(self.root)
        self.assertEqual(rc, 1, out)
        self.assertEqual((self.root / uig_matrix.MATRIX).read_text(encoding="utf-8"), before)

    def test_findings_file_has_its_columns(self):
        header = (ROOT / "docs/release/findings.csv").read_text(encoding="utf-8").splitlines()[0]
        self.assertEqual(header, "id,rule_or_area,screen,finding,proposed_fix,status")


if __name__ == "__main__":
    unittest.main()
