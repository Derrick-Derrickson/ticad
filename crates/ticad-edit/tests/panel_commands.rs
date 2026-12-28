//! `panel.new`, `panel.array` and `panel.add_instance` (T4.004).

use std::path::PathBuf;
use std::sync::Arc;
use ticad_edit::commands::registry;
use ticad_engine::{Engine, Reply};

/// A temporary directory, removed when dropped.
struct Dir(PathBuf);

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn run(e: &mut Engine, line: &str) -> Reply {
    ticad_dsl::exec_line(e, line).unwrap_or_else(|| panic!("no command in '{line}'")).reply
}

// req: REQ_OUT_130
#[test]
fn req_out_130_panel_commands_build_a_panel_file() {
    let dir = Dir(std::env::temp_dir().join(format!("ticad-panel-commands-{}", std::process::id())));
    std::fs::create_dir_all(&dir.0).unwrap();
    let board = r#"(kicad_pcb (version 20241229) (generator "test") (layers (0 "F.Cu" signal) (2 "B.Cu" signal) (25 "Edge.Cuts" user)) (net 0 "")
  (gr_rect (start 0 0) (end 20 10) (stroke (width 0.1) (type solid)) (fill no) (layer "Edge.Cuts") (uuid "00000000-0000-0000-0000-000000000001")))"#;
    std::fs::write(dir.0.join("b.kicad_pcb"), board).unwrap();
    let mut e = Engine::new();
    e.set_dispatch(Arc::new(registry()));
    e.open(&dir.0.join("b.kicad_pcb")).unwrap();

    // The relative paths start beside the open board.
    for line in ["panel.new p.ticad_panel", "panel.array p.ticad_panel b.kicad_pcb 2 3 spacing_x=2 spacing_y=3 x=5", "panel.add_instance p.ticad_panel b.kicad_pcb x=100 rotation=90 mirror=true"] {
        let r = run(&mut e, line);
        assert!(!r.is_error, "{line}: {}", r.text);
    }
    let path = dir.0.join("p.ticad_panel");
    let panel = ticad_doc::panel_file::load(&path).unwrap();
    assert_eq!(panel.instances().len(), 7);
    let last = &panel.instances()[6];
    assert_eq!((last.id, last.transform.offset.x, last.transform.rotation, last.transform.mirror), (7, 100_000_000, 90.0, true));
    let sixth = panel.outline(6).unwrap();
    assert_eq!((sixth.min.x, sixth.min.y), (49_000_000, 13_000_000));

    let before = std::fs::read(&path).unwrap();
    for line in [
        "panel.new p.ticad_panel",
        "panel.new b.kicad_pcb",
        "panel.array p.ticad_panel b.kicad_pcb 0 1",
        "panel.array p.ticad_panel b.kicad_pcb -1 1",
        "panel.add_instance p.ticad_panel absent.kicad_pcb",
        "panel.add_instance absent.ticad_panel b.kicad_pcb",
    ] {
        assert!(run(&mut e, line).is_error, "{line}");
    }
    assert_eq!(std::fs::read(&path).unwrap(), before);
    assert_eq!(std::fs::read_to_string(dir.0.join("b.kicad_pcb")).unwrap(), board);
}
