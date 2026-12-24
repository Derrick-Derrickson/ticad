//! Acceptance tests for push-and-shove conflict mode and via shoving option (T2.470: REQ_RTE_004, REQ_RTE_005).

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
        size: (800_000, 800_000),
        drill: Some(Drill { size: (400_000, 400_000), offset: Point::new(0, 0), info: Default::default() }),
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

fn base_board() -> Board {
    let mut b = Board::new();
    for id in [LayerId::F_CU, LayerId::B_CU] {
        b.layers.push(LayerDef { id, kind: "signal".into(), user_name: None, function: None });
    }
    let r = Arc::make_mut(&mut b.rules);
    r.clearance = 200_000;
    r.track_width = 250_000;
    r.min_track_width = 100_000;
    r.min_via_diameter = 600_000;
    r.min_through_hole = 300_000;
    r.min_annular_ring = 150_000;
    b
}

fn seg(a: Point, b: Point, net: NetId, layer: LayerId, locked: bool, uuid: &str) -> Track {
    Track {
        geom: TrackGeom::Segment { a, b },
        width: 250_000,
        layer,
        net,
        locked,
        uuid: uuid.into(),
    }
}

fn snap_of(b: Board) -> Arc<Snapshot> {
    let idx = Arc::new(CopperIndex::build(&b));
    let mut snap = Snapshot::new(0, Arc::new(b));
    snap = snap.with_part(0, Part::Index(idx));
    Arc::new(snap)
}

fn assert_clean(b: &Board) {
    let idx = CopperIndex::build(b);
    let viols = copper_clearance(b, &idx, &DrcOptions::default());
    assert!(viols.is_empty(), "expected 0 copper clearance violations, got {}: {viols:?}", viols.len());
}

// req: REQ_RTE_004
#[test]
fn req_rte_004_pushed_tracks_of_other_nets_end_free_of_violations() {
    let mut b = base_board();
    let n0 = b.intern_net("N0");
    let n1 = b.intern_net("N1");
    let n2 = b.intern_net("N2");
    let n3 = b.intern_net("N3");

    // Three parallel horizontal tracks of other nets spaced at the 0.45 mm minimum,
    // with their pads fanned out so the starting board is DRC-clean.
    // Pushing N1 upward forces a three-deep push (N1 -> N2 -> N3).
    let y1 = 450_000;
    let y2 = 900_000;
    let y3 = 1_350_000;
    b.footprints.push(make_fp("U1", Point::new(0, 0), vec![
        make_pad("1", Point::new(2 * MM, y1), n1),
        make_pad("2", Point::new(18 * MM, y1), n1),
        make_pad("3", Point::new(3 * MM, 2 * MM), n2),
        make_pad("4", Point::new(17 * MM, 2 * MM), n2),
        make_pad("5", Point::new(4 * MM, 4 * MM), n3),
        make_pad("6", Point::new(16 * MM, 4 * MM), n3),
    ]));
    b.tracks.push(seg(Point::new(2 * MM, y1), Point::new(18 * MM, y1), n1, LayerId::F_CU, false, "t-n1"));
    b.tracks.push(seg(Point::new(3 * MM, 2 * MM), Point::new(3 * MM, y2), n2, LayerId::F_CU, false, "t-n2-l"));
    b.tracks.push(seg(Point::new(3 * MM, y2), Point::new(17 * MM, y2), n2, LayerId::F_CU, false, "t-n2"));
    b.tracks.push(seg(Point::new(17 * MM, y2), Point::new(17 * MM, 2 * MM), n2, LayerId::F_CU, false, "t-n2-r"));
    b.tracks.push(seg(Point::new(4 * MM, 4 * MM), Point::new(4 * MM, y3), n3, LayerId::F_CU, false, "t-n3-l"));
    b.tracks.push(seg(Point::new(4 * MM, y3), Point::new(16 * MM, y3), n3, LayerId::F_CU, false, "t-n3"));
    b.tracks.push(seg(Point::new(16 * MM, y3), Point::new(16 * MM, 4 * MM), n3, LayerId::F_CU, false, "t-n3-r"));

    // Route net N0 from (6mm, -2mm) up to (6mm, 0.30mm) and across to (14mm, 0.30mm).
    b.footprints.push(make_fp("U0", Point::new(0, 0), vec![
        make_pad("1", Point::new(6 * MM, -2 * MM), n0),
        make_pad("2", Point::new(14 * MM, -2 * MM), n0),
    ]));
    assert_clean(&b);

    let snap = snap_of(b.clone());
    let settings = RouteSettings {
        conflict_mode: ConflictMode::Shove,
        corner_style: CornerStyle::AnyAngle,
        ..RouteSettings::default()
    };
    let mut route = Route::begin_on(snap, Start::Pad("U0.1"), Some(LayerId::F_CU), None, settings).unwrap();
    let out1 = route.step(Point::new(6 * MM, 300_000));
    assert!(matches!(out1, Outcome::Accepted { .. }), "step 1 failed: {out1:?}");
    assert!(matches!(route.step(Point::new(14 * MM, 300_000)), Outcome::Accepted { .. }));
    assert!(matches!(route.step(Point::new(14 * MM, -2 * MM)), Outcome::Accepted { .. }));

    let mut session = Session::from_snapshot(&snap_of(b), None);
    session.apply(route.commit_ops()).unwrap();
    let after = &session.board;

    // All three foreign tracks must have been pushed (original uuids replaced).
    for id in ["t-n1", "t-n2", "t-n3"] {
        assert!(!after.tracks.iter().any(|t| t.uuid == id), "expected {id} to be pushed");
    }
    assert_clean(after);
    assert_eq!(ticad_conn::ratsnest(after).len(), 0, "all nets must remain connected");
}

// req: REQ_RTE_005
#[test]
fn req_rte_005_vias_moved_only_when_option_is_on() {
    let mut b = base_board();
    let n0 = b.intern_net("N0");
    let n1 = b.intern_net("N1");

    let via_pos = Point::new(10 * MM, 200_000);
    b.footprints.push(make_fp("U1", Point::new(0, 0), vec![
        make_pad("1", Point::new(2 * MM, 200_000), n1),
        make_pad("2", Point::new(18 * MM, 200_000), n1),
    ]));
    b.tracks.push(seg(Point::new(2 * MM, 200_000), via_pos, n1, LayerId::F_CU, false, "t-fcu"));
    b.tracks.push(seg(via_pos, Point::new(18 * MM, 200_000), n1, LayerId::B_CU, false, "t-bcu"));
    b.vias.push(Via {
        pos: via_pos,
        size: 600_000,
        drill: 300_000,
        layers: (LayerId::F_CU, LayerId::B_CU),
        net: n1,
        locked: false,
        unused: Default::default(),
        padstack: Default::default(),
        uuid: "via-n1".into(),
        drill_info: Default::default(),
    });
    b.footprints.push(make_fp("U0", Point::new(0, 0), vec![
        make_pad("1", Point::new(6 * MM, -2 * MM), n0),
        make_pad("2", Point::new(14 * MM, -2 * MM), n0),
    ]));
    assert_clean(&b);

    // 1. With shove_vias = false, the via is a fixed obstacle and the shove must be rejected.
    let snap_off = snap_of(b.clone());
    let settings_off = RouteSettings {
        conflict_mode: ConflictMode::Shove,
        corner_style: CornerStyle::AnyAngle,
        shove_vias: false,
        ..RouteSettings::default()
    };
    let mut r_off = Route::begin_on(snap_off, Start::Pad("U0.1"), Some(LayerId::F_CU), None, settings_off).unwrap();
    assert!(matches!(r_off.step(Point::new(6 * MM, -500_000)), Outcome::Accepted { .. }));
    let out_off = r_off.step(Point::new(14 * MM, 0));
    assert!(matches!(out_off, Outcome::Rejected { .. }), "expected rejection when shove_vias is off, got {out_off:?}");

    // 2. With shove_vias = true, the via is shoved aside and the board ends clean.
    let snap_on = snap_of(b.clone());
    let settings_on = RouteSettings {
        conflict_mode: ConflictMode::Shove,
        corner_style: CornerStyle::AnyAngle,
        shove_vias: true,
        ..RouteSettings::default()
    };
    let mut r_on = Route::begin_on(snap_on, Start::Pad("U0.1"), Some(LayerId::F_CU), None, settings_on).unwrap();
    assert!(matches!(r_on.step(Point::new(6 * MM, -500_000)), Outcome::Accepted { .. }));
    let out_on = r_on.step(Point::new(14 * MM, 0));
    assert!(matches!(out_on, Outcome::Accepted { .. }), "expected acceptance when shove_vias is on, got {out_on:?}");
    assert!(matches!(r_on.step(Point::new(14 * MM, -2 * MM)), Outcome::Accepted { .. }));

    let mut session = Session::from_snapshot(&snap_of(b), None);
    session.apply(r_on.commit_ops()).unwrap();
    let after = &session.board;
    assert_eq!(after.vias.len(), 1);
    assert_ne!(after.vias[0].pos, via_pos, "via should have moved");
    assert_clean(after);
    assert_eq!(ticad_conn::ratsnest(after).len(), 0, "all nets must remain connected");
}

#[test]
fn locked_track_never_moved() {
    let mut b = base_board();
    let n0 = b.intern_net("N0");
    let n1 = b.intern_net("N1");

    let y1 = 200_000;
    b.footprints.push(make_fp("U1", Point::new(0, 0), vec![
        make_pad("1", Point::new(2 * MM, y1), n1),
        make_pad("2", Point::new(18 * MM, y1), n1),
    ]));
    let locked_track = seg(Point::new(2 * MM, y1), Point::new(18 * MM, y1), n1, LayerId::F_CU, true, "t-locked");
    b.tracks.push(locked_track.clone());
    b.footprints.push(make_fp("U0", Point::new(0, 0), vec![
        make_pad("1", Point::new(6 * MM, -2 * MM), n0),
        make_pad("2", Point::new(14 * MM, -2 * MM), n0),
    ]));
    assert_clean(&b);

    let snap = snap_of(b);
    let settings = RouteSettings {
        conflict_mode: ConflictMode::Shove,
        corner_style: CornerStyle::AnyAngle,
        ..RouteSettings::default()
    };
    let mut route = Route::begin_on(snap, Start::Pad("U0.1"), Some(LayerId::F_CU), None, settings).unwrap();
    assert!(matches!(route.step(Point::new(6 * MM, -500_000)), Outcome::Accepted { .. }));
    let out = route.step(Point::new(14 * MM, 0));
    assert!(matches!(out, Outcome::Rejected { .. }), "locked track must reject shove, got {out:?}");
    route.undo(1);
    assert!(route.commit_ops().is_empty(), "rejected shove must not produce commit ops");
}

#[test]
fn shove_mode_preview_and_undo_restore_pushed_board() {
    let mut b = base_board();
    let n0 = b.intern_net("N0");
    let n1 = b.intern_net("N1");

    let y1 = 450_000;
    b.footprints.push(make_fp("U1", Point::new(0, 0), vec![
        make_pad("1", Point::new(2 * MM, y1), n1),
        make_pad("2", Point::new(18 * MM, y1), n1),
    ]));
    b.tracks.push(seg(Point::new(2 * MM, y1), Point::new(18 * MM, y1), n1, LayerId::F_CU, false, "t-n1"));
    b.footprints.push(make_fp("U0", Point::new(0, 0), vec![
        make_pad("1", Point::new(6 * MM, -2 * MM), n0),
        make_pad("2", Point::new(14 * MM, -2 * MM), n0),
    ]));
    assert_clean(&b);

    let snap = snap_of(b.clone());
    let settings = RouteSettings {
        conflict_mode: ConflictMode::Shove,
        corner_style: CornerStyle::AnyAngle,
        ..RouteSettings::default()
    };
    let mut route = Route::begin_on(snap, Start::Pad("U0.1"), Some(LayerId::F_CU), None, settings).unwrap();
    let p_target = Point::new(6 * MM, 300_000);

    // Preview must succeed without mutating pending state or commit_ops.
    let preview = route.preview(p_target).expect("preview in shove mode should succeed");
    assert_eq!(preview.len(), 1);
    assert!(route.commit_ops().is_empty());

    // Step pushes t-n1; undo must drop the shove op as well as the track.
    assert!(matches!(route.step(p_target), Outcome::Accepted { .. }));
    assert!(route.commit_ops().iter().any(|op| matches!(op, ticad_core::Op::RemoveTrack { uuid } if uuid == "t-n1")));
    route.undo(1);
    assert!(route.commit_ops().is_empty(), "undo must clear pending shove ops");

    // Re-stepping after undo must still succeed and produce a clean board.
    assert!(matches!(route.step(p_target), Outcome::Accepted { .. }));
    assert!(matches!(route.step(Point::new(14 * MM, 300_000)), Outcome::Accepted { .. }));
    assert!(matches!(route.step(Point::new(14 * MM, -2 * MM)), Outcome::Accepted { .. }));

    let mut session = Session::from_snapshot(&snap_of(b), None);
    session.apply(route.commit_ops()).unwrap();
    assert_clean(&session.board);
    assert_eq!(ticad_conn::ratsnest(&session.board).len(), 0);
}

#[test]
fn via_after_shove_checks_effective_board() {
    let mut b = base_board();
    let n0 = b.intern_net("N0");
    let n1 = b.intern_net("N1");

    let y1 = 450_000;
    b.footprints.push(make_fp("U1", Point::new(0, 0), vec![
        make_pad("1", Point::new(2 * MM, 2 * MM), n1),
        make_pad("2", Point::new(18 * MM, 2 * MM), n1),
    ]));
    b.tracks.push(seg(Point::new(2 * MM, 2 * MM), Point::new(2 * MM, y1), n1, LayerId::F_CU, false, "t-n1-l"));
    b.tracks.push(seg(Point::new(2 * MM, y1), Point::new(18 * MM, y1), n1, LayerId::F_CU, false, "t-n1"));
    b.tracks.push(seg(Point::new(18 * MM, y1), Point::new(18 * MM, 2 * MM), n1, LayerId::F_CU, false, "t-n1-r"));
    b.footprints.push(make_fp("U0", Point::new(0, 0), vec![
        make_pad("1", Point::new(6 * MM, -2 * MM), n0),
        make_pad("2", Point::new(14 * MM, -2 * MM), n0),
    ]));
    assert_clean(&b);

    let snap = snap_of(b.clone());
    let settings = RouteSettings {
        conflict_mode: ConflictMode::Shove,
        corner_style: CornerStyle::AnyAngle,
        ..RouteSettings::default()
    };
    let mut route = Route::begin_on(snap, Start::Pad("U0.1"), Some(LayerId::F_CU), None, settings).unwrap();

    // Push t-n1 up from y=0.45mm to y>=0.75mm across x=5..7mm.
    assert!(matches!(route.step(Point::new(5 * MM, 300_000)), Outcome::Accepted { .. }));
    assert!(matches!(route.step(Point::new(7 * MM, 300_000)), Outcome::Accepted { .. }));
    assert!(matches!(route.step(Point::new(6 * MM, 300_000)), Outcome::Accepted { .. }));
    // Via at (6, 0.3) needs 0.625mm to t-n1; pushed t-n1 is only ~0.45mm away, so via must be rejected.
    assert!(matches!(route.via_on_snapshot(LayerId::B_CU), Outcome::Rejected { .. }));

    // Step down to (6, 0.1), which is 0.65mm from pushed t-n1 (but only 0.35mm from the original t-n1).
    assert!(matches!(route.step(Point::new(6 * MM, 100_000)), Outcome::Accepted { .. }));
    let via_out = route.via_on_snapshot(LayerId::B_CU);
    assert!(matches!(via_out, Outcome::Accepted { .. }), "via should succeed after t-n1 was shoved away: {via_out:?}");

    // Finish on B.Cu to U0.2 and verify the committed board is DRC-clean.
    assert!(matches!(route.step(Point::new(14 * MM, -2 * MM)), Outcome::Accepted { .. }));
    let mut session = Session::from_snapshot(&snap_of(b), None);
    session.apply(route.commit_ops()).unwrap();
    assert_clean(&session.board);
    assert_eq!(ticad_conn::ratsnest(&session.board).len(), 0);
}
