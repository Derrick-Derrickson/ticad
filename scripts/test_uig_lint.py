"""Tests for scripts/uig_lint.py (T2.017)."""
import contextlib
import io
import os
import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import uig_lint  # noqa: E402


def run_lint(args):
    buf, err = io.StringIO(), io.StringIO()
    with contextlib.redirect_stdout(buf), contextlib.redirect_stderr(err):
        rc = uig_lint.main(args)
    return rc, buf.getvalue(), err.getvalue()


def make_fixture(root: Path, files: dict[str, str]):
    for rel, content in files.items():
        path = root / rel
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(content, encoding="utf-8")


class UigLintTest(unittest.TestCase):
    def test_uig_lint_selftest(self):
        """A fixture with one violation of each rule is reported; a clean fixture passes."""
        with tempfile.TemporaryDirectory() as tmp:
            bad = Path(tmp) / "bad"
            make_fixture(
                bad,
                {
                    "crates/ticad-ui/src/widget.rs": "\n".join(
                        [
                            "use egui::Color32;",
                            "fn draw(ui: &mut egui::Ui) {",
                            "    let _c = Color32::from_rgb(10, 20, 30);",
                            '    ui.label("Hardcoded status");',
                            '    ui.collapsing("Advanced", |_| {}); // UIG-127',
                            '    ui.button("Save As..."); // UIG-127',
                            '    ui.button("Export all fabrication files now"); // UIG-127',
                            "}",
                        ]
                    )
                    + "\n",
                },
            )
            rc, out, _ = run_lint(["--root", str(bad)])
            self.assertEqual(rc, 1, out)
            for rule in ("UIG-027", "UIG-104", "UIG-120", "UIG-121", "UIG-127"):
                self.assertIn(rule, out, f"expected {rule} in output:\n{out}")
            self.assertIn("crates/ticad-ui/src/widget.rs:3:", out)
            self.assertIn("crates/ticad-ui/src/widget.rs:4:", out)
            self.assertIn("crates/ticad-ui/src/widget.rs:5:", out)
            self.assertIn("crates/ticad-ui/src/widget.rs:6:", out)
            self.assertIn("crates/ticad-ui/src/widget.rs:7:", out)

            clean = Path(tmp) / "clean"
            make_fixture(
                clean,
                {
                    "crates/ticad-ui/src/tokens.rs": (
                        "use egui::Color32;\n"
                        "pub const BG: Color32 = Color32::from_rgb(0x20, 0x23, 0x26);\n"
                    ),
                    "crates/ticad-edit/src/theme.rs": (
                        "pub const ACCENT: &str = \"#3DAEE9\";\n"
                    ),
                    "crates/ticad-ui/src/widget.rs": "\n".join(
                        [
                            "fn draw(ui: &mut egui::Ui) {",
                            '    ui.label(crate::tr!("status-ready", context: "Status"));',
                            '    ui.button(crate::tr!("save-as", context: "Button"));',
                            "}",
                        ]
                    )
                    + "\n",
                    "crates/ticad-edit/src/commands/file.rs": (
                        'fn menu(s: &mut Spec) { s.menu = Some("File/Save As\\u{2026}".into()); }\n'
                    ),
                    "crates/ticad-ui/locales/en.ftl": (
                        "cmd-file-save-as-title = Save As…\n"
                    ),
                },
            )
            rc, out, err = run_lint(["--root", str(clean)])
            self.assertEqual(rc, 0, out + err)
            self.assertEqual(out, "")

    def test_waiver_requires_matching_rule_comment(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            make_fixture(
                root,
                {
                    "crates/ticad-ui/src/waived.rs": "\n".join(
                        [
                            "fn draw(ui: &mut egui::Ui) {",
                            "    let _c = egui::Color32::RED; // UIG-027",
                            '    ui.label("Debug only"); // UIG-127',
                            "}",
                        ]
                    )
                    + "\n",
                },
            )
            rc, out, _ = run_lint(["--root", str(root)])
            self.assertEqual(rc, 0, out)

            make_fixture(
                root,
                {
                    "crates/ticad-ui/src/wrong_waiver.rs": (
                        "fn draw(ui: &mut egui::Ui) {\n"
                        '    ui.label("Not waived"); // UIG-027\n'
                        "}\n"
                    ),
                },
            )
            rc, out, _ = run_lint(["--root", str(root)])
            self.assertEqual(rc, 1)
            self.assertIn("UIG-127", out)
