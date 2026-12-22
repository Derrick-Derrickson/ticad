use std::sync::Arc;
use ticad_core::{snapshot::Part, Snapshot};
use ticad_geom::CopperIndex;
use ticad_model::*;
use ticad_route::posture::infer_posture;
use ticad_route::{ConflictMode, CornerStyle, Outcome, Posture, Route, RouteSettings, Start};

const MM: Nm = 1_000_000;

fn make_snapshot(b: Board) -> Arc<Snapshot> {
    let idx = Arc::new(CopperIndex::build(&b));
    let conn = Arc::new(ticad_conn::compute(&b, &idx));
    let snap = Snapshot::new(1, Arc::new(b))
        .with_part(1, Part::Index(idx))
        .with_part(1, Part::Connectivity(conn));
    Arc::new(snap)
}

fn make_pad(num: &str, pos: Point, net: NetId) -> Pad {
    Pad {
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
    }
}

fn make_board() -> Board {
    let mut b = Board::new();
    for id in [LayerId::F_CU, LayerId::B_CU] {
        b.layers.push(LayerDef { id, kind: "signal".into(), user_name: None, function: None });
    }
    let net_a = b.intern_net("A");
    {
        let r = Arc::make_mut(&mut b.rules);
        r.clearance = 200_000;
        r.track_width = 250_000;
        r.min_track_width = 100_000;
        r.min_via_diameter = 600_000;
        r.min_through_hole = 300_000;
        r.min_annular_ring = 150_000;
    }

    b.footprints.push(Footprint {
        lib_id: "Test:R".into(),
        reference: "U1".into(),
        value: "R".into(),
        pos: Point::new(0, 0),
        angle: 0.0,
        layer: LayerId::F_CU,
        locked: false,
        pads: vec![
            make_pad("1", Point::new(0, 0), net_a),
            make_pad("2", Point::new(20 * MM, 10 * MM), net_a),
        ],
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

fn seg_is_diagonal(t: &Track) -> bool {
    match t.geom {
        TrackGeom::Segment { a, b } => {
            let dx = (b.x - a.x).abs();
            let dy = (b.y - a.y).abs();
            dx > 0 && dx == dy
        }
        TrackGeom::Arc { .. } => false,
    }
}

fn seg_is_straight(t: &Track) -> bool {
    match t.geom {
        TrackGeom::Segment { a, b } => a.x == b.x || a.y == b.y,
        TrackGeom::Arc { .. } => false,
    }
}

// req: REQ_RTE_010
#[test]
fn req_rte_010_toggle_switches_preview_between_diagonal_first_and_straight_first() {
    let snap = make_snapshot(make_board());
    let settings = RouteSettings { corner_style: CornerStyle::Deg45, ..Default::default() };
    let mut route = Route::begin_on(snap.clone(), Start::Pad("U1.1"), None, None, settings).unwrap();
    let target = Point::new(8 * MM, 3 * MM);

    // Default static posture is diagonal-first.
    let p1 = route.preview(target).unwrap();
    assert_eq!(p1.len(), 2);
    assert!(seg_is_diagonal(&p1[0]), "expected diagonal first, got {:?}", p1[0].geom);
    assert!(seg_is_straight(&p1[1]), "expected straight second, got {:?}", p1[1].geom);

    // Toggle switches preview to straight-first.
    assert_eq!(route.toggle_posture(), Posture::StraightFirst);
    let p2 = route.preview(target).unwrap();
    assert_eq!(p2.len(), 2);
    assert!(seg_is_straight(&p2[0]), "expected straight first, got {:?}", p2[0].geom);
    assert!(seg_is_diagonal(&p2[1]), "expected diagonal second, got {:?}", p2[1].geom);

    // Manual toggle holds even as the cursor moves before the next fixed point.
    route.record_cursor(Point::new(2 * MM, 2 * MM));
    route.record_cursor(Point::new(4 * MM, 4 * MM));
    let p_held = route.preview(target).unwrap();
    assert!(seg_is_straight(&p_held[0]), "manual toggle should hold until next fixed point");

    // Toggle again switches back to diagonal-first.
    assert_eq!(route.toggle_posture(), Posture::DiagonalFirst);
    let p3 = route.preview(target).unwrap();
    assert!(seg_is_diagonal(&p3[0]));
    assert!(seg_is_straight(&p3[1]));

    // Toggle to straight-first, then commit a fixed point: manual toggle clears at the fixed point.
    assert_eq!(route.toggle_posture(), Posture::StraightFirst);
    let fixed = Point::new(5 * MM, 2 * MM);
    let out = route.step(fixed);
    assert!(matches!(out, Outcome::Accepted { .. }), "{out:?}");
    assert!(!route.has_manual_posture());

    // After the fixed point, Auto resumes (diagonal-first when static or inferred from new trail).
    let next_target = Point::new(12 * MM, 5 * MM);
    let p_after = route.preview(next_target).unwrap();
    assert_eq!(p_after.len(), 2);
    assert!(seg_is_diagonal(&p_after[0]));

    // Walkaround mode also honors effective_posture() in preview_to.
    let walk_settings = RouteSettings {
        corner_style: CornerStyle::Deg45,
        conflict_mode: ConflictMode::Walkaround,
        ..Default::default()
    };
    let mut walk_route = Route::begin_on(snap.clone(), Start::Pad("U1.1"), None, None, walk_settings).unwrap();
    let wp1 = walk_route.preview(target).unwrap();
    assert_eq!(wp1.len(), 2);
    assert!(seg_is_diagonal(&wp1[0]), "walkaround default should be diagonal-first, got {:?}", wp1[0].geom);
    assert!(seg_is_straight(&wp1[1]));

    assert_eq!(walk_route.toggle_posture(), Posture::StraightFirst);
    let wp2 = walk_route.preview(target).unwrap();
    assert_eq!(wp2.len(), 2);
    assert!(seg_is_straight(&wp2[0]), "walkaround preview should switch to straight-first after toggle, got {:?}", wp2[0].geom);
    assert!(seg_is_diagonal(&wp2[1]));

    // Shove mode also clears manual posture at a fixed point.
    let shove_settings = RouteSettings {
        corner_style: CornerStyle::Deg45,
        conflict_mode: ConflictMode::Shove,
        ..Default::default()
    };
    let mut shove_route = Route::begin_on(snap, Start::Pad("U1.1"), None, None, shove_settings).unwrap();
    assert_eq!(shove_route.toggle_posture(), Posture::StraightFirst);
    assert!(shove_route.has_manual_posture());
    let shove_out = shove_route.step(fixed);
    assert!(matches!(shove_out, Outcome::Accepted { .. }), "{shove_out:?}");
    assert!(!shove_route.has_manual_posture());
}

// req: REQ_RTE_011
#[test]
fn req_rte_011_posture_inferred_from_cursor_trail_without_toggling() {
    let snap = make_snapshot(make_board());
    let settings = RouteSettings { corner_style: CornerStyle::Deg45, posture: Posture::Auto, ..Default::default() };
    let mut route = Route::begin_on(snap.clone(), Start::Pad("U1.1"), None, None, settings).unwrap();

    // Move horizontally first, then turn diagonally toward (8, 3).
    let trail_straight = [
        Point::new(0, 0),
        Point::new(MM, 0),
        Point::new(3 * MM, 0),
        Point::new(5 * MM, 0),
        Point::new(8 * MM, 3 * MM),
    ];
    assert_eq!(infer_posture(&trail_straight), Posture::StraightFirst);

    for &pt in &trail_straight[1..] {
        route.record_cursor(pt);
    }
    let preview_straight = route.preview(Point::new(8 * MM, 3 * MM)).unwrap();
    assert_eq!(preview_straight.len(), 2);
    assert!(seg_is_straight(&preview_straight[0]), "expected straight-first from trail");
    assert!(seg_is_diagonal(&preview_straight[1]));

    // Pure function check: diagonal-first trail infers DiagonalFirst without mutating anything.
    let trail_diag = [
        Point::new(0, 0),
        Point::new(MM, MM),
        Point::new(3 * MM, 3 * MM),
        Point::new(8 * MM, 3 * MM),
    ];
    assert_eq!(infer_posture(&trail_diag), Posture::DiagonalFirst);
}

#[test]
fn inference_stable_under_jitter() {
    // Sub-threshold jitter near origin followed by straight motion.
    let jitter_origin_straight = [
        Point::new(0, 0),
        Point::new(40_000, 40_000),
        Point::new(-30_000, 20_000),
        Point::new(MM, 50_000),
        Point::new(2 * MM, -40_000),
        Point::new(5 * MM, 30_000),
        Point::new(8 * MM, 3 * MM),
    ];
    assert_eq!(infer_posture(&jitter_origin_straight), Posture::StraightFirst);

    // Small wobble along the 22.5-degree boundary must not flip-flop posture.
    let boundary_jitter = [
        Point::new(0, 0),
        Point::new(1_000_000, 405_000),
        Point::new(1_500_000, 620_000),
        Point::new(2_000_000, 810_000),
        Point::new(2_500_000, 1_050_000),
    ];
    let p_full = infer_posture(&boundary_jitter);
    for len in 2..=boundary_jitter.len() {
        assert_eq!(infer_posture(&boundary_jitter[..len]), p_full, "flipped at prefix len {len}");
    }

    // Small wobble along a 45-degree diagonal move stays DiagonalFirst.
    let jitter_diag = [
        Point::new(0, 0),
        Point::new(1_000_000, 950_000),
        Point::new(2_000_000, 2_050_000),
        Point::new(6_000_000, 2_050_000),
    ];
    assert_eq!(infer_posture(&jitter_diag), Posture::DiagonalFirst);
}
