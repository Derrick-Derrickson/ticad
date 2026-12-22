use std::sync::Arc;
use ticad_core::{snapshot::Part, Snapshot};
use ticad_geom::CopperIndex;
use ticad_model::*;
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

fn make_board_with_obstacle(obs_pos: Option<Point>) -> Board {
    let mut b = Board::new();
    for id in [LayerId::F_CU, LayerId::B_CU] {
        b.layers.push(LayerDef { id, kind: "signal".into(), user_name: None, function: None });
    }
    let net_a = b.intern_net("A");
    let net_b = b.intern_net("B");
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
            make_pad("2", Point::new(20 * MM, 0), net_a),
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

    if let Some(pos) = obs_pos {
        b.footprints.push(Footprint {
            lib_id: "Test:R".into(),
            reference: "U2".into(),
            value: "R".into(),
            pos,
            angle: 0.0,
            layer: LayerId::F_CU,
            locked: false,
            pads: vec![make_pad("1", pos, net_b)],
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
    }

    b
}

// req: REQ_RTE_012
#[test]
fn req_rte_012_orthogonal_style_gives_only_0_and_90_degree_segments() {
    let snap = make_snapshot(make_board_with_obstacle(None));

    for posture in [Posture::Auto, Posture::DiagonalFirst, Posture::StraightFirst] {
        let settings = RouteSettings {
            corner_style: CornerStyle::Ortho90,
            posture,
            ..Default::default()
        };
        let mut r = Route::begin_on(snap.clone(), Start::Pad("U1.1"), None, None, settings).unwrap();

        let p1 = Point::new(6 * MM, 2 * MM);
        let out1 = r.step(p1);
        assert!(matches!(out1, Outcome::Accepted { head, .. } if head == p1), "posture {posture:?}: {out1:?}");
        assert_eq!(r.tracks.len(), 2, "expected 2 orthogonal segments for diagonal target");

        let p2 = Point::new(3 * MM, -4 * MM);
        let out2 = r.step(p2);
        assert!(matches!(out2, Outcome::Accepted { head, .. } if head == p2), "posture {posture:?}: {out2:?}");
        assert_eq!(r.tracks.len(), 4);

        for tr in &r.tracks {
            let TrackGeom::Segment { a, b } = tr.geom else { panic!("expected straight segment, got {:?}", tr.geom) };
            let dx = b.x - a.x;
            let dy = b.y - a.y;
            assert!(
                dx == 0 || dy == 0,
                "segment {a} -> {b} is not 0 or 90 degrees (dx={dx}, dy={dy}) for posture {posture:?}"
            );
            assert!(ticad_route::corner::is_orthogonal(a, b));
        }
    }
}

// req: REQ_RTE_013
#[test]
fn req_rte_013_any_angle_segment_goes_straight_to_target_and_is_rule_checked() {
    // Unobstructed any-angle target: (6mm, 2mm) is neither 0/90 nor 45 degrees from (0, 0).
    let clean_snap = make_snapshot(make_board_with_obstacle(None));
    let settings = RouteSettings {
        corner_style: CornerStyle::AnyAngle,
        ..Default::default()
    };
    let mut r = Route::begin_on(clean_snap, Start::Pad("U1.1"), None, None, settings.clone()).unwrap();
    let target = Point::new(6 * MM, 2 * MM);
    let out = r.step(target);
    assert!(matches!(out, Outcome::Accepted { head, .. } if head == target), "got {out:?}");
    assert_eq!(r.tracks.len(), 1, "any-angle must emit a single straight segment to target");
    match &r.tracks[0].geom {
        TrackGeom::Segment { a, b } => {
            assert_eq!(*a, Point::new(0, 0));
            assert_eq!(*b, target);
        }
        other => panic!("expected segment, got {other:?}"),
    }

    // Rule-check at an arbitrary angle (~18.43 deg, along (0,0) -> (6mm, 2mm)):
    // Place an obstacle pad (radius 0.5mm) so its center is at (3mm, 1.5mm).
    // Distance from (3mm, 1.5mm) to line y = x/3 is |3*1.5 - 3|/sqrt(10) = 1.5/sqrt(10) ≈ 0.4743mm.
    // Pad radius (0.5mm) + track half-width (0.125mm) + clearance (0.2mm) = 0.825mm > 0.4743mm -> must reject!
    let blocked_snap = make_snapshot(make_board_with_obstacle(Some(Point::new(3 * MM, 1_500_000))));
    let mut r_blocked = Route::begin_on(blocked_snap, Start::Pad("U1.1"), None, None, settings.clone()).unwrap();
    let rej = r_blocked.step(target);
    match rej {
        Outcome::Rejected { blocker, furthest } => {
            assert!(blocker.actual < blocker.required, "expected clearance violation: {blocker:?}");
            assert_ne!(furthest, target);
        }
        other => panic!("expected rejection at arbitrary angle, got {other:?}"),
    }
    assert!(r_blocked.tracks.is_empty(), "rejected any-angle step must not leave pending tracks");

    // Place obstacle pad just outside required clearance at the same arbitrary angle:
    // At x = 3mm, line y = 1mm. Required center-to-center distance = 0.5 + 0.125 + 0.2 = 0.825mm.
    // Perpendicular offset of (0, +1.0mm) from (3mm, 1mm) gives perpendicular distance 1.0 * 3/sqrt(10) ≈ 0.9487mm > 0.825mm.
    let clear_snap = make_snapshot(make_board_with_obstacle(Some(Point::new(3 * MM, 2 * MM))));
    let mut r_clear = Route::begin_on(clear_snap, Start::Pad("U1.1"), None, None, settings).unwrap();
    let acc = r_clear.step(target);
    assert!(matches!(acc, Outcome::Accepted { head, .. } if head == target), "expected acceptance just outside clearance, got {acc:?}");
}

#[test]
fn walkaround_respects_any_angle_and_ortho90_when_unobstructed() {
    let snap = make_snapshot(make_board_with_obstacle(None));
    let target = Point::new(7 * MM, 3 * MM);

    let mut r_any = Route::begin_on(
        snap.clone(),
        Start::Pad("U1.1"),
        None,
        None,
        RouteSettings {
            conflict_mode: ConflictMode::Walkaround,
            corner_style: CornerStyle::AnyAngle,
            ..Default::default()
        },
    )
    .unwrap();
    assert!(matches!(r_any.step(target), Outcome::Accepted { head, .. } if head == target));
    assert_eq!(r_any.tracks.len(), 1);

    let mut r_ortho = Route::begin_on(
        snap,
        Start::Pad("U1.1"),
        None,
        None,
        RouteSettings {
            conflict_mode: ConflictMode::Walkaround,
            corner_style: CornerStyle::Ortho90,
            ..Default::default()
        },
    )
    .unwrap();
    assert!(matches!(r_ortho.step(target), Outcome::Accepted { head, .. } if head == target));
    assert_eq!(r_ortho.tracks.len(), 2);
    for tr in &r_ortho.tracks {
        let TrackGeom::Segment { a, b } = tr.geom else { panic!("expected segment") };
        assert!(ticad_route::corner::is_orthogonal(a, b));
    }
}

#[test]
fn check_item_has_exact_clearance_at_arbitrary_angle() {
    // Verify check_item directly against an arbitrary-angle track primitive (no 45-deg hull inflation).
    let b = make_board_with_obstacle(Some(Point::new(3 * MM, 2 * MM)));
    let snap = make_snapshot(b.clone());
    let idx: &CopperIndex = snap.index().unwrap();
    let r = Route::begin_on(
        snap.clone(),
        Start::Pad("U1.1"),
        None,
        None,
        RouteSettings { corner_style: CornerStyle::AnyAngle, ..Default::default() },
    )
    .unwrap();

    // Segment (0, 0) -> (6mm, 2mm): perpendicular distance to (3mm, 2mm) is 3/sqrt(10) mm ≈ 0.948683 mm.
    // Pad radius = 0.5mm, track half-width = 0.125mm => gap = 0.948683 - 0.625 = 0.323683 mm > 0.200 mm.
    let ok_prim = ticad_geom::prim::Prim::cap(Point::new(0, 0), Point::new(6 * MM, 2 * MM), r.width / 2);
    assert!(r.check_item(&b, idx, &ok_prim, &[LayerId::F_CU], false).is_none());

    // Segment (0, 0) -> (6mm, 2.5mm): at x=3mm, y=1.25mm, dy=0.75mm, perp = 0.75 * 6 / sqrt(42.25) ≈ 0.6923mm < 0.825mm.
    let bad_prim = ticad_geom::prim::Prim::cap(Point::new(0, 0), Point::new(6 * MM, 2_500_000), r.width / 2);
    assert!(r.check_item(&b, idx, &bad_prim, &[LayerId::F_CU], false).is_some());
}
