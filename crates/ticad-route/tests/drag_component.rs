//! Acceptance and unit tests for `ticad_route::drag_component` (T2.542, REQ_BRD_104,
//! REQ_BRD_105, REQ_RTE_082).

use std::collections::HashSet;
use std::sync::Arc;
use ticad_conn::ratsnest;
use ticad_core::{ops, Op, Snapshot};
use ticad_drc::DrcOptions;
use ticad_geom::CopperIndex;
use ticad_model::item::Item;
use ticad_model::{
    Board, Footprint, LayerDef, LayerId, LayerSet, NetId, Pad, PadKind, PadShape, Point, Track,
    TrackGeom,
};
use ticad_route::drag_component::{drag_component, TrackMoveMode};
use ticad_route::ConflictMode;

fn pt(x_mm: f64, y_mm: f64) -> Point {
    Point::new(
        (x_mm * 1_000_000.0).round() as i64,
        (y_mm * 1_000_000.0).round() as i64,
    )
}

fn seg(
    a: Point,
    b: Point,
    net: NetId,
    layer: LayerId,
    width: i64,
    locked: bool,
    uuid: &str,
) -> Track {
    Track {
        geom: TrackGeom::Segment { a, b },
        width,
        layer,
        net,
        locked,
        uuid: uuid.to_string(),
    }
}

fn smd_layers(cu: LayerId) -> LayerSet {
    let mut s = LayerSet::single(cu);
    if cu == LayerId::F_CU {
        s.insert(LayerId::F_MASK);
        s.insert(LayerId::F_PASTE);
    } else if cu == LayerId::B_CU {
        s.insert(LayerId::B_MASK);
        s.insert(LayerId::B_PASTE);
    }
    s
}

fn pad(pos: Point, net: NetId, layer: LayerId, number: &str, uuid: &str) -> Pad {
    Pad {
        number: number.to_string(),
        kind: PadKind::Smd,
        shape: PadShape::Rect,
        pos,
        angle: 0.0,
        size: (800_000, 800_000),
        drill: None,
        layers: smd_layers(layer),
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
        uuid: uuid.to_string(),
    }
}

fn make_fp(ref_des: &str, pos: Point, pads: Vec<Pad>, uuid: &str) -> Footprint {
    Footprint {
        lib_id: "Test:R".into(),
        reference: ref_des.to_string(),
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
        uuid: uuid.to_string(),
    }
}

fn make_board() -> Board {
    let mut b = Board::default();
    for id in [LayerId::F_CU, LayerId::B_CU] {
        b.layers.push(LayerDef {
            id,
            kind: "signal".into(),
            user_name: None,
            function: None,
        });
    }
    for id in [
        LayerId::F_MASK,
        LayerId::B_MASK,
        LayerId::F_PASTE,
        LayerId::B_PASTE,
        LayerId::EDGE_CUTS,
    ] {
        b.layers.push(LayerDef {
            id,
            kind: "user".into(),
            user_name: None,
            function: None,
        });
    }
    b.nets = Arc::new(vec![String::new(), "SIG1".to_string(), "SIG2".to_string()]);
    let rules = Arc::make_mut(&mut b.rules);
    rules.clearance = 200_000; // 0.2 mm
    rules.min_track_width = 150_000;
    b.graphics.push(ticad_model::Graphic {
        geom: ticad_model::GraphicGeom::Simple(ticad_model::Shape::Rect {
            a: pt(-50.0, -50.0),
            b: pt(150.0, 150.0),
        }),
        layer: LayerId::EDGE_CUTS,
        width: 100_000,
        filled: false,
        net: NetId::NONE,
        uuid: "outline".into(),
    });
    b
}

fn move_fp_op(board: &Board, fp_uuid: &str, delta: Point) -> Op {
    let idx = board.footprints.by_uuid(fp_uuid).expect("footprint exists");
    let mut fp = board.footprints[idx].clone();
    fp.pos = fp.pos + delta;
    for p in &mut fp.pads {
        p.pos = p.pos + delta;
    }
    Op::Replace(Item::Footprint(fp))
}

fn apply_ops(board: &Board, ops_list: &[Op]) -> Board {
    let mut next = board.clone();
    for op in ops_list {
        ops::apply(&mut next, op.clone()).expect("op applies cleanly");
    }
    next
}

fn assert_drc_clean(board: &Board) {
    let idx = CopperIndex::build(board);
    let opt = DrcOptions {
        region: None,
        skip_unconnected: true,
        mode: ticad_drc::DrcMode::Online,
    };
    let viols = ticad_drc::run(board, &idx, &opt);
    assert!(
        viols.is_empty(),
        "expected 0 DRC violations, got {}: {:?}",
        viols.len(),
        viols.iter().map(|v| v.describe()).collect::<Vec<_>>()
    );
}

fn is_octilinear(a: Point, b: Point) -> bool {
    let dx = (b.x - a.x).abs();
    let dy = (b.y - a.y).abs();
    dx == 0 || dy == 0 || (dx - dy).abs() <= 5
}

// req: REQ_BRD_104
#[test]
fn req_brd_104_tracks_stay_attached_by_stretching() {
    let mut b = make_board();
    let sig1 = NetId(1);
    b.footprints.push(make_fp(
        "U1",
        pt(10.0, 10.0),
        vec![pad(pt(10.0, 10.0), sig1, LayerId::F_CU, "1", "pad_u1_1")],
        "fp_u1",
    ));
    b.footprints.push(make_fp(
        "U2",
        pt(30.0, 10.0),
        vec![pad(pt(30.0, 10.0), sig1, LayerId::F_CU, "1", "pad_u2_1")],
        "fp_u2",
    ));
    // Two-segment line from U1.1 (10, 10) -> (20, 10) -> U2.1 (30, 10).
    b.tracks.push(seg(pt(10.0, 10.0), pt(20.0, 10.0), sig1, LayerId::F_CU, 250_000, false, "t1"));
    b.tracks.push(seg(pt(20.0, 10.0), pt(30.0, 10.0), sig1, LayerId::F_CU, 250_000, false, "t2"));

    let snap = Snapshot::new(0, Arc::new(b.clone()));
    let delta = pt(0.0, 5.0);
    let res = drag_component(
        &snap,
        &[("fp_u1".to_string(), delta)],
        &HashSet::new(),
        TrackMoveMode::Stretch,
        ConflictMode::Shove,
    )
    .expect("stretch succeeds");
    assert!(res.warnings.is_empty(), "unexpected warnings: {:?}", res.warnings);

    let mut all_ops = vec![move_fp_op(&b, "fp_u1", delta)];
    all_ops.extend(res.ops);
    let next = apply_ops(&b, &all_ops);

    let t1 = next.tracks.iter().find(|t| t.uuid == "t1").expect("t1 kept");
    let t2 = next.tracks.iter().find(|t| t.uuid == "t2").expect("t2 kept");
    assert_eq!(t1.endpoints(), (pt(10.0, 15.0), pt(20.0, 10.0)));
    assert_eq!(t2.endpoints(), (pt(20.0, 10.0), pt(30.0, 10.0)));
}

// req: REQ_BRD_105
#[test]
fn req_brd_105_tracks_stay_attached_by_rerouting() {
    let mut b = make_board();
    let sig1 = NetId(1);
    b.footprints.push(make_fp(
        "U1",
        pt(10.0, 10.0),
        vec![pad(pt(10.0, 10.0), sig1, LayerId::F_CU, "1", "pad_u1_1")],
        "fp_u1",
    ));
    b.footprints.push(make_fp(
        "U2",
        pt(30.0, 10.0),
        vec![pad(pt(30.0, 10.0), sig1, LayerId::F_CU, "1", "pad_u2_1")],
        "fp_u2",
    ));
    b.tracks.push(seg(pt(10.0, 10.0), pt(30.0, 10.0), sig1, LayerId::F_CU, 250_000, false, "t1"));

    let snap = Snapshot::new(0, Arc::new(b.clone()));
    let delta = pt(0.0, 5.0);
    let res = drag_component(
        &snap,
        &[("fp_u1".to_string(), delta)],
        &HashSet::new(),
        TrackMoveMode::Reroute,
        ConflictMode::Shove,
    )
    .expect("reroute succeeds");
    assert!(res.warnings.is_empty(), "unexpected warnings: {:?}", res.warnings);

    let mut all_ops = vec![move_fp_op(&b, "fp_u1", delta)];
    all_ops.extend(res.ops);
    let next = apply_ops(&b, &all_ops);

    assert_drc_clean(&next);
    assert_eq!(ratsnest(&next).len(), 0, "SIG1 must remain connected");
    assert!(!next.tracks.is_empty());
    for t in &next.tracks {
        let (a, end_b) = t.endpoints();
        assert!(is_octilinear(a, end_b), "rerouted segment {:?}->{:?} should be 45/90 deg", a, end_b);
    }
}

// req: REQ_RTE_082
#[test]
fn req_rte_082_component_moved_with_tracks_relegalised() {
    let mut b = make_board();
    let sig1 = NetId(1);
    let sig2 = NetId(2);
    b.footprints.push(make_fp(
        "U1",
        pt(10.0, 10.0),
        vec![pad(pt(10.0, 10.0), sig1, LayerId::F_CU, "1", "pad_u1_1")],
        "fp_u1",
    ));
    b.footprints.push(make_fp(
        "U2",
        pt(30.0, 10.0),
        vec![pad(pt(30.0, 10.0), sig1, LayerId::F_CU, "1", "pad_u2_1")],
        "fp_u2",
    ));
    // Fixed obstacle pad on SIG2: clear of the initial track on y=10, but directly on the
    // planned 45-degree segment (25,15)->(10,15) when U1 moves to (10,15), forcing walkaround.
    b.footprints.push(make_fp(
        "U3",
        pt(17.5, 15.0),
        vec![pad(pt(17.5, 15.0), sig2, LayerId::F_CU, "1", "pad_u3_1")],
        "fp_u3",
    ));
    b.tracks.push(seg(pt(10.0, 10.0), pt(30.0, 10.0), sig1, LayerId::F_CU, 250_000, false, "t1"));

    assert_drc_clean(&b);
    assert_eq!(ratsnest(&b).len(), 0);

    let snap = Snapshot::new(0, Arc::new(b.clone()));
    let delta = pt(0.0, 5.0);
    let res = drag_component(
        &snap,
        &[("fp_u1".to_string(), delta)],
        &HashSet::new(),
        TrackMoveMode::Reroute,
        ConflictMode::Shove,
    )
    .expect("reroute around obstacle succeeds");
    assert!(res.warnings.is_empty(), "unexpected warnings: {:?}", res.warnings);

    let mut all_ops = vec![move_fp_op(&b, "fp_u1", delta)];
    all_ops.extend(res.ops);
    let next = apply_ops(&b, &all_ops);

    assert!(
        next.tracks.len() > 2,
        "expected walkaround detour (>2 segments) around U3, got {} tracks",
        next.tracks.len()
    );
    assert_drc_clean(&next);
    assert_eq!(ratsnest(&next).len(), 0, "same connectivity must be preserved");
}

#[test]
fn reroute_failure_leaves_track_stretched_and_reports_never_deletes() {
    let mut b = make_board();
    let sig1 = NetId(1);
    let sig2 = NetId(2);
    b.footprints.push(make_fp(
        "U1",
        pt(10.0, 10.0),
        vec![pad(pt(10.0, 10.0), sig1, LayerId::F_CU, "1", "pad_u1_1")],
        "fp_u1",
    ));
    b.footprints.push(make_fp(
        "U2",
        pt(30.0, 10.0),
        vec![pad(pt(30.0, 10.0), sig1, LayerId::F_CU, "1", "pad_u2_1")],
        "fp_u2",
    ));
    // Box U2.1 completely inside a closed ring of locked SIG2 tracks so no legal route can reach it.
    b.tracks.push(seg(pt(28.0, 8.0), pt(32.0, 8.0), sig2, LayerId::F_CU, 300_000, true, "wall_s"));
    b.tracks.push(seg(pt(32.0, 8.0), pt(32.0, 12.0), sig2, LayerId::F_CU, 300_000, true, "wall_e"));
    b.tracks.push(seg(pt(32.0, 12.0), pt(28.0, 12.0), sig2, LayerId::F_CU, 300_000, true, "wall_n"));
    b.tracks.push(seg(pt(28.0, 12.0), pt(28.0, 8.0), sig2, LayerId::F_CU, 300_000, true, "wall_w"));
    b.tracks.push(seg(pt(10.0, 10.0), pt(30.0, 10.0), sig1, LayerId::F_CU, 250_000, false, "t1"));

    let snap = Snapshot::new(0, Arc::new(b.clone()));
    let delta = pt(0.0, 5.0);
    let res = drag_component(
        &snap,
        &[("fp_u1".to_string(), delta)],
        &HashSet::new(),
        TrackMoveMode::Reroute,
        ConflictMode::Shove,
    )
    .expect("fallback to stretch should return Ok with warning");

    assert!(
        !res.warnings.is_empty(),
        "expected a warning when reroute fails"
    );
    assert!(
        res.warnings.iter().any(|w| w.contains("t1")),
        "warning should name the failed track 't1', got: {:?}",
        res.warnings
    );

    let mut all_ops = vec![move_fp_op(&b, "fp_u1", delta)];
    all_ops.extend(res.ops);
    let next = apply_ops(&b, &all_ops);

    // Track must NOT be deleted; it must be left stretched to the new pad position.
    let t1 = next.tracks.iter().find(|t| t.uuid == "t1").expect("t1 must never be deleted");
    assert_eq!(t1.endpoints(), (pt(10.0, 15.0), pt(30.0, 10.0)));
}

#[test]
fn locked_attached_track_is_not_modified_and_reported() {
    let mut b = make_board();
    let sig1 = NetId(1);
    b.footprints.push(make_fp(
        "U1",
        pt(10.0, 10.0),
        vec![pad(pt(10.0, 10.0), sig1, LayerId::F_CU, "1", "pad_u1_1")],
        "fp_u1",
    ));
    b.tracks.push(seg(pt(10.0, 10.0), pt(20.0, 10.0), sig1, LayerId::F_CU, 250_000, true, "t_locked"));

    let snap = Snapshot::new(0, Arc::new(b.clone()));
    let delta = pt(0.0, 5.0);
    for mode in [TrackMoveMode::Stretch, TrackMoveMode::Reroute] {
        let res = drag_component(
            &snap,
            &[("fp_u1".to_string(), delta)],
            &HashSet::new(),
            mode,
            ConflictMode::Shove,
        )
        .expect("locked track should not error");
        assert!(
            res.warnings.iter().any(|w| w.contains("t_locked")),
            "expected warning for locked track in {:?}, got {:?}",
            mode,
            res.warnings
        );
        let mut all_ops = vec![move_fp_op(&b, "fp_u1", delta)];
        all_ops.extend(res.ops);
        let next = apply_ops(&b, &all_ops);
        let t = next.tracks.iter().find(|t| t.uuid == "t_locked").expect("locked track kept");
        assert_eq!(t.endpoints(), (pt(10.0, 10.0), pt(20.0, 10.0)));
    }
}

#[test]
fn reroute_drags_only_pad_segment_and_preserves_rest_of_line() {
    let mut b = make_board();
    let sig1 = NetId(1);
    b.footprints.push(make_fp(
        "U1",
        pt(10.0, 10.0),
        vec![pad(pt(10.0, 10.0), sig1, LayerId::F_CU, "1", "pad_u1_1")],
        "fp_u1",
    ));
    b.footprints.push(make_fp(
        "U2",
        pt(30.0, 15.0),
        vec![pad(pt(30.0, 15.0), sig1, LayerId::F_CU, "1", "pad_u2_1")],
        "fp_u2",
    ));
    // Hand-routed line with an intermediate segment and an arc far from U1.
    b.tracks.push(seg(pt(10.0, 10.0), pt(15.0, 10.0), sig1, LayerId::F_CU, 250_000, false, "t_pad"));
    b.tracks.push(seg(pt(15.0, 10.0), pt(20.0, 15.0), sig1, LayerId::F_CU, 250_000, false, "t_mid"));
    b.tracks.push(Track {
        geom: TrackGeom::Arc {
            start: pt(20.0, 15.0),
            mid: pt(22.5, 16.0),
            end: pt(25.0, 15.0),
        },
        width: 250_000,
        layer: LayerId::F_CU,
        net: sig1,
        locked: false,
        uuid: "t_arc".to_string(),
    });
    b.tracks.push(seg(pt(25.0, 15.0), pt(30.0, 15.0), sig1, LayerId::F_CU, 250_000, false, "t_far"));

    let snap = Snapshot::new(0, Arc::new(b.clone()));
    let delta = pt(0.0, 0.5);
    let res = drag_component(
        &snap,
        &[("fp_u1".to_string(), delta)],
        &HashSet::new(),
        TrackMoveMode::Reroute,
        ConflictMode::Shove,
    )
    .expect("nudge reroute succeeds");
    assert!(res.warnings.is_empty(), "unexpected warnings: {:?}", res.warnings);

    let mut all_ops = vec![move_fp_op(&b, "fp_u1", delta)];
    all_ops.extend(res.ops);
    let next = apply_ops(&b, &all_ops);

    assert_drc_clean(&next);
    assert_eq!(ratsnest(&next).len(), 0);
    // The rest of the hand-routed line (including the arc) must be preserved untouched.
    assert!(next.tracks.iter().any(|t| t.uuid == "t_mid"));
    assert!(next.tracks.iter().any(|t| t.uuid == "t_arc" && matches!(t.geom, TrackGeom::Arc { .. })));
    assert!(next.tracks.iter().any(|t| t.uuid == "t_far"));
}

#[test]
fn reroute_multi_pad_component_with_interacting_lines() {
    let mut b = make_board();
    let sig1 = NetId(1);
    let sig2 = NetId(2);
    b.footprints.push(make_fp(
        "J1",
        pt(10.0, 10.5),
        vec![
            pad(pt(10.0, 10.0), sig1, LayerId::F_CU, "1", "pad_j1_1"),
            pad(pt(10.0, 11.5), sig2, LayerId::F_CU, "2", "pad_j1_2"),
        ],
        "fp_j1",
    ));
    b.footprints.push(make_fp(
        "J2",
        pt(30.0, 10.5),
        vec![
            pad(pt(30.0, 10.0), sig1, LayerId::F_CU, "1", "pad_j2_1"),
            pad(pt(30.0, 11.5), sig2, LayerId::F_CU, "2", "pad_j2_2"),
        ],
        "fp_j2",
    ));
    // Parallel routes from J1 to J2 so moving J1 downward causes line 1 to interact with line 2.
    b.tracks.push(seg(pt(10.0, 10.0), pt(15.0, 10.0), sig1, LayerId::F_CU, 250_000, false, "l1_a"));
    b.tracks.push(seg(pt(15.0, 10.0), pt(30.0, 10.0), sig1, LayerId::F_CU, 250_000, false, "l1_b"));
    b.tracks.push(seg(pt(10.0, 11.5), pt(15.0, 11.5), sig2, LayerId::F_CU, 250_000, false, "l2_a"));
    b.tracks.push(seg(pt(15.0, 11.5), pt(30.0, 11.5), sig2, LayerId::F_CU, 250_000, false, "l2_b"));

    assert_drc_clean(&b);
    assert_eq!(ratsnest(&b).len(), 0);

    let snap = Snapshot::new(0, Arc::new(b.clone()));
    let delta = pt(0.0, 3.0);
    let res = drag_component(
        &snap,
        &[("fp_j1".to_string(), delta)],
        &HashSet::new(),
        TrackMoveMode::Reroute,
        ConflictMode::Shove,
    )
    .expect("multi-pad interacting reroute succeeds");
    assert!(res.warnings.is_empty(), "unexpected warnings: {:?}", res.warnings);

    let mut all_ops = vec![move_fp_op(&b, "fp_j1", delta)];
    all_ops.extend(res.ops);
    let next = apply_ops(&b, &all_ops);

    assert_drc_clean(&next);
    assert_eq!(ratsnest(&next).len(), 0, "both nets must remain connected");
}

#[test]
fn reroute_short_stub_sub_pad_nudge_is_not_redragged() {
    let mut b = make_board();
    let sig1 = NetId(1);
    let mut big_pad = pad(pt(10.0, 10.0), sig1, LayerId::F_CU, "1", "pad_u1_1");
    big_pad.size = (1_500_000, 1_500_000); // 1.5 mm pad: bbox [9.25, 10.75] x [9.25, 10.75]
    b.footprints.push(make_fp(
        "U1",
        pt(10.0, 10.0),
        vec![big_pad],
        "fp_u1",
    ));
    b.footprints.push(make_fp(
        "U2",
        pt(20.0, 10.0),
        vec![pad(pt(20.0, 10.0), sig1, LayerId::F_CU, "1", "pad_u2_1")],
        "fp_u2",
    ));
    // Stub ends just outside the 1.5 mm pad edge at (10.8, 10.0); a (0, 0.2) nudge places the
    // 45-degree waypoint (10.6, 10.2) inside the original pad bbox.
    b.tracks.push(seg(pt(10.0, 10.0), pt(10.8, 10.0), sig1, LayerId::F_CU, 250_000, false, "t_stub"));
    b.tracks.push(seg(pt(10.8, 10.0), pt(20.0, 10.0), sig1, LayerId::F_CU, 250_000, false, "t_far"));

    let snap = Snapshot::new(0, Arc::new(b.clone()));
    let delta = pt(0.0, 0.2);
    let res = drag_component(
        &snap,
        &[("fp_u1".to_string(), delta)],
        &HashSet::new(),
        TrackMoveMode::Reroute,
        ConflictMode::Shove,
    )
    .expect("short-stub sub-pad nudge reroute succeeds");
    assert!(res.warnings.is_empty(), "unexpected warnings: {:?}", res.warnings);

    let mut all_ops = vec![move_fp_op(&b, "fp_u1", delta)];
    all_ops.extend(res.ops);
    let next = apply_ops(&b, &all_ops);

    assert_drc_clean(&next);
    assert_eq!(ratsnest(&next).len(), 0, "SIG1 must remain connected");
    assert!(next.tracks.iter().any(|t| t.uuid == "t_far"));

    let dest = pt(10.0, 10.2);
    assert!(
        next.tracks
            .iter()
            .any(|t| {
                let (a, end_b) = t.endpoints();
                a == dest || end_b == dest
            }),
        "expected a track endpoint at exact moved pad center (10.0, 10.2); got {:?}",
        next.tracks.iter().map(|t| t.endpoints()).collect::<Vec<_>>()
    );
    for t in &next.tracks {
        let (a, end_b) = t.endpoints();
        assert!(is_octilinear(a, end_b), "segment {:?}->{:?} should be 45/90 deg", a, end_b);
    }
}

#[test]
fn reroute_two_footprints_with_different_deltas_and_single_joining_segment() {
    let mut b = make_board();
    let sig1 = NetId(1);
    b.footprints.push(make_fp(
        "U1",
        pt(10.0, 10.0),
        vec![pad(pt(10.0, 10.0), sig1, LayerId::F_CU, "1", "pad_u1_1")],
        "fp_u1",
    ));
    b.footprints.push(make_fp(
        "U2",
        pt(20.0, 10.0),
        vec![pad(pt(20.0, 10.0), sig1, LayerId::F_CU, "1", "pad_u2_1")],
        "fp_u2",
    ));
    b.tracks.push(seg(
        pt(10.0, 10.0),
        pt(20.0, 10.0),
        sig1,
        LayerId::F_CU,
        250_000,
        false,
        "t_join",
    ));

    assert_drc_clean(&b);
    assert_eq!(ratsnest(&b).len(), 0);

    let snap = Snapshot::new(0, Arc::new(b.clone()));
    let delta_u1 = pt(0.0, 1.0);
    let delta_u2 = pt(2.0, 0.0);
    let res = drag_component(
        &snap,
        &[
            ("fp_u1".to_string(), delta_u1),
            ("fp_u2".to_string(), delta_u2),
        ],
        &HashSet::new(),
        TrackMoveMode::Reroute,
        ConflictMode::Shove,
    )
    .expect("different-delta two-footprint reroute succeeds");
    assert!(res.warnings.is_empty(), "unexpected warnings: {:?}", res.warnings);

    let all_ops = vec![move_fp_op(&b, "fp_u1", delta_u1), move_fp_op(&b, "fp_u2", delta_u2)]
        .into_iter()
        .chain(res.ops)
        .collect::<Vec<_>>();
    let next = apply_ops(&b, &all_ops);

    assert_drc_clean(&next);
    assert_eq!(ratsnest(&next).len(), 0, "net must remain connected when both footprints move by different deltas");
}
