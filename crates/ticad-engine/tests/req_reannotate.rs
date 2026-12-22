//! Acceptance tests for geographic re-annotation (T3.024, REQ_BRD_135).

use std::path::PathBuf;
use ticad_core::Op;
use ticad_engine::eco::BackAnnotationKind;
use ticad_engine::place_auto::reannotate::{
    reannotate_components, ReannotateDirection, ReannotateOptions, ReannotateSide,
};
use ticad_engine::Engine;
use ticad_model::board::{Graphic, GraphicGeom, NetId, Pad, PadKind, PadShape, Shape, UnusedLayers};
use ticad_model::footprint::{
    Attrs, Field, FieldStyle, Footprint, FootprintOverrides, Heights, MountType,
};
use ticad_model::layer::{LayerId, LayerSet};
use ticad_model::pad::{FabProperty, MaskPaste};
use ticad_model::padstack::Padstack;
use ticad_model::units::{mm_f64, Point};
use ticad_model::Item;

struct Scratch(PathBuf);

impl Scratch {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "ticad_req_reannotate_{}_{}",
            std::process::id(),
            tag
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn new_engine(tag: &str) -> (Scratch, Engine) {
    let dir = Scratch::new(tag);
    let path = dir.0.join("board.kicad_pcb");
    let mut e = Engine::new();
    e.new_board(&path, 2, &[], None).unwrap();
    (dir, e)
}

fn make_footprint(
    reference: &str,
    uuid: &str,
    pos: Point,
    layer: LayerId,
    locked: bool,
) -> Footprint {
    let pad = Pad {
        number: "1".into(),
        kind: PadKind::Smd,
        shape: PadShape::Rect,
        pos,
        angle: 0.0,
        size: (mm_f64(0.8), mm_f64(0.8)),
        drill: None,
        layers: LayerSet::single(layer),
        net: NetId::NONE,
        clearance: None,
        mask_margin: None,
        mask_paste: MaskPaste::default(),
        unused: UnusedLayers::default(),
        padstack: Padstack::default(),
        zone_connect: None,
        thermal_gap: None,
        thermal_bridge_width: None,
        thermal_bridge_angle: None,
        pin_function: None,
        pin_type: None,
        pad_to_die: None,
        pad_to_die_delay: None,
        fab_property: FabProperty::None,
        uuid: format!("{uuid}_pad1"),
    };

    Footprint {
        lib_id: "Resistor_SMD:R_0603".into(),
        reference: reference.into(),
        value: "10k".into(),
        pos,
        angle: 0.0,
        layer,
        locked,
        pads: vec![pad],
        graphics: vec![Graphic {
            geom: GraphicGeom::Simple(Shape::Rect {
                a: Point::new(pos.x - mm_f64(0.5), pos.y - mm_f64(0.3)),
                b: Point::new(pos.x + mm_f64(0.5), pos.y + mm_f64(0.3)),
            }),
            width: 50_000,
            filled: false,
            layer: LayerId::F_SILKS,
            net: NetId::NONE,
            uuid: format!("{uuid}_g"),
        }],
        barcodes: Vec::new(),
        mask_paste: MaskPaste::default(),
        zones: Vec::new(),
        private_layers: Vec::new(),
        net_tie_groups: Vec::new(),
        jumper_groups: Vec::new(),
        attrs: Attrs {
            mount: MountType::Smd,
            ..Attrs::default()
        },
        description: String::new(),
        keywords: String::new(),
        datasheet: String::new(),
        fields: vec![
            Field {
                name: "Reference".into(),
                text: reference.into(),
                layer: LayerId::F_SILKS,
                position: Point::ZERO,
                size: (mm_f64(1.0), mm_f64(1.0)),
                style: FieldStyle::default(),
                visible: true,
            },
            Field {
                name: "Value".into(),
                text: "10k".into(),
                layer: LayerId::F_FAB,
                position: Point::ZERO,
                size: (mm_f64(1.0), mm_f64(1.0)),
                style: FieldStyle::default(),
                visible: true,
            },
        ],
        component_class: Vec::new(),
        heights: Heights::default(),
        embed_orientation: None,
        overrides: FootprintOverrides::default(),
        sheet_path: String::new(),
        symbol_path: String::new(),
        uuid: uuid.into(),
    }
}

fn ref_at_uuid(e: &Engine, uuid: &str) -> String {
    e.board()
        .unwrap()
        .footprints
        .iter()
        .find(|f| f.uuid == uuid)
        .unwrap()
        .reference
        .clone()
}

// req: REQ_BRD_135
#[test]
fn req_brd_135_left_to_right_top_to_bottom() {
    let (_d, mut e) = new_engine("ltr_ttb");
    // Place 4 resistors in two rows with slight Y jitter (within 1 mm grid tolerance),
    // and 2 capacitors to verify each prefix is numbered independently.
    let ops = vec![
        Op::Add(Item::Footprint(make_footprint(
            "R4",
            "u_r4",
            Point::mm(30.0, 10.4),
            LayerId::F_CU,
            false,
        ))),
        Op::Add(Item::Footprint(make_footprint(
            "R2",
            "u_r2",
            Point::mm(10.0, 10.0),
            LayerId::F_CU,
            false,
        ))),
        Op::Add(Item::Footprint(make_footprint(
            "R1",
            "u_r1",
            Point::mm(30.0, 25.0),
            LayerId::F_CU,
            false,
        ))),
        Op::Add(Item::Footprint(make_footprint(
            "R3",
            "u_r3",
            Point::mm(10.0, 25.3),
            LayerId::F_CU,
            false,
        ))),
        Op::Add(Item::Footprint(make_footprint(
            "C9",
            "u_c9",
            Point::mm(20.0, 10.2),
            LayerId::F_CU,
            false,
        ))),
        Op::Add(Item::Footprint(make_footprint(
            "C5",
            "u_c5",
            Point::mm(5.0, 25.0),
            LayerId::F_CU,
            false,
        ))),
    ];
    e.apply(ops).unwrap();

    let snap = e.snapshot().unwrap();
    let outcome = reannotate_components(
        &snap,
        ReannotateOptions {
            direction: ReannotateDirection::LtrTtb,
            side: ReannotateSide::Front,
            start: 1,
            tolerance: mm_f64(1.0),
            keep_locked: true,
            scope: None,
        },
    )
    .unwrap();

    assert!(!outcome.ops.is_empty());
    e.apply(outcome.ops).unwrap();

    // Row 1 (Y ~ 10 mm): u_r2 (X=10) -> R1, u_r4 (X=30) -> R2
    // Row 2 (Y ~ 25 mm): u_r3 (X=10) -> R3, u_r1 (X=30) -> R4
    assert_eq!(ref_at_uuid(&e, "u_r2"), "R1");
    assert_eq!(ref_at_uuid(&e, "u_r4"), "R2");
    assert_eq!(ref_at_uuid(&e, "u_r3"), "R3");
    assert_eq!(ref_at_uuid(&e, "u_r1"), "R4");

    // Capacitors: u_c9 (Y=10.2) -> C1, u_c5 (Y=25.0) -> C2
    assert_eq!(ref_at_uuid(&e, "u_c9"), "C1");
    assert_eq!(ref_at_uuid(&e, "u_c5"), "C2");

    // Single commit: one undo restores all original references.
    e.undo().unwrap();
    assert_eq!(ref_at_uuid(&e, "u_r4"), "R4");
    assert_eq!(ref_at_uuid(&e, "u_r2"), "R2");
    assert_eq!(ref_at_uuid(&e, "u_r1"), "R1");
    assert_eq!(ref_at_uuid(&e, "u_r3"), "R3");
}

// req: REQ_BRD_135
#[test]
fn req_brd_135_back_side_and_start_number() {
    let (_d, mut e) = new_engine("back_start");
    let ops = vec![
        Op::Add(Item::Footprint(make_footprint(
            "R1",
            "u_front",
            Point::mm(10.0, 10.0),
            LayerId::F_CU,
            false,
        ))),
        Op::Add(Item::Footprint(make_footprint(
            "R2",
            "u_back_right",
            Point::mm(30.0, 10.0),
            LayerId::B_CU,
            false,
        ))),
        Op::Add(Item::Footprint(make_footprint(
            "R3",
            "u_back_left",
            Point::mm(10.0, 10.0),
            LayerId::B_CU,
            false,
        ))),
    ];
    e.apply(ops).unwrap();

    let snap = e.snapshot().unwrap();
    let outcome = reannotate_components(
        &snap,
        ReannotateOptions {
            direction: ReannotateDirection::LtrTtb,
            side: ReannotateSide::Back,
            start: 100,
            tolerance: mm_f64(1.0),
            keep_locked: true,
            scope: None,
        },
    )
    .unwrap();
    e.apply(outcome.ops).unwrap();

    // Front component untouched; back components numbered starting at 100 left-to-right.
    assert_eq!(ref_at_uuid(&e, "u_front"), "R1");
    assert_eq!(ref_at_uuid(&e, "u_back_left"), "R100");
    assert_eq!(ref_at_uuid(&e, "u_back_right"), "R101");
}

// req: REQ_BRD_135
#[test]
fn req_brd_135_changes_appear_in_back_annotation() {
    let d = Scratch::new("back_annot");
    let lib = d.0.join("libs").join("Custom.pretty");
    std::fs::create_dir_all(&lib).unwrap();
    let custom_fp = r#"(footprint "FP"
	(layer "F.Cu")
	(pad "1" smd rect (at -0.8 0) (size 0.8 0.9) (layers "F.Cu" "F.Paste" "F.Mask"))
	(pad "2" smd rect (at 0.8 0) (size 0.8 0.9) (layers "F.Cu" "F.Paste" "F.Mask"))
)
"#;
    std::fs::write(lib.join("FP.kicad_mod"), custom_fp).unwrap();

    let blank = r#"(kicad_pcb
	(version 20260206)
	(generator "pcbnew")
	(general (thickness 1.6))
	(layers
		(0 "F.Cu" signal)
		(2 "B.Cu" signal)
		(25 "Edge.Cuts" user)
		(31 "F.CrtYd" user "F.Courtyard")
		(35 "F.Fab" user)
		(5 "F.SilkS" user "F.Silkscreen")
		(1 "F.Mask" user)
		(13 "F.Paste" user)
	)
	(setup (pad_to_mask_clearance 0))
	(net 0 "")
)
"#;
    let board_path = d.0.join("b.kicad_pcb");
    std::fs::write(&board_path, blank).unwrap();

    let netlist = r#"(export (version "E")
  (components
    (comp (ref "R1") (value "10k") (footprint "Custom:FP")
      (sheetpath (names "/") (tstamps "/")) (tstamps "1001"))
    (comp (ref "R2") (value "10k") (footprint "Custom:FP")
      (sheetpath (names "/") (tstamps "/")) (tstamps "1002")))
  (nets
    (net (code "1") (name "VCC") (node (ref "R1") (pin "1")) (node (ref "R2") (pin "1"))))
)
"#;
    let net_path = d.0.join("b.net");
    std::fs::write(&net_path, netlist).unwrap();

    let mut e = Engine::new();
    e.open(&board_path).unwrap();
    e.import_netlist_with(&net_path, &[d.0.join("libs")]).unwrap();

    // Place R1 to the right of R2 so geographic re-annotation swaps them.
    let mut r1 = e.board().unwrap().footprint("R1").unwrap().clone();
    let mut r2 = e.board().unwrap().footprint("R2").unwrap().clone();
    r1.pos = Point::mm(30.0, 10.0);
    r2.pos = Point::mm(10.0, 10.0);
    let r1_uuid = r1.uuid.clone();
    let r2_uuid = r2.uuid.clone();
    e.apply(vec![
        Op::Replace(Item::Footprint(r1)),
        Op::Replace(Item::Footprint(r2)),
    ])
    .unwrap();

    let snap = e.snapshot().unwrap();
    let outcome = reannotate_components(
        &snap,
        ReannotateOptions {
            direction: ReannotateDirection::LtrTtb,
            side: ReannotateSide::Front,
            start: 1,
            tolerance: mm_f64(1.0),
            keep_locked: true,
            scope: None,
        },
    )
    .unwrap();
    e.apply(outcome.ops).unwrap();

    assert_eq!(ref_at_uuid(&e, &r2_uuid), "R1");
    assert_eq!(ref_at_uuid(&e, &r1_uuid), "R2");

    let cl = e.back_annotation().unwrap();
    assert_eq!(cl.len(), 2, "{:?}", cl.changes);
    assert!(cl.changes.iter().any(|c| {
        c.symbol_path == "/1001"
            && c.kind
                == BackAnnotationKind::Reference {
                    old_ref: "R1".into(),
                    new_ref: "R2".into(),
                }
    }));
    assert!(cl.changes.iter().any(|c| {
        c.symbol_path == "/1002"
            && c.kind
                == BackAnnotationKind::Reference {
                    old_ref: "R2".into(),
                    new_ref: "R1".into(),
                }
    }));
}

// req: REQ_BRD_135
#[test]
fn req_brd_135_column_sweep_and_locked_kept() {
    let (_d, mut e) = new_engine("col_locked");
    let ops = vec![
        // Locked R1 must stay R1 even though it's at the bottom-right, and R2/R3 must skip 1.
        Op::Add(Item::Footprint(make_footprint(
            "R1",
            "u_r1_locked",
            Point::mm(40.0, 40.0),
            LayerId::F_CU,
            true,
        ))),
        Op::Add(Item::Footprint(make_footprint(
            "R9",
            "u_col1_bot",
            Point::mm(10.0, 30.0),
            LayerId::F_CU,
            false,
        ))),
        Op::Add(Item::Footprint(make_footprint(
            "R8",
            "u_col1_top",
            Point::mm(10.2, 10.0),
            LayerId::F_CU,
            false,
        ))),
        Op::Add(Item::Footprint(make_footprint(
            "R7",
            "u_col2_top",
            Point::mm(25.0, 10.0),
            LayerId::F_CU,
            false,
        ))),
    ];
    e.apply(ops).unwrap();

    let snap = e.snapshot().unwrap();
    let outcome = reannotate_components(
        &snap,
        ReannotateOptions {
            direction: ReannotateDirection::TtbLtr,
            side: ReannotateSide::Both,
            start: 1,
            tolerance: mm_f64(1.0),
            keep_locked: true,
            scope: None,
        },
    )
    .unwrap();
    e.apply(outcome.ops).unwrap();

    assert_eq!(ref_at_uuid(&e, "u_r1_locked"), "R1");
    assert_eq!(ref_at_uuid(&e, "u_col1_top"), "R2");
    assert_eq!(ref_at_uuid(&e, "u_col1_bot"), "R3");
    assert_eq!(ref_at_uuid(&e, "u_col2_top"), "R4");
}
