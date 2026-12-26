//! Acceptance tests for test point placement and flagging (T3.031, REQ_BRD_217, REQ_BRD_218).

use std::path::PathBuf;
use ticad_core::{new_uuid, Op};
use ticad_engine::mech::testpoint::{
    place_test_point, testpoint_set, TestPointKindArg, TestPointOptions,
};
use ticad_engine::Engine;
use ticad_model::board::{DrillInfo, NetId, Pad, PadKind, PadShape, UnusedLayers, Via};
use ticad_model::footprint::{Attrs, Field, Footprint, FootprintOverrides, Heights, MountType};
use ticad_model::layer::{LayerId, LayerSet};
use ticad_model::pad::{FabProperty, MaskPaste};
use ticad_model::padstack::Padstack;
use ticad_model::units::{Nm, Point};
use ticad_model::Item;

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "ticad_req_testpoints_{}_{}",
            std::process::id(),
            tag
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn new_engine(tag: &str, nets: &[&str]) -> (TempDir, PathBuf, Engine) {
    let dir = TempDir::new(tag);
    let path = dir.0.join("board.kicad_pcb");
    let mut net_lines = String::from("\t(net 0 \"\")\n");
    for (i, n) in nets.iter().enumerate() {
        net_lines.push_str(&format!("\t(net {} \"{n}\")\n", i + 1));
    }
    let pcb = format!(
        "(kicad_pcb (version 20260206) (generator \"ticad\")\n\t(layers\n\t\t(0 \"F.Cu\" signal)\n\t\t(31 \"B.Cu\" signal)\n\t\t(37 \"F.Mask\" user)\n\t\t(38 \"B.Mask\" user)\n\t)\n{net_lines})\n"
    );
    std::fs::write(&path, pcb).unwrap();
    let mut e = Engine::new();
    e.open(&path).unwrap();
    (dir, path, e)
}

fn make_pad(number: &str, pos: Point, net: NetId) -> Pad {
    Pad {
        number: number.to_owned(),
        kind: PadKind::Smd,
        shape: PadShape::Rect,
        pos,
        angle: 0.0,
        size: (1_000_000, 1_000_000),
        drill: None,
        layers: LayerSet::single(LayerId::F_CU).union(LayerSet::single(LayerId::F_MASK)),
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

fn add_footprint_with_pads(e: &mut Engine, reference: &str, pos: Point, pads: Vec<Pad>) {
    let fp = Footprint {
        lib_id: "Test:TwoPad".to_owned(),
        reference: reference.to_owned(),
        value: "10k".to_owned(),
        pos,
        angle: 0.0,
        layer: LayerId::F_CU,
        locked: false,
        pads,
        graphics: Vec::new(),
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
            Field::user("Reference", reference),
            Field::user("Value", "10k"),
        ],
        component_class: Vec::new(),
        heights: Heights::default(),
        embed_orientation: None,
        overrides: FootprintOverrides::default(),
        sheet_path: String::new(),
        symbol_path: String::new(),
        uuid: new_uuid(),
    };
    e.apply(vec![Op::Add(Item::Footprint(fp))]).unwrap();
}

// req: REQ_BRD_217
#[test]
fn req_brd_217_test_point_pad_and_via_on_net() {
    let (_dir, _path, mut e) = new_engine("217", &["SIG_A"]);
    let sig_net = e.board().unwrap().net("SIG_A").unwrap();

    let pad_pos = Point::mm(20.0, 30.0);
    let snap = e.snapshot().unwrap();
    let pad_res = place_test_point(
        &snap,
        &TestPointOptions {
            pos: pad_pos,
            kind: TestPointKindArg::Pad,
            net: Some(sig_net),
            layer: None,
            size: None,
        },
    )
    .unwrap();
    e.apply(pad_res.ops).unwrap();

    let via_pos = Point::mm(40.0, 30.0);
    let snap = e.snapshot().unwrap();
    let via_res = place_test_point(
        &snap,
        &TestPointOptions {
            pos: via_pos,
            kind: TestPointKindArg::Via,
            net: Some(sig_net),
            layer: None,
            size: None,
        },
    )
    .unwrap();
    e.apply(via_res.ops).unwrap();

    let b = e.board().unwrap();
    assert_eq!(b.footprints.len(), 1);
    let fp = &b.footprints[0];
    assert!(fp.is_board_only(), "test point pad footprint must be board_only");
    assert!(fp.attrs.exclude_from_bom, "test point pad footprint must be excluded from BOM");
    assert_eq!(fp.pads.len(), 1);
    let pad = &fp.pads[0];
    assert_eq!(pad.net, sig_net);
    assert_eq!(pad.pos, pad_pos);
    assert_eq!(pad.fab_property, FabProperty::TestPoint);
    assert!(pad.test_point().is_some());

    assert_eq!(b.vias.len(), 1);
    let via = &b.vias[0];
    assert_eq!(via.net, sig_net);
    assert_eq!(via.pos, via_pos);
    assert!(via.padstack.test_point.is_some());
}

// req: REQ_BRD_218
#[test]
fn req_brd_218_flag_existing_pad_as_test_point() {
    let (_dir, _path, mut e) = new_engine("218", &["NET1"]);
    let net1 = e.board().unwrap().net("NET1").unwrap();

    let p1 = make_pad("1", Point::mm(10.0, 10.0), net1);
    let p2 = make_pad("2", Point::mm(12.0, 10.0), net1);
    let p1_uuid = p1.uuid.clone();
    let p2_uuid = p2.uuid.clone();
    add_footprint_with_pads(&mut e, "R1", Point::mm(11.0, 10.0), vec![p1, p2]);

    let via = Via {
        pos: Point::mm(20.0, 20.0),
        size: 600_000 as Nm,
        drill: 300_000 as Nm,
        layers: (LayerId::F_CU, LayerId::B_CU),
        net: net1,
        locked: false,
        unused: UnusedLayers::default(),
        padstack: Padstack::default(),
        uuid: new_uuid(),
        drill_info: DrillInfo::default(),
    };
    let via_uuid = via.uuid.clone();
    e.apply(vec![Op::AddVia(via)]).unwrap();

    // Flag pad 1 as test point; pad 2 remains untouched.
    let snap = e.snapshot().unwrap();
    let ops = testpoint_set(&snap, &p1_uuid, true).unwrap();
    e.apply(ops).unwrap();

    {
        let b = e.board().unwrap();
        let fp = b.footprints.iter().find(|f| f.reference == "R1").unwrap();
        let pad1 = fp.pads.iter().find(|p| p.uuid == p1_uuid).unwrap();
        let pad2 = fp.pads.iter().find(|p| p.uuid == p2_uuid).unwrap();
        assert_eq!(pad1.fab_property, FabProperty::TestPoint);
        assert!(pad1.test_point().is_some());
        assert_eq!(pad2.fab_property, FabProperty::None);
        assert!(pad2.test_point().is_none());
    }

    // Clear test-point flag on pad 1.
    let snap = e.snapshot().unwrap();
    let ops = testpoint_set(&snap, &p1_uuid, false).unwrap();
    e.apply(ops).unwrap();
    {
        let b = e.board().unwrap();
        let fp = b.footprints.iter().find(|f| f.reference == "R1").unwrap();
        let pad1 = fp.pads.iter().find(|p| p.uuid == p1_uuid).unwrap();
        assert_eq!(pad1.fab_property, FabProperty::None);
        assert!(pad1.test_point().is_none());
    }

    // Flag and clear existing via as test point.
    let snap = e.snapshot().unwrap();
    let ops = testpoint_set(&snap, &via_uuid, true).unwrap();
    e.apply(ops).unwrap();
    assert!(e.board().unwrap().vias[0].padstack.test_point.is_some());

    let snap = e.snapshot().unwrap();
    let ops = testpoint_set(&snap, &via_uuid, false).unwrap();
    e.apply(ops).unwrap();
    assert!(e.board().unwrap().vias[0].padstack.test_point.is_none());
}

#[test]
fn test_point_flag_round_trips_in_file() {
    let (_dir, path, mut e) = new_engine("roundtrip", &["VCC"]);
    let net1 = e.board().unwrap().net("VCC").unwrap();

    let p1 = make_pad("1", Point::mm(10.0, 10.0), net1);
    let p1_uuid = p1.uuid.clone();
    add_footprint_with_pads(&mut e, "U1", Point::mm(10.0, 10.0), vec![p1]);

    // Flag existing pad.
    let snap = e.snapshot().unwrap();
    let ops = testpoint_set(&snap, &p1_uuid, true).unwrap();
    e.apply(ops).unwrap();

    // Place a test point pad and a test point via.
    let snap = e.snapshot().unwrap();
    let pad_res = place_test_point(
        &snap,
        &TestPointOptions {
            pos: Point::mm(25.0, 15.0),
            kind: TestPointKindArg::Pad,
            net: Some(net1),
            layer: None,
            size: None,
        },
    )
    .unwrap();
    e.apply(pad_res.ops).unwrap();

    let snap = e.snapshot().unwrap();
    let via_res = place_test_point(
        &snap,
        &TestPointOptions {
            pos: Point::mm(35.0, 15.0),
            kind: TestPointKindArg::Via,
            net: Some(net1),
            layer: None,
            size: None,
        },
    )
    .unwrap();
    e.apply(via_res.ops).unwrap();

    // Save and reload in a fresh Engine.
    e.save(Some(&path)).unwrap();
    let mut e2 = Engine::new();
    e2.open(&path).unwrap();

    let b2 = e2.board().unwrap();
    let u1 = b2.footprints.iter().find(|f| f.reference == "U1").unwrap();
    let u1_p1 = u1.pads.iter().find(|p| p.uuid == p1_uuid).unwrap();
    assert_eq!(u1_p1.fab_property, FabProperty::TestPoint);
    assert!(u1_p1.test_point().is_some());

    let tp_fp = b2
        .footprints
        .iter()
        .find(|f| f.reference != "U1")
        .expect("placed test point footprint should round-trip");
    assert!(tp_fp.is_board_only());
    assert_eq!(tp_fp.pads.len(), 1);
    assert_eq!(tp_fp.pads[0].fab_property, FabProperty::TestPoint);
    assert!(tp_fp.pads[0].test_point().is_some());
    assert_eq!(b2.net_name(tp_fp.pads[0].net), "VCC");

    assert_eq!(b2.vias.len(), 1);
    assert!(b2.vias[0].padstack.test_point.is_some());
    assert_eq!(b2.net_name(b2.vias[0].net), "VCC");
}
