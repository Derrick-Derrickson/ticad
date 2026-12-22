use std::path::PathBuf;
use ticad_core::ops::{BoardPart, FlipAxis};
use ticad_core::{new_uuid, with_uuid_sequence, Op};
use ticad_engine::transform::{move_items, MoveTarget};
use ticad_engine::Engine;
use ticad_model::board::{Drill, DrillInfo, NetId, Pad, PadKind, PadShape, UnusedLayers};
use ticad_model::footprint::{
    Attrs, EmbedOrientation, Field, FieldStyle, Footprint, FootprintOverrides, Height, Heights,
    MountType,
};
use ticad_model::layer::{LayerId, LayerSet};
use ticad_model::pad::{FabProperty, MaskPaste};
use ticad_model::padstack::Padstack;
use ticad_model::region::{BoardRegion, RegionKind};
use ticad_model::stack::{LayerStack, StackKind};
use ticad_model::units::{mm_f64, Point};
use ticad_model::Item;

struct TmpDir(PathBuf);

impl TmpDir {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("ticad_place_region_{}_{tag}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}

impl Drop for TmpDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn new_engine_4l(tag: &str) -> (TmpDir, PathBuf, Engine) {
    let dir = TmpDir::new(tag);
    let path = dir.0.join("board.kicad_pcb");
    let e = with_uuid_sequence((0x7432_3434_3500_0001, 0), || {
        let mut e = Engine::new();
        e.new_board(&path, 4, &[], None).unwrap();
        e
    });
    (dir, path, e)
}

fn make_smd_fp(reference: &str, pos: Point) -> Footprint {
    let mut layers = LayerSet::single(LayerId::F_CU);
    layers.insert(LayerId::F_MASK);
    layers.insert(LayerId::F_PASTE);
    let pad = Pad {
        number: "1".into(),
        kind: PadKind::Smd,
        shape: PadShape::Rect,
        pos,
        angle: 0.0,
        size: (mm_f64(1.0), mm_f64(1.0)),
        drill: None,
        layers,
        net: NetId(0),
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
        uuid: new_uuid(),
    };
    Footprint {
        lib_id: "Test:SMD".into(),
        reference: reference.into(),
        value: "10k".into(),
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
        fields: vec![Field {
            name: "Reference".into(),
            text: reference.into(),
            layer: LayerId::F_SILKS,
            position: Point::ZERO,
            size: (mm_f64(1.0), mm_f64(1.0)),
            style: FieldStyle::default(),
            visible: true,
        }],
        component_class: Vec::new(),
        heights: Heights::default(),
        embed_orientation: None,
        overrides: FootprintOverrides::default(),
        sheet_path: String::new(),
        symbol_path: String::new(),
        uuid: new_uuid(),
    }
}

fn make_th_fp(reference: &str, pos: Point) -> Footprint {
    let mut layers = LayerSet::EMPTY;
    for l in [
        LayerId::F_CU,
        LayerId::inner(1),
        LayerId::inner(2),
        LayerId::B_CU,
        LayerId::F_MASK,
        LayerId::B_MASK,
    ] {
        layers.insert(l);
    }
    let pad = Pad {
        number: "1".into(),
        kind: PadKind::ThruHole,
        shape: PadShape::Circle,
        pos,
        angle: 0.0,
        size: (mm_f64(1.6), mm_f64(1.6)),
        drill: Some(Drill {
            size: (mm_f64(1.0), mm_f64(1.0)),
            offset: Point::ZERO,
            info: DrillInfo::default(),
        }),
        layers,
        net: NetId(0),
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
        uuid: new_uuid(),
    };
    Footprint {
        lib_id: "Test:TH".into(),
        reference: reference.into(),
        value: "HDR".into(),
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
            mount: MountType::ThroughHole,
            ..Default::default()
        },
        description: String::new(),
        keywords: String::new(),
        datasheet: String::new(),
        fields: vec![Field {
            name: "Reference".into(),
            text: reference.into(),
            layer: LayerId::F_SILKS,
            position: Point::ZERO,
            size: (mm_f64(1.0), mm_f64(1.0)),
            style: FieldStyle::default(),
            visible: true,
        }],
        component_class: Vec::new(),
        heights: Heights::default(),
        embed_orientation: None,
        overrides: FootprintOverrides::default(),
        sheet_path: String::new(),
        symbol_path: String::new(),
        uuid: new_uuid(),
    }
}

fn rigid_flex_board(tag: &str) -> (TmpDir, PathBuf, Engine) {
    let (dir, path, mut engine) = new_engine_4l(tag);
    let u1 = make_smd_fp("U1", Point::new(mm_f64(20.0), mm_f64(20.0)));
    let u2 = make_smd_fp("U2", Point::new(mm_f64(20.0), mm_f64(40.0)));
    let j1 = make_th_fp("J1", Point::new(mm_f64(20.0), mm_f64(60.0)));

    let rigid_stack = engine.board().unwrap().stack.clone();
    // Flex stack keeps only the two inner copper layers (In1.Cu, In2.Cu) and the dielectric between them.
    let mut flex_stack = LayerStack::default_for(&["In1.Cu".to_owned(), "In2.Cu".to_owned()], 200_000);
    flex_stack
        .layers
        .retain(|l| l.kind == StackKind::Copper || l.kind == StackKind::Dielectric);

    let rigid = BoardRegion {
        uuid: "11111111-1111-4111-8111-111111111111".into(),
        name: "rigid_main".into(),
        outline: vec![
            Point::new(0, 0),
            Point::new(mm_f64(50.0), 0),
            Point::new(mm_f64(50.0), mm_f64(80.0)),
            Point::new(0, mm_f64(80.0)),
        ],
        stack: rigid_stack,
        kind: RegionKind::Rigid,
    };
    let flex = BoardRegion {
        uuid: "22222222-2222-4222-8222-222222222222".into(),
        name: "flex_tail".into(),
        outline: vec![
            Point::new(mm_f64(50.0), 0),
            Point::new(mm_f64(100.0), 0),
            Point::new(mm_f64(100.0), mm_f64(80.0)),
            Point::new(mm_f64(50.0), mm_f64(80.0)),
        ],
        stack: flex_stack,
        kind: RegionKind::Flex,
    };

    engine
        .apply(vec![
            Op::Add(Item::Footprint(u1)),
            Op::Add(Item::Footprint(u2)),
            Op::Add(Item::Footprint(j1)),
            Op::Add(Item::Region(rigid)),
            Op::Add(Item::Region(flex)),
            Op::FlipFootprint {
                reference: "U2".into(),
                axis: FlipAxis::TopBottom,
            },
        ])
        .unwrap();
    (dir, path, engine)
}

// req: REQ_BRD_028
#[test]
fn req_brd_028_component_moved_to_flex_region_lands_on_that_regions_outer_layer() {
    let (_dir, path, mut engine) = rigid_flex_board("req_brd_028");
    engine.save(None).unwrap();
    let before = std::fs::read(&path).unwrap();

    // Move top-side SMD U1 from rigid [F.Cu..B.Cu] into flex [In1.Cu, In2.Cu].
    engine.place("U1", Some(70.0), Some(20.0), None).unwrap();
    let b = engine.board().unwrap();
    let u1 = b.footprint("U1").unwrap();
    assert_eq!(u1.layer, LayerId::inner(1), "top component must land on flex top outer layer In1.Cu");
    for p in &u1.pads {
        assert_eq!(p.layers.copper(), LayerSet::single(LayerId::inner(1)));
        assert!(p.layers.contains(LayerId::F_MASK));
    }

    // Move bottom-side SMD U2 from rigid B.Cu into flex [In1.Cu, In2.Cu].
    engine.place("U2", Some(75.0), Some(40.0), None).unwrap();
    let b = engine.board().unwrap();
    let u2 = b.footprint("U2").unwrap();
    assert_eq!(u2.layer, LayerId::inner(2), "bottom component must land on flex bottom outer layer In2.Cu");
    for p in &u2.pads {
        assert_eq!(p.layers.copper(), LayerSet::single(LayerId::inner(2)));
        assert!(p.layers.contains(LayerId::B_MASK));
    }

    // Move through-hole J1 into flex: pad copper layers stay consistent with flex stack.
    engine.place("J1", Some(80.0), Some(60.0), None).unwrap();
    let b = engine.board().unwrap();
    let j1 = b.footprint("J1").unwrap();
    let mut expected_flex_cu = LayerSet::EMPTY;
    expected_flex_cu.insert(LayerId::inner(1));
    expected_flex_cu.insert(LayerId::inner(2));
    for p in &j1.pads {
        assert_eq!(p.layers.copper(), expected_flex_cu);
    }

    // Moving back to rigid restores the original outer and through-hole copper layers.
    engine.place("U1", Some(20.0), Some(20.0), None).unwrap();
    engine.place("U2", Some(20.0), Some(40.0), None).unwrap();
    engine.place("J1", Some(20.0), Some(60.0), None).unwrap();
    let b = engine.board().unwrap();
    assert_eq!(b.footprint("U1").unwrap().layer, LayerId::F_CU);
    for p in &b.footprint("U1").unwrap().pads {
        assert_eq!(p.layers.copper(), LayerSet::single(LayerId::F_CU));
    }
    assert_eq!(b.footprint("U2").unwrap().layer, LayerId::B_CU);
    for p in &b.footprint("U2").unwrap().pads {
        assert_eq!(p.layers.copper(), LayerSet::single(LayerId::B_CU));
    }
    let mut expected_rigid_cu = LayerSet::EMPTY;
    for l in [LayerId::F_CU, LayerId::inner(1), LayerId::inner(2), LayerId::B_CU] {
        expected_rigid_cu.insert(l);
    }
    for p in &b.footprint("J1").unwrap().pads {
        assert_eq!(p.layers.copper(), expected_rigid_cu);
    }

    // Undo all 6 moves and verify exact byte restoration.
    for _ in 0..6 {
        engine.undo().unwrap();
    }
    engine.save(None).unwrap();
    assert_eq!(std::fs::read(&path).unwrap(), before);
}

// req: REQ_BRD_046
#[test]
fn req_brd_046_component_embedded_on_inner_layer_in_cavity_with_orientation() {
    let (_dir, path, mut engine) = new_engine_4l("req_brd_046");
    let center = Point::new(mm_f64(20.0), mm_f64(20.0));
    let mut fp = make_smd_fp("U1", center);
    // Give U1 two off-centre pads so mirroring on `down` is observable.
    let mut pad2 = fp.pads[0].clone();
    pad2.number = "2".into();
    pad2.uuid = new_uuid();
    fp.pads[0].pos = Point::new(mm_f64(19.0), mm_f64(18.5));
    fp.pads[0].angle = 15.0;
    pad2.pos = Point::new(mm_f64(21.0), mm_f64(21.5));
    pad2.angle = 0.0;
    fp.pads.push(pad2);

    fp.heights.footprint = Some(Height {
        min: 0,
        max: mm_f64(1.0),
    });
    let mut stack = engine.board().unwrap().stack.clone();
    stack.layer_mut("In1.Cu").unwrap().cavity_height = Some(mm_f64(1.5));
    stack.layer_mut("In2.Cu").unwrap().cavity_height = Some(mm_f64(1.5));
    engine
        .apply(vec![
            Op::Add(Item::Footprint(fp)),
            Op::SetBoardPart(BoardPart::Stack(Box::new(stack))),
        ])
        .unwrap();

    engine.save(None).unwrap();
    let before = std::fs::read(&path).unwrap();

    // Embed on In1.Cu facing up: pads keep their positions and top-side mask/paste.
    engine.embed_component("U1", "In1.Cu", "up").unwrap();
    let u1 = engine.board().unwrap().footprint("U1").unwrap();
    assert_eq!(u1.layer, LayerId::inner(1));
    assert_eq!(u1.embed_orientation(), Some(EmbedOrientation::Up));
    assert_eq!(u1.pads[0].pos, Point::new(mm_f64(19.0), mm_f64(18.5)));
    assert_eq!(u1.pads[0].angle, 15.0);
    assert_eq!(u1.pads[1].pos, Point::new(mm_f64(21.0), mm_f64(21.5)));
    for p in &u1.pads {
        assert_eq!(p.layers.copper(), LayerSet::single(LayerId::inner(1)));
        assert!(p.layers.contains(LayerId::F_MASK));
    }

    // Save and reopen: `ticad:embed` = "up" survives, and no bare `embed_up` attr token is written.
    engine.save(None).unwrap();
    let saved_up = std::fs::read_to_string(&path).unwrap();
    assert!(saved_up.contains(r#"(property "ticad:embed" "up""#), "missing ticad:embed up in:\n{saved_up}");
    assert!(!saved_up.contains("embed_up"), "unexpected bare embed_up attr token");
    let mut reopened = Engine::new();
    reopened.open(&path).unwrap();
    assert_eq!(reopened.board().unwrap().footprint("U1").unwrap().embed_orientation(), Some(EmbedOrientation::Up));

    // Embed on In2.Cu facing down: pads and angles are mirrored across the footprint centre.
    engine.embed_component("U1", "In2.Cu", "down").unwrap();
    let u1 = engine.board().unwrap().footprint("U1").unwrap();
    assert_eq!(u1.layer, LayerId::inner(2));
    assert_eq!(u1.embed_orientation(), Some(EmbedOrientation::Down));
    assert_eq!(u1.pads[0].pos, Point::new(mm_f64(19.0), mm_f64(21.5)));
    assert_eq!(u1.pads[0].angle, -15.0);
    assert_eq!(u1.pads[1].pos, Point::new(mm_f64(21.0), mm_f64(18.5)));
    for p in &u1.pads {
        assert_eq!(p.layers.copper(), LayerSet::single(LayerId::inner(2)));
        assert!(p.layers.contains(LayerId::B_MASK));
    }

    // Save and reopen: `ticad:embed` = "down" survives, and no bare `embed_down` attr token is written.
    engine.save(None).unwrap();
    let saved_down = std::fs::read_to_string(&path).unwrap();
    assert!(saved_down.contains(r#"(property "ticad:embed" "down""#), "missing ticad:embed down in:\n{saved_down}");
    assert!(!saved_down.contains("embed_down"), "unexpected bare embed_down attr token");
    let mut reopened = Engine::new();
    reopened.open(&path).unwrap();
    let u1_rt = reopened.board().unwrap().footprint("U1").unwrap();
    assert_eq!(u1_rt.embed_orientation(), Some(EmbedOrientation::Down));
    assert_eq!(u1_rt.pads[0].pos, Point::new(mm_f64(19.0), mm_f64(21.5)));

    // Undo both embeds and check restoration.
    engine.undo().unwrap();
    engine.undo().unwrap();
    let u1 = engine.board().unwrap().footprint("U1").unwrap();
    assert_eq!(u1.layer, LayerId::F_CU);
    assert_eq!(u1.embed_orientation(), None);
    assert_eq!(u1.pads[0].pos, Point::new(mm_f64(19.0), mm_f64(18.5)));
    engine.save(None).unwrap();
    assert_eq!(std::fs::read(&path).unwrap(), before);
}

#[test]
fn edit_move_across_rigid_and_flex_remaps_layers() {
    let (_dir, _path, mut engine) = rigid_flex_board("edit_move_region");
    let u1_uuid = engine.board().unwrap().footprint("U1").unwrap().uuid.clone();
    let ops = move_items(
        &engine.snapshot().unwrap(),
        std::slice::from_ref(&u1_uuid),
        MoveTarget::Relative(Point::new(mm_f64(50.0), 0)),
    )
    .unwrap();
    engine.apply(ops).unwrap();
    let b = engine.board().unwrap();
    let u1 = b.footprint("U1").unwrap();
    assert_eq!(u1.layer, LayerId::inner(1));
    for p in &u1.pads {
        assert_eq!(p.layers.copper(), LayerSet::single(LayerId::inner(1)));
    }
    let ops = move_items(
        &engine.snapshot().unwrap(),
        &[u1_uuid],
        MoveTarget::Relative(Point::new(mm_f64(-50.0), 0)),
    )
    .unwrap();
    engine.apply(ops).unwrap();
    let b = engine.board().unwrap();
    assert_eq!(b.footprint("U1").unwrap().layer, LayerId::F_CU);
}

#[test]
fn embed_refused_without_cavity() {
    let (_dir, _path, mut engine) = new_engine_4l("embed_refused");
    let mut fp = make_smd_fp("U1", Point::new(mm_f64(20.0), mm_f64(20.0)));
    fp.heights.footprint = Some(Height {
        min: 0,
        max: mm_f64(1.0),
    });
    engine.apply(vec![Op::Add(Item::Footprint(fp))]).unwrap();

    // No cavity defined on In1.Cu -> refused.
    let err = engine.embed_component("U1", "In1.Cu", "up").unwrap_err();
    assert!(err.0.contains("cavity"), "unexpected error: {}", err.0);
    assert_eq!(engine.board().unwrap().footprint("U1").unwrap().layer, LayerId::F_CU);

    // Cavity too small (0.5 mm < 1.0 mm component) -> refused.
    let mut stack = engine.board().unwrap().stack.clone();
    stack.layer_mut("In1.Cu").unwrap().cavity_height = Some(mm_f64(0.5));
    engine
        .apply(vec![Op::SetBoardPart(BoardPart::Stack(Box::new(stack)))])
        .unwrap();
    let err = engine.embed_component("U1", "In1.Cu", "up").unwrap_err();
    assert!(
        err.0.contains("cavity") || err.0.contains("height"),
        "unexpected error: {}",
        err.0
    );
    assert_eq!(engine.board().unwrap().footprint("U1").unwrap().layer, LayerId::F_CU);

    // Outer layer F.Cu -> refused.
    let err = engine.embed_component("U1", "F.Cu", "up").unwrap_err();
    assert!(err.0.contains("internal"), "unexpected error: {}", err.0);
}
