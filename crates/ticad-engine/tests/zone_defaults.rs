//! T2.464: board default zone properties (REQ_BRD_079) and zone names in rules (REQ_RTE_130).
//! Each test writes only into a fresh directory under the system temp dir and removes it on drop.

use std::path::PathBuf;
use ticad_core::Op;
use ticad_engine::structure::ZoneSettings;
use ticad_engine::{Engine, Outline};
use ticad_model::board::{Graphic, GraphicGeom, NetId, Shape, Track, TrackGeom, ZoneConnection};
use ticad_model::defaults::{ZoneDefaults, ZoneFillMode, ZoneFillStyle};
use ticad_model::item::Item;
use ticad_model::units::Point;
use ticad_model::{LayerId, Value};

const BOARD: &str = r#"(kicad_pcb (version 20240108) (generator "pcbnew")
  (general (thickness 1.6))
  (paper "A4")
  (layers (0 "F.Cu" signal) (2 "B.Cu" signal) (17 "Dwgs.User" user) (25 "Edge.Cuts" user))
  (setup (pad_to_mask_clearance 0))
  (net 0 "")
  (net 1 "GND")
  (net 2 "VCC")
  (gr_rect (start 0 0) (end 40 40) (stroke (width 0.1) (type default)) (fill none) (layer "Edge.Cuts") (uuid "edge-0001"))
)
"#;

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> TempDir {
        let dir = std::env::temp_dir().join(format!("ticad_zone_defaults_{}_{tag}", std::process::id()));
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

fn open_board(tag: &str) -> (TempDir, PathBuf, Engine) {
    let dir = TempDir::new(tag);
    let path = dir.0.join("board.kicad_pcb");
    std::fs::write(&path, BOARD).unwrap();
    let mut e = Engine::new();
    e.open(&path).unwrap();
    (dir, path, e)
}

// req: REQ_BRD_079
#[test]
fn req_brd_079_new_zone_takes_default_clearance_width_thermal_fill_mode_and_hatch() {
    let (_dir, _path, mut e) = open_board("apply_defaults");

    e.setup_set("defaults.zone.clearance", "0.35mm").unwrap();
    e.setup_set("defaults.zone.min_width", "0.3mm").unwrap();
    e.setup_set("defaults.zone.pad_connection", "thru_hole_only").unwrap();
    e.setup_set("defaults.zone.thermal_gap", "0.45mm").unwrap();
    e.setup_set("defaults.zone.thermal_bridge_width", "0.4mm").unwrap();
    e.setup_set("defaults.zone.fill_mode", "hatch").unwrap();
    e.setup_set("defaults.zone.hatch_width", "0.25mm").unwrap();
    e.setup_set("defaults.zone.hatch_gap", "0.6mm").unwrap();
    e.setup_set("defaults.zone.hatch_orientation", "45").unwrap();
    e.setup_set("defaults.zone.hatch_offset", "0.1mm 0.2mm").unwrap();

    // Verify setup.get reads back the configured defaults.
    assert_eq!(e.setup_get("defaults.zone.clearance").unwrap(), "0.35");
    assert_eq!(e.setup_get("defaults.zone.min_width").unwrap(), "0.3");
    assert_eq!(e.setup_get("defaults.zone.pad_connection").unwrap(), "thru_hole_only");
    assert_eq!(e.setup_get("defaults.zone.thermal_gap").unwrap(), "0.45");
    assert_eq!(e.setup_get("defaults.zone.thermal_bridge_width").unwrap(), "0.4");
    assert_eq!(e.setup_get("defaults.zone.fill_mode").unwrap(), "hatch");
    assert_eq!(e.setup_get("defaults.zone.hatch_width").unwrap(), "0.25");
    assert_eq!(e.setup_get("defaults.zone.hatch_gap").unwrap(), "0.6");
    assert_eq!(e.setup_get("defaults.zone.hatch_orientation").unwrap(), "45");
    assert_eq!(e.setup_get("defaults.zone.hatch_offset").unwrap(), "0.1 0.2");

    // 1. Zone created via add_zone.
    let rect = Outline::Rect { x0: 2.0, y0: 2.0, x1: 15.0, y1: 15.0, r: 0.0 };
    e.add_zone(Some("GND"), &["F.Cu".into()], Some(rect), &ZoneSettings::default()).unwrap();

    let b = e.board().unwrap();
    assert_eq!(b.zones.len(), 1);
    let z1 = &b.zones[0];
    assert_eq!(z1.clearance, 350_000);
    assert_eq!(z1.min_thickness, 300_000);
    assert_eq!(z1.pad_connection, ZoneConnection::ThtThermal);
    assert_eq!(z1.thermal_gap, 450_000);
    assert_eq!(z1.thermal_bridge_width, 400_000);
    let expected_style = ZoneFillStyle {
        fill_mode: ZoneFillMode::Hatch,
        hatch_width: 250_000,
        hatch_gap: 600_000,
        hatch_orientation: 45_000_000,
        hatch_offset: (100_000, 200_000),
    };
    assert_eq!(b.zone_fill_styles.get(&z1.uuid), Some(&expected_style));

    // 2. Zone created via convert_to_zone.
    let gfx_uuid = "gr-rect-zone-0001".to_owned();
    let g = Graphic {
        geom: GraphicGeom::Simple(Shape::Rect {
            a: Point::mm(20.0, 2.0),
            b: Point::mm(35.0, 15.0),
        }),
        layer: LayerId::DWGS_USER,
        width: 100_000,
        filled: false,
        net: NetId::NONE,
        uuid: gfx_uuid.clone(),
    };
    e.apply(vec![Op::Add(Item::Graphic(g))]).unwrap();
    e.convert_to_zone(&[gfx_uuid], "GND", &["F.Cu".into()], false).unwrap();

    let b = e.board().unwrap();
    assert_eq!(b.zones.len(), 2);
    let z2 = &b.zones[1];
    assert_eq!(z2.clearance, 350_000);
    assert_eq!(z2.min_thickness, 300_000);
    assert_eq!(z2.pad_connection, ZoneConnection::ThtThermal);
    assert_eq!(z2.thermal_gap, 450_000);
    assert_eq!(z2.thermal_bridge_width, 400_000);
    assert_eq!(b.zone_fill_styles.get(&z2.uuid), Some(&expected_style));
}

// req: REQ_RTE_130
#[test]
fn req_rte_130_rule_scoped_by_zone_name_changes_clearance_inside_that_zone() {
    let (_dir, _path, mut e) = open_board("zone_name_rule");

    // Add a copper zone on F.Cu without a name, then name it 'hv_zone' via set_zone.
    let zone_rect = Outline::Rect { x0: 5.0, y0: 5.0, x1: 20.0, y1: 20.0, r: 0.0 };
    e.add_zone(Some("GND"), &["F.Cu".into()], Some(zone_rect), &ZoneSettings::default()).unwrap();
    let uuid = e.board().unwrap().zones[0].uuid.clone();
    e.set_zone(&uuid[..8], &ZoneSettings { name: Some("hv_zone".into()), ..Default::default() }).unwrap();
    assert_eq!(e.board().unwrap().zones[0].name, "hv_zone");

    // Pair 1 inside hv_zone: (10,10)-(15,10) on GND and (10,10.45)-(15,10.45) on VCC -> 0.25mm edge gap.
    // Pair 2 outside hv_zone: (25,25)-(30,25) on GND and (25,25.45)-(30,25.45) on VCC -> 0.25mm edge gap.
    let gnd = e.board().unwrap().net("GND").unwrap();
    let vcc = e.board().unwrap().net("VCC").unwrap();
    let mk_track = |net: NetId, y: f64, x0: f64, x1: f64, uuid: &str| {
        Op::Add(Item::Track(Track {
            geom: TrackGeom::Segment { a: Point::mm(x0, y), b: Point::mm(x1, y) },
            width: 200_000,
            layer: LayerId::F_CU,
            net,
            uuid: uuid.into(),
            locked: false,
        }))
    };
    e.apply(vec![
        mk_track(gnd, 10.0, 10.0, 15.0, "trk-in-1"),
        mk_track(vcc, 10.45, 10.0, 15.0, "trk-in-2"),
        mk_track(gnd, 25.0, 25.0, 30.0, "trk-out-1"),
        mk_track(vcc, 25.45, 25.0, 30.0, "trk-out-2"),
    ])
    .unwrap();

    // Control: without the custom rule, both pairs satisfy the 0.2mm board clearance (0 clearance violations).
    let baseline = e.drc(None, 20).unwrap();
    assert!(
        !baseline.contains("clearance"),
        "expected 0 clearance violations before adding hv_zone rule, got:\n{baseline}"
    );

    // Point the custom rule directly at the copper zone's name ('hv_zone').
    let dru = "(version 1)\n(rule hv_clearance\n  (constraint clearance (min 0.5mm))\n  (condition \"A.insideArea('hv_zone')\"))\n";
    e.apply(vec![Op::SetSetting { path: "rules.custom_text".into(), value: Value::Str(dru.into()) }]).unwrap();

    let report = e.drc(None, 20).unwrap();
    assert!(
        report.contains("\"clearance\": 1"),
        "expected exactly 1 clearance violation inside hv_zone, got:\n{report}"
    );
    assert!(
        report.contains("10,10->15,10") && report.contains("need 0.5 have 0.25"),
        "expected the violation on the inside pair, got:\n{report}"
    );
}

#[test]
fn defaults_do_not_change_existing_zones() {
    let (_dir, _path, mut e) = open_board("existing_unchanged");

    let r1 = Outline::Rect { x0: 2.0, y0: 2.0, x1: 10.0, y1: 10.0, r: 0.0 };
    e.add_zone(Some("GND"), &["F.Cu".into()], Some(r1), &ZoneSettings::default()).unwrap();

    let z1_before = e.board().unwrap().zones[0].clone();
    let style1_before = e.board().unwrap().zone_fill_styles.get(&z1_before.uuid).cloned();

    e.setup_set("defaults.zone.clearance", "0.6mm").unwrap();
    e.setup_set("defaults.zone.min_width", "0.4mm").unwrap();
    e.setup_set("defaults.zone.pad_connection", "solid").unwrap();
    e.setup_set("defaults.zone.thermal_gap", "0.7mm").unwrap();
    e.setup_set("defaults.zone.thermal_bridge_width", "0.8mm").unwrap();
    e.setup_set("defaults.zone.fill_mode", "hatch").unwrap();
    e.setup_set("defaults.zone.hatch_width", "0.3mm").unwrap();
    e.setup_set("defaults.zone.hatch_gap", "0.9mm").unwrap();

    let b = e.board().unwrap();
    assert_eq!(b.zones[0].clearance, z1_before.clearance);
    assert_eq!(b.zones[0].min_thickness, z1_before.min_thickness);
    assert_eq!(b.zones[0].pad_connection, z1_before.pad_connection);
    assert_eq!(b.zones[0].thermal_gap, z1_before.thermal_gap);
    assert_eq!(b.zones[0].thermal_bridge_width, z1_before.thermal_bridge_width);
    assert_eq!(b.zone_fill_styles.get(&z1_before.uuid).cloned(), style1_before);

    let r2 = Outline::Rect { x0: 15.0, y0: 15.0, x1: 25.0, y1: 25.0, r: 0.0 };
    e.add_zone(Some("GND"), &["F.Cu".into()], Some(r2), &ZoneSettings::default()).unwrap();
    let b = e.board().unwrap();
    assert_eq!(b.zones[1].clearance, 600_000);
    assert_eq!(b.zones[1].min_thickness, 400_000);
    assert_eq!(b.zones[1].pad_connection, ZoneConnection::Full);
}

#[test]
fn duplicate_zone_names_are_allowed_and_reported() {
    let (_dir, _path, mut e) = open_board("duplicate_names");

    let r1 = Outline::Rect { x0: 2.0, y0: 2.0, x1: 10.0, y1: 10.0, r: 0.0 };
    let msg1 = e
        .add_zone(
            Some("GND"),
            &["F.Cu".into()],
            Some(r1),
            &ZoneSettings { name: Some("POUR_A".into()), ..Default::default() },
        )
        .unwrap();
    assert!(!msg1.to_lowercase().contains("duplicate"), "first zone should not warn: {msg1}");

    let r2 = Outline::Rect { x0: 15.0, y0: 15.0, x1: 25.0, y1: 25.0, r: 0.0 };
    let msg2 = e
        .add_zone(
            Some("VCC"),
            &["B.Cu".into()],
            Some(r2),
            &ZoneSettings { name: Some("POUR_A".into()), ..Default::default() },
        )
        .unwrap();
    assert!(
        msg2.to_lowercase().contains("duplicate") || msg2.to_lowercase().contains("already"),
        "duplicate zone name should be reported on add: {msg2}"
    );
    assert_eq!(e.board().unwrap().zones.iter().filter(|z| z.name == "POUR_A").count(), 2);

    let r3 = Outline::Rect { x0: 26.0, y0: 26.0, x1: 35.0, y1: 35.0, r: 0.0 };
    e.add_zone(
        Some("GND"),
        &["F.Cu".into()],
        Some(r3),
        &ZoneSettings { name: Some("POUR_B".into()), ..Default::default() },
    )
    .unwrap();
    let msg3 = e
        .set_zone("POUR_B", &ZoneSettings { name: Some("POUR_A".into()), ..Default::default() })
        .unwrap();
    assert!(
        msg3.to_lowercase().contains("duplicate") || msg3.to_lowercase().contains("already"),
        "duplicate zone name should be reported on rename: {msg3}"
    );
    assert_eq!(e.board().unwrap().zones.iter().filter(|z| z.name == "POUR_A").count(), 3);
}

#[test]
fn zone_defaults_persist_across_save_and_reload() {
    let (_dir, path, mut e) = open_board("persist");

    e.setup_set("defaults.zone.clearance", "0.42mm").unwrap();
    e.setup_set("defaults.zone.min_width", "0.33mm").unwrap();
    e.setup_set("defaults.zone.pad_connection", "solid").unwrap();
    e.setup_set("defaults.zone.thermal_gap", "0.55mm").unwrap();
    e.setup_set("defaults.zone.thermal_bridge_width", "0.44mm").unwrap();
    e.setup_set("defaults.zone.fill_mode", "hatch").unwrap();
    e.setup_set("defaults.zone.hatch_width", "0.22mm").unwrap();
    e.setup_set("defaults.zone.hatch_gap", "0.77mm").unwrap();
    e.setup_set("defaults.zone.hatch_orientation", "30").unwrap();
    e.setup_set("defaults.zone.hatch_offset", "0.15mm 0.25mm").unwrap();

    let rect = Outline::Rect { x0: 2.0, y0: 2.0, x1: 15.0, y1: 15.0, r: 0.0 };
    e.add_zone(Some("GND"), &["F.Cu".into()], Some(rect), &ZoneSettings::default()).unwrap();

    let expected_defaults = e.board().unwrap().zone_defaults;
    let expected_styles = e.board().unwrap().zone_fill_styles.clone();
    e.save(None).unwrap();

    let saved = std::fs::read_to_string(&path).unwrap();
    assert!(saved.contains("(mode hatch)"), "saved zone should have KiCad-native (mode hatch):\n{saved}");
    assert!(saved.contains("(hatch_thickness 0.22)"), "saved zone should have (hatch_thickness 0.22):\n{saved}");
    assert!(saved.contains("(hatch_gap 0.77)"), "saved zone should have (hatch_gap 0.77):\n{saved}");
    assert!(saved.contains("(hatch_orientation 30)"), "saved zone should have (hatch_orientation 30):\n{saved}");

    let mut e2 = Engine::new();
    e2.open(&path).unwrap();
    assert_eq!(e2.board().unwrap().zone_defaults, expected_defaults);
    assert_eq!(e2.board().unwrap().zone_fill_styles, expected_styles);
}

#[test]
fn zone_defaults_undo_restores_previous_defaults() {
    let (_dir, _path, mut e) = open_board("undo");
    let before = ZoneDefaults::default();
    assert_eq!(e.board().unwrap().zone_defaults, before);

    e.setup_set("defaults.zone.clearance", "0.5mm").unwrap();
    assert_eq!(e.board().unwrap().zone_defaults.clearance, 500_000);

    e.undo().unwrap();
    assert_eq!(e.board().unwrap().zone_defaults, before);
}
