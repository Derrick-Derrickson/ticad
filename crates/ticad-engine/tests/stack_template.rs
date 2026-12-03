//! T2.420: Layer stack templates (`stack.save_template`, `stack.load_template`, REQ_BRD_049).
//! Each test writes only into a fresh directory under the system temp dir and removes it on drop.

use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use ticad_core::ops::BoardPart;
use ticad_core::Op;
use ticad_engine::Engine;
use ticad_model::board::{Track, TrackGeom, Via};
use ticad_model::item::Item;
use ticad_model::layer::LayerId;
use ticad_model::padstack::Padstack;
use ticad_model::stack::{
    LayerStack, Roughness, RoughnessModel, Slab, ViaKind, ViaSpan,
};
use ticad_model::units::{Nm, Point};
use ticad_model::NetId;

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> TempDir {
        static N: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "ticad_stack_template_{}_{}_{}",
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

fn build_rich_4layer_stack() -> LayerStack {
    let mut stack = LayerStack::default_for(
        &[
            "F.Cu".to_owned(),
            "In1.Cu".to_owned(),
            "In2.Cu".to_owned(),
            "B.Cu".to_owned(),
        ],
        1_600_000,
    );
    stack.via_plating = 28_000;
    stack.copper_finish = "ENIG".to_owned();
    stack.dielectric_constraints = true;
    stack.symmetric = true;

    let fcu = stack.layer_mut("F.Cu").unwrap();
    fcu.weight = Some(1.0);
    fcu.roughness = Roughness {
        model: RoughnessModel::Hammerstad,
        factor: 0.0012,
    };
    fcu.slab.thickness = 35_000;

    let d1 = stack.layer_mut("dielectric 1").unwrap();
    d1.sub_type = "prepreg".to_owned();
    d1.slab.material = "Generic FR-4".to_owned();
    d1.slab.epsilon_r = Some(4.35);
    d1.slab.loss_tangent = Some(0.018);
    d1.slab.thickness = 120_000;
    d1.slab.thickness_locked = true;
    d1.sublayers.push(Slab {
        thickness: 80_000,
        thickness_locked: false,
        material: "Generic FR-4".to_owned(),
        color: String::new(),
        epsilon_r: Some(4.2),
        loss_tangent: Some(0.015),
    });

    let f_uid = stack.layer("F.Cu").unwrap().uid;
    let in1_uid = stack.layer("In1.Cu").unwrap().uid;
    let in2_uid = stack.layer("In2.Cu").unwrap().uid;
    let b_uid = stack.layer("B.Cu").unwrap().uid;

    stack
        .add_span(ViaSpan {
            name: "through".to_owned(),
            kind: ViaKind::Through,
            from: f_uid,
            to: b_uid,
        })
        .unwrap();
    stack
        .add_span(ViaSpan {
            name: "blind_top".to_owned(),
            kind: ViaKind::Blind,
            from: f_uid,
            to: in1_uid,
        })
        .unwrap();
    stack
        .add_span(ViaSpan {
            name: "buried_core".to_owned(),
            kind: ViaKind::Buried,
            from: in1_uid,
            to: in2_uid,
        })
        .unwrap();

    stack
}

// req: REQ_BRD_049
#[test]
fn req_brd_049_stack_saved_and_loaded_into_another_board_is_equal() {
    let (dir_a, mut e_a) = new_stack_board("save_a", 4, 1_600_000);
    let rich = build_rich_4layer_stack();
    e_a.apply(vec![Op::SetBoardPart(BoardPart::Stack(Box::new(rich.clone())))])
        .unwrap();

    let template_path = dir_a.0.join("stack.toml");
    e_a.stack_save_template(&template_path).unwrap();

    // Load into a different board (starts as 2-layer default stack) and verify exact equality.
    let (_dir_b, mut e_b) = new_stack_board("load_b", 2, 1_000_000);
    let original_b = e_b.board().unwrap().stack.clone();
    assert_ne!(original_b, rich);

    let msg = e_b.stack_load_template(&template_path).unwrap();
    assert!(!msg.is_empty());
    assert_eq!(e_b.board().unwrap().stack, rich);

    // Loading replaces the stack in one commit: one undo restores the previous stack.
    e_b.undo().unwrap();
    assert_eq!(e_b.board().unwrap().stack, original_b);
}

#[test]
fn template_file_is_deterministic() {
    let (dir, mut e) = new_stack_board("det", 4, 1_600_000);
    let rich = build_rich_4layer_stack();
    e.apply(vec![Op::SetBoardPart(BoardPart::Stack(Box::new(rich)))])
        .unwrap();

    let path1 = dir.0.join("first.toml");
    let path2 = dir.0.join("second.toml");
    e.stack_save_template(&path1).unwrap();
    e.stack_save_template(&path2).unwrap();

    let text1 = std::fs::read_to_string(&path1).unwrap();
    let text2 = std::fs::read_to_string(&path2).unwrap();
    assert_eq!(text1, text2);
    assert!(!text1.is_empty());
}

#[test]
fn load_refused_when_layers_with_items_would_vanish() {
    // Board A: 2-layer template (F.Cu, B.Cu).
    let (dir_2, e_2) = new_stack_board("two_layer", 2, 1_600_000);
    let two_layer_template = dir_2.0.join("two.toml");
    e_2.stack_save_template(&two_layer_template).unwrap();

    // Board B: 4-layer board with a track on In1.Cu.
    let (_dir_4, mut e_4) = new_stack_board("four_layer", 4, 1_600_000);
    let in1_id = e_4.board().unwrap().layer_by_name("In1.Cu").unwrap();
    let stack_before = e_4.board().unwrap().stack.clone();

    e_4.apply(vec![Op::Add(Item::Track(Track {
        uuid: "trk-in1-1".to_owned(),
        geom: TrackGeom::Segment {
            a: Point::new(10_000_000, 10_000_000),
            b: Point::new(20_000_000, 10_000_000),
        },
        width: 250_000,
        layer: in1_id,
        net: NetId(0),
        locked: false,
    }))])
    .unwrap();

    let err = e_4.stack_load_template(&two_layer_template).unwrap_err();
    assert!(
        err.0.contains("In1.Cu"),
        "refusal should name the copper layer holding items, got: {}",
        err.0
    );
    assert_eq!(e_4.board().unwrap().stack, stack_before);

    // Also verify a through via passing through In1.Cu/In2.Cu prevents removing those layers.
    let (_dir_via, mut e_via) = new_stack_board("four_via", 4, 1_600_000);
    let f_id = LayerId::F_CU;
    let b_id = LayerId::B_CU;
    e_via
        .apply(vec![Op::Add(Item::Via(Via {
            uuid: "via-thru-1".to_owned(),
            pos: Point::new(15_000_000, 15_000_000),
            size: 600_000,
            drill: 300_000,
            layers: (f_id, b_id),
            net: NetId(0),
            locked: false,
            unused: Default::default(),
            padstack: Padstack::default(),
            drill_info: Default::default(),
        }))])
        .unwrap();
    let err_via = e_via.stack_load_template(&two_layer_template).unwrap_err();
    assert!(
        err_via.0.contains("In1.Cu") || err_via.0.contains("In2.Cu"),
        "refusal should name an inner copper layer passed through by the via, got: {}",
        err_via.0
    );
}
