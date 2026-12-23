//! Acceptance and unit tests for `component.explode` and `component.absorb` (T2.437).

use std::path::PathBuf;
use ticad_core::ops::{FlipAxis, ItemRef};
use ticad_core::{new_uuid, with_uuid_sequence, Op};
use ticad_engine::Engine;
use ticad_model::annot::{TextItem, TextStyle};
use ticad_model::board::{
    Drill, DrillInfo, Graphic, GraphicGeom, NetId, Pad, PadKind, PadShape, Shape, UnusedLayers,
};
use ticad_model::footprint::{Attrs, Footprint, FootprintOverrides, Heights, MountType};
use ticad_model::font::FontDb;
use ticad_model::integrity::check_integrity;
use ticad_model::item::{Item, ItemKind};
use ticad_model::layer::{LayerId, LayerSet};
use ticad_model::pad::{FabProperty, MaskPaste};
use ticad_model::padstack::Padstack;
use ticad_model::units::{mm_f64, Point};
use ticad_render::scene::{Capsule, LayerGeom, Scene, SceneLayer};

struct TmpDir(PathBuf);

impl TmpDir {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("ticad_explode_{}_{tag}", std::process::id()));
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
    let e = with_uuid_sequence((0x7432_3433_3700_0001, 0), || {
        let mut e = Engine::new();
        e.new_board(&path, 2, &[], None).unwrap();
        e
    });
    (dir, e)
}

fn make_smd_pad(number: &str, pos: Point, angle: f64, layer: LayerId, net: NetId) -> Pad {
    let mut layers = LayerSet::EMPTY;
    layers.insert(layer);
    if layer == LayerId::F_CU {
        layers.insert(LayerId::F_MASK);
        layers.insert(LayerId::F_PASTE);
    } else {
        layers.insert(LayerId::B_MASK);
        layers.insert(LayerId::B_PASTE);
    }
    Pad {
        number: number.into(),
        kind: PadKind::Smd,
        shape: PadShape::Rect,
        pos,
        angle,
        size: (mm_f64(1.0), mm_f64(0.6)),
        drill: None,
        layers,
        net,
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
    }
}

fn make_th_pad(number: &str, pos: Point, net: NetId) -> Pad {
    let mut layers = LayerSet::EMPTY;
    layers.insert(LayerId::F_CU);
    layers.insert(LayerId::B_CU);
    layers.insert(LayerId::F_MASK);
    layers.insert(LayerId::B_MASK);
    Pad {
        number: number.into(),
        kind: PadKind::ThruHole,
        shape: PadShape::Circle,
        pos,
        angle: 0.0,
        size: (mm_f64(1.8), mm_f64(1.8)),
        drill: Some(Drill {
            info: DrillInfo::default(),
            size: (mm_f64(0.9), mm_f64(0.9)),
            offset: Point::ZERO,
        }),
        layers,
        net,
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
    }
}

fn add_test_footprint(e: &mut Engine, reference: &str, pos: Point, angle: f64) {
    with_uuid_sequence((0x7432_3433_3700_0002, 0), || {
        let p1 = make_smd_pad("1", pos + Point::new(mm_f64(-1.0), 0).rotated(angle), angle, LayerId::F_CU, NetId::NONE);
        let p2 = make_th_pad("2", pos + Point::new(mm_f64(1.0), 0).rotated(angle), NetId::NONE);
        let g_line = Graphic {
            geom: GraphicGeom::Simple(Shape::Segment {
                a: pos + Point::new(mm_f64(-1.5), mm_f64(-1.0)).rotated(angle),
                b: pos + Point::new(mm_f64(1.5), mm_f64(-1.0)).rotated(angle),
            }),
            layer: LayerId::F_SILKS,
            width: mm_f64(0.15),
            filled: false,
            net: NetId::NONE,
            uuid: new_uuid(),
        };
        let g_text = Graphic {
            geom: GraphicGeom::Text {
                item: TextItem {
                    at: pos + Point::new(0, mm_f64(1.5)).rotated(angle),
                    angle,
                    layer: LayerId::F_SILKS,
                    text: "U1_LABEL".into(),
                    uuid: new_uuid(),
                    ..Default::default()
                },
                face: None,
            },
            layer: LayerId::F_SILKS,
            width: 0,
            filled: false,
            net: NetId::NONE,
            uuid: new_uuid(),
        };
        let fp = Footprint {
            lib_id: "Test:R_0805".into(),
            reference: reference.into(),
            value: "10k".into(),
            pos,
            angle,
            layer: LayerId::F_CU,
            locked: false,
            pads: vec![p1, p2],
            graphics: vec![g_line, g_text],
            barcodes: Vec::new(),
            mask_paste: MaskPaste::default(),
            zones: Vec::new(),
            private_layers: Vec::new(),
            net_tie_groups: Vec::new(),
            jumper_groups: Vec::new(),
            attrs: Attrs { mount: MountType::Smd, ..Default::default() },
            description: String::new(),
            keywords: String::new(),
            datasheet: String::new(),
            fields: Vec::new(),
            component_class: Vec::new(),
            heights: Heights::default(),
            embed_orientation: None,
            overrides: FootprintOverrides::default(),
            sheet_path: String::new(),
            symbol_path: String::new(),
            uuid: new_uuid(),
        };
        e.apply(vec![
            Op::Add(Item::Footprint(fp)),
            Op::SetPadNet { reference: reference.into(), pad: "1".into(), net: "VCC".into() },
            Op::SetPadNet { reference: reference.into(), pad: "2".into(), net: "GND".into() },
        ])
        .unwrap();
    });
}

fn strip_class_flags(caps: &[Capsule]) -> Vec<([f32; 2], [f32; 2], f32, u32)> {
    let mut v: Vec<_> = caps.iter().map(|c| (c.a, c.b, c.radius, c.net)).collect();
    v.sort_by(|x, y| x.0[0].total_cmp(&y.0[0]).then(x.0[1].total_cmp(&y.0[1])).then(x.1[0].total_cmp(&y.1[0])));
    v
}

fn assert_layer_geom_equal(a: &LayerGeom, b: &LayerGeom, layer: SceneLayer) {
    assert_eq!(strip_class_flags(&a.caps), strip_class_flags(&b.caps), "caps mismatch on {layer:?}");
    assert_eq!(
        strip_class_flags(&a.outline_caps),
        strip_class_flags(&b.outline_caps),
        "outline_caps mismatch on {layer:?}"
    );
    assert_eq!(a.tris, b.tris, "tris mismatch on {layer:?}");
    assert_eq!(a.tri_nets, b.tri_nets, "tri_nets mismatch on {layer:?}");
}

// req: REQ_BRD_121
#[test]
fn req_brd_121_exploded_component_leaves_identical_copper_and_graphics() {
    let (_dir, mut e) = new_engine("req_brd_121");
    add_test_footprint(&mut e, "U1", Point::new(mm_f64(20.0), mm_f64(15.0)), 30.0);

    let before_bytes = e.s().unwrap().to_kicad_string();
    let before_scene = Scene::build(e.board().unwrap(), &FontDb::none());

    let res = e.explode_component("U1").unwrap();
    assert_eq!(res.pads, 2);
    assert_eq!(res.graphics, 1);
    assert_eq!(res.texts, 1);

    let b = e.board().unwrap();
    assert!(b.footprint("U1").is_none(), "exploded footprint U1 must be removed");
    assert_eq!(b.footprints.len(), 2, "two free pads as board-only footprints");
    assert_eq!(b.graphics.len(), 1);
    assert_eq!(b.texts.len(), 1);
    assert!(check_integrity(b).is_empty(), "integrity must be clean after explode");

    // Nets are preserved on the free pads.
    let vcc_id = b.net("VCC").expect("VCC net kept");
    let gnd_id = b.net("GND").expect("GND net kept");
    let pad_nets: Vec<NetId> = b.footprints.iter().map(|f| f.pads[0].net).collect();
    assert!(pad_nets.contains(&vcc_id));
    assert!(pad_nets.contains(&gnd_id));

    let after_scene = Scene::build(b, &FontDb::none());
    assert_eq!(
        before_scene.layers.keys().collect::<Vec<_>>(),
        after_scene.layers.keys().collect::<Vec<_>>(),
        "rendered layer set must be identical before and after explode"
    );
    for (layer, before_geom) in &before_scene.layers {
        let after_geom = &after_scene.layers[layer];
        assert_layer_geom_equal(before_geom, after_geom, *layer);
    }

    // Undo restores the exact board state.
    e.undo().unwrap();
    assert_eq!(e.s().unwrap().to_kicad_string(), before_bytes);
}

// req: REQ_BRD_122
#[test]
fn req_brd_122_added_primitives_move_with_the_component() {
    let (_dir, mut e) = new_engine("req_brd_122");
    add_test_footprint(&mut e, "U1", Point::new(mm_f64(10.0), mm_f64(20.0)), 0.0);

    let (g_uuid, t_uuid, fp_pad_uuid) = with_uuid_sequence((0x7432_3433_3700_0003, 0), || {
        let g_uuid = new_uuid();
        let g = Graphic {
            geom: GraphicGeom::Simple(Shape::Segment {
                a: Point::new(mm_f64(12.0), mm_f64(20.0)),
                b: Point::new(mm_f64(14.0), mm_f64(20.0)),
            }),
            layer: LayerId::F_SILKS,
            width: mm_f64(0.15),
            filled: false,
            net: NetId::NONE,
            uuid: g_uuid.clone(),
        };
        let t_uuid = new_uuid();
        let t = TextItem {
            at: Point::new(mm_f64(10.0), mm_f64(23.0)),
            angle: 0.0,
            layer: LayerId::F_SILKS,
            text: "EXTRA".into(),
            uuid: t_uuid.clone(),
            ..Default::default()
        };
        let fp_pad_uuid = new_uuid();
        let pad = make_smd_pad("3", Point::new(mm_f64(10.0), mm_f64(17.0)), 0.0, LayerId::F_CU, NetId::NONE);
        let free_pad_fp = Footprint {
            lib_id: String::new(),
            reference: String::new(),
            value: String::new(),
            pos: pad.pos,
            angle: pad.angle,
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
            attrs: Attrs { board_only: true, ..Default::default() },
            description: String::new(),
            keywords: String::new(),
            datasheet: String::new(),
            fields: Vec::new(),
            component_class: Vec::new(),
            heights: Heights::default(),
            embed_orientation: None,
            overrides: FootprintOverrides::default(),
            sheet_path: String::new(),
            symbol_path: String::new(),
            uuid: fp_pad_uuid.clone(),
        };
        e.apply(vec![
            Op::Add(Item::Graphic(g)),
            Op::Add(Item::Text(t)),
            Op::Add(Item::Footprint(free_pad_fp)),
        ])
        .unwrap();
        (g_uuid, t_uuid, fp_pad_uuid)
    });

    let before_absorb = e.s().unwrap().to_kicad_string();
    let res = e.absorb_primitives("U1", &[g_uuid.clone(), t_uuid.clone(), fp_pad_uuid.clone()]).unwrap();
    assert_eq!(res.absorbed, 3);

    let b = e.board().unwrap();
    assert_eq!(b.graphics.len(), 0);
    assert_eq!(b.texts.len(), 0);
    assert_eq!(b.footprints.len(), 1);
    let u1 = b.footprint("U1").unwrap();
    assert_eq!(u1.pads.len(), 3);
    assert_eq!(u1.graphics.len(), 4);

    // Move U1 to (25, 40) and rotate 90 degrees.
    e.place("U1", Some(25.0), Some(40.0), Some(90.0)).unwrap();
    let u1 = e.board().unwrap().footprint("U1").unwrap();
    let expected_pad_pos = Point::new(0, mm_f64(-3.0)).rotated(90.0) + Point::new(mm_f64(25.0), mm_f64(40.0));
    let absorbed_pad = u1.pads.iter().find(|p| p.number == "3").unwrap();
    assert_eq!(absorbed_pad.pos, expected_pad_pos);

    let expected_text_at = Point::new(0, mm_f64(3.0)).rotated(90.0) + Point::new(mm_f64(25.0), mm_f64(40.0));
    let absorbed_text = u1.graphics.iter().find(|g| matches!(&g.geom, GraphicGeom::Text { item, .. } if item.text == "EXTRA")).unwrap();
    if let GraphicGeom::Text { item, .. } = &absorbed_text.geom {
        assert_eq!(item.at, expected_text_at);
    }

    // Undo move, then undo absorb -> exact pre-absorb board.
    e.undo().unwrap();
    e.undo().unwrap();
    assert_eq!(e.s().unwrap().to_kicad_string(), before_absorb);
}

#[test]
fn rotated_and_flipped_absorb_then_explode_has_no_drift() {
    let (_dir, mut e) = new_engine("rotated_flipped");
    add_test_footprint(&mut e, "U1", Point::new(mm_f64(15.25), mm_f64(27.5)), 45.0);
    e.apply(vec![Op::FlipFootprint {
        reference: "U1".into(),
        axis: FlipAxis::LeftRight,
    }])
    .unwrap();

    let (g_uuid, t_uuid) = with_uuid_sequence((0x7432_3433_3700_0004, 0), || {
        let g_uuid = new_uuid();
        let g = Graphic {
            geom: GraphicGeom::Simple(Shape::Segment {
                a: Point::new(mm_f64(16.0), mm_f64(28.0)),
                b: Point::new(mm_f64(19.0), mm_f64(31.0)),
            }),
            layer: LayerId::B_SILKS,
            width: mm_f64(0.12),
            filled: false,
            net: NetId::NONE,
            uuid: g_uuid.clone(),
        };
        let t_uuid = new_uuid();
        let t = TextItem {
            at: Point::new(mm_f64(14.0), mm_f64(26.0)),
            angle: 15.0,
            layer: LayerId::B_SILKS,
            text: "BACK_TEXT".into(),
            style: TextStyle { mirrored: true, ..Default::default() },
            uuid: t_uuid.clone(),
            ..Default::default()
        };
        e.apply(vec![Op::Add(Item::Graphic(g)), Op::Add(Item::Text(t))]).unwrap();
        (g_uuid, t_uuid)
    });

    e.absorb_primitives("U1", &[g_uuid.clone(), t_uuid.clone()]).unwrap();
    let scene_before_explode = Scene::build(e.board().unwrap(), &FontDb::none());

    e.explode_component("U1").unwrap();
    let scene_after_explode = Scene::build(e.board().unwrap(), &FontDb::none());

    assert_eq!(
        scene_before_explode.layers.keys().collect::<Vec<_>>(),
        scene_after_explode.layers.keys().collect::<Vec<_>>()
    );
    for (layer, before_geom) in &scene_before_explode.layers {
        assert_layer_geom_equal(before_geom, &scene_after_explode.layers[layer], *layer);
    }

    let b = e.board().unwrap();
    let g = b.graphics.iter().find(|g| g.uuid == g_uuid).unwrap();
    assert_eq!(
        g.geom,
        GraphicGeom::Simple(Shape::Segment {
            a: Point::new(mm_f64(16.0), mm_f64(28.0)),
            b: Point::new(mm_f64(19.0), mm_f64(31.0)),
        })
    );
    let t = b.texts.iter().find(|t| t.uuid == t_uuid).unwrap();
    assert_eq!(t.at, Point::new(mm_f64(14.0), mm_f64(26.0)));
    assert_eq!(t.angle, 15.0);
    assert!(t.style.mirrored);
}

#[test]
fn explode_and_absorb_reject_locked_items() {
    let (_dir, mut e) = new_engine("locked");
    add_test_footprint(&mut e, "U1", Point::new(mm_f64(10.0), mm_f64(10.0)), 0.0);
    let u1_uuid = e.board().unwrap().footprint("U1").unwrap().uuid.clone();
    e.apply(vec![Op::SetLocked {
        items: vec![ItemRef::new(ItemKind::Footprint, u1_uuid.clone())],
        locked: true,
    }])
    .unwrap();

    let err = e.explode_component("U1").unwrap_err();
    assert!(err.0.contains("U1") && err.0.contains("locked"), "got: {}", err.0);

    e.apply(vec![Op::SetLocked {
        items: vec![ItemRef::new(ItemKind::Footprint, u1_uuid)],
        locked: false,
    }])
    .unwrap();

    let g_uuid = with_uuid_sequence((0x7432_3433_3700_0005, 0), || {
        let u = new_uuid();
        e.apply(vec![Op::Add(Item::Graphic(Graphic {
            geom: GraphicGeom::Simple(Shape::Segment {
                a: Point::new(0, 0),
                b: Point::new(mm_f64(1.0), 0),
            }),
            layer: LayerId::F_SILKS,
            width: mm_f64(0.15),
            filled: false,
            net: NetId::NONE,
            uuid: u.clone(),
        }))])
        .unwrap();
        e.apply(vec![Op::SetLocked {
            items: vec![ItemRef::new(ItemKind::Graphic, u.clone())],
            locked: true,
        }])
        .unwrap();
        u
    });

    let err = e.absorb_primitives("U1", &[g_uuid]).unwrap_err();
    assert!(err.0.contains("locked"), "got: {}", err.0);
}
