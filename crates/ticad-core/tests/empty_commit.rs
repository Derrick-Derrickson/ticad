//! A commit with nothing to apply makes no revision and no undo step; the board and its history
//! are as they were.
use ticad_core::*;

const BOARD: &str = r#"(kicad_pcb (version 20240108) (generator "test") (generator_version "8.0")
  (general (thickness 1.6))
  (paper "A4")
  (layers (0 "F.Cu" signal) (2 "B.Cu" signal) (44 "Edge.Cuts" user))
  (setup (pad_to_mask_clearance 0))
  (net 0 "")
)
"#;

/// A temporary directory, removed when the guard is dropped.
struct Scratch(std::path::PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn empty_group_makes_no_revision_and_no_undo_step() {
    let d = Scratch(std::env::temp_dir().join(format!("ticad-empty-commit-{}", std::process::id())));
    std::fs::create_dir_all(&d.0).unwrap();
    let src = d.0.join("b.kicad_pcb");
    std::fs::write(&src, BOARD).unwrap();
    let mut s = Session::open(&src).unwrap();
    let rev = s.rev();
    s.apply(Vec::new()).unwrap();
    assert_eq!(s.rev(), rev, "no revision for an empty group");
    assert!(s.history().is_empty(), "no undo step for an empty group");
    assert!(!s.undo());
}
