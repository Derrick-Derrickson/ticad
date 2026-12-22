//! Acceptance and unit tests for numeric move and rotate (`edit.move`, `edit.rotate`,
//! `edit.rotate_by`, T2.438, REQ_BRD_089, REQ_BRD_091, REQ_BRD_092).

use std::path::PathBuf;
use ticad_core::ops::ItemRef;
use ticad_core::{with_uuid_sequence, Op};
use ticad_engine::transform::{
    move_items, parse_move_target, rotate_by_increment, rotate_items, MoveTarget, RotateDirection,
    RotatePivot,
};
use ticad_engine::Engine;
use ticad_model::annot::{Anchor, DimKind, Dimension, TextItem};
use ticad_model::board::{
    Graphic, GraphicGeom, NetId, Pad, PadKind, PadShape, Shape, Track, TrackGeom, UnusedLayers, Via,
};
use ticad_model::footprint::{Attrs, Footprint, FootprintOverrides, Heights, MountType};
use ticad_model::integrity::check_integrity;
use ticad_model::item::{Item, ItemKind};
use ticad_model::layer::{LayerId, LayerSet};
use ticad_model::numeric::UDEG_PER_DEG;
use ticad_model::pad::{FabProperty, MaskPaste};
use ticad_model::padstack::Padstack;
use ticad_model::units::{mm_f64, Point};

struct TmpDir(PathBuf);

impl TmpDir {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("ticad_transform_{}_{tag}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}

impl Drop for TmpDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn new_engine(tag: &str) -> (TmpDir, Engine) {
    let dir = TmpDir::new(tag);
    let path = dir.0.join("board.kicad_pcb");
    let e = with_uuid_sequence((0x7432_3433_3800_0001, 0), || {
        let mut e = Engine::new();
        e.new_board(&path, 2, &[], None).unwrap();
        e
    });
    (dir, e)
}

fn smd_pad(number: &str, pos: Point) -> Pad {
    let mut layers = LayerSet::EMPTY;
    layers.insert(LayerId::F_CU);
    layers.insert(LayerId::F_MASK);
    layers.insert(LayerId::F_PASTE);
    Pad {
        number: number.into(),
        kind: PadKind::Smd,
        shape: PadShape::Rect,
        pos,
        size: (mm_f64(1.0), mm_f64(1.2)),
        angle: 0.0,
        drill: None,
        layers,
        net: NetId::NONE,
        uuid: ticad_core::new_uuid(),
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
    }
}

fn add_footprint(e: &mut Engine, reference: &str, pos: Point, angle: f64) -> String {
    let uuid = ticad_core::new_uuid();
    let fp = Footprint {
        reference: reference.into(),
        value: "R_0805".into(),
        lib_id: "Resistor_SMD:R_0805".into(),
        layer: LayerId::F_CU,
        pos,
        angle,
        locked: false,
        attrs: Attrs {
            mount: MountType::Smd,
            ..Default::default()
        },
        pads: vec![
            smd_pad("1", pos + Point::new(mm_f64(-1.0), 0).rotated(angle)),
            smd_pad("2", pos + Point::new(mm_f64(1.0), 0).rotated(angle)),
        ],
        graphics: vec![Graphic {
            geom: GraphicGeom::Simple(Shape::Rect {
                a: pos + Point::new(mm_f64(-2.0), mm_f64(-1.0)).rotated(angle),
                b: pos + Point::new(mm_f64(2.0), mm_f64(1.0)).rotated(angle),
            }),
            layer: LayerId::F_CRTYD,
            width: mm_f64(0.05),
            filled: false,
            uuid: ticad_core::new_uuid(),
            net: NetId::NONE,
        }],
        fields: Vec::new(),
        uuid: uuid.clone(),
        zones: Vec::new(),
        barcodes: Vec::new(),
        mask_paste: MaskPaste::default(),
        private_layers: Vec::new(),
        net_tie_groups: Vec::new(),
        jumper_groups: Vec::new(),
        description: String::new(),
        keywords: String::new(),
        datasheet: String::new(),
        component_class: Vec::new(),
        overrides: FootprintOverrides::default(),
        heights: Heights::default(),
        embed_orientation: None,
        sheet_path: String::new(),
        symbol_path: String::new(),
    };
    e.apply(vec![Op::Add(Item::Footprint(fp))]).unwrap();
    uuid
}

// req: REQ_BRD_089
#[test]
fn req_brd_089_move_absolute_relative_cartesian_and_polar() {
    let (_dir, mut e) = new_engine("req_brd_089");
    let u1 = with_uuid_sequence((1, 0), || add_footprint(&mut e, "U1", Point::mm(10.0, 20.0), 0.0));
    let u2 = with_uuid_sequence((2, 0), || add_footprint(&mut e, "U2", Point::mm(30.0, 20.0), 0.0));
    let via_uuid = with_uuid_sequence((3, 0), || {
        let uuid = ticad_core::new_uuid();
        let via = Via {
            pos: Point::mm(20.0, 20.0),
            size: mm_f64(0.8),
            drill: mm_f64(0.4),
            layers: (LayerId::F_CU, LayerId::B_CU),
            net: NetId::NONE,
            uuid: uuid.clone(),
            locked: false,
            padstack: Padstack::default(),
            unused: UnusedLayers::default(),
            drill_info: Default::default(),
        };
        e.apply(vec![Op::Add(Item::Via(via))]).unwrap();
        uuid
    });

    // 1. Relative Cartesian (+DX,+DY) on a multi-item selection.
    let sel = vec![u1.clone(), u2.clone(), via_uuid.clone()];
    let target = parse_move_target("+5,-10", false).unwrap();
    assert_eq!(target, MoveTarget::Relative(Point::mm(5.0, -10.0)));
    let snap = e.snapshot().unwrap();
    let ops = move_items(&snap, &sel, target).unwrap();
    e.apply(ops).unwrap();

    let b = e.board().unwrap();
    assert_eq!(b.footprint("U1").unwrap().pos, Point::mm(15.0, 10.0));
    assert_eq!(b.footprint("U2").unwrap().pos, Point::mm(35.0, 10.0));
    assert_eq!(b.vias.iter().find(|v| v.uuid == via_uuid).unwrap().pos, Point::mm(25.0, 10.0));

    // 2. Relative polar (+R<ANGLE): +10<90 moves by (0, -10) mm in KiCad Y-down CCW coords.
    let target = parse_move_target("+10<90", false).unwrap();
    assert_eq!(target, MoveTarget::Relative(Point::mm(0.0, -10.0)));
    let snap = e.snapshot().unwrap();
    let ops = move_items(&snap, &sel, target).unwrap();
    e.apply(ops).unwrap();

    let b = e.board().unwrap();
    assert_eq!(b.footprint("U1").unwrap().pos, Point::mm(15.0, 0.0));
    assert_eq!(b.footprint("U2").unwrap().pos, Point::mm(35.0, 0.0));
    assert_eq!(b.vias.iter().find(|v| v.uuid == via_uuid).unwrap().pos, Point::mm(25.0, 0.0));

    // 3. Absolute Cartesian on a single footprint moves its origin to (50, 60).
    let target = parse_move_target("50,60", false).unwrap();
    assert_eq!(target, MoveTarget::Absolute(Point::mm(50.0, 60.0)));
    let snap = e.snapshot().unwrap();
    let ops = move_items(&snap, std::slice::from_ref(&u1), target).unwrap();
    e.apply(ops).unwrap();
    assert_eq!(e.board().unwrap().footprint("U1").unwrap().pos, Point::mm(50.0, 60.0));

    // 4. Absolute Cartesian on a multi-item selection moves the selection centre to (40, 40).
    let sel2 = vec![u1.clone(), u2.clone()];
    let target = parse_move_target("40,40", false).unwrap();
    let snap = e.snapshot().unwrap();
    let ops = move_items(&snap, &sel2, target).unwrap();
    e.apply(ops).unwrap();
    let b = e.board().unwrap();
    let p1 = b.footprint("U1").unwrap().pos;
    let p2 = b.footprint("U2").unwrap().pos;
    // U1 and U2 maintain their relative offset (p1 - p2) = (15, 60) mm.
    assert_eq!(p1 - p2, Point::mm(15.0, 60.0));
    assert!(check_integrity(b).is_empty());
}

// req: REQ_BRD_091
#[test]
fn req_brd_091_rotate_by_configured_increment_in_one_command() {
    let (_dir, mut e) = new_engine("req_brd_091");
    let u1 = with_uuid_sequence((10, 0), || add_footprint(&mut e, "U1", Point::mm(20.0, 20.0), 0.0));
    let txt_uuid = with_uuid_sequence((11, 0), || {
        let uuid = ticad_core::new_uuid();
        let txt = TextItem {
            uuid: uuid.clone(),
            text: "NOTE".into(),
            at: Point::mm(40.0, 40.0),
            angle: 0.0,
            layer: LayerId::F_SILKS,
            ..Default::default()
        };
        e.apply(vec![Op::Add(Item::Text(txt))]).unwrap();
        uuid
    });

    // Configured increments: 22.5 deg for placement, 15.0 deg for graphics.
    let placement_step = 22_500_000; // 22.5 * UDEG_PER_DEG
    let graphics_step = 15 * UDEG_PER_DEG;
    let sel = vec![u1.clone(), txt_uuid.clone()];

    // Single command: rotate CCW.
    let snap = e.snapshot().unwrap();
    let ops = rotate_by_increment(
        &snap,
        &sel,
        RotateDirection::Ccw,
        placement_step,
        graphics_step,
        RotatePivot::Origin,
    )
    .unwrap();
    e.apply(ops).unwrap();

    let b = e.board().unwrap();
    assert_eq!(b.footprint("U1").unwrap().angle, 22.5);
    assert_eq!(b.texts.iter().find(|t| t.uuid == txt_uuid).unwrap().angle, 15.0);

    // Single command: rotate CW.
    let snap = e.snapshot().unwrap();
    let ops = rotate_by_increment(
        &snap,
        &sel,
        RotateDirection::Cw,
        placement_step,
        graphics_step,
        RotatePivot::Origin,
    )
    .unwrap();
    e.apply(ops).unwrap();

    let b = e.board().unwrap();
    assert_eq!(b.footprint("U1").unwrap().angle, 0.0);
    assert_eq!(b.texts.iter().find(|t| t.uuid == txt_uuid).unwrap().angle, 0.0);
}

// req: REQ_BRD_092
#[test]
fn req_brd_092_rotate_by_entered_angle_about_origin_and_about_selection_centre() {
    let (_dir, mut e) = new_engine("req_brd_092");
    let u1 = with_uuid_sequence((20, 0), || add_footprint(&mut e, "U1", Point::mm(10.0, 20.0), 0.0));
    let u2 = with_uuid_sequence((21, 0), || add_footprint(&mut e, "U2", Point::mm(30.0, 20.0), 0.0));
    let sel = vec![u1.clone(), u2.clone()];

    // 1. Rotate by 45 deg about each component's own origin: positions stay fixed, angles become 45.
    let snap = e.snapshot().unwrap();
    let ops = rotate_items(&snap, &sel, 45.0, RotatePivot::Origin).unwrap();
    e.apply(ops).unwrap();
    {
        let b = e.board().unwrap();
        assert_eq!(b.footprint("U1").unwrap().pos, Point::mm(10.0, 20.0));
        assert_eq!(b.footprint("U2").unwrap().pos, Point::mm(30.0, 20.0));
        assert_eq!(b.footprint("U1").unwrap().angle, 45.0);
        assert_eq!(b.footprint("U2").unwrap().angle, 45.0);
    }

    // Undo back to 0 deg.
    e.undo().unwrap();

    // 2. Rotate by 90 deg about the selection centre (20, 20):
    //    U1 (10, 20) -> (20, 30); U2 (30, 20) -> (20, 10); both angles -> 90.
    let snap = e.snapshot().unwrap();
    let ops = rotate_items(&snap, &sel, 90.0, RotatePivot::Centre).unwrap();
    e.apply(ops).unwrap();
    {
        let b = e.board().unwrap();
        assert_eq!(b.footprint("U1").unwrap().pos, Point::mm(20.0, 30.0));
        assert_eq!(b.footprint("U2").unwrap().pos, Point::mm(20.0, 10.0));
        assert_eq!(b.footprint("U1").unwrap().angle, 90.0);
        assert_eq!(b.footprint("U2").unwrap().angle, 90.0);
        assert!(check_integrity(b).is_empty());
    }
}

#[test]
fn four_quarter_turns_restore_bytes() {
    let (_dir, mut e) = new_engine("quarter_turns");
    let u1 = with_uuid_sequence((30, 0), || add_footprint(&mut e, "U1", Point::mm(10.0, 20.0), 0.0));
    let u2 = with_uuid_sequence((31, 0), || add_footprint(&mut e, "U2", Point::mm(30.0, 20.0), 90.0));
    let tr_uuid = with_uuid_sequence((32, 0), || {
        let uuid = ticad_core::new_uuid();
        let tr = Track {
            geom: TrackGeom::Segment {
                a: Point::mm(10.0, 10.0),
                b: Point::mm(30.0, 30.0),
            },
            width: mm_f64(0.25),
            layer: LayerId::F_CU,
            net: NetId::NONE,
            uuid: uuid.clone(),
            locked: false,
        };
        e.apply(vec![Op::Add(Item::Track(tr))]).unwrap();
        uuid
    });
    let sel = vec![u1, u2, tr_uuid];

    // 4 x 90 deg about own origin restores exact KiCad bytes.
    let before = e.s().unwrap().to_kicad_string();
    for _ in 0..4 {
        let snap = e.snapshot().unwrap();
        let ops = rotate_items(&snap, &sel, 90.0, RotatePivot::Origin).unwrap();
        e.apply(ops).unwrap();
    }
    assert_eq!(e.s().unwrap().to_kicad_string(), before);

    // 4 x 90 deg about selection centre restores exact KiCad bytes.
    for _ in 0..4 {
        let snap = e.snapshot().unwrap();
        let ops = rotate_items(&snap, &sel, 90.0, RotatePivot::Centre).unwrap();
        e.apply(ops).unwrap();
    }
    assert_eq!(e.s().unwrap().to_kicad_string(), before);
}

#[test]
fn locked_item_is_reported_and_rejected() {
    let (_dir, mut e) = new_engine("locked");
    let u1 = with_uuid_sequence((40, 0), || add_footprint(&mut e, "U1", Point::mm(10.0, 20.0), 0.0));
    e.apply(vec![Op::SetLocked {
        items: vec![ItemRef::new(ItemKind::Footprint, u1.clone())],
        locked: true,
    }])
    .unwrap();

    let snap = e.snapshot().unwrap();
    let err = move_items(&snap, std::slice::from_ref(&u1), MoveTarget::Relative(Point::mm(1.0, 0.0)))
        .unwrap_err();
    assert!(err.0.contains("U1") && err.0.contains("locked"), "unexpected error: {}", err.0);

    let err = rotate_items(&snap, &[u1], 90.0, RotatePivot::Origin).unwrap_err();
    assert!(err.0.contains("U1") && err.0.contains("locked"), "unexpected error: {}", err.0);
}

#[test]
fn move_two_footprints_sharing_reference() {
    let (_dir, mut e) = new_engine("shared_ref");
    let h1 = with_uuid_sequence((50, 0), || add_footprint(&mut e, "REF**", Point::mm(10.0, 10.0), 0.0));
    let h2 = with_uuid_sequence((51, 0), || add_footprint(&mut e, "REF**", Point::mm(30.0, 10.0), 0.0));

    let snap = e.snapshot().unwrap();
    let ops = move_items(
        &snap,
        &[h1.clone(), h2.clone()],
        MoveTarget::Relative(Point::mm(5.0, -2.0)),
    )
    .unwrap();
    e.apply(ops).unwrap();

    let b = e.board().unwrap();
    let fp1 = &b.footprints[b.footprints.by_uuid(&h1).unwrap()];
    let fp2 = &b.footprints[b.footprints.by_uuid(&h2).unwrap()];
    assert_eq!(fp1.pos, Point::mm(15.0, 8.0));
    assert_eq!(fp2.pos, Point::mm(35.0, 8.0));
    assert_eq!(fp1.pads[0].pos, Point::mm(14.0, 8.0));
    assert_eq!(fp2.pads[0].pos, Point::mm(34.0, 8.0));
    assert!(check_integrity(b).is_empty());
}

#[test]
fn anchored_dimension_requires_anchor_targets() {
    let (_dir, mut e) = new_engine("anchored_dim");
    let u1 = with_uuid_sequence((60, 0), || add_footprint(&mut e, "U1", Point::mm(10.0, 10.0), 0.0));
    let (pad1_uuid, pad2_uuid) = {
        let b = e.board().unwrap();
        let fp = &b.footprints[b.footprints.by_uuid(&u1).unwrap()];
        (fp.pads[0].uuid.clone(), fp.pads[1].uuid.clone())
    };
    let dim_uuid = with_uuid_sequence((61, 0), || {
        let uuid = ticad_core::new_uuid();
        let mut dim = Dimension::new(
            &uuid,
            DimKind::Aligned,
            Anchor::Pad { uuid: pad1_uuid },
            Anchor::Pad { uuid: pad2_uuid },
            mm_f64(2.0),
        );
        dim.refresh(e.board().unwrap());
        e.apply(vec![Op::Add(Item::Dimension(dim))]).unwrap();
        uuid
    });

    // Moving or rotating the anchored dimension alone is refused.
    let snap = e.snapshot().unwrap();
    let err = move_items(
        &snap,
        std::slice::from_ref(&dim_uuid),
        MoveTarget::Relative(Point::mm(5.0, 0.0)),
    )
    .unwrap_err();
    assert!(err.0.contains("anchored"), "unexpected error: {}", err.0);

    let err = rotate_items(&snap, std::slice::from_ref(&dim_uuid), 90.0, RotatePivot::Origin)
        .unwrap_err();
    assert!(err.0.contains("anchored"), "unexpected error: {}", err.0);

    // Moving it together with its anchor footprint succeeds.
    let ops = move_items(
        &snap,
        &[u1, dim_uuid.clone()],
        MoveTarget::Relative(Point::mm(5.0, 0.0)),
    )
    .unwrap();
    e.apply(ops).unwrap();
    let b = e.board().unwrap();
    let dim = b.dimensions.iter().find(|d| d.uuid == dim_uuid).unwrap();
    assert_eq!(dim.last[0], Point::mm(14.0, 10.0));
    assert_eq!(dim.last[1], Point::mm(16.0, 10.0));
}
