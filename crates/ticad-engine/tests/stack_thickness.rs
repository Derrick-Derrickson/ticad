//! T2.418: Board thickness calculation (`stack.thickness`) and target-thickness adjustment
//! (`stack.fit_thickness`).
//! Each test writes only into a fresh directory under the system temp dir and removes it on drop.

use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use ticad_core::ops::BoardPart;
use ticad_core::Op;
use ticad_engine::Engine;
use ticad_model::stack::{LayerStack, StackKind, StackLayer};
use ticad_model::units::Nm;

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> TempDir {
        static N: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "ticad_stack_thickness_{}_{}_{}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed),
            tag
        ));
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

fn new_stack_board(tag: &str, copper_count: usize, total_nm: Nm) -> (TempDir, Engine) {
    let dir = TempDir::new(tag);
    let path = dir.0.join("board.kicad_pcb");
    let mut e = Engine::new();
    e.new_board(&path, copper_count, &[], None).unwrap();
    let copper: Vec<String> = (0..copper_count)
        .map(|i| {
            if i == 0 {
                "F.Cu".to_owned()
            } else if i + 1 == copper_count {
                "B.Cu".to_owned()
            } else {
                format!("In{i}.Cu")
            }
        })
        .collect();
    let stack = LayerStack::default_for(&copper, total_nm);
    e.apply(vec![Op::SetBoardPart(BoardPart::Stack(Box::new(stack)))])
        .unwrap();
    (dir, e)
}

fn sum_contributing_layers(stack: &LayerStack) -> Nm {
    stack
        .layers
        .iter()
        .filter(|l| {
            matches!(
                l.kind,
                StackKind::Copper | StackKind::Dielectric | StackKind::SolderMask
            )
        })
        .map(StackLayer::thickness)
        .sum()
}

// req: REQ_BRD_034
#[test]
fn req_brd_034_thickness_is_sum_of_stack_layers() {
    // 4-layer stack: verify exact nanometre sum and formatted report.
    let (_d4, mut e4) = new_stack_board("4layer", 4, 1_600_000);
    let expected_4 = sum_contributing_layers(&e4.board().unwrap().stack);
    assert_eq!(expected_4, 1_600_000);
    assert_eq!(e4.stack_thickness_nm().unwrap(), expected_4);
    assert!(e4.stack_thickness().unwrap().contains("1.6"));

    // Modify one dielectric layer by an odd number of nanometres and re-verify.
    let mut stack4 = e4.board().unwrap().stack.clone();
    stack4.layer_mut("dielectric 1").unwrap().slab.thickness += 12_345;
    e4.apply(vec![Op::SetBoardPart(BoardPart::Stack(Box::new(stack4)))])
        .unwrap();
    assert_eq!(e4.stack_thickness_nm().unwrap(), 1_612_345);

    // 8-layer stack: verify exact nanometre sum.
    let (_d8, e8) = new_stack_board("8layer", 8, 2_400_000);
    let b8 = e8.board().unwrap();
    let copper_count = b8
        .stack
        .layers
        .iter()
        .filter(|l| l.kind == StackKind::Copper)
        .count();
    assert_eq!(copper_count, 8);
    let expected_8 = sum_contributing_layers(&b8.stack);
    assert_eq!(expected_8, 2_400_000);
    assert_eq!(e8.stack_thickness_nm().unwrap(), expected_8);
}

// req: REQ_BRD_035
#[test]
fn req_brd_035_dielectrics_adjusted_to_target_with_fixed_layers_kept() {
    let (_dir, mut e) = new_stack_board("fit", 4, 1_600_000);

    // Lock dielectric 2 (core) so only dielectric 1 and dielectric 3 may scale.
    let mut stack = e.board().unwrap().stack.clone();
    stack.layer_mut("dielectric 2").unwrap().slab.thickness_locked = true;
    e.apply(vec![Op::SetBoardPart(BoardPart::Stack(Box::new(stack)))])
        .unwrap();

    let before = e.board().unwrap().stack.clone();
    let copper_before: Vec<(String, Nm)> = before
        .layers
        .iter()
        .filter(|l| l.kind == StackKind::Copper)
        .map(|l| (l.name.clone(), l.thickness()))
        .collect();
    let mask_before: Vec<(String, Nm)> = before
        .layers
        .iter()
        .filter(|l| l.kind == StackKind::SolderMask)
        .map(|l| (l.name.clone(), l.thickness()))
        .collect();
    let fixed_d2 = before.layer("dielectric 2").unwrap().thickness();
    let d1_before = before.layer("dielectric 1").unwrap().thickness();
    let d3_before = before.layer("dielectric 3").unwrap().thickness();

    // Target with a non-trivial remainder in nanometres.
    let target: Nm = 2_000_001;
    let msg = e.stack_fit_thickness(target).unwrap();
    assert!(!msg.is_empty());

    let after = &e.board().unwrap().stack;
    assert_eq!(e.stack_thickness_nm().unwrap(), target);
    assert_eq!(after.total_thickness(), target);

    // Copper and solder mask thicknesses never change.
    for (name, t) in &copper_before {
        assert_eq!(after.layer(name).unwrap().thickness(), *t);
    }
    for (name, t) in &mask_before {
        assert_eq!(after.layer(name).unwrap().thickness(), *t);
    }

    // Fixed dielectric layer is untouched.
    assert_eq!(after.layer("dielectric 2").unwrap().thickness(), fixed_d2);
    assert!(after.layer("dielectric 2").unwrap().slab.thickness_locked);

    // Unlocked dielectric layers grew to hit the target.
    let d1_after = after.layer("dielectric 1").unwrap().thickness();
    let d3_after = after.layer("dielectric 3").unwrap().thickness();
    assert!(d1_after > d1_before);
    assert!(d3_after > d3_before);

    // One undo step restores the exact prior stack; redo re-applies it.
    e.undo().unwrap();
    assert_eq!(e.board().unwrap().stack, before);
    assert_eq!(e.stack_thickness_nm().unwrap(), 1_600_000);
    e.redo().unwrap();
    assert_eq!(e.stack_thickness_nm().unwrap(), target);
}

// req: REQ_BRD_035
#[test]
fn req_brd_035_impossible_target_refused_with_reason() {
    let (_dir, mut e) = new_stack_board("refuse", 4, 1_600_000);
    let orig = e.board().unwrap().stack.clone();

    // 1. Target below fixed layers (4 x 35um copper + 2 x 10um mask = 160_000 nm).
    let err = e.stack_fit_thickness(100_000).unwrap_err();
    assert!(!err.0.is_empty());
    assert_eq!(e.board().unwrap().stack, orig);

    // 2. Non-positive target.
    let err_zero = e.stack_fit_thickness(0).unwrap_err();
    assert!(!err_zero.0.is_empty());
    assert_eq!(e.board().unwrap().stack, orig);

    // 3. All dielectric layers locked.
    let mut locked = orig.clone();
    for l in &mut locked.layers {
        if l.kind == StackKind::Dielectric {
            l.slab.thickness_locked = true;
        }
    }
    e.apply(vec![Op::SetBoardPart(BoardPart::Stack(Box::new(locked.clone())))])
        .unwrap();
    let err_locked = e.stack_fit_thickness(2_000_000).unwrap_err();
    assert!(!err_locked.0.is_empty());
    assert_eq!(e.board().unwrap().stack, locked);
}
