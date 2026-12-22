//! Acceptance tests for unplaced components report (T3.026, REQ_BRD_210).

use std::collections::BTreeSet;
use std::path::PathBuf;
use ticad_core::ops::BoardPart;
use ticad_core::Op;
use ticad_engine::place_auto::unplaced::{
    is_unplaced_on_board, unplaced_components, UnplacedReason,
};
use ticad_engine::Engine;
use ticad_model::board::{Graphic, GraphicGeom, NetId, Pad, PadKind, PadShape, Shape, UnusedLayers};
use ticad_model::footprint::{
    Attrs, Footprint, FootprintOverrides, Heights, MountType,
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
            "ticad_req_unplaced_{}_{}",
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

fn new_board_engine(tag: &str) -> (Scratch, Engine) {
    let dir = Scratch::new(tag);
    let path = dir.0.join("board.kicad_pcb");
    let mut e = Engine::new();
    e.new_board(&path, 2, &[], None).unwrap();
    let outline = Graphic {
        geom: GraphicGeom::Simple(Shape::Rect {
            a: Point::mm(0.0, 0.0),
            b: Point::mm(80.0, 80.0),
        }),
        layer: LayerId::EDGE_CUTS,
        width: mm_f64(0.15),
        filled: false,
        net: NetId::NONE,
        uuid: "outline_rect".into(),
    };
    e.apply(vec![Op::Add(Item::Graphic(outline))]).unwrap();
    (dir, e)
}

fn make_footprint(
    reference: &str,
    value: &str,
    lib_id: &str,
    sheet_path: &str,
    uuid: &str,
    pos: Point,
) -> Footprint {
    let pad = Pad {
        number: "1".into(),
        kind: PadKind::Smd,
        shape: PadShape::Rect,
        pos,
        angle: 0.0,
        size: (mm_f64(0.8), mm_f64(0.8)),
        drill: None,
        layers: LayerSet::single(LayerId::F_CU),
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
        lib_id: lib_id.into(),
        reference: reference.into(),
        value: value.into(),
        pos,
        angle: 0.0,
        layer: LayerId::F_CU,
        locked: false,
        pads: vec![pad],
        graphics: Vec::new(),
        barcodes: Vec::new(),
        mask_paste: MaskPaste::default(),
        zones: Vec::new(),
        private_layers: Vec::new(),
        net_tie_groups: Vec::new(),
        jumper_groups: Vec::new(),
        attrs: Attrs {
            mount: MountType::Smd,
            ..Default::default()
        },
        description: String::new(),
        keywords: String::new(),
        datasheet: String::new(),
        fields: Vec::new(),
        component_class: Vec::new(),
        heights: Heights::default(),
        embed_orientation: None,
        overrides: FootprintOverrides::default(),
        sheet_path: sheet_path.into(),
        symbol_path: String::new(),
        uuid: uuid.into(),
    }
}

// req: REQ_BRD_210
#[test]
fn req_brd_210_lists_off_board_and_never_moved() {
    let (_dir, mut engine) = new_board_engine("lists_off_board_and_never_moved");

    let u1 = make_footprint(
        "U1",
        "MCU",
        "Package_QFP:LQFP-48",
        "/Logic/",
        "uuid_u1",
        Point::mm(20.0, 20.0),
    );
    let r1 = make_footprint(
        "R1",
        "10k",
        "Resistor_SMD:R_0603",
        "/Power/",
        "uuid_r1",
        Point::mm(100.0, 20.0),
    );
    let c1 = make_footprint(
        "C1",
        "100nF",
        "Capacitor_SMD:C_0603",
        "/Analog/",
        "uuid_c1",
        Point::mm(40.0, 40.0),
    );

    let mut never_moved = BTreeSet::new();
    never_moved.insert("uuid_c1".to_owned());

    engine
        .apply(vec![
            Op::Add(Item::Footprint(u1)),
            Op::Add(Item::Footprint(r1)),
            Op::Add(Item::Footprint(c1)),
            Op::SetBoardPart(BoardPart::NeverMoved(never_moved)),
        ])
        .unwrap();

    let board = engine.board().unwrap();
    assert!(!is_unplaced_on_board(board, board.footprint("U1").unwrap()));
    assert!(is_unplaced_on_board(board, board.footprint("R1").unwrap()));
    assert!(is_unplaced_on_board(board, board.footprint("C1").unwrap()));

    let entries = unplaced_components(board, None);
    assert_eq!(entries.len(), 2, "expected C1 and R1, got {entries:?}");

    assert_eq!(entries[0].reference, "C1");
    assert_eq!(entries[0].value, "100nF");
    assert_eq!(entries[0].footprint, "Capacitor_SMD:C_0603");
    assert_eq!(entries[0].sheet, "/Analog/");
    assert_eq!(entries[0].reason, UnplacedReason::NeverMoved);

    assert_eq!(entries[1].reference, "R1");
    assert_eq!(entries[1].value, "10k");
    assert_eq!(entries[1].footprint, "Resistor_SMD:R_0603");
    assert_eq!(entries[1].sheet, "/Power/");
    assert_eq!(entries[1].reason, UnplacedReason::OffBoard);

    // Moving C1 clears its never-moved state.
    engine.place("C1", Some(45.0), Some(45.0), None).unwrap();
    let board_after = engine.board().unwrap();
    assert!(!is_unplaced_on_board(
        board_after,
        board_after.footprint("C1").unwrap()
    ));
    let entries_after = unplaced_components(board_after, None);
    assert_eq!(entries_after.len(), 1);
    assert_eq!(entries_after[0].reference, "R1");

    // Undoing the move restores C1 to the unplaced report.
    engine.undo().unwrap();
    let board_undone = engine.board().unwrap();
    assert!(is_unplaced_on_board(
        board_undone,
        board_undone.footprint("C1").unwrap()
    ));
    assert_eq!(unplaced_components(board_undone, None).len(), 2);
}

// req: REQ_BRD_210
#[test]
fn req_brd_210_empty_when_all_placed() {
    let (dir, mut engine) = new_board_engine("empty_when_all_placed");

    let u1 = make_footprint(
        "U1",
        "MCU",
        "Package_QFP:LQFP-48",
        "/Logic/",
        "uuid_u1",
        Point::mm(20.0, 20.0),
    );
    let r1 = make_footprint(
        "R1",
        "10k",
        "Resistor_SMD:R_0603",
        "/Power/",
        "uuid_r1",
        Point::mm(50.0, 50.0),
    );

    engine
        .apply(vec![Op::Add(Item::Footprint(u1)), Op::Add(Item::Footprint(r1))])
        .unwrap();

    let board = engine.board().unwrap();
    assert!(unplaced_components(board, None).is_empty());

    // Saving and reopening preserves placed/unplaced state.
    let path = dir.0.join("board.kicad_pcb");
    engine.save(Some(&path)).unwrap();
    let mut reopened = Engine::new();
    reopened.open(&path).unwrap();
    assert!(unplaced_components(reopened.board().unwrap(), None).is_empty());
}

#[test]
fn place_table_clears_never_moved() {
    let (dir, mut engine) = new_board_engine("place_table_clears_never_moved");

    let c1 = make_footprint(
        "C1",
        "100nF",
        "Capacitor_SMD:C_0603",
        "/Analog/",
        "uuid_c1",
        Point::mm(20.0, 20.0),
    );
    let mut never_moved = BTreeSet::new();
    never_moved.insert("uuid_c1".to_owned());

    engine
        .apply(vec![
            Op::Add(Item::Footprint(c1)),
            Op::SetBoardPart(BoardPart::NeverMoved(never_moved)),
        ])
        .unwrap();

    assert_eq!(unplaced_components(engine.board().unwrap(), None).len(), 1);

    let csv_path = dir.0.join("place.csv");
    std::fs::write(&csv_path, "ref,x,y,rot\nC1,35.0,40.0,90\n").unwrap();
    engine.place_table(&csv_path).unwrap();

    let board = engine.board().unwrap();
    assert!(!board.never_moved.contains("uuid_c1"));
    assert!(unplaced_components(board, None).is_empty());
}

#[test]
fn netlist_eco_marks_added_never_moved_unless_design_block_placed() {
    let (dir, mut engine) = new_board_engine("netlist_eco_design_block");

    let lib_dir = dir.0.join("lib/Custom.pretty");
    std::fs::create_dir_all(&lib_dir).unwrap();
    std::fs::write(
        lib_dir.join("FP_A.kicad_mod"),
        "(footprint \"FP_A\"\n  (layer \"F.Cu\")\n  (pad \"1\" smd rect (at -0.5 0) (size 0.6 0.6) (layers \"F.Cu\"))\n  (pad \"2\" smd rect (at 0.5 0) (size 0.6 0.6) (layers \"F.Cu\"))\n)\n",
    )
    .unwrap();

    let net = ticad_engine::structure::parse_netlist(
        r#"(export (version "E")
  (components
    (comp (ref "R1") (value "10k") (footprint "Custom:FP_A") (path "/1001"))
    (comp (ref "R2") (value "4k7") (footprint "Custom:FP_A") (path "/1002")))
  (design_blocks
    (design_block (name "PowerStage")
      (comp (ref "R1") (at 25.0 15.0 90.0) (layer "F.Cu")))))
"#,
    )
    .unwrap();

    let board_path = dir.0.join("board.kicad_pcb");
    let eco = ticad_engine::eco::plan_update(
        &engine.snapshot().unwrap(),
        &net,
        &ticad_engine::eco::PlanOptions {
            libs: vec![dir.0.join("lib")],
            board_path: Some(board_path),
            apply_design_blocks: true,
            ..Default::default()
        },
    )
    .unwrap();
    eco.apply(&mut engine).unwrap();

    let board = engine.board().unwrap();
    let r1 = board.footprint("R1").unwrap();
    let r2 = board.footprint("R2").unwrap();

    // R1 was placed by ApplyDesignBlockLayout inside the outline, so never_moved is unset.
    assert!(!board.never_moved.contains(&r1.uuid));
    assert!(!is_unplaced_on_board(board, r1));

    // R2 was added without a design-block placement, so it is marked never_moved.
    assert!(board.never_moved.contains(&r2.uuid));
    assert!(is_unplaced_on_board(board, r2));

    let entries = unplaced_components(board, None);
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].reference, "R2");
    // plan_update stages newly added footprints outside the board outline, so OffBoard takes
    // precedence in the report while board.never_moved still tracks R2.
    assert_eq!(entries[0].reason, UnplacedReason::OffBoard);
}
