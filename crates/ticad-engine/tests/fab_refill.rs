//! T2.533: Refill out-of-date zones before fabrication output (`fab.export`).
//! Each test writes only into a fresh directory under the system temp dir and removes it on drop.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use ticad_core::Op;
use ticad_engine::structure::ZoneSettings;
use ticad_engine::{Engine, Outline};
use ticad_model::layer::{LayerId, LayerSet};
use ticad_model::units::Point;
use ticad_model::{NetId, Track, TrackGeom};

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> TempDir {
        static N: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "ticad_fab_refill_{}_{}_{}",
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

fn new_rect_board(tag: &str, w: f64, h: f64) -> (TempDir, Engine) {
    let dir = TempDir::new(tag);
    let path = dir.0.join("board.kicad_pcb");
    let mut e = Engine::new();
    e.new_board(
        &path,
        2,
        &[],
        Some(Outline::Rect { x0: 0.0, y0: 0.0, x1: w, y1: h, r: 0.0 }),
    )
    .unwrap();
    (dir, e)
}

fn add_copper_zone(e: &mut Engine, name: &str, net: &str, w: f64, h: f64, layers: LayerSet) -> String {
    if !net.is_empty() {
        let tmp = ticad_core::new_uuid();
        e.apply(vec![
            Op::AddTrack(Track {
                geom: TrackGeom::Segment { a: Point::mm(0.0, 0.0), b: Point::mm(1.0, 0.0) },
                width: 200_000,
                layer: LayerId::F_CU,
                net: NetId::NONE,
                locked: false,
                uuid: tmp.clone(),
            }),
            Op::SetNet { uuid: tmp.clone(), net: net.into() },
            Op::RemoveTrack { uuid: tmp },
        ])
        .unwrap();
    }
    let layer_names: Vec<String> = layers.iter().map(|l| l.name().to_string()).collect();
    let settings = ZoneSettings {
        name: Some(name.into()),
        clearance: Some(0.25),
        min_width: Some(0.25),
        thermal_gap: Some(0.5),
        thermal_bridge: Some(0.5),
        connect: Some("solid".into()),
        islands: Some("keep".into()),
        ..Default::default()
    };
    let shape = Some(Outline::Rect { x0: 2.0, y0: 2.0, x1: w - 2.0, y1: h - 2.0, r: 0.0 });
    e.add_zone(Some(net), &layer_names, shape, &settings).unwrap();
    let uuid = e.board().unwrap().zones.iter().last().unwrap().uuid.clone();
    e.apply(vec![Op::SetZoneFills { uuid: uuid.clone(), fills: Default::default() }]).unwrap();
    uuid
}

fn add_vcc_track(e: &mut Engine, a: Point, b: Point) {
    let uuid = ticad_core::new_uuid();
    let t = Track {
        geom: TrackGeom::Segment { a, b },
        width: 400_000,
        layer: LayerId::F_CU,
        net: NetId::NONE,
        locked: false,
        uuid: uuid.clone(),
    };
    e.apply(vec![
        Op::AddTrack(t),
        Op::SetNet { uuid, net: "VCC".into() },
    ])
    .unwrap();
}

fn read_fcu_gerber(dir: &Path) -> String {
    let entry = std::fs::read_dir(dir)
        .unwrap()
        .filter_map(|r| r.ok())
        .find(|ent| ent.file_name().to_string_lossy().contains("F_Cu"))
        .expect("F_Cu Gerber must exist");
    std::fs::read_to_string(entry.path()).unwrap()
}

// req: REQ_OUT_015
#[test]
fn req_out_015_out_of_date_zone_refilled_before_outputs_are_generated() {
    let (dir, mut e) = new_rect_board("req_out_015", 40.0, 30.0);
    let z_uuid = add_copper_zone(&mut e, "GND_POUR", "GND", 40.0, 30.0, LayerSet::single(LayerId::F_CU));
    e.fill_zones().unwrap();
    assert!(e.stale_zones().unwrap().is_empty());

    let before_fills = e.board().unwrap().zones.iter().find(|z| z.uuid == z_uuid).unwrap().fills.clone();
    assert!(!before_fills.is_empty(), "zone should be filled initially");

    // Add a VCC track across the middle of the GND zone, making the zone out of date.
    add_vcc_track(&mut e, Point::mm(10.0, 15.0), Point::mm(30.0, 15.0));
    assert!(
        e.stale_zones().unwrap().contains(&z_uuid),
        "zone must be out of date after adding track inside it"
    );

    // Export with default refill=true: fab.export must refill the out-of-date zone inside the
    // job and generate the copper Gerber from the refilled snapshot, without mutating the live
    // board (preserving MCP compat).
    let fab_auto = dir.0.join("fab_auto");
    let reply = e.fab_export(&fab_auto).unwrap();
    assert!(!reply.contains("out of date"), "unexpected stale warning on refill=true: {reply}");
    assert!(
        e.stale_zones().unwrap().contains(&z_uuid),
        "fab_export must leave the live board untouched (MCP compat)"
    );

    let after_fills = e.board().unwrap().zones.iter().find(|z| z.uuid == z_uuid).unwrap().fills.clone();
    assert_eq!(before_fills, after_fills, "live board zone fill must remain unchanged");

    // Refill the live board explicitly and export again: the copper file from fab_auto must be
    // byte-identical to a clean export on the refilled board.
    e.fill_zones().unwrap();
    let fab_clean = dir.0.join("fab_clean");
    e.fab_export(&fab_clean).unwrap();
    assert_eq!(
        read_fcu_gerber(&fab_auto),
        read_fcu_gerber(&fab_clean),
        "copper Gerber must reflect the refilled zone from a single consistent snapshot"
    );
}

#[test]
fn refill_no_warns_and_leaves_fill() {
    let (dir, mut e) = new_rect_board("refill_no", 40.0, 30.0);
    let z_uuid = add_copper_zone(&mut e, "GND_POUR", "GND", 40.0, 30.0, LayerSet::single(LayerId::F_CU));
    e.fill_zones().unwrap();
    let before_fills = e.board().unwrap().zones.iter().find(|z| z.uuid == z_uuid).unwrap().fills.clone();

    // Add a VCC track across the zone, making it out of date.
    add_vcc_track(&mut e, Point::mm(10.0, 15.0), Point::mm(30.0, 15.0));
    assert!(e.stale_zones().unwrap().contains(&z_uuid));

    // Export with refill=false: must generate as is, leave the fill unchanged, and warn.
    let fab_no = dir.0.join("fab_no");
    let reply = e.fab_export_with(&fab_no, false).unwrap();
    assert!(reply.contains("warning:"), "expected warning in reply: {reply}");
    assert!(reply.contains("out of date"), "expected out-of-date warning: {reply}");
    assert!(reply.contains("GND_POUR"), "expected zone name in warning: {reply}");

    let current_fills = e.board().unwrap().zones.iter().find(|z| z.uuid == z_uuid).unwrap().fills.clone();
    assert_eq!(before_fills, current_fills, "refill=no must leave the zone fill unchanged");
    assert!(
        e.stale_zones().unwrap().contains(&z_uuid),
        "refill=no must leave the zone marked out of date"
    );

    // Compare against a refilled export to verify the exported copper file kept the old fill.
    let fab_refilled = dir.0.join("fab_refilled");
    e.fab_export_with(&fab_refilled, true).unwrap();
    assert_ne!(
        read_fcu_gerber(&fab_no),
        read_fcu_gerber(&fab_refilled),
        "refill=no copper Gerber must differ from refilled copper Gerber"
    );
}

#[test]
fn unfilled_zones_reported_not_filled() {
    let (dir, mut e) = new_rect_board("unfilled", 40.0, 30.0);
    let z_uuid = add_copper_zone(&mut e, "UNFILLED_POUR", "GND", 40.0, 30.0, LayerSet::single(LayerId::F_CU));

    // With refill=false on a never-filled zone, it must be reported as not filled and left empty.
    let fab_no = dir.0.join("fab_no");
    let reply = e.fab_export_with(&fab_no, false).unwrap();
    assert!(reply.contains("not filled"), "expected not-filled report in reply: {reply}");
    assert!(reply.contains("UNFILLED_POUR"), "expected unfilled zone name in reply: {reply}");
    assert!(
        e.board().unwrap().zones.iter().find(|z| z.uuid == z_uuid).unwrap().fills.is_empty(),
        "zone must remain unfilled when refill=no"
    );

    // Save and reopen the board with the unfilled zone: on a fresh open `out_of_date` is empty,
    // so even with default refill=true the unfilled zone is not auto-filled and is reported not filled.
    let pcb_path = dir.0.join("board.kicad_pcb");
    e.save(Some(&pcb_path)).unwrap();
    let mut e2 = Engine::new();
    e2.open(&pcb_path).unwrap();
    let fab_open = dir.0.join("fab_open");
    let reply2 = e2.fab_export(&fab_open).unwrap();
    assert!(reply2.contains("not filled"), "expected not-filled report on reopened unfilled zone: {reply2}");
    assert!(reply2.contains("UNFILLED_POUR"), "expected unfilled zone name on reopened board: {reply2}");
}
