//! Acceptance and unit tests for global edit by scope (`edit.global`, T2.433,
//! REQ_UI_159, REQ_UI_160, REQ_RTE_088).

use std::collections::HashMap;
use std::path::PathBuf;
use ticad_core::{with_uuid_sequence, Op};
use ticad_engine::global_edit::{global_edit, GlobalKind, GlobalScope};
use ticad_engine::Engine;
use ticad_model::annot::TextItem;
use ticad_model::board::{
    DrillInfo, Graphic, GraphicGeom, NetClass, NetId, Shape, Track, TrackGeom, UnusedLayers, Via,
};
use ticad_model::layer::LayerId;
use ticad_model::numeric::LengthUnit;
use ticad_model::padstack::Padstack;
use ticad_model::units::{mm_f64, Point};
use ticad_model::Item;

struct TmpDir(PathBuf);

impl TmpDir {
    fn new(tag: &str) -> Self {
        let dir =
            std::env::temp_dir().join(format!("ticad_global_edit_{}_{tag}", std::process::id()));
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
    let e = with_uuid_sequence((0x7432_3433_3300_0001, 0), || {
        let mut e = Engine::new();
        e.new_board(&path, 4, &[], None).unwrap();
        e
    });
    (dir, e)
}

fn make_track(x0: f64, y0: f64, x1: f64, y1: f64, width_mm: f64, layer: LayerId, net: NetId) -> Track {
    Track {
        geom: TrackGeom::Segment {
            a: Point::mm(x0, y0),
            b: Point::mm(x1, y1),
        },
        width: mm_f64(width_mm),
        layer,
        net,
        uuid: ticad_core::new_uuid(),
        locked: false,
    }
}

fn make_via(x: f64, y: f64, size_mm: f64, drill_mm: f64, layers: (LayerId, LayerId), net: NetId) -> Via {
    let size = mm_f64(size_mm);
    let drill = mm_f64(drill_mm);
    Via {
        pos: Point::mm(x, y),
        size,
        drill,
        layers,
        net,
        locked: false,
        unused: UnusedLayers::default(),
        padstack: Padstack::default(),
        uuid: ticad_core::new_uuid(),
        drill_info: DrillInfo::default(),
    }
}

fn make_text(text: &str, layer: LayerId) -> TextItem {
    TextItem {
        uuid: ticad_core::new_uuid(),
        text: text.to_owned(),
        at: Point::mm(10.0, 10.0),
        layer,
        size: (mm_f64(1.0), mm_f64(1.0)),
        thickness: mm_f64(0.15),
        ..Default::default()
    }
}

fn make_graphic(x0: f64, y0: f64, x1: f64, y1: f64, width_mm: f64, layer: LayerId) -> Graphic {
    Graphic {
        geom: GraphicGeom::Simple(Shape::Segment {
            a: Point::mm(x0, y0),
            b: Point::mm(x1, y1),
        }),
        layer,
        width: mm_f64(width_mm),
        filled: false,
        net: NetId::NONE,
        uuid: ticad_core::new_uuid(),
    }
}

fn add_power_netclass(e: &mut Engine) {
    let mut classes = e.board().unwrap().rules.netclasses().to_vec();
    classes.push(NetClass {
        name: "Power".into(),
        clearance: Some(mm_f64(0.3)),
        track_width: Some(mm_f64(0.5)),
        via_diameter: Some(mm_f64(0.9)),
        via_drill: Some(mm_f64(0.45)),
        microvia_diameter: None,
        microvia_drill: None,
        diff_pair_width: None,
        diff_pair_gap: None,
        diff_pair_via_gap: None,
        patterns: vec!["GND".into(), "VCC".into()],
        priority: Some(1),
    });
    let net_to_class = HashMap::new();
    e.apply(vec![Op::SetNetclasses { classes, net_to_class }]).unwrap();
}

fn set_item_net(e: &mut Engine, uuid: &str, net: &str) {
    e.apply(vec![Op::SetNet {
        uuid: uuid.to_owned(),
        net: net.to_owned(),
    }])
    .unwrap();
}

// req: REQ_UI_159
#[test]
fn req_ui_159_tracks_and_vias_edited_by_net_netclass_layer_and_selection() {
    let (_dir, mut e) = new_engine("req_ui_159");
    add_power_netclass(&mut e);
    let in1 = e.layer("In1.Cu").unwrap();
    let in2 = e.layer("In2.Cu").unwrap();

    let (t_gnd_f, t_gnd_b, t_vcc_f, t_sig_f, v_gnd, v_vcc, v_blind_in) =
        with_uuid_sequence((0x7432_3433_3300_0100, 0), || {
            let t1 = make_track(0.0, 0.0, 10.0, 0.0, 0.25, LayerId::F_CU, NetId::NONE);
            let t2 = make_track(0.0, 2.0, 10.0, 2.0, 0.25, LayerId::B_CU, NetId::NONE);
            let t3 = make_track(0.0, 4.0, 10.0, 4.0, 0.25, LayerId::F_CU, NetId::NONE);
            let t4 = make_track(0.0, 6.0, 10.0, 6.0, 0.25, LayerId::F_CU, NetId::NONE);
            let v1 = make_via(5.0, 0.0, 0.6, 0.3, (LayerId::F_CU, LayerId::B_CU), NetId::NONE);
            let v2 = make_via(5.0, 4.0, 0.6, 0.3, (LayerId::F_CU, LayerId::B_CU), NetId::NONE);
            let v3 = make_via(5.0, 6.0, 0.6, 0.3, (in1, in2), NetId::NONE);
            let ops = vec![
                Op::Add(Item::Track(t1.clone())),
                Op::Add(Item::Track(t2.clone())),
                Op::Add(Item::Track(t3.clone())),
                Op::Add(Item::Track(t4.clone())),
                Op::Add(Item::Via(v1.clone())),
                Op::Add(Item::Via(v2.clone())),
                Op::Add(Item::Via(v3.clone())),
            ];
            e.apply(ops).unwrap();
            set_item_net(&mut e, &t1.uuid, "GND");
            set_item_net(&mut e, &t2.uuid, "GND");
            set_item_net(&mut e, &t3.uuid, "VCC");
            set_item_net(&mut e, &t4.uuid, "SIG");
            set_item_net(&mut e, &v1.uuid, "GND");
            set_item_net(&mut e, &v2.uuid, "VCC");
            set_item_net(&mut e, &v3.uuid, "SIG");
            (t1.uuid, t2.uuid, t3.uuid, t4.uuid, v1.uuid, v2.uuid, v3.uuid)
        });

    // 1. Filter tracks by net AND layer: only t_gnd_f matches.
    let scope = GlobalScope::parse("net=GND layer=F.Cu").unwrap();
    let out = global_edit(
        &e.snapshot().unwrap(),
        GlobalKind::Tracks,
        &scope,
        &[],
        "Width",
        "0.4mm",
        LengthUnit::Mm,
    )
    .unwrap();
    assert_eq!((out.matched, out.changed, out.locked), (1, 1, 0));
    e.apply(out.ops).unwrap();

    let b = e.board().unwrap();
    assert_eq!(b.tracks.get(b.tracks.by_uuid(&t_gnd_f).unwrap()).unwrap().width, mm_f64(0.4));
    assert_eq!(b.tracks.get(b.tracks.by_uuid(&t_gnd_b).unwrap()).unwrap().width, mm_f64(0.25));
    assert_eq!(b.tracks.get(b.tracks.by_uuid(&t_vcc_f).unwrap()).unwrap().width, mm_f64(0.25));

    // 2. Filter tracks by netclass AND layer: t_gnd_f and t_vcc_f match Power on F.Cu.
    let scope = GlobalScope::parse("netclass=Power layer=F.Cu").unwrap();
    let out = global_edit(
        &e.snapshot().unwrap(),
        GlobalKind::Tracks,
        &scope,
        &[],
        "Width",
        "0.55mm",
        LengthUnit::Mm,
    )
    .unwrap();
    assert_eq!((out.matched, out.changed), (2, 2));
    e.apply(out.ops).unwrap();

    let b = e.board().unwrap();
    assert_eq!(b.tracks.get(b.tracks.by_uuid(&t_gnd_f).unwrap()).unwrap().width, mm_f64(0.55));
    assert_eq!(b.tracks.get(b.tracks.by_uuid(&t_vcc_f).unwrap()).unwrap().width, mm_f64(0.55));
    assert_eq!(b.tracks.get(b.tracks.by_uuid(&t_sig_f).unwrap()).unwrap().width, mm_f64(0.25));

    // 3. Filter vias by netclass AND selection: only v_gnd is selected in Power.
    let scope = GlobalScope::parse("netclass=Power selection").unwrap();
    let out = global_edit(
        &e.snapshot().unwrap(),
        GlobalKind::Vias,
        &scope,
        std::slice::from_ref(&v_gnd),
        "Diameter",
        "0.85mm",
        LengthUnit::Mm,
    )
    .unwrap();
    assert_eq!((out.matched, out.changed), (1, 1));
    e.apply(out.ops).unwrap();

    let b = e.board().unwrap();
    assert_eq!(b.vias.get(b.vias.by_uuid(&v_gnd).unwrap()).unwrap().size, mm_f64(0.85));
    assert_eq!(b.vias.get(b.vias.by_uuid(&v_vcc).unwrap()).unwrap().size, mm_f64(0.6));

    // 4. Filter vias by layer: F.Cu matches v_gnd and v_vcc (through), not v_blind_in (In1..In2).
    let scope = GlobalScope::parse("layer=F.Cu").unwrap();
    let out = global_edit(
        &e.snapshot().unwrap(),
        GlobalKind::Vias,
        &scope,
        &[],
        "Drill",
        "0.4mm",
        LengthUnit::Mm,
    )
    .unwrap();
    assert_eq!((out.matched, out.changed), (2, 2));
    e.apply(out.ops).unwrap();

    let b = e.board().unwrap();
    assert_eq!(b.vias.get(b.vias.by_uuid(&v_gnd).unwrap()).unwrap().drill, mm_f64(0.4));
    assert_eq!(b.vias.get(b.vias.by_uuid(&v_vcc).unwrap()).unwrap().drill, mm_f64(0.4));
    assert_eq!(b.vias.get(b.vias.by_uuid(&v_blind_in).unwrap()).unwrap().drill, mm_f64(0.3));
}

// req: REQ_UI_160
#[test]
fn req_ui_160_text_and_graphics_edited_by_layer_and_selection() {
    let (_dir, mut e) = new_engine("req_ui_160");

    let (tx_f1, tx_f2, tx_b, g_f1, g_f2, g_b) =
        with_uuid_sequence((0x7432_3433_3300_0200, 0), || {
            let tx1 = make_text("HELLO", LayerId::F_SILKS);
            let tx2 = make_text("WORLD", LayerId::F_SILKS);
            let tx3 = make_text("BACK", LayerId::B_SILKS);
            let g1 = make_graphic(0.0, 0.0, 5.0, 0.0, 0.15, LayerId::F_SILKS);
            let g2 = make_graphic(0.0, 2.0, 5.0, 2.0, 0.15, LayerId::F_SILKS);
            let g3 = make_graphic(0.0, 4.0, 5.0, 4.0, 0.15, LayerId::B_SILKS);
            e.apply(vec![
                Op::Add(Item::Text(tx1.clone())),
                Op::Add(Item::Text(tx2.clone())),
                Op::Add(Item::Text(tx3.clone())),
                Op::Add(Item::Graphic(g1.clone())),
                Op::Add(Item::Graphic(g2.clone())),
                Op::Add(Item::Graphic(g3.clone())),
            ])
            .unwrap();
            (tx1.uuid, tx2.uuid, tx3.uuid, g1.uuid, g2.uuid, g3.uuid)
        });

    // Edit text by layer=F.SilkS: changes tx_f1 and tx_f2 thickness, leaves tx_b alone.
    let scope = GlobalScope::parse("layer=F.SilkS").unwrap();
    let out = global_edit(
        &e.snapshot().unwrap(),
        GlobalKind::Text,
        &scope,
        &[],
        "Thickness",
        "0.25mm",
        LengthUnit::Mm,
    )
    .unwrap();
    assert_eq!((out.matched, out.changed), (2, 2));
    e.apply(out.ops).unwrap();

    let b = e.board().unwrap();
    assert_eq!(b.texts.get(b.texts.by_uuid(&tx_f1).unwrap()).unwrap().thickness, mm_f64(0.25));
    assert_eq!(b.texts.get(b.texts.by_uuid(&tx_f2).unwrap()).unwrap().thickness, mm_f64(0.25));
    assert_eq!(b.texts.get(b.texts.by_uuid(&tx_b).unwrap()).unwrap().thickness, mm_f64(0.15));

    // Edit text by layer AND selection: only tx_f1 is selected.
    let scope = GlobalScope::parse("layer=F.SilkS selection").unwrap();
    let out = global_edit(
        &e.snapshot().unwrap(),
        GlobalKind::Text,
        &scope,
        std::slice::from_ref(&tx_f1),
        "Size",
        "2mm 2mm",
        LengthUnit::Mm,
    )
    .unwrap();
    assert_eq!((out.matched, out.changed), (1, 1));
    e.apply(out.ops).unwrap();

    let b = e.board().unwrap();
    assert_eq!(
        b.texts.get(b.texts.by_uuid(&tx_f1).unwrap()).unwrap().size,
        (mm_f64(2.0), mm_f64(2.0))
    );
    assert_eq!(
        b.texts.get(b.texts.by_uuid(&tx_f2).unwrap()).unwrap().size,
        (mm_f64(1.0), mm_f64(1.0))
    );

    // Edit graphics by layer=F.SilkS, then by selection.
    let scope = GlobalScope::parse("layer=F.SilkS").unwrap();
    let out = global_edit(
        &e.snapshot().unwrap(),
        GlobalKind::Graphics,
        &scope,
        &[],
        "Width",
        "0.3mm",
        LengthUnit::Mm,
    )
    .unwrap();
    assert_eq!((out.matched, out.changed), (2, 2));
    e.apply(out.ops).unwrap();

    let scope = GlobalScope::parse("selection").unwrap();
    let out = global_edit(
        &e.snapshot().unwrap(),
        GlobalKind::Graphics,
        &scope,
        std::slice::from_ref(&g_f2),
        "Layer",
        "B.SilkS",
        LengthUnit::Mm,
    )
    .unwrap();
    assert_eq!((out.matched, out.changed), (1, 1));
    e.apply(out.ops).unwrap();

    let b = e.board().unwrap();
    assert_eq!(b.graphics.get(b.graphics.by_uuid(&g_f1).unwrap()).unwrap().width, mm_f64(0.3));
    assert_eq!(b.graphics.get(b.graphics.by_uuid(&g_f2).unwrap()).unwrap().layer, LayerId::B_SILKS);
    assert_eq!(b.graphics.get(b.graphics.by_uuid(&g_b).unwrap()).unwrap().width, mm_f64(0.15));
}

// req: REQ_RTE_088
#[test]
fn req_rte_088_bulk_width_via_size_layer_and_netclass_values() {
    let (_dir, mut e) = new_engine("req_rte_088");
    add_power_netclass(&mut e);

    let (t_pwr, t_sig, v_pwr, v_sig) = with_uuid_sequence((0x7432_3433_3300_0300, 0), || {
        let t1 = make_track(0.0, 0.0, 10.0, 0.0, 0.18, LayerId::F_CU, NetId::NONE);
        let t2 = make_track(0.0, 2.0, 10.0, 2.0, 0.18, LayerId::F_CU, NetId::NONE);
        let v1 = make_via(5.0, 0.0, 0.5, 0.25, (LayerId::F_CU, LayerId::B_CU), NetId::NONE);
        let v2 = make_via(5.0, 2.0, 0.5, 0.25, (LayerId::F_CU, LayerId::B_CU), NetId::NONE);
        e.apply(vec![
            Op::Add(Item::Track(t1.clone())),
            Op::Add(Item::Track(t2.clone())),
            Op::Add(Item::Via(v1.clone())),
            Op::Add(Item::Via(v2.clone())),
        ])
        .unwrap();
        set_item_net(&mut e, &t1.uuid, "GND");
        set_item_net(&mut e, &t2.uuid, "SIG");
        set_item_net(&mut e, &v1.uuid, "GND");
        set_item_net(&mut e, &v2.uuid, "SIG");
        (t1.uuid, t2.uuid, v1.uuid, v2.uuid)
    });

    // Apply `rule` to track widths across all tracks:
    // Power net (GND) -> 0.5mm; Default net (SIG) -> board default 0.25mm.
    let all = GlobalScope::parse("all").unwrap();
    let out = global_edit(
        &e.snapshot().unwrap(),
        GlobalKind::Tracks,
        &all,
        &[],
        "Width",
        "rule",
        LengthUnit::Mm,
    )
    .unwrap();
    assert_eq!((out.matched, out.changed), (2, 2));
    e.apply(out.ops).unwrap();

    let b = e.board().unwrap();
    assert_eq!(b.tracks.get(b.tracks.by_uuid(&t_pwr).unwrap()).unwrap().width, mm_f64(0.5));
    assert_eq!(b.tracks.get(b.tracks.by_uuid(&t_sig).unwrap()).unwrap().width, mm_f64(0.25));

    // Apply `rule` to via diameter and drill across all vias:
    // Power net (GND) -> 0.9mm / 0.45mm; Default net (SIG) -> board default 0.6mm / 0.3mm.
    let out = global_edit(
        &e.snapshot().unwrap(),
        GlobalKind::Vias,
        &all,
        &[],
        "Diameter",
        "rule",
        LengthUnit::Mm,
    )
    .unwrap();
    assert_eq!((out.matched, out.changed), (2, 2));
    e.apply(out.ops).unwrap();

    let out = global_edit(
        &e.snapshot().unwrap(),
        GlobalKind::Vias,
        &all,
        &[],
        "Drill",
        "rule",
        LengthUnit::Mm,
    )
    .unwrap();
    assert_eq!((out.matched, out.changed), (2, 2));
    e.apply(out.ops).unwrap();

    let b = e.board().unwrap();
    let vp = b.vias.get(b.vias.by_uuid(&v_pwr).unwrap()).unwrap();
    let vs = b.vias.get(b.vias.by_uuid(&v_sig).unwrap()).unwrap();
    assert_eq!((vp.size, vp.drill), (mm_f64(0.9), mm_f64(0.45)));
    assert_eq!((vs.size, vs.drill), (mm_f64(0.6), mm_f64(0.3)));

    // Bulk layer change on tracks filtered by net=GND.
    let gnd_scope = GlobalScope::parse("net=GND").unwrap();
    let out = global_edit(
        &e.snapshot().unwrap(),
        GlobalKind::Tracks,
        &gnd_scope,
        &[],
        "Layer",
        "B.Cu",
        LengthUnit::Mm,
    )
    .unwrap();
    assert_eq!((out.matched, out.changed), (1, 1));
    e.apply(out.ops).unwrap();

    let b = e.board().unwrap();
    assert_eq!(b.tracks.get(b.tracks.by_uuid(&t_pwr).unwrap()).unwrap().layer, LayerId::B_CU);
    assert_eq!(b.tracks.get(b.tracks.by_uuid(&t_sig).unwrap()).unwrap().layer, LayerId::F_CU);
}

#[test]
fn global_edit_skips_and_counts_locked_items() {
    let (_dir, mut e) = new_engine("locked");
    add_power_netclass(&mut e);

    let (t_open, t_locked, v_locked) = with_uuid_sequence((0x7432_3433_3300_0400, 0), || {
        let t1 = make_track(0.0, 0.0, 5.0, 0.0, 0.25, LayerId::F_CU, NetId::NONE);
        let mut t2 = make_track(0.0, 2.0, 5.0, 2.0, 0.25, LayerId::F_CU, NetId::NONE);
        t2.locked = true;
        let mut v1 = make_via(2.0, 0.0, 0.6, 0.3, (LayerId::F_CU, LayerId::B_CU), NetId::NONE);
        v1.locked = true;
        e.apply(vec![
            Op::Add(Item::Track(t1.clone())),
            Op::Add(Item::Track(t2.clone())),
            Op::Add(Item::Via(v1.clone())),
        ])
        .unwrap();
        set_item_net(&mut e, &t1.uuid, "GND");
        set_item_net(&mut e, &t2.uuid, "GND");
        set_item_net(&mut e, &v1.uuid, "GND");
        (t1.uuid, t2.uuid, v1.uuid)
    });

    let scope = GlobalScope::parse("net=GND").unwrap();
    let out = global_edit(
        &e.snapshot().unwrap(),
        GlobalKind::Tracks,
        &scope,
        &[],
        "Width",
        "0.4mm",
        LengthUnit::Mm,
    )
    .unwrap();
    assert_eq!((out.matched, out.changed, out.locked), (2, 1, 1));
    let summary = out.summary();
    assert!(summary.contains("matched 2"), "{summary}");
    assert!(summary.contains("changed 1"), "{summary}");
    assert!(summary.contains("1 locked"), "{summary}");
    e.apply(out.ops).unwrap();

    let b = e.board().unwrap();
    assert_eq!(b.tracks.get(b.tracks.by_uuid(&t_open).unwrap()).unwrap().width, mm_f64(0.4));
    assert_eq!(b.tracks.get(b.tracks.by_uuid(&t_locked).unwrap()).unwrap().width, mm_f64(0.25));

    // Locked via is also skipped and counted, producing no ops.
    let out_v = global_edit(
        &e.snapshot().unwrap(),
        GlobalKind::Vias,
        &scope,
        &[],
        "Diameter",
        "0.8mm",
        LengthUnit::Mm,
    )
    .unwrap();
    assert_eq!((out_v.matched, out_v.changed, out_v.locked), (1, 0, 1));
    assert!(out_v.ops.is_empty());
    let b = e.board().unwrap();
    assert_eq!(b.vias.get(b.vias.by_uuid(&v_locked).unwrap()).unwrap().size, mm_f64(0.6));
}

#[test]
fn global_edit_validates_inputs() {
    let (_dir, e) = new_engine("validate");
    let snap = e.snapshot().unwrap();

    assert!(GlobalKind::parse("footprints").is_err());
    assert!(GlobalScope::parse("").is_err());
    assert!(GlobalScope::parse("bogus=1").is_err());

    let net_scope = GlobalScope::parse("net=GND").unwrap();
    assert!(global_edit(
        &snap,
        GlobalKind::Text,
        &net_scope,
        &[],
        "Thickness",
        "0.2mm",
        LengthUnit::Mm
    )
    .is_err());

    let all = GlobalScope::parse("all").unwrap();
    assert!(global_edit(&snap, GlobalKind::Tracks, &all, &[], "UUID", "x", LengthUnit::Mm).is_err());
    assert!(global_edit(&snap, GlobalKind::Text, &all, &[], "Text", "rule", LengthUnit::Mm).is_err());
    assert!(global_edit(&snap, GlobalKind::Tracks, &all, &[], "Layer", "rule", LengthUnit::Mm).is_err());
}
