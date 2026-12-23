//! Acceptance tests for test point placement and flagging (T3.031, REQ_BRD_217, REQ_BRD_218).
//! Each test writes only into a fresh directory under the system temp dir and removes it on drop.

use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use ticad_core::ops::ItemRef;
use ticad_core::{new_uuid, Op};
use ticad_engine::mech::testpoint::{place_test_point, testpoint_set, TestPointForm, TestPointOptions};
use ticad_engine::{Engine, Outline};
use ticad_model::board::{NetId, Pad, PadKind, PadShape, UnusedLayers};
use ticad_model::footprint::{Attrs, Field, Footprint, FootprintOverrides, Heights, MountType};
use ticad_model::integrity::check_integrity;
use ticad_model::item::ItemKind;
use ticad_model::layer::{LayerId, LayerSet};
use ticad_model::pad::{FabProperty, MaskPaste};
use ticad_model::padstack::{Padstack, TestPoint, TestPointKind};
use ticad_model::units::{mm_f64, Point};
use ticad_model::Item;

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> TempDir {
        static N: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "ticad_testpoints_{}_{}_{}",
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

/// A two-layer board with one SMD pad on net GND (footprint J1, pad 1).
fn new_board(tag: &str) -> (TempDir, Engine) {
    let dir = TempDir::new(tag);
    let mut e = Engine::new();
    e.new_board(
        &dir.0.join("board.kicad_pcb"),
        2,
        &[],
        Some(Outline::Rect { x0: 0.0, y0: 0.0, x1: 100.0, y1: 100.0, r: 0.0 }),
    )
    .unwrap();
    let pos = at(10.0, 10.0);
    let mut layers = LayerSet::single(LayerId::F_CU);
    layers.insert(LayerId::F_MASK);
    layers.insert(LayerId::F_PASTE);
    let pad = Pad {
        number: "1".into(),
        kind: PadKind::Smd,
        shape: PadShape::Rect,
        pos,
        angle: 0.0,
        size: (mm_f64(2.0), mm_f64(2.0)),
        drill: None,
        layers,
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
        uuid: new_uuid(),
    };
    let fp = Footprint {
        lib_id: "Test:Pad".into(),
        reference: "J1".into(),
        value: "PAD".into(),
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
        attrs: Attrs { mount: MountType::Smd, ..Attrs::default() },
        description: String::new(),
        keywords: String::new(),
        datasheet: String::new(),
        // A reference is written to the file only as a field.
        fields: vec![Field::user("Reference", "J1")],
        component_class: Vec::new(),
        heights: Heights::default(),
        overrides: FootprintOverrides::default(),
        sheet_path: String::new(),
        symbol_path: String::new(),
        embed_orientation: None,
        uuid: new_uuid(),
    };
    e.apply(vec![
        Op::Add(Item::Footprint(fp)),
        Op::SetPadNet { reference: "J1".into(), pad: "1".into(), net: "GND".into() },
    ])
    .unwrap();
    (dir, e)
}

fn at(x: f64, y: f64) -> Point {
    Point::new(mm_f64(x), mm_f64(y))
}

fn options(e: &Engine, form: TestPointForm, pos: Point) -> TestPointOptions {
    TestPointOptions {
        net: e.board().unwrap().net("GND").unwrap(),
        form,
        pos,
        side: LayerId::F_CU,
        size: None,
    }
}

fn place(e: &mut Engine, opts: &TestPointOptions) -> String {
    let snap = e.snapshot().unwrap();
    let placed = place_test_point(&snap, opts).unwrap();
    e.apply(placed.ops).unwrap();
    placed.uuid
}

fn flag(e: &mut Engine, item: &ItemRef, on: bool) {
    let ops = testpoint_set(e.board().unwrap(), item, on).unwrap();
    e.apply(ops).unwrap();
}

fn j1_pad(e: &Engine) -> ItemRef {
    ItemRef::new(ItemKind::Pad, e.board().unwrap().footprint("J1").unwrap().pads[0].uuid.clone())
}

// req: REQ_BRD_217
#[test]
fn req_brd_217_test_point_pad_and_via_on_net() {
    let (_dir, mut e) = new_board("place");
    let gnd = e.board().unwrap().net("GND").unwrap();

    let opts = options(&e, TestPointForm::Pad, at(30.0, 30.0));
    let pad_uuid = place(&mut e, &opts);
    let opts = options(&e, TestPointForm::Via, at(50.0, 30.0));
    let via_uuid = place(&mut e, &opts);

    let b = e.board().unwrap();
    let fp = b.footprint("TP1").expect("the pad test point is a footprint");
    assert!(fp.attrs.board_only && fp.attrs.exclude_from_bom && fp.attrs.exclude_from_pos_files);
    assert_eq!(fp.pos, at(30.0, 30.0));
    assert_eq!(fp.pads.len(), 1);
    let pad = &fp.pads[0];
    assert_eq!(pad.uuid, pad_uuid);
    assert_eq!((pad.net, pad.pos, pad.kind), (gnd, at(30.0, 30.0), PadKind::Smd));
    assert_eq!(pad.fab_property, FabProperty::TestPoint);
    assert!(pad.layers.contains(LayerId::F_CU) && pad.layers.contains(LayerId::F_MASK));
    assert!(!pad.layers.contains(LayerId::F_PASTE), "a probe pad gets no solder paste");

    let via = b.vias.iter().find(|v| v.uuid == via_uuid).expect("the via test point");
    assert_eq!((via.net, via.pos), (gnd, at(50.0, 30.0)));
    assert_eq!(via.padstack.test_point, Some(TestPoint { kind: TestPointKind::Fabrication, layer: LayerId::F_CU }));
    assert!(via.padstack.protection.top.is_some_and(|s| s.open), "the probed side has a mask opening");
    assert_eq!(via.padstack.protection.bottom, None);
    assert!(check_integrity(b).is_empty());

    // A second pad takes the next reference, on the back side with its own size.
    let mut opts = options(&e, TestPointForm::Pad, at(70.0, 30.0));
    opts.side = LayerId::B_CU;
    opts.size = Some(mm_f64(1.5));
    place(&mut e, &opts);
    let fp = e.board().unwrap().footprint("TP2").unwrap();
    assert_eq!(fp.layer, LayerId::B_CU);
    assert_eq!(fp.pads[0].size, (mm_f64(1.5), mm_f64(1.5)));
    assert_eq!(fp.pads[0].test_point().unwrap().layer, LayerId::B_CU);
}

// req: REQ_BRD_218
#[test]
fn req_brd_218_flag_existing_pad_as_test_point() {
    let (_dir, mut e) = new_board("flag");
    let item = j1_pad(&e);
    let before = e.board().unwrap().footprint("J1").unwrap().pads[0].clone();
    assert!(before.test_point().is_none());

    flag(&mut e, &item, true);
    let pad = e.board().unwrap().footprint("J1").unwrap().pads[0].clone();
    assert_eq!(pad.fab_property, FabProperty::TestPoint);
    // The pad property is the only change: no other field designates a test point.
    assert_eq!(pad, Pad { fab_property: FabProperty::TestPoint, ..before.clone() });
    assert!(testpoint_set(e.board().unwrap(), &item, true).unwrap().is_empty(), "already flagged");

    flag(&mut e, &item, false);
    assert_eq!(e.board().unwrap().footprint("J1").unwrap().pads[0], before);
    assert!(testpoint_set(e.board().unwrap(), &item, false).unwrap().is_empty(), "already clear");

    let missing = ItemRef::new(ItemKind::Pad, new_uuid());
    assert!(testpoint_set(e.board().unwrap(), &missing, true).is_err());
}

#[test]
fn test_point_flag_round_trips_in_file() {
    let (dir, mut e) = new_board("round_trip");
    let item = j1_pad(&e);
    flag(&mut e, &item, true);
    let opts = options(&e, TestPointForm::Pad, at(30.0, 30.0));
    place(&mut e, &opts);
    let opts = options(&e, TestPointForm::Via, at(50.0, 30.0));
    place(&mut e, &opts);
    let mut opts = options(&e, TestPointForm::Pad, at(70.0, 30.0));
    opts.side = LayerId::B_CU;
    place(&mut e, &opts);
    let path = dir.0.join("saved.kicad_pcb");
    e.save(Some(&path)).unwrap();

    let mut re = Engine::new();
    re.open(&path).unwrap();
    let b = re.board().unwrap();
    assert_eq!(b.footprint("J1").unwrap().pads[0].fab_property, FabProperty::TestPoint);
    let fp = b.footprint("TP1").unwrap();
    assert!(fp.attrs.board_only && fp.attrs.exclude_from_bom && fp.attrs.exclude_from_pos_files);
    assert_eq!(fp.value, "TestPoint");
    assert_eq!(fp.pads[0].fab_property, FabProperty::TestPoint);
    assert_eq!(b.net_name(fp.pads[0].net), "GND");
    let via = b.vias.iter().next().unwrap();
    assert!(via.padstack.protection.top.is_some_and(|s| s.open), "the mask opening is saved");
    assert_eq!(via.padstack.test_point, Some(TestPoint { kind: TestPointKind::Fabrication, layer: LayerId::F_CU }));
    let back = &b.footprint("TP2").unwrap().pads[0];
    assert_eq!((back.pos, back.size), (at(70.0, 30.0), (mm_f64(1.0), mm_f64(1.0))));
    assert_eq!(back.test_point().unwrap().layer, LayerId::B_CU);

    // Removing the flags from the opened file is saved too.
    let j1 = j1_pad(&re);
    let via = ItemRef::new(ItemKind::Via, via.uuid.clone());
    flag(&mut re, &j1, false);
    flag(&mut re, &via, false);
    re.save(Some(&path)).unwrap();
    let mut cleared = Engine::new();
    cleared.open(&path).unwrap();
    let b = cleared.board().unwrap();
    assert_eq!(b.footprint("J1").unwrap().pads[0].fab_property, FabProperty::None);
    assert_eq!(b.vias.iter().next().unwrap().padstack.test_point, None);

    // And so is flagging them again in an opened file.
    flag(&mut cleared, &j1, true);
    flag(&mut cleared, &via, true);
    cleared.save(Some(&path)).unwrap();
    let mut flagged = Engine::new();
    flagged.open(&path).unwrap();
    let b = flagged.board().unwrap();
    assert_eq!(b.footprint("J1").unwrap().pads[0].fab_property, FabProperty::TestPoint);
    assert_eq!(b.vias.iter().next().unwrap().padstack.test_point, Some(TestPoint { kind: TestPointKind::Fabrication, layer: LayerId::F_CU }));
}
