//! `project.files` and `project.open_file` (REQ_UI_238).

use std::path::{Path, PathBuf};
use ticad_edit::commands::registry;
use ticad_engine::Engine;
use ticad_engine::command::Params;
use ticad_testkit::parity_reply_run;

/// A temporary project directory with one small board, removed when dropped.
struct Project(PathBuf);
impl Drop for Project {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

impl Project {
    fn new(tag: &str) -> Project {
        let d = std::env::temp_dir().join(format!("ticad-edit-project-files-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let p = Project(d);
        let board = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../bench/exittest-route/ecc83-pp.kicad_pcb");
        std::fs::copy(&board, p.0.join("ecc83-pp.kicad_pcb")).unwrap();
        std::fs::copy(board.with_extension("kicad_pro"), p.0.join("ecc83-pp.kicad_pro")).unwrap();
        std::fs::write(p.0.join("fp-lib-table"), "(fp_lib_table (lib (name \"Mine\") (type \"KiCad\") (uri \"${KIPRJMOD}/mine.pretty\")))").unwrap();
        p
    }

    fn board(&self) -> PathBuf {
        self.0.join("ecc83-pp.kicad_pcb")
    }
}

// req: REQ_UI_238
#[test]
fn project_files_same_through_tl_and_mcp() {
    let p = Project::new("parity");
    let listed = parity_reply_run(&registry, &p.board(), &[], "project.files", Params::new());
    assert!(listed.contains("ecc83-pp.kicad_pcb"), "{listed}");
    assert!(listed.contains("fp-lib-table"), "{listed}");
    // After an edit the board is listed as modified through both, although MCP answers most
    // read-only commands from a snapshot that knows nothing of unsaved changes.
    let edit = ["draw.line Dwgs.User 0,0 10,0"];
    let listed = parity_reply_run(&registry, &p.board(), &edit, "project.files", Params::new());
    assert!(listed.contains("ecc83-pp.kicad_pcb  board  [open]  [modified]"), "{listed}");
    // Opening a board is not an edit, so the reply check covers it.
    parity_reply_run(&registry, &p.board(), &[], "project.open_file", Params::new().text("path", "ecc83-pp.kicad_pcb"));
}

#[test]
fn project_files_lists_groups_and_marks_the_open_board() {
    let p = Project::new("list");
    let reg = registry();
    let mut e = Engine::new();
    let r = reg.invoke(&mut e, "project.files", Params::new());
    assert!(r.is_error, "no board open: {}", r.text);

    e.open(&p.board()).unwrap();
    let r = reg.invoke(&mut e, "project.files", Params::new());
    assert!(!r.is_error, "{}", r.text);
    assert_eq!(
        r.text,
        "boards:\n  ecc83-pp.kicad_pcb  board  [open]\nlibraries:\n  mine.pretty  footprint library  Mine  [missing]\nother:\n  ecc83-pp.kicad_pro  project\n  fp-lib-table  library table"
    );
}

#[test]
fn project_open_file_opens_listed_boards_only() {
    let p = Project::new("open");
    std::fs::copy(p.board(), p.0.join("second.kicad_pcb")).unwrap();
    let reg = registry();
    let mut e = Engine::new();
    e.open(&p.board()).unwrap();

    for bad in ["nothing.kicad_pcb", "../second.kicad_pcb", "fp-lib-table"] {
        let r = reg.invoke(&mut e, "project.open_file", Params::new().text("path", bad));
        assert!(r.is_error, "{bad}: {}", r.text);
        assert_eq!(e.board_path(), Some(p.board()), "{bad}");
    }

    let r = reg.invoke(&mut e, "project.open_file", Params::new().text("path", "second.kicad_pcb"));
    assert!(!r.is_error, "{}", r.text);
    assert_eq!(e.board_path(), Some(p.0.join("second.kicad_pcb")));
}
