//! Acceptance and unit tests for `ticad_engine::duplicate` (T2.436, REQ_BRD_111).
//! Each test writes only into a fresh directory under the system temp dir and removes it on drop.

use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use ticad_core::{new_uuid, Op};
use ticad_engine::{duplicate, Engine, Outline};
use ticad_model::board::{
    DrillInfo, NetId, Pad, PadKind, PadShape, Track, TrackGeom, UnusedLayers, Via,
};
use ticad_model::footprint::{Attrs, Footprint, FootprintOverrides, Heights, MountType};
use ticad_model::layer::{LayerId, LayerSet};
use ticad_model::pad::{FabProperty, MaskPaste};
use ticad_model::padstack::Padstack;
use ticad_model::units::{mm_f64, Point};
use ticad_model::Item;

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> TempDir {
        static N: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "ticad_duplicate_{}_{}_{}",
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

fn new_board(tag: &str) -> (TempDir, PathBuf, Engine) {
    let dir = TempDir::new(tag);
    let path = dir.0.join("board.kicad_pcb");
    let mut e = Engine::new();
    e.new_board(
        &path,
        2,
        &[],
        Some(Outline::Rect { x0: 0.0, y0: 0.0, x1: 100.0, y1: 100.0, r: 0.0 }),
    )
    .unwrap();
    (dir, path, e)
}

fn make_resistor(reference: &str, x_mm: f64, y_mm: f64) -> Footprint {
    let pos = Point::new(mm_f64(x_mm), mm_f64(y_mm));
    let pad = |num: &str, dx_mm: f64| Pad {
        number: num.into(),
        kind: PadKind::Smd,
        pos: Point::new(pos.x + mm_f64(dx_mm), pos.y),
        angle: 0.0,
        size: (mm_f64(1.0), mm_f64(1.2)),
        shape: PadShape::Rect,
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
        uuid: new_uuid(),
    };
    Footprint {
        lib_id: "Resistor_SMD:R_0805".into(),
        reference: reference.into(),
        value: "10k".into(),
        pos,
        angle: 0.0,
        layer: LayerId::F_CU,
        locked: false,
        pads: vec![pad("1", -1.0), pad("2", 1.0)],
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
        fields: Vec::new(),
        component_class: Vec::new(),
        heights: Heights::default(),
        embed_orientation: None,
        overrides: FootprintOverrides::default(),
        sheet_path: String::new(),
        symbol_path: String::new(),
        uuid: new_uuid(),
    }
}

fn add_track(e: &mut Engine, net: &str, x0: f64, y0: f64, x1: f64, y1: f64) -> String {
    let net_id = e.board().unwrap().net(net).unwrap();
    let uuid = new_uuid();
    let tr = Track {
        geom: TrackGeom::Segment {
            a: Point::new(mm_f64(x0), mm_f64(y0)),
            b: Point::new(mm_f64(x1), mm_f64(y1)),
        },
        width: mm_f64(0.25),
        layer: LayerId::F_CU,
        net: net_id,
        locked: false,
        uuid: uuid.clone(),
    };
    e.apply(vec![Op::Add(Item::Track(tr))]).unwrap();
    uuid
}

fn add_via(e: &mut Engine, net: &str, x: f64, y: f64) -> String {
    let net_id = e.board().unwrap().net(net).unwrap();
    let uuid = new_uuid();
    let via = Via {
        pos: Point::new(mm_f64(x), mm_f64(y)),
        size: mm_f64(0.6),
        drill: mm_f64(0.3),
        layers: (LayerId::F_CU, LayerId::B_CU),
        net: net_id,
        locked: false,
        unused: UnusedLayers::default(),
        padstack: Padstack::default(),
        uuid: uuid.clone(),
        drill_info: DrillInfo::default(),
    };
    e.apply(vec![Op::Add(Item::Via(via))]).unwrap();
    uuid
}

// req: REQ_BRD_111
#[test]
fn req_brd_111_duplicate_increments_reference_designators() {
    let (_dir, _path, mut e) = new_board("increment");
    let r1 = make_resistor("R1", 10.0, 10.0);
    let r2 = make_resistor("R2", 20.0, 10.0);
    let r1_uuid = r1.uuid.clone();
    let r2_uuid = r2.uuid.clone();
    e.apply(vec![
        Op::Add(Item::Footprint(r1)),
        Op::Add(Item::Footprint(r2)),
        Op::SetPadNet { reference: "R1".into(), pad: "1".into(), net: "VCC".into() },
        Op::SetPadNet { reference: "R2".into(), pad: "2".into(), net: "GND".into() },
    ])
    .unwrap();
    let tr_uuid = add_track(&mut e, "VCC", 10.0, 10.0, 15.0, 10.0);
    let via_uuid = add_via(&mut e, "VCC", 15.0, 10.0);

    // Case 1: R1 and R2 give R3 and R4, with offset (5, 10) mm;
    // copied tracks and vias keep their nets, copied footprint pads have none.
    let delta = Point::new(mm_f64(5.0), mm_f64(10.0));
    let snap = e.snapshot().unwrap();
    let ops = duplicate::duplicate(
        &snap,
        &[r2_uuid.clone(), r1_uuid.clone(), tr_uuid.clone(), via_uuid.clone()],
        delta,
    )
    .unwrap();
    e.apply(ops).unwrap();

    let b = e.board().unwrap();
    let mut refs: Vec<&str> = b.footprints.iter().map(|f| f.reference.as_str()).collect();
    refs.sort();
    assert_eq!(refs, vec!["R1", "R2", "R3", "R4"]);

    let r3 = b.footprint("R3").expect("R3 created");
    let r4 = b.footprint("R4").expect("R4 created");
    assert_eq!(r3.pos, Point::new(mm_f64(15.0), mm_f64(20.0)));
    assert_eq!(r4.pos, Point::new(mm_f64(25.0), mm_f64(20.0)));
    assert_ne!(r3.uuid, r1_uuid);
    assert_ne!(r4.uuid, r2_uuid);
    assert!(r3.pads.iter().all(|p| p.net.is_none()), "copied footprint pads must have no net");
    assert!(r4.pads.iter().all(|p| p.net.is_none()), "copied footprint pads must have no net");

    assert_eq!(b.tracks.len(), 2);
    let copied_tr = b.tracks.iter().find(|t| t.uuid != tr_uuid).unwrap();
    assert_eq!(b.net_name(copied_tr.net), "VCC");
    assert_eq!(
        copied_tr.geom,
        TrackGeom::Segment {
            a: Point::new(mm_f64(15.0), mm_f64(20.0)),
            b: Point::new(mm_f64(20.0), mm_f64(20.0)),
        }
    );

    assert_eq!(b.vias.len(), 2);
    let copied_via = b.vias.iter().find(|v| v.uuid != via_uuid).unwrap();
    assert_eq!(b.net_name(copied_via.net), "VCC");
    assert_eq!(copied_via.pos, Point::new(mm_f64(20.0), mm_f64(20.0)));

    // Case 2: R3 and R4 are now taken; duplicating R1 and R2 again skips R3 and R4 -> R5 and R6.
    let snap2 = e.snapshot().unwrap();
    let ops2 = duplicate::duplicate(&snap2, &[r1_uuid, r2_uuid], Point::ZERO).unwrap();
    e.apply(ops2).unwrap();

    let b2 = e.board().unwrap();
    let mut refs2: Vec<&str> = b2.footprints.iter().map(|f| f.reference.as_str()).collect();
    refs2.sort();
    assert_eq!(refs2, vec!["R1", "R2", "R3", "R4", "R5", "R6"]);
}

#[test]
fn duplicate_is_one_undo_step() {
    let (_dir, path, mut e) = new_board("undo");
    let r1 = make_resistor("R1", 10.0, 10.0);
    let r2 = make_resistor("R2", 20.0, 10.0);
    let r1_uuid = r1.uuid.clone();
    let r2_uuid = r2.uuid.clone();
    e.apply(vec![
        Op::Add(Item::Footprint(r1)),
        Op::Add(Item::Footprint(r2)),
        Op::SetPadNet { reference: "R1".into(), pad: "1".into(), net: "VCC".into() },
    ])
    .unwrap();
    let tr_uuid = add_track(&mut e, "VCC", 10.0, 10.0, 15.0, 10.0);
    e.save(None).unwrap();
    let before = std::fs::read(&path).unwrap();

    let snap = e.snapshot().unwrap();
    let ops = duplicate::duplicate(
        &snap,
        &[r1_uuid, r2_uuid, tr_uuid],
        Point::new(mm_f64(5.0), mm_f64(5.0)),
    )
    .unwrap();
    e.apply(ops).unwrap();

    assert_eq!(e.board().unwrap().footprints.len(), 4);
    assert_eq!(e.board().unwrap().tracks.len(), 2);

    e.undo().unwrap();
    e.save(None).unwrap();
    let after_undo = std::fs::read(&path).unwrap();
    assert_eq!(before, after_undo);
    assert_eq!(e.board().unwrap().footprints.len(), 2);
    assert_eq!(e.board().unwrap().tracks.len(), 1);
}
