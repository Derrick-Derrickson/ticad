//! T2.403: command parity tests for `setup.set`, `setup.get` and `setup.origin` across the
//! registry, tl and MCP.

use std::path::PathBuf;
use std::sync::Arc;
use ticad_edit::commands::registry;
use ticad_engine::command::Params;
use ticad_engine::Engine;
use ticad_testkit::parity;

const BOARD: &str = r#"(kicad_pcb (version 20240108) (generator "pcbnew")
  (general (thickness 1.6))
  (paper "A4")
  (layers (0 "F.Cu" signal) (2 "B.Cu" signal))
  (setup (pad_to_mask_clearance 0))
  (net 0 "")
  (segment (start 1 2) (end 10 2) (width 0.25) (layer "F.Cu") (net 0) (uuid "11111111-1111-1111-1111-111111111111")))
"#;

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> TempDir {
        let dir = std::env::temp_dir().join(format!("ticad_setup_cmd_{}_{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        TempDir(dir)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn scratch_board(tag: &str) -> (TempDir, PathBuf) {
    let dir = TempDir::new(tag);
    let path = dir.0.join("board.kicad_pcb");
    std::fs::write(&path, BOARD).expect("write scratch board");
    (dir, path)
}

#[test]
fn setup_set_and_origin_command_parity() {
    let (_dir, board) = scratch_board("parity");

    let saved_sheet = parity(&board, "setup.set", Params::new().text("name", "sheet.size").text("value", "A3 portrait"));
    assert!(String::from_utf8_lossy(&saved_sheet).contains("(paper \"A3\" portrait)"));

    let _saved_extents = parity(&board, "setup.set", Params::new().text("name", "board.extents").text("value", "0 0 120 80"));

    let saved_drill = parity(&board, "setup.origin", Params::new().text("kind", "drill").text("at", "10,20"));
    assert!(String::from_utf8_lossy(&saved_drill).contains("origins"));

    let saved_place = parity(&board, "setup.origin", Params::new().text("kind", "placement").text("at", "-5,7.5"));
    assert!(String::from_utf8_lossy(&saved_place).contains("(aux_axis_origin -5 7.5)"));
}

#[test]
fn setup_get_reads_reflected_design_settings() {
    let (_dir, board) = scratch_board("get");
    let mut e = Engine::new();
    e.set_dispatch(Arc::new(registry()));
    e.open(&board).unwrap();

    let r = e.invoke("setup.set", Params::new().text("name", "sheet.size").text("value", "A2"));
    assert!(!r.is_error, "{}", r.text);

    let g = e.invoke("setup.get", Params::new().text("name", "sheet.size"));
    assert!(!g.is_error, "{}", g.text);
    assert_eq!(g.text.trim(), "A2");

    let all = e.invoke("setup.get", Params::new());
    assert!(!all.is_error, "{}", all.text);
    assert!(all.text.contains("sheet.size=A2"), "{}", all.text);
    assert!(all.text.contains("rules.clearance="), "{}", all.text);
}
