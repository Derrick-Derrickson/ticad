//! Acceptance and unit tests for component text positioning, visibility, reset,
//! and assembly designators (T2.443, REQ_BRD_114..REQ_BRD_117).

use std::path::PathBuf;
use ticad_core::{with_uuid_sequence, Op};
use ticad_engine::component_text::{
    ensure_assembly_designator, ensure_assembly_designators, find_assembly_designator,
    move_component_text, reset_component_text, resize_component_text, rotate_component_text,
    set_component_text_visibility, TextFieldKind, TextFieldTarget, TextResize,
};
use ticad_engine::silk::RefEdit;
use ticad_engine::transform::{move_items, rotate_items, MoveTarget, RotatePivot};
use ticad_engine::{Engine, Outline};
use ticad_model::annot::{HAlign, VAlign};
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

fn open_engine(path: &std::path::Path) -> Engine {
    let mut e = Engine::new();
    e.open(path).unwrap();
    e
}

fn new_engine(tag: &str) -> (TmpDir, PathBuf, Engine) {
    let dir = TmpDir::new(tag);
    let path = dir.0.join("board.kicad_pcb");
    let e = with_uuid_sequence((0x7432_3434_3300_0001, 0), || {
        let mut e = Engine::new();
        e.new_board(&path, 2, &[], Some(Outline::Rect { x0: 0.0, y0: 0.0, x1: 100.0, y1: 80.0, r: 0.0 }))
            .unwrap();
        e
    });
    (dir, path, e)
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
            embed_orientation: None,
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
    let (_dir, path, mut e) = new_engine("req_brd_114");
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

    // Edits survive save and reload.
    e.save(None).unwrap();
    let e = open_engine(&path);
    let r1 = fp(&e, "R1");
    assert_eq!(r1.pos, comp_pos);
    let rf = r1.field("Reference").unwrap();
    assert_eq!(rf.position, Point::mm(5.0, -6.0));
    assert!((rf.style.angle - 90.0).abs() < 1e-6);
    assert_eq!(rf.size, (mm_f64(1.5), mm_f64(1.5)));
    assert_eq!(rf.style.thickness, mm_f64(0.25));
    let vf = r1.field("Value").unwrap();
    assert_eq!(vf.position, Point::mm(2.0, 5.0));
    assert!((vf.style.angle - 45.0).abs() < 1e-6);
    assert_eq!(vf.size, (mm_f64(0.8), mm_f64(0.6)));
}

// req: REQ_BRD_115
#[test]
fn req_brd_115_reference_and_value_hidden_and_shown() {
    let (_dir, path, mut e) = new_engine("req_brd_115");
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

    // Hidden state survives save and reload, and no ticad_lib:* user fields leak into KiCad fields.
    e.save(None).unwrap();
    let mut e = open_engine(&path);
    let u1 = fp(&e, "U1");
    assert!(!u1.field("Reference").unwrap().visible);
    assert!(u1.field("Value").unwrap().visible);
    assert!(!u1.fields.iter().any(|f| f.name.starts_with("ticad_lib:")));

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
    let (_dir, path, mut e) = new_engine("req_brd_116");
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

    // Save and reload before resetting: ticad:lib_texts must survive round-trip.
    e.save(None).unwrap();
    let mut e = open_engine(&path);

    // Reset both to library positions without needing any library file.
    let snap = e.snapshot().unwrap();
    let (ops, _) = reset_component_text(&snap, "C1", TextFieldTarget::Both).unwrap();
    e.apply(ops).unwrap();

    e.save(None).unwrap();
    let e = open_engine(&path);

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
    let (_dir, path, mut e) = new_engine("req_brd_117");
    let comp_pos = Point::mm(30.0, 25.0);
    let fp_uuid = add_footprint(&mut e, "R2", "4k7", comp_pos);

    // Save and reload first so we exercise the patched-footprint save path too.
    e.save(None).unwrap();
    let mut e = open_engine(&path);

    // Ensure assembly designator on F.Fab at component centre, sized to fit.
    let snap = e.snapshot().unwrap();
    let (ops, _) = ensure_assembly_designators(&snap, Some("R2")).unwrap();
    assert_eq!(ops.len(), 1);
    e.apply(ops).unwrap();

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
        std::slice::from_ref(&fp_uuid),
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

    // Save and reload: the newly added assembly designator must be written and reloaded.
    e.save(None).unwrap();
    let e = open_engine(&path);
    let r2 = fp(&e, "R2");
    let (_, fab_g) = find_assembly_designator(r2).expect("assembly designator survived save/reload");
    let GraphicGeom::Text { item, .. } = &fab_g.geom else {
        panic!("expected text");
    };
    assert_eq!(item.at, expected_pos);
}

#[test]
fn legacy_fp_text_without_property_is_refused() {
    let dir = TmpDir::new("legacy_fp_text");
    let path = dir.0.join("legacy.kicad_pcb");
    let pcb = r#"(kicad_pcb (version 20221018) (generator "pcbnew")
  (layers (0 "F.Cu" signal) (31 "B.Cu" signal) (37 "F.SilkS" user) (49 "F.Fab" user))
  (net 0 "")
  (footprint "Resistor_SMD:R_0805" (layer "F.Cu") (at 20 20) (uuid "fp-legacy-1")
    (fp_text reference "R1" (at 0 -1.5) (layer "F.SilkS") (effects (font (size 1 1) (thickness 0.15))) (uuid "txt-ref-1"))
    (fp_text value "10k" (at 0 1.5) (layer "F.Fab") (effects (font (size 1 1) (thickness 0.15))) (uuid "txt-val-1"))
  )
)"#;
    std::fs::write(&path, pcb).unwrap();
    let e = open_engine(&path);
    let snap = e.snapshot().unwrap();
    let err = move_component_text(&snap, "R1", TextFieldKind::Reference, MoveTarget::Relative(Point::mm(1.0, 0.0)))
        .unwrap_err();
    assert!(err.0.contains("legacy fp_text"), "unexpected error: {}", err.0);
    let err = reset_component_text(&snap, "R1", TextFieldTarget::Both).unwrap_err();
    assert!(err.0.contains("legacy fp_text"), "unexpected error: {}", err.0);
}

#[test]
fn hide_and_show_preserves_field_justification() {
    let (_dir, _path, mut e) = new_engine("justify_preserve");
    add_footprint(&mut e, "R3", "1k", Point::mm(10.0, 10.0));
    let mut r3 = fp(&e, "R3").clone();
    r3.field_mut("Reference").unwrap().style.justify = "left bottom".into();
    assert!(ensure_assembly_designator(&mut r3));
    e.apply(vec![Op::Replace(Item::Footprint(r3))]).unwrap();

    let snap = e.snapshot().unwrap();
    let (ops, _) = set_component_text_visibility(&snap, "R3", TextFieldTarget::One(TextFieldKind::Reference), false).unwrap();
    e.apply(ops).unwrap();

    let snap = e.snapshot().unwrap();
    let (ops, _) = set_component_text_visibility(&snap, "R3", TextFieldTarget::One(TextFieldKind::Reference), true).unwrap();
    e.apply(ops).unwrap();

    let r3 = fp(&e, "R3");
    let g = r3.graphics.iter().find(|g| matches!(&g.geom, GraphicGeom::Text { item, .. } if item.text == "R3")).unwrap();
    let GraphicGeom::Text { item, .. } = &g.geom else { panic!("expected text") };
    assert_eq!(item.h, HAlign::Left);
    assert_eq!(item.v, VAlign::Bottom);
}

#[test]
fn hide_and_show_preserves_field_font_face() {
    let (_dir, _path, mut e) = new_engine("face_preserve");
    add_footprint(&mut e, "R4", "1k", Point::mm(10.0, 10.0));
    let mut r4 = fp(&e, "R4").clone();
    r4.field_mut("Reference").unwrap().style.face = Some("Liberation Sans".into());
    e.apply(vec![Op::Replace(Item::Footprint(r4))]).unwrap();

    let snap = e.snapshot().unwrap();
    let (ops, _) = set_component_text_visibility(&snap, "R4", TextFieldTarget::One(TextFieldKind::Reference), false).unwrap();
    e.apply(ops).unwrap();

    let snap = e.snapshot().unwrap();
    let (ops, _) = set_component_text_visibility(&snap, "R4", TextFieldTarget::One(TextFieldKind::Reference), true).unwrap();
    e.apply(ops).unwrap();

    let r4 = fp(&e, "R4");
    let g = r4.graphics.iter().find(|g| matches!(&g.geom, GraphicGeom::Text { item, .. } if item.text == "R4")).unwrap();
    let GraphicGeom::Text { item, face } = &g.geom else { panic!("expected text") };
    assert_eq!(item.font.as_deref(), Some("Liberation Sans"));
    assert_eq!(face.as_deref(), Some("Liberation Sans"));
}

#[test]
fn shown_field_text_is_drawn_as_a_reload_draws_it() {
    let (_dir, path, mut e) = new_engine("show_reload");
    add_footprint(&mut e, "R5", "1k", Point::mm(10.0, 10.0));
    let one = TextFieldTarget::One(TextFieldKind::Reference);
    let snap = e.snapshot().unwrap();
    let (ops, _) = set_component_text_visibility(&snap, "R5", one, false).unwrap();
    e.apply(ops).unwrap();
    let snap = e.snapshot().unwrap();
    let (ops, _) = set_component_text_visibility(&snap, "R5", one, true).unwrap();
    e.apply(ops).unwrap();
    // An angle at which keep-upright turns the text.
    let snap = e.snapshot().unwrap();
    let (ops, _) = rotate_component_text(&snap, "R5", TextFieldKind::Reference, 270.0).unwrap();
    e.apply(ops).unwrap();

    let drawn = |e: &Engine| {
        let g = fp(e, "R5").graphics.iter().find(|g| matches!(&g.geom, GraphicGeom::Text { item, .. } if item.text == "R5")).unwrap();
        let GraphicGeom::Text { item, .. } = &g.geom else { panic!("expected text") };
        (g.width, item.style, item.layout(Point::ZERO, 0.0))
    };
    let live = drawn(&e);
    e.save(None).unwrap();
    assert_eq!(live, drawn(&open_engine(&path)));
}

#[test]
fn reset_without_lib_texts_record_reports_not_recorded() {
    let dir = TmpDir::new("reset_no_record");
    let path = dir.0.join("no_record.kicad_pcb");
    let pcb = r#"(kicad_pcb (version 20240108) (generator "pcbnew")
  (layers (0 "F.Cu" signal) (31 "B.Cu" signal) (37 "F.SilkS" user) (49 "F.Fab" user))
  (net 0 "")
  (footprint "Resistor_SMD:R_0805" (layer "F.Cu") (at 20 20) (uuid "fp-norec-1")
    (property "Reference" "R5" (at 0 -1.5 0) (layer "F.SilkS") (uuid "txt-ref-5") (effects (font (size 1 1) (thickness 0.15))))
    (property "Value" "1k" (at 0 1.5 0) (layer "F.Fab") (uuid "txt-val-5") (effects (font (size 1 1) (thickness 0.15))))
  )
)"#;
    std::fs::write(&path, pcb).unwrap();
    let e = open_engine(&path);

    let snap = e.snapshot().unwrap();
    let (ops, msg) = reset_component_text(&snap, "R5", TextFieldTarget::Both).unwrap();
    assert!(ops.is_empty());
    assert!(
        msg.contains("no library position recorded"),
        "expected 'no library position recorded' reply, got: {msg}"
    );
}

#[test]
fn kicad7_tstamp_board_text_assembly_saves_cleanly() {
    let dir = TmpDir::new("kicad7_assembly_save");
    let path = dir.0.join("kicad7.kicad_pcb");
    let pcb = r#"(kicad_pcb (version 20221018) (generator "pcbnew")
  (layers (0 "F.Cu" signal) (31 "B.Cu" signal) (37 "F.SilkS" user) (49 "F.Fab" user))
  (net 0 "")
  (footprint "Resistor_SMD:R_0805" (layer "F.Cu") (at 20 20) (uuid "fp-legacy-1")
    (fp_text reference "R1" (at 0 -1.5) (layer "F.SilkS") (effects (font (size 1 1) (thickness 0.15))) (tstamp "txt-ref-1"))
    (fp_text value "10k" (at 0 1.5) (layer "F.Fab") (effects (font (size 1 1) (thickness 0.15))) (tstamp "txt-val-1"))
  )
  (footprint "Resistor_SMD:R_0805" (layer "F.Cu") (at 30 20) (uuid "fp-legacy-2")
    (fp_text reference "R2" (at 0 -1.5) (layer "F.SilkS") (effects (font (size 1 1) (thickness 0.15))) (tstamp "txt-ref-2"))
    (fp_text value "22k" (at 0 1.5) (layer "F.Fab") (effects (font (size 1 1) (thickness 0.15))) (tstamp "txt-val-2"))
    (fp_text user "${REFERENCE}" (at 1 1) (layer "F.Fab") (effects (font (size 1 1) (thickness 0.15))) (tstamp "txt-fab-2"))
  )
)"#;
    std::fs::write(&path, pcb).unwrap();
    let mut e = open_engine(&path);

    let snap = e.snapshot().unwrap();
    let (ops, msg) = ensure_assembly_designators(&snap, None).unwrap();
    assert!(msg.contains("skipped 1"), "expected skipped legacy tstamp note, got: {msg}");
    e.apply(ops).unwrap();

    // Must save cleanly without refusing on either footprint.
    e.save(None).unwrap();

    // Targeting the legacy-tstamp designator footprint directly is refused cleanly.
    let snap = e.snapshot().unwrap();
    let err = ensure_assembly_designators(&snap, Some("R2")).unwrap_err();
    assert!(err.0.contains("legacy tstamp"), "unexpected error: {}", err.0);

    // Reload and verify R1's new assembly designator survived.
    let reloaded = open_engine(&path);
    let r1 = fp(&reloaded, "R1");
    assert!(find_assembly_designator(r1).is_some(), "R1 assembly designator should persist");
}

#[test]
fn shown_field_text_is_kept_upright_as_after_reload() {
    let (_tmp, path, mut e) = new_engine("show_upright");
    add_footprint(&mut e, "R1", "10k", Point::mm(20.0, 20.0));

    for visible in [false, true] {
        let (ops, _) = set_component_text_visibility(&e.snapshot().unwrap(), "R1", TextFieldTarget::Both, visible).unwrap();
        e.apply(ops).unwrap();
    }
    let upright = |e: &Engine| {
        let mut v: Vec<(String, bool)> = fp(e, "R1")
            .graphics
            .iter()
            .filter_map(|g| match &g.geom {
                GraphicGeom::Text { item, .. } => Some((item.text.clone(), item.style.keep_upright)),
                _ => None,
            })
            .collect();
        v.sort();
        v
    };
    let live = upright(&e);
    assert_eq!(live, [("10k".to_owned(), true), ("R1".to_owned(), true)]);

    e.save(None).unwrap();
    assert_eq!(upright(&open_engine(&path)), live);
}
