//! Acceptance and unit tests for component text positioning, visibility, reset,
//! and assembly designators (T2.443, REQ_BRD_114..REQ_BRD_117).

use std::path::PathBuf;
use ticad_core::{with_uuid_sequence, Op};
use ticad_engine::component_text::{
    ensure_assembly_designator, find_assembly_designator, move_component_text,
    reset_component_text, resize_component_text, rotate_component_text,
    set_component_text_visibility, TextFieldKind, TextFieldTarget, TextResize,
};
use ticad_engine::silk::RefEdit;
use ticad_engine::transform::{move_items, rotate_items, MoveTarget, RotatePivot};
use ticad_engine::{Engine, Outline};
use ticad_model::board::{
    Graphic, GraphicGeom, NetId, Pad, PadKind, PadShape, Shape, UnusedLayers,
};
use ticad_model::footprint::{
    Attrs, Field, FieldStyle, Footprint, FootprintOverrides, Heights, MountType,
};
use ticad_model::item::Item;
use ticad_model::layer::{LayerId, LayerSet};
use ticad_model::pad::{FabProperty, MaskPaste};
use ticad_model::padstack::Padstack;
use ticad_model::units::{mm_f64, Point};

struct TmpDir(PathBuf);

impl TmpDir {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "ticad_component_text_{}_{tag}",
            std::process::id()
        ));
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
    let e = with_uuid_sequence((0x7432_3434_3300_0001, 0), || {
        let mut e = Engine::new();
        e.new_board(&path, 2, &[], Some(Outline::Rect { x0: 0.0, y0: 0.0, x1: 100.0, y1: 80.0, r: 0.0 }))
            .unwrap();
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
        fab_property: FabProperty::None,
    }
}

fn add_footprint(e: &mut Engine, reference: &str, value: &str, pos: Point) -> String {
    with_uuid_sequence((0x7432_3434_3300_0010, pos.x as u64), || {
        let uuid = ticad_core::new_uuid();
        let crtyd = Graphic {
            geom: GraphicGeom::Simple(Shape::Rect {
                a: pos + Point::mm(-1.8, -1.0),
                b: pos + Point::mm(1.8, 1.0),
            }),
            layer: LayerId::F_CRTYD,
            width: mm_f64(0.05),
            filled: false,
            net: NetId::NONE,
            uuid: ticad_core::new_uuid(),
        };
        let fp = Footprint {
            lib_id: "Device:R_0805".into(),
            reference: reference.into(),
            value: value.into(),
            pos,
            angle: 0.0,
            layer: LayerId::F_CU,
            locked: false,
            pads: vec![
                smd_pad("1", pos + Point::mm(-1.0, 0.0)),
                smd_pad("2", pos + Point::mm(1.0, 0.0)),
            ],
            graphics: vec![crtyd],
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
            fields: vec![
                Field {
                    name: "Reference".into(),
                    text: reference.into(),
                    layer: LayerId::F_SILKS,
                    position: Point::mm(0.0, -2.0),
                    size: (mm_f64(1.0), mm_f64(1.0)),
                    style: FieldStyle::default(),
                    visible: true,
                },
                Field {
                    name: "Value".into(),
                    text: value.into(),
                    layer: LayerId::F_FAB,
                    position: Point::mm(0.0, 2.0),
                    size: (mm_f64(1.0), mm_f64(1.0)),
                    style: FieldStyle::default(),
                    visible: true,
                },
            ],
            component_class: Vec::new(),
            heights: Heights::default(),
            overrides: FootprintOverrides::default(),
            sheet_path: String::new(),
            symbol_path: String::new(),
            uuid: uuid.clone(),
        };
        e.apply(vec![Op::Add(Item::Footprint(fp))]).unwrap();
        uuid
    })
}

fn fp<'a>(e: &'a Engine, reference: &str) -> &'a Footprint {
    e.board()
        .unwrap()
        .footprints
        .iter()
        .find(|f| f.reference == reference)
        .unwrap()
}

// req: REQ_BRD_114
#[test]
fn req_brd_114_reference_and_value_moved_rotated_and_resized_independently() {
    let (_dir, mut e) = new_engine("req_brd_114");
    let comp_pos = Point::mm(25.0, 30.0);
    add_footprint(&mut e, "R1", "10k", comp_pos);

    // Move Reference to absolute (30, 24) and Value by relative (+2, +3).
    let snap = e.snapshot().unwrap();
    let (ops, _) = move_component_text(
        &snap,
        "R1",
        TextFieldKind::Reference,
        MoveTarget::Absolute(Point::mm(30.0, 24.0)),
    )
    .unwrap();
    e.apply(ops).unwrap();

    let snap = e.snapshot().unwrap();
    let (ops, _) = move_component_text(
        &snap,
        "R1",
        TextFieldKind::Value,
        MoveTarget::Relative(Point::mm(2.0, 3.0)),
    )
    .unwrap();
    e.apply(ops).unwrap();

    // Rotate Reference to 90 deg and Value to 45 deg.
    let snap = e.snapshot().unwrap();
    let (ops, _) = rotate_component_text(&snap, "R1", TextFieldKind::Reference, 90.0).unwrap();
    e.apply(ops).unwrap();

    let snap = e.snapshot().unwrap();
    let (ops, _) = rotate_component_text(&snap, "R1", TextFieldKind::Value, 45.0).unwrap();
    e.apply(ops).unwrap();

    // Resize Reference to 1.5x1.5 mm (0.25 mm thick) and Value to 0.8x0.6 mm.
    let snap = e.snapshot().unwrap();
    let (ops, _) = resize_component_text(
        &snap,
        "R1",
        TextFieldKind::Reference,
        TextResize {
            size: (mm_f64(1.5), mm_f64(1.5)),
            thickness: Some(mm_f64(0.25)),
        },
    )
    .unwrap();
    e.apply(ops).unwrap();

    let snap = e.snapshot().unwrap();
    let (ops, _) = resize_component_text(
        &snap,
        "R1",
        TextFieldKind::Value,
        TextResize {
            size: (mm_f64(0.8), mm_f64(0.6)),
            thickness: None,
        },
    )
    .unwrap();
    e.apply(ops).unwrap();

    let r1 = fp(&e, "R1");
    // Component itself did not move or rotate.
    assert_eq!(r1.pos, comp_pos);
    assert_eq!(r1.angle, 0.0);

    let rf = r1.field("Reference").unwrap();
    assert_eq!(rf.position, Point::mm(5.0, -6.0));
    assert!((rf.style.angle - 90.0).abs() < 1e-6);
    assert_eq!(rf.size, (mm_f64(1.5), mm_f64(1.5)));
    assert_eq!(rf.style.thickness, mm_f64(0.25));

    let vf = r1.field("Value").unwrap();
    assert_eq!(vf.position, Point::mm(2.0, 5.0));
    assert!((vf.style.angle - 45.0).abs() < 1e-6);
    assert_eq!(vf.size, (mm_f64(0.8), mm_f64(0.6)));
    assert_eq!(vf.style.thickness, mm_f64(0.15));
}

// req: REQ_BRD_115
#[test]
fn req_brd_115_reference_and_value_hidden_and_shown() {
    let (_dir, mut e) = new_engine("req_brd_115");
    add_footprint(&mut e, "U1", "ATmega328", Point::mm(40.0, 40.0));

    // Hide Reference only; Value stays visible.
    let snap = e.snapshot().unwrap();
    let (ops, _) =
        set_component_text_visibility(&snap, "U1", TextFieldTarget::One(TextFieldKind::Reference), false)
            .unwrap();
    e.apply(ops).unwrap();

    let u1 = fp(&e, "U1");
    assert!(!u1.field("Reference").unwrap().visible);
    assert!(u1.field("Value").unwrap().visible);

    // Hide Value too.
    let snap = e.snapshot().unwrap();
    let (ops, _) =
        set_component_text_visibility(&snap, "U1", TextFieldTarget::One(TextFieldKind::Value), false)
            .unwrap();
    e.apply(ops).unwrap();
    let u1 = fp(&e, "U1");
    assert!(!u1.field("Reference").unwrap().visible);
    assert!(!u1.field("Value").unwrap().visible);

    // Show both at once.
    let snap = e.snapshot().unwrap();
    let (ops, _) = set_component_text_visibility(&snap, "U1", TextFieldTarget::Both, true).unwrap();
    e.apply(ops).unwrap();
    let u1 = fp(&e, "U1");
    assert!(u1.field("Reference").unwrap().visible);
    assert!(u1.field("Value").unwrap().visible);
}

// req: REQ_BRD_116
#[test]
fn req_brd_116_texts_reset_to_library_positions() {
    let (_dir, mut e) = new_engine("req_brd_116");
    add_footprint(&mut e, "C1", "100nF", Point::mm(15.0, 20.0));

    // Move, rotate, resize, and hide both via text.* and silk.ref.
    e.set_ref(
        "C1",
        RefEdit {
            pos: Some((50.0, 50.0)),
            angle: Some(90.0),
            hidden: Some(true),
        },
    )
    .unwrap();

    let snap = e.snapshot().unwrap();
    let (ops, _) = move_component_text(
        &snap,
        "C1",
        TextFieldKind::Value,
        MoveTarget::Absolute(Point::mm(60.0, 60.0)),
    )
    .unwrap();
    e.apply(ops).unwrap();

    let snap = e.snapshot().unwrap();
    let (ops, _) = resize_component_text(
        &snap,
        "C1",
        TextFieldKind::Value,
        TextResize {
            size: (mm_f64(2.0), mm_f64(2.0)),
            thickness: Some(mm_f64(0.3)),
        },
    )
    .unwrap();
    e.apply(ops).unwrap();

    // Reset both to library positions without needing any library file.
    let snap = e.snapshot().unwrap();
    let (ops, _) = reset_component_text(&snap, "C1", TextFieldTarget::Both).unwrap();
    e.apply(ops).unwrap();

    let c1 = fp(&e, "C1");
    let rf = c1.field("Reference").unwrap();
    assert_eq!(rf.position, Point::mm(0.0, -2.0));
    assert!((rf.style.angle - 0.0).abs() < 1e-6);
    assert_eq!(rf.size, (mm_f64(1.0), mm_f64(1.0)));
    assert!(rf.visible);

    let vf = c1.field("Value").unwrap();
    assert_eq!(vf.position, Point::mm(0.0, 2.0));
    assert!((vf.style.angle - 0.0).abs() < 1e-6);
    assert_eq!(vf.size, (mm_f64(1.0), mm_f64(1.0)));
    assert_eq!(vf.style.thickness, mm_f64(0.15));
    assert!(vf.visible);
}

// req: REQ_BRD_117
#[test]
fn req_brd_117_assembly_designator_stays_at_centre_when_silk_text_moves() {
    let (_dir, mut e) = new_engine("req_brd_117");
    let comp_pos = Point::mm(30.0, 25.0);
    let fp_uuid = add_footprint(&mut e, "R2", "4k7", comp_pos);

    // Ensure assembly designator on F.Fab at component centre, sized to fit.
    let mut r2 = fp(&e, "R2").clone();
    assert!(ensure_assembly_designator(&mut r2));
    e.apply(vec![Op::Replace(Item::Footprint(r2))]).unwrap();

    let r2 = fp(&e, "R2");
    let (_, fab_g) = find_assembly_designator(r2).expect("assembly designator exists");
    assert_eq!(fab_g.layer, LayerId::F_FAB);
    let GraphicGeom::Text { item, .. } = &fab_g.geom else {
        panic!("expected text");
    };
    assert_eq!(item.at, comp_pos);
    assert!(item.size.0 >= mm_f64(0.25) && item.size.0 <= mm_f64(1.5));

    // Move silkscreen Reference text away using both text.move and silk.ref.
    let snap = e.snapshot().unwrap();
    let (ops, _) = move_component_text(
        &snap,
        "R2",
        TextFieldKind::Reference,
        MoveTarget::Absolute(Point::mm(45.0, 10.0)),
    )
    .unwrap();
    e.apply(ops).unwrap();

    e.set_ref(
        "R2",
        RefEdit {
            pos: Some((55.0, 12.0)),
            angle: Some(90.0),
            hidden: Some(true),
        },
    )
    .unwrap();

    // Assembly designator must still be at component centre on F.Fab!
    let r2 = fp(&e, "R2");
    let (_, fab_g) = find_assembly_designator(r2).expect("assembly designator still exists");
    let GraphicGeom::Text { item, .. } = &fab_g.geom else {
        panic!("expected text");
    };
    assert_eq!(item.at, comp_pos);

    // Now move and rotate the component itself: assembly designator follows the component.
    let snap = e.snapshot().unwrap();
    let ops = move_items(
        &snap,
        &[fp_uuid.clone()],
        MoveTarget::Relative(Point::mm(10.0, -5.0)),
    )
    .unwrap();
    e.apply(ops).unwrap();

    let snap = e.snapshot().unwrap();
    let ops = rotate_items(&snap, &[fp_uuid], 90.0, RotatePivot::Origin).unwrap();
    e.apply(ops).unwrap();

    let r2 = fp(&e, "R2");
    let expected_pos = comp_pos + Point::mm(10.0, -5.0);
    assert_eq!(r2.pos, expected_pos);
    let (_, fab_g) = find_assembly_designator(r2).expect("assembly designator followed component");
    let GraphicGeom::Text { item, .. } = &fab_g.geom else {
        panic!("expected text");
    };
    assert_eq!(item.at, expected_pos);
}
