use std::sync::Arc;
use ticad_core::{snapshot::Part, Session, Snapshot};
use ticad_drc::{checks::clearance::copper_clearance, DrcOptions};
use ticad_geom::CopperIndex;
use ticad_model::*;
use ticad_route::{ConflictMode, CornerStyle, Outcome, Route, RouteSettings, Start};

const MM: Nm = 1_000_000;

fn make_pad(num: &str, pos: Point, net: NetId) -> Pad {
    Pad {
        number: num.into(),
        kind: PadKind::ThruHole,
        shape: PadShape::Circle,
        pos,
        angle: 0.0,
        size: (1_200_000, 1_200_000),
        drill: Some(Drill { size: (600_000, 600_000), offset: Point::new(0, 0), info: Default::default() }),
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
        uuid: format!("pad-{num}"),
    }
}

fn make_fp(reference: &str, pos: Point, pads: Vec<Pad>) -> Footprint {
    Footprint {
        lib_id: "Test:R".into(),
        reference: reference.into(),
        value: "R".into(),
        pos,
        angle: 0.0,
        layer: LayerId::F_CU,
        locked: false,
        pads,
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
        overrides: Default::default(),
        sheet_path: String::new(),
        symbol_path: String::new(),
        embed_orientation: None,
        uuid: format!("fp-{reference}"),
    }
}

/// Board with U1.1 at (0,0) and U1.2 at (20mm,0) on net A,
/// plus two obstacle pads U2.1 at (6mm,0) and U3.1 at (14mm,0) on net B.
fn obstacle_board() -> Board {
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

    b.footprints.push(make_fp(
        "U1",
        Point::new(0, 0),
        vec![
            make_pad("1", Point::new(0, 0), net_a),
            make_pad("2", Point::new(20 * MM, 0), net_a),
        ],
    ));
    b.footprints.push(make_fp(
        "U2",
        Point::new(6 * MM, 0),
        vec![make_pad("1", Point::new(6 * MM, 0), net_b)],
    ));
    b.footprints.push(make_fp(
        "U3",
        Point::new(14 * MM, 0),
        vec![make_pad("1", Point::new(14 * MM, 0), net_b)],
    ));

    // Large board outline enclosing everything so edge checks pass.
    let pts = [
        Point::new(-10 * MM, -10 * MM),
        Point::new(30 * MM, -10 * MM),
        Point::new(30 * MM, 10 * MM),
        Point::new(-10 * MM, 10 * MM),
    ];
    for w in 0..4 {
        b.graphics.push(Graphic {
            geom: GraphicGeom::Simple(Shape::Segment { a: pts[w], b: pts[(w + 1) % 4] }),
            width: 100_000,
            layer: LayerId::EDGE_CUTS,
            net: NetId::NONE,
            filled: false,
            uuid: format!("edge-{w}"),
        });
    }
    b
}

fn snap_of(b: Board) -> Arc<Snapshot> {
    let idx = Arc::new(CopperIndex::build(&b));
    let s = Snapshot::new(0, Arc::new(b));
    Arc::new(s.with_part(s.rev, Part::Index(idx)))
}

// req: REQ_RTE_002
#[test]
fn req_rte_002_ignore_mode_places_track_as_drawn_and_marks_each_violation() {
    let b = obstacle_board();
    let snap = snap_of(b.clone());
    let settings = RouteSettings {
        conflict_mode: ConflictMode::Ignore,
        corner_style: CornerStyle::AnyAngle,
        ..RouteSettings::default()
    };
    let mut r = Route::begin_on(snap, Start::Pad("U1.1"), None, None, settings).unwrap();
    let target = Point::new(20 * MM, 0);

    // Preview must also succeed with the segment as drawn.
    let preview = r.preview(target).expect("ignore mode preview should succeed");
    assert_eq!(preview.len(), 1);
    assert_eq!(preview[0].endpoints(), (Point::new(0, 0), target));

    // Step places the track as drawn through both U2.1 and U3.1 and marks both violations.
    let out = r.step(target);
    assert!(matches!(out, Outcome::Accepted { head, .. } if head == target), "got {out:?}");
    assert_eq!(r.tracks.len(), 1);
    assert_eq!(r.tracks[0].endpoints(), (Point::new(0, 0), target));

    let marked = r.violations();
    assert_eq!(marked.len(), 2, "expected 2 marked violations (U2.1 and U3.1), got {marked:?}");

    // Commit and run DRC: violations made in ignore mode must equal those DRC reports after commit.
    let mut sess = Session::from_snapshot(&snap_of(b), None);
    sess.apply(r.commit_ops()).unwrap();
    let idx = CopperIndex::build(&sess.board);
    let drc = copper_clearance(&sess.board, &idx, &DrcOptions::default());
    assert_eq!(drc.len(), marked.len(), "DRC reported {} violations vs {} marked", drc.len(), marked.len());
    for m in &marked {
        let item = m.item.expect("marked violation must reference blocking item");
        assert!(
            drc.iter().any(|v| v.items.contains(&item)),
            "DRC missing violation for item {item:?}"
        );
    }
}

// req: REQ_RTE_007
#[test]
fn req_rte_007_stop_mode_ends_at_last_legal_point_before_first_obstacle() {
    let b = obstacle_board();
    let snap = snap_of(b.clone());
    let settings = RouteSettings {
        conflict_mode: ConflictMode::Stop,
        corner_style: CornerStyle::AnyAngle,
        ..RouteSettings::default()
    };
    let mut r = Route::begin_on(snap, Start::Pad("U1.1"), None, None, settings).unwrap();
    let target = Point::new(20 * MM, 0);

    let out = r.step(target);
    let head = match out {
        Outcome::Accepted { head, .. } => head,
        other => panic!("expected Accepted in stop mode, got {other:?}"),
    };

    // U2.1 is at x=6mm with radius 0.6mm, track half-width 0.125mm, clearance 0.2mm ->
    // min center x of obstacle edge is 6.0 - (0.6 + 0.2 + 0.125) = 5.075mm.
    assert!(head.x > 4 * MM && head.x < 6 * MM, "stopped head x={} should be just before U2.1", head.x);
    assert_eq!(head.y, 0);
    assert_eq!(r.tracks.len(), 1);
    assert_eq!(r.tracks[0].endpoints(), (Point::new(0, 0), head));

    // Committed stopped track must have 0 DRC violations.
    let mut sess = Session::from_snapshot(&snap_of(b), None);
    sess.apply(r.commit_ops()).unwrap();
    let idx = CopperIndex::build(&sess.board);
    let drc = copper_clearance(&sess.board, &idx, &DrcOptions::default());
    assert!(drc.is_empty(), "stop mode created DRC violations: {drc:?}");
}

// req: REQ_RTE_008
#[test]
fn req_rte_008_mode_switched_during_route_with_pending_segments_kept() {
    let b = obstacle_board();
    let snap = snap_of(b);
    let settings = RouteSettings {
        conflict_mode: ConflictMode::Reject,
        corner_style: CornerStyle::AnyAngle,
        ..RouteSettings::default()
    };
    let mut r = Route::begin_on(snap, Start::Pad("U1.1"), None, None, settings).unwrap();

    // Place a legal pending segment first.
    let p1 = Point::new(0, 3 * MM);
    assert!(matches!(r.step(p1), Outcome::Accepted { head, .. } if head == p1));
    assert_eq!(r.tracks.len(), 1);

    // Cycle through the fixed order: Reject -> Stop -> Ignore -> Walkaround -> Shove -> Reject.
    let expected = [
        ConflictMode::Stop,
        ConflictMode::Ignore,
        ConflictMode::Walkaround,
        ConflictMode::Shove,
        ConflictMode::Reject,
    ];
    for exp in expected {
        let next = r.next_conflict_mode();
        assert_eq!(next, exp);
        assert_eq!(r.settings.conflict_mode, exp);
        assert_eq!(r.tracks.len(), 1, "pending segments must be kept on mode cycle");
        assert_eq!(r.head, p1, "route head must be kept on mode cycle");
    }

    // Switch to Ignore while keeping pending segment and route through obstacle.
    r.set_conflict_mode(ConflictMode::Ignore);
    assert_eq!(r.tracks.len(), 1);
    let p2 = Point::new(6 * MM, 0);
    assert!(matches!(r.step(p2), Outcome::Accepted { head, .. } if head == p2));
    assert_eq!(r.tracks.len(), 2);
    assert_eq!(r.tracks[0].endpoints(), (Point::new(0, 0), p1));
    assert_eq!(r.tracks[1].endpoints(), (p1, p2));
}
