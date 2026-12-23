//! Acceptance tests for T3.013: corner fillets (REQ_RTE_086) and arc-to-segment conversion (REQ_RTE_087).

use std::sync::Arc;

use ticad_core::{new_uuid, Op, Snapshot};
use ticad_drc::DrcOptions;
use ticad_engine::Engine;
use ticad_geom::prim::ArcC;
use ticad_geom::CopperIndex;
use ticad_model::*;
use ticad_route::edit::fillet::{arcs_to_segments, arcs_to_segments_with_report, fillet, fillet_with_report};

const MM: Nm = 1_000_000;

fn clean_board() -> Board {
    let mut b = Board::new();
    for id in [LayerId::F_CU, LayerId::B_CU] {
        b.layers.push(LayerDef {
            id,
            kind: "signal".into(),
            user_name: None,
            function: None,
        });
    }
    b.intern_net("SIG");
    b.intern_net("OTHER");
    {
        let r = Arc::make_mut(&mut b.rules);
        r.clearance = 200_000;
        r.track_width = 250_000;
        r.min_track_width = 100_000;
    }
    b
}

fn board_with_tracks(tracks: Vec<Track>) -> Board {
    let mut b = clean_board();
    for t in tracks {
        b.tracks.push(t);
    }
    b
}

fn seg_track(a: Point, b: Point, net: NetId, locked: bool) -> Track {
    Track {
        geom: TrackGeom::Segment { a, b },
        width: 250_000,
        layer: LayerId::F_CU,
        net,
        locked,
        uuid: new_uuid(),
    }
}

fn make_snapshot(b: Board) -> Arc<Snapshot> {
    Arc::new(Snapshot::new(0, Arc::new(b)))
}

fn engine_with_tracks(tracks: Vec<Track>) -> Engine {
    let dir = std::env::temp_dir().join(format!("ticad_edit_fillet_{}", new_uuid()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("board.kicad_pcb");
    let mut e = Engine::new();
    e.new_board(&path, 2, &[], None).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    let ops: Vec<Op> = tracks.into_iter().map(Op::AddTrack).collect();
    if !ops.is_empty() {
        e.apply(ops).unwrap();
    }
    e
}

fn assert_arc_tangent(seg1: (Point, Point), arc: (Point, Point, Point), seg2: (Point, Point), expected_r: f64) {
    let (s_a, s_b) = seg1;
    let (a_start, a_mid, a_end) = arc;
    let (e_a, e_b) = seg2;

    assert_eq!(s_b, a_start, "first segment must meet arc start on integer grid");
    assert_eq!(a_end, e_a, "arc end must meet second segment on integer grid");

    let ac = ArcC::from_3pts(a_start.into(), a_mid.into(), a_end.into()).expect("valid arc");
    assert!((ac.r - expected_r).abs() < 10.0, "expected radius {expected_r}, got {}", ac.r);

    let u1x = (s_b.x - s_a.x) as f64;
    let u1y = (s_b.y - s_a.y) as f64;
    let len1 = u1x.hypot(u1y);
    let r1x = a_start.x as f64 - ac.c.x;
    let r1y = a_start.y as f64 - ac.c.y;
    let dot1 = (u1x * r1x + u1y * r1y).abs() / (len1 * ac.r);
    assert!(dot1 < 1e-4, "arc not tangent to incoming segment: normalized dot={dot1}");

    let u2x = (e_b.x - e_a.x) as f64;
    let u2y = (e_b.y - e_a.y) as f64;
    let len2 = u2x.hypot(u2y);
    let r2x = a_end.x as f64 - ac.c.x;
    let r2y = a_end.y as f64 - ac.c.y;
    let dot2 = (u2x * r2x + u2y * r2y).abs() / (len2 * ac.r);
    assert!(dot2 < 1e-4, "arc not tangent to outgoing segment: normalized dot={dot2}");
}

// req: REQ_RTE_086
#[test]
fn req_rte_086_fillet_is_tangent_and_clears_drc() {
    let t1 = seg_track(Point::new(0, 0), Point::new(10 * MM, 0), NetId(0), false);
    let t2 = seg_track(Point::new(10 * MM, 0), Point::new(10 * MM, 10 * MM), NetId(0), false);
    let sel = vec![t1.uuid.clone(), t2.uuid.clone()];

    let mut e = engine_with_tracks(vec![t1, t2]);
    let snap = e.snapshot().unwrap();

    let (ops, report) = fillet_with_report(&snap, &sel, 2 * MM);
    assert_eq!(report.applied, 1);
    assert!(report.skipped.is_empty(), "unexpected skips: {:?}", report.skipped);
    e.apply(ops).unwrap();

    let after = e.board().unwrap();
    let segs: Vec<_> = after
        .tracks
        .iter()
        .filter_map(|t| match t.geom {
            TrackGeom::Segment { a, b } => Some((a, b)),
            _ => None,
        })
        .collect();
    let arcs: Vec<_> = after
        .tracks
        .iter()
        .filter_map(|t| match t.geom {
            TrackGeom::Arc { start, mid, end } => Some((start, mid, end)),
            _ => None,
        })
        .collect();

    assert_eq!(segs.len(), 2, "expected 2 shortened segments");
    assert_eq!(arcs.len(), 1, "expected 1 tangent arc");

    let (s1, s2) = if segs[0].0 == Point::new(0, 0) {
        (segs[0], segs[1])
    } else {
        (segs[1], segs[0])
    };
    assert_arc_tangent(s1, arcs[0], s2, (2 * MM) as f64);

    // Must clear DRC cleanly.
    let idx = CopperIndex::build(after);
    let violations = ticad_drc::run(after, &idx, &DrcOptions::default());
    let track_violations: Vec<_> = violations
        .iter()
        .filter(|v| v.rule == "clearance" || v.rule.starts_with("track_"))
        .collect();
    assert!(track_violations.is_empty(), "expected no track/clearance DRC violations, got {track_violations:#?}");
}

// req: REQ_RTE_086
#[test]
fn req_rte_086_too_large_radius_skipped_with_reason() {
    // 1. Radius too large for segment length (2 mm segments, 5 mm radius).
    let t1 = seg_track(Point::new(0, 0), Point::new(2 * MM, 0), NetId(1), false);
    let t2 = seg_track(Point::new(2 * MM, 0), Point::new(2 * MM, 2 * MM), NetId(1), false);
    let sel = vec![t1.uuid.clone(), t2.uuid.clone()];
    let snap = make_snapshot(board_with_tracks(vec![t1, t2]));

    let (ops, report) = fillet_with_report(&snap, &sel, 5 * MM);
    assert!(ops.is_empty(), "expected no ops when radius does not fit");
    assert_eq!(report.applied, 0);
    assert_eq!(report.skipped.len(), 1);
    assert!(
        report.skipped[0].reason.to_lowercase().contains("fit")
            || report.skipped[0].reason.to_lowercase().contains("short")
            || report.skipped[0].reason.to_lowercase().contains("large"),
        "expected size/fit reason, got: {}",
        report.skipped[0].reason
    );

    // 2. Radius fits geometrically, but an obstacle on the inside of the bend causes region check failure.
    let t1 = seg_track(Point::new(0, 0), Point::new(10 * MM, 0), NetId(1), false);
    let t2 = seg_track(Point::new(10 * MM, 0), Point::new(10 * MM, 10 * MM), NetId(1), false);
    // Place an OTHER-net track right where the 3 mm fillet arc will swing through (center (7mm, 3mm), r=3mm).
    let blocker = seg_track(Point::new(8 * MM, MM), Point::new(10 * MM, MM), NetId(2), false);
    let sel2 = vec![t1.uuid.clone(), t2.uuid.clone()];
    let snap2 = make_snapshot(board_with_tracks(vec![t1, t2, blocker]));

    let (ops2, report2) = fillet_with_report(&snap2, &sel2, 3 * MM);
    assert!(ops2.is_empty(), "expected no ops when arc violates clearance/region check");
    assert_eq!(report2.applied, 0);
    assert_eq!(report2.skipped.len(), 1);
    assert!(
        report2.skipped[0].reason.to_lowercase().contains("clearance")
            || report2.skipped[0].reason.to_lowercase().contains("region")
            || report2.skipped[0].reason.to_lowercase().contains("keepout"),
        "expected region/clearance skip reason, got: {}",
        report2.skipped[0].reason
    );
}

// req: REQ_RTE_087
#[test]
fn req_rte_087_arc_back_to_corner_restores_segments() {
    let corner = Point::new(10 * MM, 0);
    let t1 = seg_track(Point::new(0, 0), corner, NetId(0), false);
    let t2 = seg_track(corner, Point::new(10 * MM, 10 * MM), NetId(0), false);
    let sel = vec![t1.uuid.clone(), t2.uuid.clone()];

    let mut e = engine_with_tracks(vec![t1, t2]);

    let snap1 = e.snapshot().unwrap();
    let ops = fillet(&snap1, &sel, 2 * MM);
    assert!(!ops.is_empty());
    e.apply(ops).unwrap();

    // Select the arc and convert it back to segments.
    let arc_uuids: Vec<String> = e
        .board()
        .unwrap()
        .tracks
        .iter()
        .filter(|t| matches!(t.geom, TrackGeom::Arc { .. }))
        .map(|t| t.uuid.clone())
        .collect();
    assert_eq!(arc_uuids.len(), 1);

    let snap2 = e.snapshot().unwrap();
    let (unfillet_ops, unfillet_report) = arcs_to_segments_with_report(&snap2, &arc_uuids);
    assert_eq!(unfillet_report.applied, 1);
    assert!(unfillet_report.skipped.is_empty());
    e.apply(unfillet_ops).unwrap();

    let after = e.board().unwrap();
    assert!(
        after.tracks.iter().all(|t| matches!(t.geom, TrackGeom::Segment { .. })),
        "all tracks must be straight segments after unfillet"
    );
    assert_eq!(after.tracks.len(), 4, "2 original shortened segments + 2 restored corner segments");

    // Two segments must meet at the tangent intersection (within 1 nm of original corner).
    let at_corner: Vec<&Track> = after
        .tracks
        .iter()
        .filter(|t| {
            let (a, b) = t.endpoints();
            (a.x - corner.x).abs() <= 1 && (a.y - corner.y).abs() <= 1
                || (b.x - corner.x).abs() <= 1 && (b.y - corner.y).abs() <= 1
        })
        .collect();
    assert_eq!(at_corner.len(), 2, "expected 2 segments meeting at tangent intersection");
}

#[test]
fn fillet_multi_corner_is_one_undo_step_and_skips_locked() {
    // Polyline with 2 corners: (0,0) -> (10,0) -> (10,10) -> (20,10)
    let p1 = seg_track(Point::new(0, 0), Point::new(10 * MM, 0), NetId(0), false);
    let p2 = seg_track(Point::new(10 * MM, 0), Point::new(10 * MM, 10 * MM), NetId(0), false);
    let p3 = seg_track(Point::new(10 * MM, 10 * MM), Point::new(20 * MM, 10 * MM), NetId(0), false);
    // Locked corner: (0,20) -> (10,20) -> (10,30)
    let l1 = seg_track(Point::new(0, 20 * MM), Point::new(10 * MM, 20 * MM), NetId(0), true);
    let l2 = seg_track(Point::new(10 * MM, 20 * MM), Point::new(10 * MM, 30 * MM), NetId(0), false);

    let sel = vec![
        p1.uuid.clone(),
        p2.uuid.clone(),
        p3.uuid.clone(),
        l1.uuid.clone(),
        l2.uuid.clone(),
    ];
    let mut e = engine_with_tracks(vec![p1, p2, p3, l1.clone(), l2.clone()]);
    let orig_count = e.board().unwrap().tracks.len();

    let snap = e.snapshot().unwrap();
    let (ops, report) = fillet_with_report(&snap, &sel, 2 * MM);
    assert_eq!(report.applied, 2, "expected 2 unlocked corners filleted");
    assert_eq!(report.skipped.len(), 1, "expected 1 locked corner skipped");
    assert!(report.skipped[0].reason.to_lowercase().contains("locked"));

    e.apply(ops).unwrap();
    let after = e.board().unwrap();
    let arc_count = after
        .tracks
        .iter()
        .filter(|t| matches!(t.geom, TrackGeom::Arc { .. }))
        .count();
    assert_eq!(arc_count, 2);
    assert!(after.tracks.iter().any(|t| t.uuid == l1.uuid));
    assert!(after.tracks.iter().any(|t| t.uuid == l2.uuid));

    // One undo step restores all tracks.
    e.undo().unwrap();
    assert_eq!(e.board().unwrap().tracks.len(), orig_count);
    assert!(e
        .board()
        .unwrap()
        .tracks
        .iter()
        .all(|t| matches!(t.geom, TrackGeom::Segment { .. })));

    // Locked arc is also skipped by arcs_to_segments.
    let locked_arc = Track {
        geom: TrackGeom::Arc {
            start: Point::new(0, 2 * MM),
            mid: Point::new(600_000, 1_400_000),
            end: Point::new(2 * MM, 0),
        },
        width: 250_000,
        layer: LayerId::F_CU,
        net: NetId(1),
        locked: true,
        uuid: new_uuid(),
    };
    let locked_uuid = locked_arc.uuid.clone();
    let snap_locked = make_snapshot(board_with_tracks(vec![locked_arc]));
    let (u_ops, u_rep) = arcs_to_segments_with_report(&snap_locked, &[locked_uuid]);
    assert!(u_ops.is_empty());
    assert_eq!(u_rep.skipped.len(), 1);
    assert!(u_rep.skipped[0].reason.to_lowercase().contains("locked"));
    assert!(arcs_to_segments(&snap_locked, &[]).is_empty());
}

#[test]
fn pad_at_corner_skipped_with_reason() {
    let corner = Point::new(10 * MM, 0);
    let t1 = seg_track(Point::new(0, 0), corner, NetId(1), false);
    let t2 = seg_track(corner, Point::new(10 * MM, 10 * MM), NetId(1), false);
    let sel = vec![t1.uuid.clone(), t2.uuid.clone()];

    let mut b = board_with_tracks(vec![t1, t2]);
    let pad = Pad {
        number: "1".into(),
        kind: PadKind::Smd,
        shape: PadShape::Rect,
        pos: corner,
        angle: 0.0,
        size: (800_000, 800_000),
        drill: None,
        layers: LayerSet::single(LayerId::F_CU),
        net: NetId(1),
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
        uuid: new_uuid(),
    };
    b.footprints.push(Footprint {
        lib_id: "Test:R".into(),
        reference: "R1".into(),
        value: "1k".into(),
        pos: corner,
        angle: 0.0,
        layer: LayerId::F_CU,
        locked: false,
        pads: vec![pad],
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
        uuid: new_uuid(),
    });

    let snap = make_snapshot(b);
    let (ops, report) = fillet_with_report(&snap, &sel, 2 * MM);
    assert!(ops.is_empty(), "expected no ops when a pad sits at the corner");
    assert_eq!(report.applied, 0);
    assert_eq!(report.skipped.len(), 1);
    assert_eq!(report.skipped[0].at, corner);
    assert!(
        report.skipped[0].reason.to_lowercase().contains("pad"),
        "expected pad skip reason, got: {}",
        report.skipped[0].reason
    );
}

#[test]
fn consumed_shared_segment_reports_skip() {
    // Three segments with two corners: (0,0) -> (10,0) -> (10,2) -> (20,2).
    // A 2 mm radius fillet at (10,0) consumes the entire 2 mm middle segment,
    // so the second corner at (10,2) must be reported in report.skipped.
    let s1 = seg_track(Point::new(0, 0), Point::new(10 * MM, 0), NetId(1), false);
    let s2 = seg_track(Point::new(10 * MM, 0), Point::new(10 * MM, 2 * MM), NetId(1), false);
    let s3 = seg_track(Point::new(10 * MM, 2 * MM), Point::new(20 * MM, 2 * MM), NetId(1), false);
    let sel = vec![s1.uuid.clone(), s2.uuid.clone(), s3.uuid.clone()];

    let snap = make_snapshot(board_with_tracks(vec![s1, s2, s3]));
    let (ops, report) = fillet_with_report(&snap, &sel, 2 * MM);
    assert!(!ops.is_empty());
    assert_eq!(report.applied, 1);
    assert_eq!(report.skipped.len(), 1);
    assert_eq!(report.skipped[0].at, Point::new(10 * MM, 2 * MM));
}

#[test]
fn unfillet_skips_when_restored_corner_violates_clearance() {
    // 90-degree arc from (8mm, 0) to (10mm, 2mm), center (8mm, 2mm), r = 2mm.
    // Its restored corner is at (10mm, 0), which sticks out beyond the arc.
    // Place an OTHER-net track right at (10mm, 0) -> (12mm, 0) so the restored corner collides.
    let arc = Track {
        geom: TrackGeom::Arc {
            start: Point::new(8 * MM, 0),
            mid: Point::new(9_414_214, 585_786),
            end: Point::new(10 * MM, 2 * MM),
        },
        width: 250_000,
        layer: LayerId::F_CU,
        net: NetId(1),
        locked: false,
        uuid: new_uuid(),
    };
    let blocker = seg_track(Point::new(10 * MM, 0), Point::new(12 * MM, 0), NetId(2), false);
    let sel = vec![arc.uuid.clone()];

    let snap = make_snapshot(board_with_tracks(vec![arc, blocker]));
    let (ops, report) = arcs_to_segments_with_report(&snap, &sel);
    assert!(ops.is_empty(), "expected no ops when restored corner violates clearance");
    assert_eq!(report.applied, 0);
    assert_eq!(report.skipped.len(), 1);
    assert!(
        report.skipped[0].reason.to_lowercase().contains("clearance"),
        "expected clearance skip reason, got: {}",
        report.skipped[0].reason
    );
}
