use std::sync::Arc;
use ticad_core::{snapshot::Part, Op, Session, Snapshot};
use ticad_geom::{CopperIndex, ItemRef};
use ticad_model::*;
use ticad_route::{Route, RouteSettings, Start};

const MM: Nm = 1_000_000;

fn make_pad(num: &str, pos: Point, net: NetId, layers: LayerSet) -> Pad {
    Pad {
        number: num.into(),
        kind: if layers.contains(LayerId::F_CU) && layers.contains(LayerId::B_CU) {
            PadKind::ThruHole
        } else {
            PadKind::Smd
        },
        shape: PadShape::Circle,
        pos,
        angle: 0.0,
        size: (1_200_000, 1_200_000),
        drill: if layers.contains(LayerId::F_CU) && layers.contains(LayerId::B_CU) {
            Some(Drill { size: (600_000, 600_000), offset: Point::new(0, 0), info: Default::default() })
        } else {
            None
        },
        layers,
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
        uuid: format!("pad-{num}-{}", pos.x),
    }
}

fn make_footprint(reference: &str, pads: Vec<Pad>, uuid: &str) -> Footprint {
    Footprint {
        lib_id: "Test:R".into(),
        reference: reference.into(),
        value: "R".into(),
        pos: Point::new(0, 0),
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
        embed_orientation: None,
        overrides: Default::default(),
        sheet_path: String::new(),
        symbol_path: String::new(),
        uuid: uuid.into(),
    }
}

fn make_track(a: Point, b: Point, layer: LayerId, net: NetId, uuid: &str) -> Track {
    Track {
        geom: TrackGeom::Segment { a, b },
        width: 250_000,
        layer,
        net,
        locked: false,
        uuid: uuid.into(),
    }
}

fn base_board() -> Board {
    let mut b = Board::new();
    for id in [LayerId::F_CU, LayerId::B_CU] {
        b.layers.push(LayerDef { id, kind: "signal".into(), user_name: None, function: None });
    }
    {
        let r = Arc::make_mut(&mut b.rules);
        r.clearance = 200_000;
        r.track_width = 250_000;
        r.min_track_width = 100_000;
        r.min_via_diameter = 600_000;
        r.min_through_hole = 300_000;
        r.min_annular_ring = 150_000;
    }
    b
}

fn make_snapshot(b: Board) -> Arc<Snapshot> {
    let idx = Arc::new(CopperIndex::build(&b));
    let conn = Arc::new(ticad_conn::compute(&b, &idx));
    let snap = Snapshot::new(0, Arc::new(b));
    let snap = snap.with_part(snap.rev, Part::Index(idx));
    Arc::new(snap.with_part(snap.rev, Part::Connectivity(conn)))
}

// req: REQ_RTE_026
#[test]
fn req_rte_026_route_started_from_ratsnest_track_middle_track_end_and_free_space() {
    let mut b = base_board();
    let net_a = b.intern_net("A");
    let net_b = b.intern_net("B");
    let both = LayerSet::single(LayerId::F_CU).union(LayerSet::single(LayerId::B_CU));

    b.footprints.push(make_footprint(
        "U1",
        vec![
            make_pad("1", Point::new(0, 0), net_a, both),
            make_pad("2", Point::new(10 * MM, 0), net_a, both),
        ],
        "u1",
    ));
    b.footprints.push(make_footprint(
        "U2",
        vec![make_pad("1", Point::new(0, 10 * MM), net_b, both)],
        "u2",
    ));

    // Existing track on net A from (0, 0) to (6mm, 0).
    b.tracks.push(make_track(Point::new(0, 0), Point::new(6 * MM, 0), LayerId::F_CU, net_a, "trk-0"));

    let snap = make_snapshot(b.clone());
    let settings = RouteSettings::default();

    // 1. Start from a ratsnest line: picks nearer end.
    let rn = &snap.connectivity().unwrap().ratsnest;
    let rn_idx = rn.iter().position(|e| e.net == net_a).expect("ratsnest edge for net A");
    let edge = &rn[rn_idx];
    let r_rn_a = Route::begin_on(
        snap.clone(),
        Start::Ratsnest { index: rn_idx, near: edge.a },
        None,
        None,
        settings.clone(),
    )
    .unwrap();
    assert_eq!(r_rn_a.head, edge.a);
    let r_rn_b = Route::begin_on(
        snap.clone(),
        Start::Ratsnest { index: rn_idx, near: edge.b },
        None,
        None,
        settings.clone(),
    )
    .unwrap();
    assert_eq!(r_rn_b.head, edge.b);

    // 2. Start from the end of an existing track.
    let r_end = Route::begin_on(
        snap.clone(),
        Start::TrackEnd { index: 0, at_b: true },
        None,
        None,
        settings.clone(),
    )
    .unwrap();
    assert_eq!(r_end.head, Point::new(6 * MM, 0));
    assert_eq!(r_end.net, net_a);

    // 3. Start from the middle of an existing track: splits the track on commit and undoes cleanly.
    let mut r_mid = Route::begin_on(
        snap.clone(),
        Start::Track { index: 0, at: Point::new(3 * MM, 100_000) },
        None,
        None,
        settings.clone(),
    )
    .unwrap();
    assert_eq!(r_mid.head, Point::new(3 * MM, 0));
    assert_eq!(r_mid.net, net_a);
    let out = r_mid.step(Point::new(3 * MM, 4 * MM));
    assert!(matches!(out, ticad_route::Outcome::Accepted { .. }), "got {out:?}");
    let ops = r_mid.commit_ops();
    assert!(
        ops.iter().any(|op| matches!(op, Op::RemoveTrack { uuid } if uuid == "trk-0")),
        "commit must split existing track"
    );

    let mut sess = Session::from_snapshot(&snap, None);
    sess.apply(ops).unwrap();
    let b_after = &sess.snapshot().board;
    assert_eq!(b_after.tracks.len(), 3, "two split halves + new branch");
    assert!(b_after.tracks.iter().any(|t| matches!(t.geom, TrackGeom::Segment { a, b } if a == Point::new(0, 0) && b == Point::new(3 * MM, 0))));
    assert!(b_after.tracks.iter().any(|t| matches!(t.geom, TrackGeom::Segment { a, b } if a == Point::new(3 * MM, 0) && b == Point::new(6 * MM, 0))));
    assert!(b_after.tracks.iter().any(|t| matches!(t.geom, TrackGeom::Segment { a, b } if a == Point::new(3 * MM, 0) && b == Point::new(3 * MM, 4 * MM))));
    assert!(sess.undo_for(0).unwrap());
    let b_undo = &sess.snapshot().board;
    assert_eq!(b_undo.tracks.len(), 1, "undo restores original unsplit track");
    assert_eq!(b_undo.tracks[0].uuid, "trk-0");

    // 4. Start from free space on an unassigned net.
    let mut r_free = Route::begin_on(
        snap,
        Start::Point { at: Point::new(20 * MM, 20 * MM), layer: LayerId::F_CU, net: None },
        None,
        None,
        settings,
    )
    .unwrap();
    assert_eq!(r_free.net, NetId::NONE);
    assert_eq!(r_free.head, Point::new(20 * MM, 20 * MM));
    let out_free = r_free.step(Point::new(25 * MM, 20 * MM));
    assert!(matches!(out_free, ticad_route::Outcome::Accepted { .. }), "got {out_free:?}");
    assert_eq!(r_free.tracks[0].net, NetId::NONE);
}

// req: REQ_RTE_024
#[test]
fn req_rte_024_route_end_snaps_to_nearest_unconnected_same_net_pad_or_track() {
    let mut b = base_board();
    let net_a = b.intern_net("A");
    let net_b = b.intern_net("B");
    let fcu = LayerSet::single(LayerId::F_CU);
    let both = fcu.union(LayerSet::single(LayerId::B_CU));

    b.footprints.push(make_footprint(
        "U1",
        vec![
            make_pad("1", Point::new(0, 0), net_a, both),
            make_pad("2", Point::new(10 * MM, 0), net_a, both),
        ],
        "u1",
    ));
    b.footprints.push(make_footprint(
        "U2",
        vec![make_pad("1", Point::new(6 * MM, 0), net_b, both)],
        "u2",
    ));

    // Track 0: already connected to U1.1 on net A.
    b.tracks.push(make_track(Point::new(0, 0), Point::new(0, 3 * MM), LayerId::F_CU, net_a, "trk-conn"));
    // Track 1: unconnected track on net A, F.Cu.
    b.tracks.push(make_track(Point::new(10 * MM, 5 * MM), Point::new(15 * MM, 5 * MM), LayerId::F_CU, net_a, "trk-unconn"));
    // Track 2: unconnected track on net A, B.Cu (different layer from active route).
    b.tracks.push(make_track(Point::new(10 * MM, 2 * MM), Point::new(15 * MM, 2 * MM), LayerId::B_CU, net_a, "trk-bcu"));

    let snap = make_snapshot(b);
    let r = Route::begin_on(snap, Start::Pad("U1.1"), None, None, RouteSettings::default()).unwrap();
    let radius = MM;

    // Snaps to unconnected same-net pad U1.2.
    let s_pad = r.snap_end(Point::new(9_700_000, 200_000), radius).expect("should snap to U1.2");
    assert_eq!(s_pad.point, Point::new(10 * MM, 0));
    assert!(matches!(s_pad.item, ItemRef::Pad { fp: 0, pad: 1 }));

    // Snaps to unconnected same-net track on F.Cu.
    let s_trk = r.snap_end(Point::new(12 * MM, 4_700_000), radius).expect("should snap to Track 1");
    assert_eq!(s_trk.point, Point::new(12 * MM, 5 * MM));
    assert_eq!(s_trk.item, ItemRef::Track(1));

    // Does NOT snap to already-connected track on same net.
    assert!(r.snap_end(Point::new(100_000, 2 * MM), radius).is_none());

    // Does NOT snap to different-net pad U2.1.
    assert!(r.snap_end(Point::new(6_100_000, 0), radius).is_none());

    // Does NOT snap to track on B.Cu while routing on F.Cu.
    assert!(r.snap_end(Point::new(12 * MM, 2_100_000), radius).is_none());

    // Does NOT snap outside snap radius.
    assert!(r.snap_end(Point::new(8 * MM, 0), radius).is_none());
}

// req: REQ_RTE_025
#[test]
fn req_rte_025_head_ratsnest_points_at_nearest_remaining_target_and_follows_the_head() {
    let mut b = base_board();
    let net_a = b.intern_net("A");
    let both = LayerSet::single(LayerId::F_CU).union(LayerSet::single(LayerId::B_CU));

    b.footprints.push(make_footprint(
        "U1",
        vec![
            make_pad("1", Point::new(0, 0), net_a, both),
            make_pad("2", Point::new(10 * MM, 0), net_a, both),
            make_pad("3", Point::new(20 * MM, 0), net_a, both),
        ],
        "u1",
    ));

    let snap = make_snapshot(b);
    let mut r = Route::begin_on(snap, Start::Pad("U1.1"), None, None, RouteSettings::default()).unwrap();

    // Initially at (0, 0): nearest remaining target is U1.2 at (10mm, 0).
    let rn0 = r.head_ratsnest().expect("ratsnest from start");
    assert_eq!(rn0.from, Point::new(0, 0));
    assert_eq!(rn0.to, Point::new(10 * MM, 0));

    // Move head to (17mm, 5mm) without touching U1.2: ratsnest follows head and switches to U1.3 at (20mm, 0).
    assert!(matches!(r.step(Point::new(0, 5 * MM)), ticad_route::Outcome::Accepted { .. }));
    assert!(matches!(r.step(Point::new(17 * MM, 5 * MM)), ticad_route::Outcome::Accepted { .. }));
    let rn1 = r.head_ratsnest().expect("ratsnest follows head");
    assert_eq!(rn1.from, Point::new(17 * MM, 5 * MM));
    assert_eq!(rn1.to, Point::new(20 * MM, 0));

    // Connect U1.3 at (20mm, 0): remaining target is now U1.2 at (10mm, 0).
    assert!(matches!(r.step(Point::new(20 * MM, 0)), ticad_route::Outcome::Accepted { .. }));
    let rn2 = r.head_ratsnest().expect("ratsnest points to remaining U1.2");
    assert_eq!(rn2.from, Point::new(20 * MM, 0));
    assert_eq!(rn2.to, Point::new(10 * MM, 0));

    // Connect U1.2 at (10mm, 0): all pads connected, no remaining ratsnest.
    assert!(matches!(r.step(Point::new(10 * MM, 0)), ticad_route::Outcome::Accepted { .. }));
    assert!(r.head_ratsnest().is_none(), "no remaining ratsnest once all targets are connected");
}
