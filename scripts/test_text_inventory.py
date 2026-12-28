"""These tests check scripts/text_inventory.py (T5.021)."""
import contextlib
import csv
import io
import os
import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import text_inventory  # noqa: E402

FIXTURE = {
    "crates/ticad-drc/src/lib.rs": r'''
#[derive(thiserror::Error)]
pub enum DrcError {
    #[error("no copper layer {0}")]
    NoLayer(String),
    Unfilled(String),
    Overlap { first: String },
    Short,
    Open,
}
fn run(report: &mut Report) -> Result<(), String> {
    report.warn("zone was not filled");
    warnings.push(format!("track {name} is locked; left in place"));
    notes.push("warning: fills are out of date".to_owned());
    debug_assert!(true, "never shown to anyone");
    let lifetime: &'static str = "PCB_TRACE";
    let _quote = ('"', '\'');
    /* "a comment is not a string" */
    Err(format!("track {name} is too thin"))
}
impl fmt::Display for DrcError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            DrcError::Unfilled(name) => write!(f, "zone {name} has no fill"),
            DrcError::Overlap { first } => {
                write!(f, "item {first} overlaps another item")
            }
            Self::Short | DrcError::Open => f.write_str("the net is not complete"),
            _ => write!(f, "the check did not run"),
        }
    }
}
impl<T> fmt::Display for WrapError<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "the wrapped item failed")
    }
}
fn apply(name: &str) -> Result<(), OpError> {
    Err(OpError(format!("no rule named {name}")))
}
#[cfg(test)]
mod tests {
    const T: &str = "only a test reads this";
}
''',
    "crates/ticad-edit/src/commands.rs": r'''
fn spec(id: &str, title: &str, description: &str) -> CommandSpec {
    CommandSpec::new(id, title)
}
fn parse_point(s: &str, label: &str) -> Result<Point, String> {
    s.parse()
}
fn register(reg: &mut Registry) {
    let start = parse_point(text, "start");
    let mut s = spec("board.open", "Open Board", "Open a board file.");
    s.params = vec![ParamSpec::required("path", ParamType::Text).doc("Path to the file.")];
    s.menu = Some("File/Open".into());
    let mut s = CommandSpec::new("board.save", "Save Board");
    s.description = "Save the board.".into();
}
''',
    "crates/ticad-edit/src/tools/route.rs": r'''
impl Tool for RouteTool {
    fn title(&self) -> &str {
        "Route"
    }
    fn activate(&mut self) -> ToolStep {
        ToolStep::cont().with_hint("Drag to move · Esc cancel")
    }
    fn cancel(&mut self) -> ToolStep {
        ToolStep::cont().with_hint("Cancelled")
    }
}
fn presentation(name: &str) -> (&str, &str, u16) {
    match name {
        "Width" => ("Width", "Geometry", 30),
    }
}
fn commands(reg: Builder) {
    reg.menu("Tools/Query");
}
''',
    "crates/ticad-ui/src/panel.rs": r'''
fn draw(ui: &mut egui::Ui) {
    ui.label(crate::tr!("panel-title"));
    ui.label("Hardcoded status");
}
''',
    "crates/ticad-ui/locales/en.ftl": (
        "# A comment\n"
        "panel-title = Layers\n"
        "cmd-board-open-title = Open Board\n"
        "tool-route = Route\n"
        "tool-hint-drag-to-move = Drag to move\n"
        "tool-hint-esc-cancel = Esc cancel\n"
        "status-cancelled = Cancelled\n"
        "count = { $n ->\n    [one] 1 net\n   *[other] { $n } nets\n}\n"
    ),
    "apps/ticad/src/main.rs": 'const USAGE: &str = "usage: ticad drc BOARD";\n',
    "crates/ticad-mcp/src/instructions.md": "Call board_open first.\n",
}


def make_fixture(root: Path):
    for rel, content in FIXTURE.items():
        path = root / rel
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(content, encoding="utf-8")


def run_inventory(root: Path):
    out = io.StringIO()
    with contextlib.redirect_stdout(out), contextlib.redirect_stderr(out):
        rc = text_inventory.main(["--root", str(root), "--out", str(root / "out")])
    areas = {}
    for path in (root / "out").glob("*.csv"):
        with path.open(newline="", encoding="utf-8") as f:
            areas[path.stem] = list(csv.DictReader(f))
    return rc, out.getvalue(), areas


def found(rows):
    return {(r["kind"], r["id"], r["text"]) for r in rows}


class TextInventoryTest(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        make_fixture(self.root)

    def test_text_inventory_finds_fixture_strings(self):
        """The scan reports each fixture string with the area and location, and skips other literals."""
        rc, _, areas = run_inventory(self.root)
        self.assertEqual(rc, 0)
        self.assertEqual(
            found(areas["engine"]),
            {
                ("error", "DrcError::NoLayer", "no copper layer {0}"),
                ("warning", "", "zone was not filled"),
                ("error", "", "track {name} is too thin"),
                ("warning", "", "track {name} is locked; left in place"),
                ("warning", "", "warning: fills are out of date"),
                ("error", "DrcError::Unfilled", "zone {name} has no fill"),
                ("error", "DrcError::Overlap", "item {first} overlaps another item"),
                ("error", "DrcError::Open", "the net is not complete"),
                ("error", "", "the check did not run"),
                ("error", "", "the wrapped item failed"),
                ("error", "", "no rule named {name}"),
            },
        )
        self.assertEqual(
            found(areas["ui"]),
            {
                ("command-label", "board.open", "Open Board"),
                ("command-description", "board.open", "Open a board file."),
                ("command-description", "board.open", "Path to the file."),
                ("command-label", "board.open", "File/Open"),
                ("command-label", "board.save", "Save Board"),
                ("command-description", "board.save", "Save the board."),
                ("tr", "panel-title", "Layers"),
                ("tr", "cmd-board-open-title", "Open Board"),
                ("tr", "count", "{ $n ->\n[one] 1 net\n*[other] { $n } nets\n}"),
                ("label", "", "Hardcoded status"),
                ("label", "", "Route"),
                ("label", "", "Drag to move · Esc cancel"),
                ("label", "", "Cancelled"),
                ("label", "", "Width"),
                ("label", "", "Geometry"),
                ("command-label", "", "Tools/Query"),
                ("tr", "tool-route", "Route"),
                ("tr", "tool-hint-drag-to-move", "Drag to move"),
                ("tr", "tool-hint-esc-cancel", "Esc cancel"),
                ("tr", "status-cancelled", "Cancelled"),
            },
        )
        self.assertEqual(
            found(areas["api"]),
            {("cli-help", "", "usage: ticad drc BOARD"), ("reply", "", "Call board_open first.")},
        )
        self.assertEqual(areas["files"], [])
        error = next(r for r in areas["engine"] if r["id"] == "DrcError::NoLayer")
        self.assertEqual((error["file"], error["line"], error["review"]), ("crates/ticad-drc/src/lib.rs", "4", ""))
        use = next(r for r in areas["ui"] if r["id"] == "panel-title")
        self.assertEqual((use["file"], use["line"]), ("crates/ticad-ui/src/panel.rs", "3"))

    def test_text_inventory_reads_a_truncated_test_module(self):
        """A file that ends inside a test-only module declaration does not stop the scan."""
        (self.root / "crates/ticad-drc/src/cut.rs").write_text("#[cfg(test)]\nmod x", encoding="utf-8")
        rc, _, _ = run_inventory(self.root)
        self.assertEqual(rc, 0)

    def test_text_inventory_reports_untranslated_literal(self):
        """A literal the UI shows without tr! is marked and printed; translated text is not."""
        _, output, areas = run_inventory(self.root)
        flagged = {r["text"] for r in areas["ui"] if r["bypasses_tr"]}
        self.assertIn("Hardcoded status", flagged)
        self.assertIn("Save Board", flagged)  # a command with no catalogue entry
        self.assertNotIn("Layers", flagged)
        self.assertNotIn("Open Board", flagged)  # translated by cmd-board-open-title
        # The UI looks tool titles and hints up by key, so equal English text is not enough.
        self.assertNotIn("Route", flagged)
        self.assertNotIn("Drag to move · Esc cancel", flagged)
        self.assertIn("Cancelled", flagged)
        self.assertIn("Geometry", flagged)
        self.assertIn("crates/ticad-ui/src/panel.rs:4: bypasses tr!: 'Hardcoded status'", output)

    def test_text_inventory_keeps_review_marks(self):
        """A second run keeps the review column of strings that did not change."""
        run_inventory(self.root)
        path = self.root / "out/engine.csv"
        path.write_text(path.read_text(encoding="utf-8").replace("not filled,,", "not filled,,ok"), encoding="utf-8")
        _, _, areas = run_inventory(self.root)
        self.assertEqual([r["text"] for r in areas["engine"] if r["review"] == "ok"], ["zone was not filled"])


if __name__ == "__main__":
    unittest.main()
