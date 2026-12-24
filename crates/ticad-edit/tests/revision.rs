//! Acceptance tests for the project revision identifier (T4.006, REQ_OUT_175, ARCH_IO_002).

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use ticad_edit::{commands, tl, Registry};
use ticad_engine::Engine;
use ticad_model::annot::vars::{resolve_text, unresolved_vars_in_str};
use ticad_model::annot::{HAlign, TextItem, TextStyle, VAlign};
use ticad_model::{LayerId, Point};

struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Self {
        static N: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!("ticad_revision_{}_{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
        std::fs::create_dir_all(&dir).expect("create temp dir");
        Self(dir)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

const BOARD: &str = "(kicad_pcb (version 20240108) (generator \"pcbnew\")\n\t(title_block (rev \"A1\"))\n)\n";
/// A project file with a key ticad does not know, which must survive the rewrite.
const PRO: &str = "{\n  \"custom\": {\n    \"keep\": 1\n  }\n}\n";

fn project() -> (TempDir, PathBuf) {
    let dir = TempDir::new();
    let board = dir.0.join("amp.kicad_pcb");
    std::fs::write(&board, BOARD).unwrap();
    std::fs::write(board.with_extension("kicad_pro"), PRO).unwrap();
    (dir, board)
}

fn open(board: &Path) -> Engine {
    let mut e = Engine::new();
    e.open(board).expect("open board");
    e
}

fn run(reg: &Registry, e: &mut Engine, line: &str) {
    let (id, params) = tl::parse_line(reg, line).expect("parse").expect("a command");
    let r = reg.invoke(e, &id, params);
    assert!(!r.is_error, "{line}: {}", r.text);
}

fn resolve(e: &Engine, text: &str) -> String {
    let item = TextItem {
        uuid: "t".into(),
        text: text.into(),
        at: Point::mm(0.0, 0.0),
        angle: 0.0,
        layer: LayerId::from_name("F.SilkS").unwrap(),
        size: (1_000_000, 1_000_000),
        thickness: 150_000,
        h: HAlign::Left,
        v: VAlign::Top,
        style: TextStyle::default(),
        font: None,
        frame: None,
        outline: None,
    };
    resolve_text(e.board().unwrap(), &item, None)
}

fn record(reg: &Registry, e: &mut Engine) {
    run(reg, e, "project.set_revision B2");
    run(reg, e, "project.add_revision_entry B1 2026-01-05 \"A. Person\" First release");
    run(reg, e, "project.add_revision_entry B2 2026-03-09 \"C. Other\" Moved the connector");
}

// req: REQ_OUT_175
#[test]
fn req_out_175_revision_is_stored_and_reloaded() {
    let reg = commands::registry();
    let (_dir, board) = project();
    let pro = board.with_extension("kicad_pro");
    let mut e = open(&board);
    record(&reg, &mut e);
    e.save(None).expect("save");

    let text = std::fs::read_to_string(&pro).unwrap();
    let doc: serde_json::Value = serde_json::from_str(&text).unwrap();
    assert_eq!(doc["custom"]["keep"], 1, "unknown keys are kept");
    assert_eq!(doc["ticad"]["revision"]["current"], "B2");
    assert_eq!(doc["ticad"]["revision"]["history"][1]["description"], "Moved the connector");

    let again = open(&board);
    let info = &again.board().unwrap().project_revision;
    assert_eq!(info.revision, "B2");
    assert_eq!(info.history.len(), 2);
    assert_eq!(info.history[0].revision, "B1");
    assert_eq!(info.history[0].date, "2026-01-05");
    assert_eq!(info.history[0].author, "A. Person");
    assert_eq!(info.history[0].description, "First release");

    // The same edits on a second copy give the same bytes.
    let (_dir2, board2) = project();
    let mut e2 = open(&board2);
    record(&reg, &mut e2);
    e2.save(None).expect("save");
    assert_eq!(std::fs::read_to_string(board2.with_extension("kicad_pro")).unwrap(), text);

    // An unrelated save leaves the stored revision alone.
    let mut again = open(&board);
    again.save(None).expect("save again");
    assert_eq!(std::fs::read_to_string(&pro).unwrap(), text);
}

#[test]
fn revision_variable_resolves_in_text() {
    let reg = commands::registry();
    let (_dir, board) = project();
    let mut e = open(&board);
    // Without a project revision the title block's value is shown, as before.
    assert_eq!(resolve(&e, "Rev ${REVISION}"), "Rev A1");

    // History entries but no current revision: only the title block speaks.
    run(&reg, &mut e, "project.add_revision_entry B2 2026-03-09 designer Moved the connector");
    assert_eq!(resolve(&e, "${REVISION}, ${REVISION_DATE}"), "A1, ${REVISION_DATE}");
    e.undo().expect("undo");

    record(&reg, &mut e);
    let text = "${REVISION} ${revision_date} ${REVISION_AUTHOR}: ${REVISION_DESCRIPTION}";
    assert_eq!(resolve(&e, text), "B2 2026-03-09 C. Other: Moved the connector");
    let layer = LayerId::from_name("F.SilkS").unwrap();
    assert!(unresolved_vars_in_str(e.board().unwrap(), None, layer, text).is_empty());

    // The details are those of the current revision's entry, not of the last one added.
    run(&reg, &mut e, "project.set_revision B1");
    assert_eq!(resolve(&e, "${REVISION} ${REVISION_DATE}"), "B1 2026-01-05");

    // Each command is one undo step.
    e.undo().expect("undo");
    assert_eq!(resolve(&e, "${REVISION}"), "B2");
    e.undo().expect("undo");
    assert_eq!(resolve(&e, "${REVISION_DATE}"), "${REVISION_DATE}");
    e.redo().expect("redo");
    assert_eq!(resolve(&e, "${REVISION_DATE}"), "2026-03-09");
}

#[test]
fn cleared_revision_leaves_the_project_file() {
    let reg = commands::registry();
    let (_dir, board) = project();
    let pro = board.with_extension("kicad_pro");
    let stored = || serde_json::from_str::<serde_json::Value>(&std::fs::read_to_string(&pro).unwrap()).unwrap();
    let mut e = open(&board);

    run(&reg, &mut e, "project.set_revision B2");
    e.save(None).expect("save");
    assert_eq!(stored()["ticad"]["revision"]["current"], "B2");

    // Undo after a save is written by the next save, as is clearing the value.
    e.undo().expect("undo");
    e.save(None).expect("save");
    assert!(stored().get("ticad").is_none());
    assert_eq!(stored()["custom"]["keep"], 1);

    e.redo().expect("redo");
    e.save(None).expect("save");
    run(&reg, &mut e, "project.set_revision \"\"");
    e.save(None).expect("save");
    assert!(stored().get("ticad").is_none());
    assert_eq!(resolve(&e, "${REVISION}"), "A1");

    // An entry with no revision is refused and records nothing.
    let (id, params) = tl::parse_line(&reg, "project.add_revision_entry \"\" 2026-03-09 designer").expect("parse").expect("a command");
    assert!(reg.invoke(&mut e, &id, params).is_error);
    assert!(e.board().unwrap().project_revision.history.is_empty());
}
