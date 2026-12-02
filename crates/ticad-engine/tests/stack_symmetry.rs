//! T2.419: layer stack symmetry check and symmetric editing.
//! Each test writes only into a fresh directory under the system temp dir and removes it on drop.

use std::path::PathBuf;
use ticad_core::ops::BoardPart;
use ticad_core::Op;
use ticad_engine::setup::symmetry::{check_symmetry, edit_layer_and_mirror, mirror_index};
use ticad_engine::Engine;

const BOARD_4L: &str = r#"(kicad_pcb (version 20240108) (generator "pcbnew")
  (general (thickness 1.6))
  (paper "A4")
  (layers
    (0 "F.Cu" signal)
    (1 "In1.Cu" signal)
    (2 "In2.Cu" signal)
    (31 "B.Cu" signal))
  (setup (pad_to_mask_clearance 0))
  (net 1 "VCC")
  (segment (start 1 2) (end 10 2) (width 0.25) (layer "F.Cu") (net 1) (uuid "11111111-1111-1111-1111-111111111111")))
"#;

const BOARD_2L: &str = r#"(kicad_pcb (version 20240108) (generator "pcbnew")
  (general (thickness 1.6))
  (paper "A4")
  (layers (0 "F.Cu" signal) (31 "B.Cu" signal))
  (setup (pad_to_mask_clearance 0))
  (net 1 "VCC")
  (segment (start 1 2) (end 10 2) (width 0.25) (layer "F.Cu") (net 1) (uuid "22222222-2222-2222-2222-222222222222")))
"#;

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> TempDir {
        let dir = std::env::temp_dir().join(format!("ticad_stack_sym_{}_{tag}", std::process::id()));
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

fn open_board(tag: &str, content: &str) -> (TempDir, PathBuf, Engine) {
    let dir = TempDir::new(tag);
    let path = dir.0.join("board.kicad_pcb");
    std::fs::write(&path, content).unwrap();
    let mut e = Engine::new();
    e.open(&path).unwrap();
    (dir, path, e)
}

// req: REQ_BRD_036
#[test]
fn req_brd_036_asymmetric_stack_reported_per_layer_and_symmetric_stack_reports_nothing() {
    // 4-copper-layer default stack (13 physical layers, odd count with dielectric 2 at centre).
    let (_dir, _path, mut e) = open_board("036_4l", BOARD_4L);
    assert!(check_symmetry(&e.board().unwrap().stack).is_empty());
    let clean_msg = e.stack_check_symmetry().unwrap();
    assert!(clean_msg.contains("symmetric"), "expected symmetric message, got: {clean_msg}");

    // Introduce thickness, material, and dielectric sub_type asymmetries.
    let mut st = e.board().unwrap().stack.clone();
    st.layer_mut("F.Cu").unwrap().slab.thickness = 70_000;
    st.layer_mut("dielectric 1").unwrap().slab.material = "Rogers".into();
    st.layer_mut("dielectric 1").unwrap().sub_type = "core".into();
    e.apply(vec![Op::SetBoardPart(BoardPart::Stack(Box::new(st)))]).unwrap();

    let findings = check_symmetry(&e.board().unwrap().stack);
    assert_eq!(findings.len(), 2, "expected 2 asymmetric layer pairs, got: {findings:?}");
    assert_eq!(findings[0].layer, "F.Cu");
    assert_eq!(findings[0].mirror, "B.Cu");
    assert_eq!(findings[0].differences, vec!["thickness"]);

    assert_eq!(findings[1].layer, "dielectric 1");
    assert_eq!(findings[1].mirror, "dielectric 3");
    assert!(findings[1].differences.contains(&"type"));
    assert!(findings[1].differences.contains(&"material"));

    let report = e.stack_check_symmetry().unwrap();
    assert!(report.contains("F.Cu") && report.contains("B.Cu"), "{report}");
    assert!(report.contains("dielectric 1") && report.contains("dielectric 3"), "{report}");

    // 2-copper-layer stack (9 physical layers, odd count with dielectric 1 at centre).
    let (_dir2, _path2, e2) = open_board("036_2l", BOARD_2L);
    assert_eq!(e2.board().unwrap().stack.layers.len() % 2, 1);
    assert!(check_symmetry(&e2.board().unwrap().stack).is_empty());
}

#[test]
fn mirror_index_and_edit_helper_respect_centre_and_kind() {
    let (_dir, _path, mut e) = open_board("mirror_helper", BOARD_4L);
    let mut stack = e.board().unwrap().stack.clone();
    stack.symmetric = true;

    // Outer copper layers mirror each other.
    assert_eq!(mirror_index(&stack, 0), Some(stack.layers.len() - 1));
    // Centre layer of an odd-count stack has no mirror.
    let mid = stack.layers.len() / 2;
    assert_eq!(mirror_index(&stack, mid), None);

    // edit_layer_and_mirror updates both the target and its mirror.
    edit_layer_and_mirror(&mut stack, 0, |l| {
        l.slab.thickness = 70_000;
        Ok(())
    })
    .unwrap();
    assert_eq!(stack.layers[0].slab.thickness, 70_000);
    assert_eq!(stack.layers[stack.layers.len() - 1].slab.thickness, 70_000);

    // If the positional mirror has a different StackKind, mirror_index returns None.
    let f_idx = stack.layers.iter().position(|l| l.name == "F.Cu").unwrap();
    let b_idx = stack.layers.len() - 1 - f_idx;
    stack.layers.remove(b_idx);
    e.apply(vec![Op::SetBoardPart(BoardPart::Stack(Box::new(stack.clone())))]).unwrap();
    let f_idx = stack.layers.iter().position(|l| l.name == "F.Cu").unwrap();
    let pos_m = stack.layers.len() - 1 - f_idx;
    assert_ne!(stack.layers[f_idx].kind, stack.layers[pos_m].kind);
    assert_eq!(mirror_index(&stack, f_idx), None);
}
