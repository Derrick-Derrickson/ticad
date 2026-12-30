//! T5.082: a failed save says whether the board file was saved, and names the file.

use std::path::PathBuf;

use ticad_core::Session;
use ticad_model::NetClass;

const BOARD: &str = r#"(kicad_pcb (version 20240108) (generator "test")
  (general (thickness 1.6))
  (paper "A4")
  (layers (0 "F.Cu" signal) (2 "B.Cu" signal) (44 "Edge.Cuts" user))
  (setup (pad_to_mask_clearance 0))
  (gr_line (start 0 0) (end 10 0) (stroke (width 0.1) (type default)) (layer "Edge.Cuts") (uuid "g1"))
)
"#;

/// A temporary directory, removed (with its contents) when the guard drops.
struct TempDir(PathBuf);

impl TempDir {
    fn new(name: &str) -> TempDir {
        let d = std::env::temp_dir().join(format!("ticad_save_messages_{}_{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        TempDir(d)
    }

    fn board(&self) -> Session {
        let path = self.0.join("b.kicad_pcb");
        std::fs::write(&path, BOARD).unwrap();
        Session::open(path).unwrap()
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn a_failed_board_write_says_the_board_was_not_saved() {
    let dir = TempDir::new("board");
    let mut s = dir.board();
    let target = dir.0.join("missing").join("out.kicad_pcb");
    let e = s.save(Some(&target)).unwrap_err().to_string();
    assert!(e.starts_with(&format!("board not saved: {}: ", target.display())), "{e}");
    assert!(!target.exists());
}

#[test]
fn a_failed_project_write_says_the_board_file_was_saved() {
    let dir = TempDir::new("project");
    let mut s = dir.board();
    let mut classes = s.board.rules.netclasses().to_vec();
    classes.push(NetClass {
        name: "FAST".into(),
        clearance: Some(150_000),
        track_width: None,
        via_diameter: None,
        via_drill: None,
        diff_pair_gap: None,
        microvia_diameter: None,
        microvia_drill: None,
        diff_pair_width: None,
        diff_pair_via_gap: None,
        priority: Some(0),
        patterns: Vec::new(),
    });
    let map = s.board.rules.net_to_class().clone();
    s.set_netclasses(classes, map).unwrap();
    // A directory where the project file goes, so that it cannot be read.
    let target = dir.0.join("out.kicad_pcb");
    std::fs::create_dir(target.with_extension("kicad_pro")).unwrap();
    let e = s.save(Some(&target)).unwrap_err().to_string();
    assert!(target.is_file());
    assert!(e.starts_with(&format!("board file {} was saved, but its project settings were not: ", target.display())), "{e}");
    assert!(e.contains("out.kicad_pro") && !e.contains("board not saved"), "{e}");
}

#[test]
fn a_failed_rule_write_says_the_board_file_was_saved() {
    let dir = TempDir::new("rules");
    let mut s = dir.board();
    s.board.custom_rules = "(version 1)\n".into();
    let target = dir.0.join("out.kicad_pcb");
    std::fs::create_dir(target.with_extension("kicad_dru")).unwrap();
    let e = s.save(Some(&target)).unwrap_err().to_string();
    assert!(target.is_file());
    assert!(e.starts_with(&format!("board file {} was saved, but its rules were not: ", target.display())), "{e}");
    assert!(e.contains("out.kicad_dru") && !e.contains("board not saved"), "{e}");
}
