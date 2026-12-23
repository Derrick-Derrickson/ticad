use std::sync::Arc;
use ticad_core::{snapshot::Part, Snapshot};
use ticad_geom::prim::ArcC;
use ticad_geom::CopperIndex;
use ticad_model::geom::arc_center;
use ticad_model::*;
use ticad_route::arc_corner::{ARC_RADIUS_STEP, DEFAULT_ARC_RADIUS};
use ticad_route::{CornerStyle, Outcome, Route, RouteSettings, Start};

const MM: Nm = 1_000_000;

fn clean_board() -> Board {
    let mut b = Board::new();
    for id in [LayerId::F_CU, LayerId::B_CU] {
        b.layers.push(LayerDef { id, kind: "signal".into(), user_name: None, function: None });
    }
    let net_a = b.intern_net("A");
    let _net_b = b.intern_net("B");
    {
        let r = Arc::make_mut(&mut b.rules);
        r.clearance = 200_000;
        r.track_width = 250_000;
        r.min_track_width = 100_000;
        r.min_via_diameter = 600_000;
        r.min_through_hole = 300_000;
        r.min_annular_ring = 150_000;
    }
    let pad = |num: &str, pos: Point, net: NetId| Pad {
        number: num.into(),
        kind: PadKind::ThruHole,
        shape: PadShape::Circle,
        pos,
        angle: 0.0,
        size: (1_000_000, 1_000_000),
        drill: Some(Drill { size: (500_000, 500_000), offset: Point::new(0, 0), info: Default::default() }),
        layers: LayerSet::single(LayerId::F_CU).union(LayerSet::single(LayerId::B_CU)),
        net,
        clearance: None,
        mask_margin: None,
        mask_paste: Default::default(),
        unused: Default::default(),
        padstack: Default::default(),
        zone_connect: None,
        thermal_gap: None,
        thermal_bridge_width: None,
        thermal_bridge_angle: None,
        pin_function: None,
        pin_type: None,
        pad_to_die: None,
        pad_to_die_delay: None,
        fab_property: Default::default(),
        uuid: format!("p-{num}"),
    };
    b.footprints.push(Footprint {
        lib_id: "Test:R".into(),
        reference: "U1".into(),
        value: "R".into(),
        pos: Point::new(0, 0),
        angle: 0.0,
        layer: LayerId::F_CU,
        locked: false,
        pads: vec![pad("1", Point::new(0, 0), net_a), pad("2", Point::new(40 * MM, 40 * MM), net_a)],
        graphics: vec![],
        barcodes: vec![],
        mask_paste: Default::default(),
        zones: vec![],
        private_layers: vec![],
        net_tie_groups: vec![],
        jumper_groups: vec![],
        attrs: Default::default(),
        description: String::new(),
        keywords: String::new(),
        datasheet: String::new(),
        fields: vec![],
        component_class: vec![],
        heights: Default::default(),
        embed_orientation: None,
        overrides: Default::default(),
        sheet_path: String::new(),
        symbol_path: String::new(),
        uuid: "u1".into(),
    });
    b
}

fn make_snapshot(b: Board) -> Arc<Snapshot> {
    let idx = Arc::new(CopperIndex::build(&b));
    Arc::new(Snapshot::new(0, Arc::new(b)).with_part(0, Part::Index(idx)))
}

fn assert_arc_tangent(seg1: (Point, Point), arc: (Point, Point, Point), seg2: (Point, Point)) {
    let (s_a, s_b) = seg1;
    let (a_start, a_mid, a_end) = arc;
    let (e_a, e_b) = seg2;

    assert_eq!(s_b, a_start, "first segment must meet arc start");
    assert_eq!(a_end, e_a, "arc end must meet second segment");

    let (cx, cy, r) = arc_center(a_start, a_mid, a_end).expect("arc must have finite centre");
    assert!(r > 0.0);

    // Radius vector at a_start must be perpendicular to seg1 direction.
    let u1x = (s_b.x - s_a.x) as f64;
    let u1y = (s_b.y - s_a.y) as f64;
    let len1 = u1x.hypot(u1y);
    let r1x = a_start.x as f64 - cx;
    let r1y = a_start.y as f64 - cy;
    let dot1 = (u1x * r1x + u1y * r1y).abs() / (len1 * r);
    assert!(dot1 < 1e-3, "arc not tangent to incoming segment: normalized dot={dot1}");

    // Radius vector at a_end must be perpendicular to seg2 direction.
    let u2x = (e_b.x - e_a.x) as f64;
    let u2y = (e_b.y - e_a.y) as f64;
    let len2 = u2x.hypot(u2y);
    let r2x = a_end.x as f64 - cx;
    let r2y = a_end.y as f64 - cy;
    let dot2 = (u2x * r2x + u2y * r2y).abs() / (len2 * r);
    assert!(dot2 < 1e-3, "arc not tangent to outgoing segment: normalized dot={dot2}");

    // ArcC::from_3pts must also succeed cleanly.
    assert!(ArcC::from_3pts(a_start.into(), a_mid.into(), a_end.into()).is_some());
}

// req: REQ_RTE_014
#[test]
fn req_rte_014_true_arc_inserted_at_45_and_90_degree_bends() {
    let snap = make_snapshot(clean_board());

    // 1. 90-degree corner style with arcs.
    let settings90 = RouteSettings {
        corner_style: CornerStyle::Arc90,
        arc_radius: Some(2 * MM),
        ..Default::default()
    };
    let mut r90 = Route::begin_on(snap.clone(), Start::Pad("U1.1"), None, None, settings90).unwrap();
    let target90 = Point::new(10 * MM, 10 * MM);
    let out90 = r90.step(target90);
    assert!(matches!(out90, Outcome::Accepted { head, .. } if head == target90), "got {out90:?}");
    assert_eq!(r90.tracks.len(), 3, "expected segment + arc + segment for 90-deg arc bend");
    let TrackGeom::Segment { a: s1a, b: s1b } = r90.tracks[0].geom else { panic!("expected segment 1") };
    let TrackGeom::Arc { start, mid, end } = r90.tracks[1].geom else { panic!("expected arc item") };
    let TrackGeom::Segment { a: s2a, b: s2b } = r90.tracks[2].geom else { panic!("expected segment 2") };
    assert_arc_tangent((s1a, s1b), (start, mid, end), (s2a, s2b));
    let (_, _, rad90) = arc_center(start, mid, end).unwrap();
    assert!((rad90 - 2.0 * MM as f64).abs() < 2_000.0, "expected ~2mm radius, got {rad90}");

    // 2. 45-degree corner style with arcs.
    let settings45 = RouteSettings {
        corner_style: CornerStyle::Arc45,
        arc_radius: Some(2 * MM),
        ..Default::default()
    };
    let mut r45 = Route::begin_on(snap, Start::Pad("U1.1"), None, None, settings45).unwrap();
    let target45 = Point::new(10 * MM, 4 * MM);
    let out45 = r45.step(target45);
    assert!(matches!(out45, Outcome::Accepted { head, .. } if head == target45), "got {out45:?}");
    assert_eq!(r45.tracks.len(), 3, "expected segment + arc + segment for 45-deg arc bend");
    let TrackGeom::Segment { a: d1a, b: d1b } = r45.tracks[0].geom else { panic!("expected segment 1") };
    let TrackGeom::Arc { start: a45_s, mid: a45_m, end: a45_e } = r45.tracks[1].geom else { panic!("expected arc item") };
    let TrackGeom::Segment { a: d2a, b: d2b } = r45.tracks[2].geom else { panic!("expected segment 2") };
    assert_arc_tangent((d1a, d1b), (a45_s, a45_m, a45_e), (d2a, d2b));
    let (_, _, rad45) = arc_center(a45_s, a45_m, a45_e).unwrap();
    assert!((rad45 - 2.0 * MM as f64).abs() < 2_000.0, "expected ~2mm radius, got {rad45}");
}

// req: REQ_RTE_015
#[test]
fn req_rte_015_radius_adjusted_during_route_applies_to_following_bends() {
    let snap = make_snapshot(clean_board());
    let settings = RouteSettings {
        corner_style: CornerStyle::Arc90,
        arc_radius: None, // auto -> DEFAULT_ARC_RADIUS (1mm)
        ..Default::default()
    };

    let mut r = Route::begin_on(snap, Start::Pad("U1.1"), None, None, settings).unwrap();
    // First bend uses default 1mm radius.
    assert!(matches!(r.step(Point::new(10 * MM, 10 * MM)), Outcome::Accepted { .. }));
    let TrackGeom::Arc { start: s1, mid: m1, end: e1 } = r.tracks[1].geom else { panic!("expected arc 1") };
    let (_, _, rad1) = arc_center(s1, m1, e1).unwrap();
    assert!((rad1 - DEFAULT_ARC_RADIUS as f64).abs() < 2_000.0, "expected default 1mm radius, got {rad1}");

    // Increase radius twice during the route (+0.25mm * 2 = 1.5mm).
    let r_next = r.step_arc_radius(true);
    assert_eq!(r_next, DEFAULT_ARC_RADIUS + ARC_RADIUS_STEP);
    let r_next2 = r.step_arc_radius(true);
    assert_eq!(r_next2, DEFAULT_ARC_RADIUS + 2 * ARC_RADIUS_STEP);

    // Second bend uses the updated 1.5mm radius.
    assert!(matches!(r.step(Point::new(20 * MM, 20 * MM)), Outcome::Accepted { .. }));
    let TrackGeom::Arc { start: s2, mid: m2, end: e2 } = r.tracks[4].geom else { panic!("expected arc 2") };
    let (_, _, rad2) = arc_center(s2, m2, e2).unwrap();
    assert!((rad2 - (DEFAULT_ARC_RADIUS + 2 * ARC_RADIUS_STEP) as f64).abs() < 2_000.0, "expected 1.5mm radius, got {rad2}");

    // Decrease radius once (-0.25mm = 1.25mm) and verify third bend.
    let r_dec = r.step_arc_radius(false);
    assert_eq!(r_dec, DEFAULT_ARC_RADIUS + ARC_RADIUS_STEP);
    assert!(matches!(r.step(Point::new(30 * MM, 30 * MM)), Outcome::Accepted { .. }));
    let TrackGeom::Arc { start: s3, mid: m3, end: e3 } = r.tracks[7].geom else { panic!("expected arc 3") };
    let (_, _, rad3) = arc_center(s3, m3, e3).unwrap();
    assert!((rad3 - (DEFAULT_ARC_RADIUS + ARC_RADIUS_STEP) as f64).abs() < 2_000.0, "expected 1.25mm radius, got {rad3}");
}

#[test]
fn arc_corner_radius_clamped_to_segment_length() {
    let snap = make_snapshot(clean_board());
    // Ask for 20mm radius on a 4mm x 3mm 90-degree bend; max possible radius is min(4mm, 3mm) = 3mm.
    let settings = RouteSettings {
        corner_style: CornerStyle::Arc90,
        arc_radius: Some(20 * MM),
        ..Default::default()
    };
    let mut r = Route::begin_on(snap, Start::Pad("U1.1"), None, None, settings).unwrap();
    let target = Point::new(4 * MM, 3 * MM);
    let out = r.step(target);
    assert!(matches!(out, Outcome::Accepted { head, .. } if head == target), "got {out:?}");
    let arc_track = r.tracks.iter().find(|t| matches!(t.geom, TrackGeom::Arc { .. })).expect("expected an arc");
    let TrackGeom::Arc { start, mid, end } = arc_track.geom else { unreachable!() };
    let (_, _, rad) = arc_center(start, mid, end).unwrap();
    assert!((rad - 3.0 * MM as f64).abs() < 2_000.0, "expected radius clamped to 3mm, got {rad}");
}

#[test]
fn arc_corner_clearance_is_exact_on_arc() {
    // Place an obstacle pad on net B at (2mm, 8mm) for a 90-deg bend from (0,0) -> (10mm, 0) -> (10mm, 10mm)
    // with radius 8mm. The arc passes near (2mm + 8*(1-cos(45°)), 8mm - 8*sin(45°)) etc.
    // Specifically, the arc centre is at (2mm, 8mm) with radius 8mm, so a pad at (2mm, 8mm) is 8mm away from the arc,
    // whereas a pad at (5mm, 5mm) is inside the circle at distance sqrt(3^2 + 3^2) = 4.24mm < 8mm, which hits the arc!
    // Wait: at (5mm, 5mm) from centre (2, 8): distance = sqrt(9+9) = 4.24mm, well inside the 8mm arc!
    // Let's place a pad at (7.66mm, 2.34mm) which is ON the arc (distance from (2,8) is sqrt(5.66^2 + 5.66^2) = 8mm),
    // while the sharp corner is at (10mm, 0) (distance 3.3mm away).
    let mut b = clean_board();
    let net_b = b.net("B").unwrap();
    b.footprints.push(Footprint {
        lib_id: "Test:R".into(),
        reference: "U2".into(),
        value: "R".into(),
        pos: Point::new(7_657_000, 2_343_000),
        angle: 0.0,
        layer: LayerId::F_CU,
        locked: false,
        pads: vec![Pad {
            number: "1".into(),
            kind: PadKind::ThruHole,
            shape: PadShape::Circle,
            pos: Point::new(7_657_000, 2_343_000),
            angle: 0.0,
            size: (1_000_000, 1_000_000),
            drill: Some(Drill { size: (500_000, 500_000), offset: Point::new(0, 0), info: Default::default() }),
            layers: LayerSet::single(LayerId::F_CU).union(LayerSet::single(LayerId::B_CU)),
            net: net_b,
            clearance: None,
            mask_margin: None,
            mask_paste: Default::default(),
            unused: Default::default(),
            padstack: Default::default(),
            zone_connect: None,
            thermal_gap: None,
            thermal_bridge_width: None,
            thermal_bridge_angle: None,
            pin_function: None,
            pin_type: None,
            pad_to_die: None,
            pad_to_die_delay: None,
            fab_property: Default::default(),
            uuid: "obs".into(),
        }],
        graphics: vec![],
        barcodes: vec![],
        mask_paste: Default::default(),
        zones: vec![],
        private_layers: vec![],
        net_tie_groups: vec![],
        jumper_groups: vec![],
        attrs: Default::default(),
        description: String::new(),
        keywords: String::new(),
        datasheet: String::new(),
        fields: vec![],
        component_class: vec![],
        heights: Default::default(),
        embed_orientation: None,
        overrides: Default::default(),
        sheet_path: String::new(),
        symbol_path: String::new(),
        uuid: "u2".into(),
    });
    let snap = make_snapshot(b);

    // With sharp Ortho90, the path (0,0) -> (10,0) -> (10,10) stays > 2.3mm from (7.657, 2.343) and succeeds.
    let sharp_settings = RouteSettings { corner_style: CornerStyle::Ortho90, ..Default::default() };
    let mut r_sharp = Route::begin_on(snap.clone(), Start::Pad("U1.1"), None, None, sharp_settings).unwrap();
    assert!(matches!(r_sharp.step(Point::new(10 * MM, 10 * MM)), Outcome::Accepted { .. }));

    // With Arc90 and radius 8mm, the arc passes directly through (7.657, 2.343) and must be rejected!
    let arc_settings = RouteSettings {
        corner_style: CornerStyle::Arc90,
        arc_radius: Some(8 * MM),
        ..Default::default()
    };
    let mut r_arc = Route::begin_on(snap, Start::Pad("U1.1"), None, None, arc_settings).unwrap();
    let out = r_arc.step(Point::new(10 * MM, 10 * MM));
    assert!(matches!(out, Outcome::Rejected { .. }), "expected arc collision with pad at (7.657, 2.343), got {out:?}");
    assert!(r_arc.tracks.is_empty(), "rejected step must not leave partial tracks");
}

#[test]
fn arc_corner_round_trips_through_kicad_save_and_load() {
    let snap = make_snapshot(clean_board());
    let settings = RouteSettings {
        corner_style: CornerStyle::Arc90,
        arc_radius: Some(2 * MM),
        ..Default::default()
    };
    let mut r = Route::begin_on(snap.clone(), Start::Pad("U1.1"), None, None, settings).unwrap();
    assert!(matches!(r.step(Point::new(10 * MM, 10 * MM)), Outcome::Accepted { .. }));

    let mut b = (*snap.board).clone();
    for t in r.tracks.iter().cloned() {
        b.tracks.push(t);
    }

    let dir = std::env::temp_dir().join(format!("ticad_arc_corner_rt_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("board.kicad_pcb");
    let orig_sexpr = ticad_sexpr::parse("(kicad_pcb (version 20240108) (generator \"ticad\"))").unwrap();
    let tree = ticad_core::save::update_tree(&orig_sexpr, &snap.board, &b);
    let text = ticad_sexpr::to_compact(&tree);
    std::fs::write(&path, &text).unwrap();
    assert!(text.contains("(arc "), "saved KiCad file must contain (arc ...) item");
    let (loaded, _) = ticad_model::load(&path).unwrap();
    let _ = std::fs::remove_dir_all(&dir);

    assert_eq!(loaded.tracks.len(), 3);
    assert_eq!(
        loaded.tracks.iter().filter(|t| matches!(t.geom, TrackGeom::Arc { .. })).count(),
        1,
        "loaded board must contain the TrackGeom::Arc item"
    );
}
