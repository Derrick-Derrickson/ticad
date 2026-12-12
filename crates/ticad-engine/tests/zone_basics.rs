//! T2.456: Zone creation, priority, reordering and fill over same-net tracks.
//! Each test writes only into a fresh directory under the system temp dir and removes it on drop.

use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use ticad_core::Op;
use ticad_engine::structure::{ZoneOrder, ZoneSettings};
use ticad_engine::{Engine, Outline};
use ticad_geom::poly::{contains, intersection, ring_area, Polys, Rule};
use ticad_geom::prim::P;
use ticad_model::board::{DrillInfo, Track, TrackGeom, UnusedLayers, Via, Zone};
use ticad_model::layer::LayerId;
use ticad_model::padstack::Padstack;
use ticad_model::units::{mm_f64, Point};
use ticad_model::NetId;

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> TempDir {
        static N: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "ticad_zone_basics_{}_{}_{}",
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

fn add_via_on_net(e: &mut Engine, x: f64, y: f64, net: &str) {
    let uuid = ticad_core::new_uuid();
    let via = Via {
        pos: Point::mm(x, y),
        size: mm_f64(0.8),
        drill: mm_f64(0.4),
        layers: (LayerId::F_CU, LayerId::B_CU),
        net: NetId::NONE,
        locked: false,
        unused: UnusedLayers::default(),
        padstack: Padstack::default(),
        uuid: uuid.clone(),
        drill_info: DrillInfo::default(),
    };
    e.apply(vec![
        Op::AddVia(via),
        Op::SetNet { uuid, net: net.into() },
    ])
    .unwrap();
}

fn add_track_on_net(e: &mut Engine, layer: LayerId, a: (f64, f64), b: (f64, f64), width: f64, net: &str) {
    let uuid = ticad_core::new_uuid();
    let track = Track {
        geom: TrackGeom::Segment {
            a: Point::mm(a.0, a.1),
            b: Point::mm(b.0, b.1),
        },
        width: mm_f64(width),
        layer,
        net: NetId::NONE,
        locked: false,
        uuid: uuid.clone(),
    };
    e.apply(vec![
        Op::AddTrack(track),
        Op::SetNet { uuid, net: net.into() },
    ])
    .unwrap();
}

fn new_board(tag: &str, w: f64, h: f64) -> (TempDir, Engine) {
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

fn zone_polys_on_layer(z: &Zone, layer: LayerId) -> Polys {
    let rings: Vec<Vec<P>> = z
        .fills
        .iter()
        .filter(|(l, _)| *l == layer)
        .map(|(_, ring)| ring.iter().map(|p| P::from(*p)).collect())
        .collect();
    Polys::from(rings)
}

fn rect_polys(x0: f64, y0: f64, x1: f64, y1: f64) -> Polys {
    let ring = vec![
        P::from(Point::mm(x0, y0)),
        P::from(Point::mm(x1, y0)),
        P::from(Point::mm(x1, y1)),
        P::from(Point::mm(x0, y1)),
    ];
    Polys::from(vec![ring])
}

fn area_mm2(p: &Polys) -> f64 {
    p.rings().iter().map(|r| ring_area(r).abs()).sum::<f64>() / 1e12
}

fn disable_dangling_checks(e: &mut Engine) {
    let mut cfg = ticad_drc::DrcConfig::default();
    for id in ["track_dangling", "via_dangling"] {
        cfg.set_enabled(id, ticad_drc::DrcMode::Batch, false);
        cfg.set_enabled(id, ticad_drc::DrcMode::Online, false);
    }
    e.apply(vec![Op::SetSetting {
        path: "drc.config".into(),
        value: ticad_model::reflect::Value::Str(cfg.to_json()),
    }])
    .unwrap();
}

// req: REQ_RTE_122
#[test]
fn req_rte_122_zone_on_two_layers_fills_around_other_net_copper_at_rule_clearance() {
    let (_dir, mut e) = new_board("rte_122", 60.0, 40.0);
    // GND via inside the zone anchors the pour on both layers.
    add_via_on_net(&mut e, 15.0, 20.0, "GND");
    // VCC via + tracks on both F.Cu and B.Cu right through the middle of the zone area.
    add_via_on_net(&mut e, 20.0, 15.0, "VCC");
    add_track_on_net(&mut e, LayerId::F_CU, (20.0, 15.0), (40.0, 15.0), 0.5, "VCC");
    add_track_on_net(&mut e, LayerId::B_CU, (20.0, 15.0), (20.0, 25.0), 0.5, "VCC");
    add_track_on_net(&mut e, LayerId::B_CU, (20.0, 25.0), (40.0, 25.0), 0.5, "VCC");

    // Polygon outline (5 vertices) on two copper layers (F.Cu and B.Cu) for net GND.
    let outline = Outline::Poly(vec![
        (10.0, 5.0),
        (50.0, 5.0),
        (52.0, 20.0),
        (50.0, 35.0),
        (10.0, 35.0),
    ]);
    let settings = ZoneSettings {
        name: Some("gnd_2layer".into()),
        clearance: Some(0.3),
        ..Default::default()
    };
    e.add_zone(
        Some("GND"),
        &["F.Cu".into(), "B.Cu".into()],
        Some(outline),
        &settings,
    )
    .unwrap();

    let b = e.board().unwrap();
    let z = b.zones.iter().find(|z| z.name == "gnd_2layer").unwrap();
    let f_fill = zone_polys_on_layer(z, LayerId::F_CU);
    let b_fill = zone_polys_on_layer(z, LayerId::B_CU);
    assert!(area_mm2(&f_fill) > 500.0, "expected fill on F.Cu");
    assert!(area_mm2(&b_fill) > 500.0, "expected fill on B.Cu");

    // F.Cu fill must stay clear of the VCC track on F.Cu (20..40, y=15, width=0.5, clearance=0.3).
    assert!(
        !contains(&f_fill, P::from(Point::mm(30.0, 15.0))),
        "F.Cu fill must not cover VCC track"
    );
    assert!(
        !contains(&f_fill, P::from(Point::mm(30.0, 15.4))),
        "F.Cu fill must respect clearance around VCC track"
    );
    // B.Cu fill must stay clear of the VCC track on B.Cu.
    assert!(
        !contains(&b_fill, P::from(Point::mm(30.0, 25.0))),
        "B.Cu fill must not cover VCC track"
    );
    assert!(
        !contains(&b_fill, P::from(Point::mm(30.0, 25.4))),
        "B.Cu fill must respect clearance around VCC track"
    );

    // 0 clearance violations after fill (dangling checks disabled on this pad-less test board).
    disable_dangling_checks(&mut e);
    let report = e.drc(None, 20).unwrap();
    assert!(
        report.starts_with("DRC 0 violations"),
        "expected 0 DRC violations after fill, got:\n{report}"
    );
}

// req: REQ_RTE_123
#[test]
fn req_rte_123_higher_priority_zone_wins_overlap_and_reorder_from_list_changes_result() {
    let (_dir, mut e) = new_board("rte_123", 60.0, 40.0);
    add_via_on_net(&mut e, 15.0, 20.0, "GND");
    add_via_on_net(&mut e, 45.0, 20.0, "VCC");

    // Two overlapping zones on F.Cu: z_gnd (10..35, 10..30) and z_vcc (25..50, 10..30).
    // Overlap region is x=[25, 35], y=[10, 30].
    let s_gnd = ZoneSettings {
        name: Some("z_gnd".into()),
        priority: Some(1),
        ..Default::default()
    };
    let s_vcc = ZoneSettings {
        name: Some("z_vcc".into()),
        priority: Some(0),
        ..Default::default()
    };
    e.add_zone(
        Some("GND"),
        &["F.Cu".into()],
        Some(Outline::Rect { x0: 10.0, y0: 10.0, x1: 35.0, y1: 30.0, r: 0.0 }),
        &s_gnd,
    )
    .unwrap();
    e.add_zone(
        Some("VCC"),
        &["F.Cu".into()],
        Some(Outline::Rect { x0: 25.0, y0: 10.0, x1: 50.0, y1: 30.0, r: 0.0 }),
        &s_vcc,
    )
    .unwrap();

    // zone.list shows zones in priority order (highest first: z_gnd before z_vcc).
    let list_before = e.zones_text().unwrap();
    let gnd_pos = list_before.find("z_gnd").unwrap();
    let vcc_pos = list_before.find("z_vcc").unwrap();
    assert!(gnd_pos < vcc_pos, "expected z_gnd before z_vcc in:\n{list_before}");

    // Higher-priority z_gnd wins the overlap center (30, 20).
    let b = e.board().unwrap();
    let zg = b.zones.iter().find(|z| z.name == "z_gnd").unwrap();
    let zv = b.zones.iter().find(|z| z.name == "z_vcc").unwrap();
    let overlap_pt = P::from(Point::mm(30.0, 20.0));
    assert!(contains(&zone_polys_on_layer(zg, LayerId::F_CU), overlap_pt));
    assert!(!contains(&zone_polys_on_layer(zv, LayerId::F_CU), overlap_pt));

    // Reorder z_vcc up in the list -> z_vcc now has higher priority and wins the overlap.
    e.reorder_zone("z_vcc", ZoneOrder::Up).unwrap();
    let list_after = e.zones_text().unwrap();
    let gnd_pos2 = list_after.find("z_gnd").unwrap();
    let vcc_pos2 = list_after.find("z_vcc").unwrap();
    assert!(vcc_pos2 < gnd_pos2, "expected z_vcc before z_gnd after reorder up in:\n{list_after}");

    let b = e.board().unwrap();
    let zg = b.zones.iter().find(|z| z.name == "z_gnd").unwrap();
    let zv = b.zones.iter().find(|z| z.name == "z_vcc").unwrap();
    assert!(contains(&zone_polys_on_layer(zv, LayerId::F_CU), overlap_pt));
    assert!(!contains(&zone_polys_on_layer(zg, LayerId::F_CU), overlap_pt));

    // Reorder z_vcc to bottom -> z_gnd wins again.
    e.reorder_zone("z_vcc", ZoneOrder::Bottom).unwrap();
    let b = e.board().unwrap();
    let zg = b.zones.iter().find(|z| z.name == "z_gnd").unwrap();
    let zv = b.zones.iter().find(|z| z.name == "z_vcc").unwrap();
    assert!(contains(&zone_polys_on_layer(zg, LayerId::F_CU), overlap_pt));
    assert!(!contains(&zone_polys_on_layer(zv, LayerId::F_CU), overlap_pt));

    // set_zone_priority directly sets priority and refills.
    e.set_zone_priority("z_vcc", 10).unwrap();
    let b = e.board().unwrap();
    let zv = b.zones.iter().find(|z| z.name == "z_vcc").unwrap();
    assert_eq!(zv.priority, 10);
    assert!(contains(&zone_polys_on_layer(zv, LayerId::F_CU), overlap_pt));

    // Undo restores the previous priority and fill.
    e.undo().unwrap();
    let b = e.board().unwrap();
    let zg = b.zones.iter().find(|z| z.name == "z_gnd").unwrap();
    let zv = b.zones.iter().find(|z| z.name == "z_vcc").unwrap();
    assert!(contains(&zone_polys_on_layer(zg, LayerId::F_CU), overlap_pt));
    assert!(!contains(&zone_polys_on_layer(zv, LayerId::F_CU), overlap_pt));
}

// req: REQ_RTE_136
#[test]
fn req_rte_136_fill_covers_same_net_tracks() {
    let (_dir, mut e) = new_board("rte_136", 60.0, 40.0);
    // Add a GND track connected to a GND via right across the middle of the planned GND zone.
    add_via_on_net(&mut e, 15.0, 20.0, "GND");
    add_track_on_net(&mut e, LayerId::F_CU, (15.0, 20.0), (45.0, 20.0), 0.5, "GND");

    let settings = ZoneSettings {
        name: Some("gnd_pour".into()),
        ..Default::default()
    };
    e.add_zone(
        Some("GND"),
        &["F.Cu".into()],
        Some(Outline::Rect { x0: 10.0, y0: 10.0, x1: 50.0, y1: 30.0, r: 0.0 }),
        &settings,
    )
    .unwrap();

    let b = e.board().unwrap();
    let z = b.zones.iter().find(|z| z.name == "gnd_pour").unwrap();
    let fill = zone_polys_on_layer(z, LayerId::F_CU);

    // Every point along the same-net track must be covered by the fill (not knocked out).
    for x in [16.0, 22.0, 30.0, 38.0, 44.0] {
        assert!(
            contains(&fill, P::from(Point::mm(x, 20.0))),
            "GND zone fill should cover same-net track at ({x}, 20.0)"
        );
    }
    // The strip of the track (15..45, 19.75..20.25) is 100% covered by the fill.
    let track_strip = rect_polys(15.0, 19.75, 45.0, 20.25);
    let covered = intersection(fill, track_strip.clone(), Rule::NonZero);
    assert!(
        (area_mm2(&covered) - area_mm2(&track_strip)).abs() < 1e-3,
        "expected full track strip to be covered: covered={}, strip={}",
        area_mm2(&covered),
        area_mm2(&track_strip)
    );

    disable_dangling_checks(&mut e);
    let report = e.drc(None, 20).unwrap();
    assert!(
        report.starts_with("DRC 0 violations"),
        "expected 0 DRC violations, got:\n{report}"
    );
}
