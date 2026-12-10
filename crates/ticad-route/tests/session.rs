use std::path::Path;
use std::sync::Arc;
use ticad_core::{snapshot::Part, Snapshot};
use ticad_geom::CopperIndex;
use ticad_model::*;
use ticad_route::{CornerStyle, Outcome, Route, RouteSettings, Start};

const MM: Nm = 1_000_000;

fn two_net_board() -> Board {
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

    let make_pad = |num: &str, pos: Point, net: NetId| Pad {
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
        fab_property: Default::default(),
        uuid: format!("p-{num}"),
    };

    // U1.1 at (0, 0) on net A, U1.2 at (10mm, 0) on net A (unconnected -> ratsnest line).
    // U2.1 at (5mm, 0) on net B (obstacle in the middle).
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
            make_pad("2", Point::new(10 * MM, 0), net_a),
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
    b.footprints.push(Footprint {
        lib_id: "Test:R".into(),
        reference: "U2".into(),
        value: "R".into(),
        pos: Point::new(5 * MM, 0),
        angle: 0.0,
        layer: LayerId::F_CU,
        locked: false,
        pads: vec![make_pad("1", Point::new(5 * MM, 0), net_b)],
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

    // Existing track of net A from (0, 5mm) to (2mm, 5mm).
    b.tracks.push(Track {
        geom: TrackGeom::Segment { a: Point::new(0, 5 * MM), b: Point::new(2 * MM, 5 * MM) },
        width: 250_000,
        layer: LayerId::F_CU,
        net: net_a,
        locked: false,
        uuid: "ta".into(),
    });

    // Existing via of net A at (0, 8mm).
    b.vias.push(Via {
        pos: Point::new(0, 8 * MM),
        size: 600_000,
        drill: 300_000,
        layers: (LayerId::F_CU, LayerId::B_CU),
        net: net_a,
        locked: false,
        unused: Default::default(),
        padstack: Default::default(),
        uuid: "va".into(),
        drill_info: Default::default(),
    });

    b
}

fn make_snapshot(b: Board) -> Arc<Snapshot> {
    let idx = Arc::new(CopperIndex::build(&b));
    let conn = Arc::new(ticad_conn::compute(&b, &idx));
    let snap = Snapshot::new(1, Arc::new(b))
        .with_part(1, Part::Index(idx))
        .with_part(1, Part::Connectivity(conn));
    Arc::new(snap)
}

// req: REQ_RTE_001
#[test]
fn req_rte_001_route_from_pad_via_track_end_and_ratsnest_with_rule_checked_preview() {
    let snap = make_snapshot(two_net_board());
    let settings = RouteSettings::default();

    // 1. Start from a pad and preview/step into an obstacle (U2.1 at (5mm, 0)).
    let mut r_pad = Route::begin_on(snap.clone(), Start::Pad("U1.1"), None, None, settings.clone()).unwrap();
    assert_eq!(r_pad.head, Point::new(0, 0));

    // Legal preview to (0, 3mm).
    let prev_ok = r_pad.preview(Point::new(0, 3 * MM)).expect("clear path should preview ok");
    assert_eq!(prev_ok.len(), 1);
    assert_eq!(r_pad.head, Point::new(0, 0), "preview must not advance head");

    // Obstacle preview straight through U2.1 at (5mm, 0) to (10mm, 0).
    let (blocker, furthest) = r_pad.preview(Point::new(10 * MM, 0)).expect_err("path through U2.1 must be rejected");
    assert!(blocker.item.is_some(), "blocker must name the blocking item");
    assert!(blocker.actual < blocker.required, "actual {} < required {}", blocker.actual, blocker.required);
    assert!(furthest.x > 0 && furthest.x < 5 * MM, "furthest {furthest} should stop before obstacle");

    // Same rejection from step(), leaving head unchanged.
    match r_pad.step(Point::new(10 * MM, 0)) {
        Outcome::Rejected { blocker: b2, furthest: f2 } => {
            assert_eq!(b2.item, blocker.item);
            assert_eq!(f2, furthest);
            assert_eq!(r_pad.head, Point::new(0, 0));
        }
        other => panic!("expected rejection, got {other:?}"),
    }

    // 2. Start from a via.
    let r_via = Route::begin_on(snap.clone(), Start::Via { index: 0, layer: None }, None, None, settings.clone()).unwrap();
    assert_eq!(r_via.head, Point::new(0, 8 * MM));
    assert_eq!(r_via.net, snap.board.net("A").unwrap());

    // 3. Start from a track end (b end of track 0 at (2mm, 5mm)).
    let r_trk = Route::begin_on(snap.clone(), Start::TrackEnd { index: 0, at_b: true }, None, None, settings.clone()).unwrap();
    assert_eq!(r_trk.head, Point::new(2 * MM, 5 * MM));
    assert_eq!(r_trk.layer, LayerId::F_CU);

    // 4. Start from a ratsnest line (pick the edge touching U1.2 at (10mm, 0)).
    let rn = &snap.connectivity().unwrap().ratsnest;
    let rn_idx = rn
        .iter()
        .position(|e| e.a == Point::new(10 * MM, 0) || e.b == Point::new(10 * MM, 0))
        .expect("ratsnest edge to U1.2");
    let r_rn = Route::begin_on(snap.clone(), Start::Ratsnest { index: rn_idx, near: Point::new(9 * MM, 0) }, None, None, settings).unwrap();
    assert_eq!(r_rn.head, Point::new(10 * MM, 0));
    assert_eq!(r_rn.net, snap.board.net("A").unwrap());
}

// req: REQ_RTE_009
#[test]
fn req_rte_009_segments_are_multiples_of_45_degrees_by_default() {
    let settings = RouteSettings::default();
    assert_eq!(settings.corner_style, CornerStyle::Deg45);

    let snap = make_snapshot(two_net_board());
    let mut r = Route::begin_on(snap, Start::Pad("U1.1"), None, None, settings).unwrap();

    // Route to a non-octilinear point (6mm, 2mm) from (0, 0).
    let target = Point::new(6 * MM, 2 * MM);
    let out = r.step(target);
    assert!(matches!(out, Outcome::Accepted { head, .. } if head == target), "got {out:?}");
    assert_eq!(r.tracks.len(), 2, "expected 2 segments for non-45 target");

    for tr in &r.tracks {
        let TrackGeom::Segment { a, b } = tr.geom else { panic!("expected segment") };
        let dx = (b.x - a.x).abs();
        let dy = (b.y - a.y).abs();
        assert!(dx == 0 || dy == 0 || dx == dy, "segment {a} -> {b} is not a multiple of 45 degrees");
    }
}

// req: REQ_RTE_022
#[test]
fn req_rte_022_undo_removes_last_segment_and_session_continues() {
    let snap = make_snapshot(two_net_board());
    let settings = RouteSettings {
        optimiser_effort: ticad_route::OptimiserEffort::Off,
        ..Default::default()
    };
    let mut r = Route::begin_on(snap, Start::Pad("U1.1"), None, None, settings).unwrap();

    let p1 = Point::new(0, 3 * MM);
    let p2 = Point::new(3 * MM, 3 * MM);
    let p3 = Point::new(3 * MM, 6 * MM);

    assert!(matches!(r.step(p1), Outcome::Accepted { .. }));
    assert!(matches!(r.step(p2), Outcome::Accepted { .. }));
    assert_eq!(r.head, p2);
    assert_eq!(r.tracks.len(), 2);

    // Undo the last segment without leaving the session.
    let undone = r.undo(1);
    assert_eq!(undone, 1);
    assert_eq!(r.head, p1);
    assert_eq!(r.tracks.len(), 1);

    // Continue routing from p1 to p3.
    assert!(matches!(r.step(p3), Outcome::Accepted { head, .. } if head == p3));
    assert_eq!(r.head, p3);
    assert_eq!(r.tracks.len(), 2);
    assert_eq!(r.commit_ops().len(), 2);
}

#[test]
fn oracle_replay_on_corpus_board_has_no_false_rejection() {
    let p = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/boards/multichannel/multichannel_mixer.kicad_pcb");
    let (orig, _) = ticad_model::load(&p).unwrap();
    // Pick a routed net and replay its tracks on a copy with that net's tracks removed.
    assert!(!orig.tracks.is_empty(), "corpus board has tracks");
    let net_id = orig.tracks[0].net;
    let net_name = orig.net_name(net_id).to_owned();
    let orig_tracks: Vec<Track> = orig.tracks.iter().filter(|t| t.net == net_id).cloned().collect();

    let mut stripped = orig.clone();
    stripped.tracks.retain(|t| t.net != net_id);
    let snap = make_snapshot(stripped);
    let idx = snap.index().unwrap();

    for t in &orig_tracks {
        if let TrackGeom::Segment { a, b } = t.geom {
            let mut r = Route::begin_on(
                snap.clone(),
                Start::Point { at: a, layer: t.layer, net: Some(&net_name) },
                Some(t.layer),
                Some(t.width),
                RouteSettings::default(),
            )
            .unwrap();
            let out = r.to(&snap.board, idx, b);
            assert!(matches!(out, Outcome::Accepted { .. }), "false rejection replaying {a} -> {b} on {}: {out:?}", t.layer);
        }
    }
}
