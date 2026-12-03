//! T2.426: Outline from selection, validation and several outlines.
//! Each test writes only into a fresh directory under the system temp dir and removes it on drop.

use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

use ticad_core::Op;
use ticad_drc::{run_board, DrcOptions};
use ticad_engine::structure::ZoneSettings;
use ticad_engine::{Engine, Outline};
use ticad_fab::gerber_layer;
use ticad_geom::contour::chain;
use ticad_model::board::{Graphic, GraphicGeom, Shape, Zone, ZoneConnection};
use ticad_model::layer::{LayerId, LayerSet};
use ticad_model::units::Point;
use ticad_model::{Item, NetId};

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> TempDir {
        static N: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "ticad_outline_cmds_{}_{}_{}",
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

fn new_empty_board(tag: &str) -> (TempDir, Engine) {
    let dir = TempDir::new(tag);
    let path = dir.0.join("board.kicad_pcb");
    let mut e = Engine::new();
    e.new_board(&path, 2, &[], None).unwrap();
    (dir, e)
}

fn add_seg(e: &mut Engine, layer: LayerId, x0: f64, y0: f64, x1: f64, y1: f64) -> String {
    let g = Graphic {
        layer,
        geom: GraphicGeom::Simple(Shape::Segment {
            a: Point::mm(x0, y0),
            b: Point::mm(x1, y1),
        }),
        width: 100_000,
        filled: false,
        net: NetId::NONE,
        uuid: ticad_core::new_uuid(),
    };
    let uuid = g.uuid.to_string();
    e.apply(vec![Op::Add(Item::Graphic(g))]).unwrap();
    uuid
}

fn add_rect(e: &mut Engine, layer: LayerId, x0: f64, y0: f64, x1: f64, y1: f64) -> String {
    let g = Graphic {
        layer,
        geom: GraphicGeom::Simple(Shape::Rect {
            a: Point::mm(x0, y0),
            b: Point::mm(x1, y1),
        }),
        width: 100_000,
        filled: false,
        net: NetId::NONE,
        uuid: ticad_core::new_uuid(),
    };
    let uuid = g.uuid.to_string();
    e.apply(vec![Op::Add(Item::Graphic(g))]).unwrap();
    uuid
}

// req: REQ_BRD_003
#[test]
fn req_brd_003_closed_selection_becomes_outline_and_open_selection_refused_with_position() {
    let (_dir, mut e) = new_empty_board("from_selection");

    // Draw an open 3-segment U-shape on Dwgs.User (missing the closing segment at (0, 20) -> (0, 0)).
    let s1 = add_seg(&mut e, LayerId::DWGS_USER, 0.0, 0.0, 30.0, 0.0);
    let s2 = add_seg(&mut e, LayerId::DWGS_USER, 30.0, 0.0, 30.0, 20.0);
    let s3 = add_seg(&mut e, LayerId::DWGS_USER, 30.0, 20.0, 0.0, 20.0);

    let err = e
        .outline_from_selection(&[s1.clone(), s2.clone(), s3.clone()], false)
        .unwrap_err();
    let msg = err.to_string();
    assert!(
        msg.contains("open end at (0.000, 0.000) mm")
            && msg.contains("open end at (0.000, 20.000) mm"),
        "open selection must be refused with both defect positions, got: {msg}"
    );
    assert!(
        chain(e.board().unwrap()).bodies.is_empty(),
        "refused selection must not modify Edge.Cuts"
    );

    // Close the contour with the 4th segment and convert to outline.
    let s4 = add_seg(&mut e, LayerId::DWGS_USER, 0.0, 20.0, 0.0, 0.0);
    let ok = e
        .outline_from_selection(&[s1, s2, s3, s4], false)
        .expect("closed selection should become outline");
    assert!(ok.contains("Edge.Cuts"), "reply: {ok}");

    let snap = e.snapshot().unwrap();
    let bodies = ticad_engine::outline::bodies(&snap);
    assert_eq!(bodies.len(), 1, "closed selection should form 1 body");
    assert_eq!(
        e.board()
            .unwrap()
            .graphics
            .iter()
            .filter(|g| g.layer == LayerId::DWGS_USER)
            .count(),
        0,
        "move mode should move graphics off Dwgs.User"
    );

    // Copy mode keeps the source graphic on Dwgs.User and adds a copy on Edge.Cuts.
    let rect_id = add_rect(&mut e, LayerId::DWGS_USER, 50.0, 0.0, 70.0, 20.0);
    e.outline_from_selection(&[rect_id], true)
        .expect("copy mode should succeed");
    let snap = e.snapshot().unwrap();
    assert_eq!(ticad_engine::outline::bodies(&snap).len(), 2);
    assert_eq!(
        e.board()
            .unwrap()
            .graphics
            .iter()
            .filter(|g| g.layer == LayerId::DWGS_USER)
            .count(),
        1,
        "copy mode should keep the source graphic on Dwgs.User"
    );
}

#[test]
fn two_outlines_are_two_bodies_in_drc_and_gerber() {
    let dir = TempDir::new("two_bodies");
    let path = dir.0.join("board.kicad_pcb");
    let mut e = Engine::new();

    // Create two disjoint rectangular board bodies: [0,0]-[20,20] and [40,0]-[60,20].
    e.new_board(
        &path,
        2,
        &[],
        Some(Outline::Rect { x0: 0.0, y0: 0.0, x1: 20.0, y1: 20.0, r: 0.0 }),
    )
    .unwrap();
    add_rect(&mut e, LayerId::EDGE_CUTS, 40.0, 0.0, 60.0, 20.0);

    let snap = e.snapshot().unwrap();
    let bodies = ticad_engine::outline::bodies(&snap);
    assert_eq!(bodies.len(), 2, "two disjoint outlines must be two bodies");

    // Place one track near the edge of body 1 (x = 0.05 mm) and one near the edge of body 2 (x = 40.05 mm).
    // Both must trigger copper edge clearance violations.
    let mut b = e.board().unwrap().clone();
    b.tracks.push(ticad_model::board::Track {
        width: 200_000,
        layer: LayerId::F_CU,
        net: NetId::NONE,
        geom: ticad_model::board::TrackGeom::Segment {
            a: Point::mm(0.05, 5.0),
            b: Point::mm(0.05, 15.0),
        },
        locked: false,
        uuid: ticad_core::new_uuid(),
    });
    b.tracks.push(ticad_model::board::Track {
        width: 200_000,
        layer: LayerId::F_CU,
        net: NetId::NONE,
        geom: ticad_model::board::TrackGeom::Segment {
            a: Point::mm(40.05, 5.0),
            b: Point::mm(40.05, 15.0),
        },
        locked: false,
        uuid: ticad_core::new_uuid(),
    });
    let viols = run_board(&b, &DrcOptions::default());
    let edge_viols: Vec<_> = viols
        .iter()
        .filter(|v| v.kind == "copper_edge_clearance")
        .collect();
    assert_eq!(
        edge_viols.len(),
        2,
        "DRC edge clearance must check against both bodies, got: {edge_viols:?}"
    );

    // Gerber Edge.Cuts must contain both outlines (8 corner/draw moves across the two rectangles).
    let gbr = gerber_layer(&b, LayerId::EDGE_CUTS, "two_bodies");
    assert!(
        gbr.contains("X40000000") && gbr.contains("X60000000"),
        "Gerber Edge.Cuts must include second body coordinates"
    );
    assert!(
        gbr.contains("X0Y0D02*") && gbr.contains("X20000000") && gbr.contains("Y-20000000"),
        "Gerber Edge.Cuts must include first body coordinates"
    );

    // A zone spanning both bodies [-5,-5]-[65,25] must be clipped to both bodies (2 disjoint fill polygons).
    let z = Zone {
        net: NetId::NONE,
        layers: LayerSet::single(LayerId::F_CU),
        name: "span".into(),
        priority: 0,
        outline: vec![vec![
            Point::mm(-5.0, -5.0),
            Point::mm(65.0, -5.0),
            Point::mm(65.0, 25.0),
            Point::mm(-5.0, 25.0),
        ]],
        fills: Default::default(),
        clearance: 200_000,
        min_thickness: 250_000,
        thermal_gap: 500_000,
        thermal_bridge_width: 500_000,
        keepout: None,
        pad_connection: ZoneConnection::Full,
        island_removal: 1,
        min_island_area: 0.0,
        filled: false,
        teardrop: false,
        smoothing: None,
        uuid: ticad_core::new_uuid(),
    };
    e.apply(vec![Op::Add(Item::Zone(z))]).unwrap();
    let _report = e.fill_zones().unwrap();
    let filled_count = e.board().unwrap().zones[0]
        .fills
        .iter()
        .filter(|(l, _)| *l == LayerId::F_CU)
        .count();
    assert_eq!(
        filled_count,
        2,
        "zone spanning two disjoint bodies must be clipped into 2 fill polygons, got {filled_count}"
    );
}

#[test]
fn outline_validate_reports_valid_and_defects() {
    let (_dir, mut e) = new_empty_board("validate");
    let ok = e.outline_validate().unwrap();
    assert!(ok.contains("0 defects"), "empty board has 0 defects: {ok}");

    add_rect(&mut e, LayerId::EDGE_CUTS, 0.0, 0.0, 20.0, 20.0);
    let ok = e.outline_validate().unwrap();
    assert!(ok.contains("1 body") && ok.contains("0 defects"), "valid rect: {ok}");

    add_seg(&mut e, LayerId::EDGE_CUTS, 5.0, 5.0, 12.0, 5.0);
    let bad = e.outline_validate().unwrap();
    assert!(
        bad.contains("open end") && bad.contains("5.000"),
        "open segment must be reported with position: {bad}"
    );
}

#[test]
fn two_bodies_allow_routing_on_second_body() {
    let dir = TempDir::new("route_two_bodies");
    let path = dir.0.join("board.kicad_pcb");
    let mut e = Engine::new();
    e.new_board(
        &path,
        2,
        &[],
        Some(Outline::Rect { x0: 0.0, y0: 0.0, x1: 20.0, y1: 20.0, r: 0.0 }),
    )
    .unwrap();
    add_rect(&mut e, LayerId::EDGE_CUTS, 40.0, 0.0, 60.0, 20.0);

    let mut b = e.board().unwrap().clone();
    let nid = NetId(b.nets.len() as u32);
    std::sync::Arc::make_mut(&mut b.nets).push("SIG".into());
    std::sync::Arc::make_mut(&mut b.net_index).insert("SIG".into(), nid);
    let idx = ticad_geom::CopperIndex::build(&b);
    let mut route = ticad_route::Route::begin(
        &b,
        &idx,
        ticad_route::Start::Point { at: Point::mm(45.0, 10.0), layer: LayerId::F_CU, net: Some("SIG") },
        Some(LayerId::F_CU),
        Some(250_000),
    )
    .unwrap();
    let ok = route.to(&b, &idx, Point::mm(55.0, 10.0));
    assert!(
        matches!(ok, ticad_route::Outcome::Accepted { .. }),
        "routing inside second body must be accepted: {ok:?}"
    );
    let outside = route.to(&b, &idx, Point::mm(30.0, 10.0));
    assert!(
        matches!(outside, ticad_route::Outcome::Rejected { .. }),
        "routing into the gap between two bodies must be rejected: {outside:?}"
    );
}

#[test]
fn zone_without_corners_on_two_body_board_fills_both_bodies() {
    let dir = TempDir::new("zone_no_corners_two_bodies");
    let path = dir.0.join("board.kicad_pcb");
    let mut e = Engine::new();
    e.new_board(
        &path,
        2,
        &[],
        Some(Outline::Rect { x0: 0.0, y0: 0.0, x1: 20.0, y1: 20.0, r: 0.0 }),
    )
    .unwrap();
    add_rect(&mut e, LayerId::EDGE_CUTS, 40.0, 0.0, 60.0, 20.0);

    // Register a GND net on the board via vias in both bodies so add_zone can create a filled copper zone.
    let via1_uuid = ticad_core::new_uuid();
    let via1 = ticad_model::board::Via {
        pos: Point::mm(10.0, 10.0),
        size: 800_000,
        drill: 400_000,
        layers: (LayerId::F_CU, LayerId::B_CU),
        net: NetId::NONE,
        locked: false,
        unused: Default::default(),
        padstack: Default::default(),
        uuid: via1_uuid.clone(),
        drill_info: Default::default(),
    };
    let via2_uuid = ticad_core::new_uuid();
    let via2 = ticad_model::board::Via {
        pos: Point::mm(50.0, 10.0),
        size: 800_000,
        drill: 400_000,
        layers: (LayerId::F_CU, LayerId::B_CU),
        net: NetId::NONE,
        locked: false,
        unused: Default::default(),
        padstack: Default::default(),
        uuid: via2_uuid.clone(),
        drill_info: Default::default(),
    };
    e.apply(vec![
        Op::AddVia(via1),
        Op::SetNet { uuid: via1_uuid, net: "GND".into() },
        Op::AddVia(via2),
        Op::SetNet { uuid: via2_uuid, net: "GND".into() },
    ])
    .unwrap();

    e.add_zone(Some("GND"), &["F.Cu".to_string()], None, &ZoneSettings::default())
        .unwrap();

    let fills: Vec<_> = e.board().unwrap().zones[0]
        .fills
        .iter()
        .filter(|(l, _)| *l == LayerId::F_CU)
        .collect();
    assert_eq!(
        fills.len(),
        2,
        "zone without corners on a two-body board must produce fill in both bodies, got {}",
        fills.len()
    );
    let in_first = fills.iter().any(|(_, poly)| poly.iter().any(|p| p.x >= 0 && p.x <= 20_000_000));
    let in_second = fills.iter().any(|(_, poly)| poly.iter().any(|p| p.x >= 40_000_000 && p.x <= 60_000_000));
    assert!(in_first && in_second, "fills must cover both body 1 and body 2");
}
