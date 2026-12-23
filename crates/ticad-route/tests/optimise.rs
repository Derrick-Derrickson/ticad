//! Acceptance and unit tests for the route optimiser kernel (T2.483, REQ_RTE_085).

use std::collections::HashSet;
use std::sync::Arc;
use ticad_core::{ops, with_uuid_sequence, Op, Snapshot};
use ticad_geom::CopperIndex;
use ticad_model::group::Group;
use ticad_model::{
    Board, Footprint, LayerDef, LayerId, LayerSet, NetId, Pad, PadKind, PadShape, Point, Track,
    TrackGeom, Via,
};
use ticad_route::line::Line;
use ticad_route::optimise::{optimise, optimise_excluding};
use ticad_route::OptimiserEffort;

fn pt(x_mm: f64, y_mm: f64) -> Point {
    Point::new((x_mm * 1_000_000.0).round() as i64, (y_mm * 1_000_000.0).round() as i64)
}

fn seg(a: Point, b: Point, net: NetId, layer: LayerId, width: i64, locked: bool, uuid: &str) -> Track {
    Track {
        geom: TrackGeom::Segment { a, b },
        width,
        layer,
        net,
        locked,
        uuid: uuid.to_string(),
    }
}

fn via(pos: Point, net: NetId, uuid: &str) -> Via {
    Via {
        pos,
        size: 600_000,
        drill: 300_000,
        layers: (LayerId::F_CU, LayerId::B_CU),
        net,
        locked: false,
        uuid: uuid.to_string(),
        drill_info: Default::default(),
        padstack: Default::default(),
        unused: Default::default(),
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

fn smd_pad(number: &str, pos: Point, net: NetId, layer: LayerId, uuid: &str) -> Pad {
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

fn make_footprint(reference: &str, pads: Vec<Pad>, uuid: &str) -> Footprint {
    Footprint {
        lib_id: "Test:R".into(),
        reference: reference.into(),
        value: "R".into(),
        pos: pt(0.0, 0.0),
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
        uuid: uuid.to_string(),
    }
}

fn base_board() -> Board {
    let mut b = Board::default();
    b.layers = vec![
        LayerDef { id: LayerId::F_CU, kind: "signal".into(), user_name: None, function: None },
        LayerDef { id: LayerId::B_CU, kind: "signal".into(), user_name: None, function: None },
        LayerDef { id: LayerId::F_MASK, kind: "user".into(), user_name: None, function: None },
        LayerDef { id: LayerId::B_MASK, kind: "user".into(), user_name: None, function: None },
        LayerDef { id: LayerId::F_PASTE, kind: "user".into(), user_name: None, function: None },
        LayerDef { id: LayerId::B_PASTE, kind: "user".into(), user_name: None, function: None },
        LayerDef { id: LayerId::EDGE_CUTS, kind: "user".into(), user_name: None, function: None },
    ];
    b.nets = Arc::new(vec![
        String::new(),
        "SIG1".to_string(),
        "SIG2".to_string(),
        "SIG3".to_string(),
        "OBS".to_string(),
        "TUNE".to_string(),
    ]);
    let rules = Arc::make_mut(&mut b.rules);
    rules.clearance = 200_000;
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

fn track_length_nm(t: &Track) -> f64 {
    match t.geom {
        TrackGeom::Segment { a, b } => a.dist(b),
        TrackGeom::Arc { start, mid, end } => start.dist(mid) + mid.dist(end),
    }
}

fn net_length(b: &Board, net: NetId) -> f64 {
    b.tracks.iter().filter(|t| t.net == net).map(track_length_nm).sum()
}

fn assemble_all_lines(b: &Board) -> Vec<Line> {
    let mut visited = vec![false; b.tracks.len()];
    let mut lines = Vec::new();
    for i in 0..b.tracks.len() {
        if visited[i] || b.tracks[i].locked {
            continue;
        }
        let line = Line::assemble(b, i);
        if line.tracks.is_empty() {
            continue;
        }
        for &idx in &line.tracks {
            visited[idx] = true;
        }
        lines.push(line);
    }
    lines
}

fn apply_ops(b: &mut Board, ops_list: &[Op]) {
    for op in ops_list {
        ops::apply(b, op.clone()).expect("apply op");
    }
}

fn build_test_board() -> Board {
    let mut b = base_board();
    let w = 250_000;

    // SIG1: pad at (0,0) -> (3,0) [collinear] -> (6,0) -> (6,4) [detour] -> (12,4) -> (12,0) -> pad at (16,0)
    // Also an unnecessary same-layer via at (3,0).
    b.footprints.push(make_footprint(
        "U1",
        vec![
            smd_pad("1", pt(0.0, 0.0), NetId(1), LayerId::F_CU, "p1a"),
            smd_pad("2", pt(16.0, 0.0), NetId(1), LayerId::F_CU, "p1b"),
        ],
        "fp1",
    ));
    b.vias.push(via(pt(3.0, 0.0), NetId(1), "v1-redundant"));
    b.tracks.push(seg(pt(0.0, 0.0), pt(3.0, 0.0), NetId(1), LayerId::F_CU, w, false, "s1-1"));
    b.tracks.push(seg(pt(3.0, 0.0), pt(6.0, 0.0), NetId(1), LayerId::F_CU, w, false, "s1-2"));
    b.tracks.push(seg(pt(6.0, 0.0), pt(6.0, 4.0), NetId(1), LayerId::F_CU, w, false, "s1-3"));
    b.tracks.push(seg(pt(6.0, 4.0), pt(12.0, 4.0), NetId(1), LayerId::F_CU, w, false, "s1-4"));
    b.tracks.push(seg(pt(12.0, 4.0), pt(12.0, 0.0), NetId(1), LayerId::F_CU, w, false, "s1-5"));
    b.tracks.push(seg(pt(12.0, 0.0), pt(16.0, 0.0), NetId(1), LayerId::F_CU, w, false, "s1-6"));

    // SIG2: detour around an obstacle pad OBS at (8, 10) plus unnecessary layer-hop via pair on B.Cu
    b.footprints.push(make_footprint(
        "U2",
        vec![
            smd_pad("1", pt(0.0, 10.0), NetId(2), LayerId::F_CU, "p2a"),
            smd_pad("2", pt(16.0, 10.0), NetId(2), LayerId::F_CU, "p2b"),
            smd_pad("3", pt(8.0, 10.0), NetId(4), LayerId::F_CU, "p-obs"),
        ],
        "fp2",
    ));
    b.vias.push(via(pt(2.0, 10.0), NetId(2), "v2-a"));
    b.vias.push(via(pt(4.0, 10.0), NetId(2), "v2-b"));
    b.tracks.push(seg(pt(0.0, 10.0), pt(2.0, 10.0), NetId(2), LayerId::F_CU, w, false, "s2-1"));
    b.tracks.push(seg(pt(2.0, 10.0), pt(4.0, 10.0), NetId(2), LayerId::B_CU, w, false, "s2-hop"));
    b.tracks.push(seg(pt(4.0, 10.0), pt(5.0, 10.0), NetId(2), LayerId::F_CU, w, false, "s2-2"));
    b.tracks.push(seg(pt(5.0, 10.0), pt(5.0, 14.0), NetId(2), LayerId::F_CU, w, false, "s2-3"));
    b.tracks.push(seg(pt(5.0, 14.0), pt(11.0, 14.0), NetId(2), LayerId::F_CU, w, false, "s2-4"));
    b.tracks.push(seg(pt(11.0, 14.0), pt(11.0, 10.0), NetId(2), LayerId::F_CU, w, false, "s2-5"));
    b.tracks.push(seg(pt(11.0, 10.0), pt(16.0, 10.0), NetId(2), LayerId::F_CU, w, false, "s2-6"));

    // SIG3: locked detour must remain completely untouched
    b.footprints.push(make_footprint(
        "U3",
        vec![
            smd_pad("1", pt(0.0, 20.0), NetId(3), LayerId::F_CU, "p3a"),
            smd_pad("2", pt(10.0, 20.0), NetId(3), LayerId::F_CU, "p3b"),
        ],
        "fp3",
    ));
    b.tracks.push(seg(pt(0.0, 20.0), pt(0.0, 24.0), NetId(3), LayerId::F_CU, w, true, "s3-locked-1"));
    b.tracks.push(seg(pt(0.0, 24.0), pt(10.0, 24.0), NetId(3), LayerId::F_CU, w, true, "s3-locked-2"));
    b.tracks.push(seg(pt(10.0, 24.0), pt(10.0, 20.0), NetId(3), LayerId::F_CU, w, true, "s3-locked-3"));

    // TUNE: generated tuning_pattern meander must NOT be flattened
    b.footprints.push(make_footprint(
        "U4",
        vec![
            smd_pad("1", pt(0.0, 30.0), NetId(5), LayerId::F_CU, "p5a"),
            smd_pad("2", pt(10.0, 30.0), NetId(5), LayerId::F_CU, "p5b"),
        ],
        "fp4",
    ));
    b.tracks.push(seg(pt(0.0, 30.0), pt(3.0, 30.0), NetId(5), LayerId::F_CU, w, false, "t-1"));
    b.tracks.push(seg(pt(3.0, 30.0), pt(3.0, 32.0), NetId(5), LayerId::F_CU, w, false, "t-2"));
    b.tracks.push(seg(pt(3.0, 32.0), pt(6.0, 32.0), NetId(5), LayerId::F_CU, w, false, "t-3"));
    b.tracks.push(seg(pt(6.0, 32.0), pt(6.0, 30.0), NetId(5), LayerId::F_CU, w, false, "t-4"));
    b.tracks.push(seg(pt(6.0, 30.0), pt(10.0, 30.0), NetId(5), LayerId::F_CU, w, false, "t-5"));
    b.groups.push(Group {
        uuid: "gen-tune".into(),
        name: "tuning_pattern:tune1".into(),
        members: vec![
            "t-1".into(),
            "t-2".into(),
            "t-3".into(),
            "t-4".into(),
            "t-5".into(),
        ],
    });

    b
}

// req: REQ_RTE_085
#[test]
fn req_rte_085_selected_routes_shortened_with_corners_joints_and_vias_removed_and_connectivity_unchanged() {
    let b = build_test_board();
    let idx_before = CopperIndex::build(&b);
    let drc_before: Vec<_> = ticad_drc::run(&b, &idx_before, &ticad_drc::DrcOptions::default())
        .into_iter()
        .filter(|v| {
            !matches!(
                v.kind,
                "via_dangling" | "track_dangling" | "unconnected_pin" | "unconnected_items"
            )
        })
        .collect();
    assert!(drc_before.is_empty(), "fixture board should start DRC clean: {drc_before:?}");

    let rats_before = ticad_conn::ratsnest(&b);
    let sig1_len_before = net_length(&b, NetId(1));
    let sig2_len_before = net_length(&b, NetId(2));
    let sig3_tracks_before: Vec<Track> = b.tracks.iter().filter(|t| t.net == NetId(3)).cloned().collect();
    let tune_tracks_before: Vec<Track> = b.tracks.iter().filter(|t| t.net == NetId(5)).cloned().collect();

    let snap = Snapshot::new(0, Arc::new(b.clone()));
    let lines = assemble_all_lines(&b);
    let excluded: HashSet<String> = ["t-1", "t-2", "t-3", "t-4", "t-5"].into_iter().map(str::to_string).collect();
    let ops_list = optimise_excluding(&snap, &lines, OptimiserEffort::High, &excluded);
    assert!(!ops_list.is_empty(), "optimise should produce operations");

    let mut after = b.clone();
    apply_ops(&mut after, &ops_list);

    // 1. Connectivity unchanged (compare actual ratsnest contents, not just length)
    let rats_after = ticad_conn::ratsnest(&after);
    let rats_key = |edges: &[ticad_conn::RatsnestEdge]| -> Vec<(NetId, i64, i64, i64, i64)> {
        let mut out: Vec<_> = edges
            .iter()
            .map(|e| {
                let (p0, p1) = if (e.a.x, e.a.y) <= (e.b.x, e.b.y) { (e.a, e.b) } else { (e.b, e.a) };
                (e.net, p0.x, p0.y, p1.x, p1.y)
            })
            .collect();
        out.sort();
        out
    };
    assert_eq!(rats_key(&rats_after), rats_key(&rats_before), "connectivity must not change");

    // 2. 0 new DRC violations
    let idx_after = CopperIndex::build(&after);
    let drc_after = ticad_drc::run(&after, &idx_after, &ticad_drc::DrcOptions::default());
    assert!(drc_after.is_empty(), "optimise must produce 0 DRC violations, got: {drc_after:?}");

    // 3. SIG1 shortened to a straight line (1 segment, 0 vias, collinear joint & detour removed)
    assert!(net_length(&after, NetId(1)) < sig1_len_before, "SIG1 should be shortened");
    let sig1_tracks: Vec<&Track> = after.tracks.iter().filter(|t| t.net == NetId(1)).collect();
    assert_eq!(sig1_tracks.len(), 1, "SIG1 should collapse to 1 straight segment, got {sig1_tracks:?}");
    assert!(!after.vias.iter().any(|v| v.uuid == "v1-redundant"), "redundant same-layer via should be removed");

    // 4. SIG2 shortened around the obstacle pad and unnecessary layer-hop vias removed
    assert!(net_length(&after, NetId(2)) < sig2_len_before, "SIG2 should be shortened around obstacle");
    assert!(
        !after.vias.iter().any(|v| v.net == NetId(2)),
        "unnecessary layer-hop vias on SIG2 should be removed, remaining: {:?}",
        after.vias
    );

    // 5. Locked tracks and generated tuning patterns untouched
    let sig3_tracks_after: Vec<Track> = after.tracks.iter().filter(|t| t.net == NetId(3)).cloned().collect();
    assert_eq!(sig3_tracks_after, sig3_tracks_before, "locked tracks must be untouched");
    let tune_tracks_after: Vec<Track> = after.tracks.iter().filter(|t| t.net == NetId(5)).cloned().collect();
    assert_eq!(tune_tracks_after, tune_tracks_before, "generated tuning_pattern tracks must not be flattened");
}

#[test]
fn optimise_is_idempotent() {
    let b = build_test_board();
    let snap1 = Snapshot::new(0, Arc::new(b.clone()));
    let lines1 = assemble_all_lines(&b);
    let excluded: HashSet<String> = ["t-1", "t-2", "t-3", "t-4", "t-5"].into_iter().map(str::to_string).collect();
    let ops1 = optimise_excluding(&snap1, &lines1, OptimiserEffort::High, &excluded);
    assert!(!ops1.is_empty());

    let mut b2 = b;
    apply_ops(&mut b2, &ops1);

    let snap2 = Snapshot::new(1, Arc::new(b2.clone()));
    let lines2 = assemble_all_lines(&b2);
    let ops2 = optimise_excluding(&snap2, &lines2, OptimiserEffort::High, &excluded);
    assert!(ops2.is_empty(), "second optimise pass should be a no-op, got {ops2:?}");
}

#[test]
fn optimise_identical_at_1_and_8_threads() {
    let mut b = base_board();
    let w = 250_000;
    for k in 0..12 {
        let y = (k as f64) * 5.0;
        let net = NetId(1);
        b.footprints.push(make_footprint(
            &format!("U{k}"),
            vec![
                smd_pad("1", pt(0.0, y), net, LayerId::F_CU, &format!("p{k}a")),
                smd_pad("2", pt(12.0, y), net, LayerId::F_CU, &format!("p{k}b")),
            ],
            &format!("fp{k}"),
        ));
        b.tracks.push(seg(pt(0.0, y), pt(4.0, y), net, LayerId::F_CU, w, false, &format!("t{k}-1")));
        b.tracks.push(seg(pt(4.0, y), pt(4.0, y + 2.0), net, LayerId::F_CU, w, false, &format!("t{k}-2")));
        b.tracks.push(seg(pt(4.0, y + 2.0), pt(8.0, y + 2.0), net, LayerId::F_CU, w, false, &format!("t{k}-3")));
        b.tracks.push(seg(pt(8.0, y + 2.0), pt(8.0, y), net, LayerId::F_CU, w, false, &format!("t{k}-4")));
        b.tracks.push(seg(pt(8.0, y), pt(12.0, y), net, LayerId::F_CU, w, false, &format!("t{k}-5")));
    }

    let snap = Snapshot::new(0, Arc::new(b.clone()));
    let lines = assemble_all_lines(&b);

    let pool1 = rayon::ThreadPoolBuilder::new().num_threads(1).build().unwrap();
    let ops1 = pool1.install(|| with_uuid_sequence((0x1234_5678, 0), || optimise(&snap, &lines, OptimiserEffort::High)));

    let pool8 = rayon::ThreadPoolBuilder::new().num_threads(8).build().unwrap();
    let ops8 = pool8.install(|| with_uuid_sequence((0x1234_5678, 0), || optimise(&snap, &lines, OptimiserEffort::High)));

    assert!(!ops1.is_empty());
    assert_eq!(ops1, ops8, "optimise output must be identical at 1 and 8 threads");
}

#[test]
fn user_group_named_tuning_is_not_frozen() {
    let mut b = base_board();
    let w = 250_000;
    let net = NetId(1);
    b.footprints.push(make_footprint(
        "U1",
        vec![
            smd_pad("1", pt(0.0, 0.0), net, LayerId::F_CU, "p1"),
            smd_pad("2", pt(10.0, 0.0), net, LayerId::F_CU, "p2"),
        ],
        "fp1",
    ));
    b.tracks.push(seg(pt(0.0, 0.0), pt(5.0, 0.0), net, LayerId::F_CU, w, false, "ut1"));
    b.tracks.push(seg(pt(5.0, 0.0), pt(5.0, 4.0), net, LayerId::F_CU, w, false, "ut2"));
    b.tracks.push(seg(pt(5.0, 4.0), pt(10.0, 0.0), net, LayerId::F_CU, w, false, "ut3"));
    b.groups.push(Group {
        uuid: "user-grp".into(),
        name: "my-tuning-group".into(),
        members: vec!["ut1".into(), "ut2".into(), "ut3".into()],
    });

    let snap = Snapshot::new(0, Arc::new(b.clone()));
    let lines = assemble_all_lines(&b);
    let ops_list = optimise(&snap, &lines, OptimiserEffort::Medium);
    assert!(!ops_list.is_empty(), "ordinary user group containing 'tuning' must still be optimised");
}

#[test]
fn t_join_on_segment_body_preserves_connectivity() {
    let mut b = base_board();
    let w = 250_000;
    let net = NetId(1);
    b.footprints.push(make_footprint(
        "U1",
        vec![
            smd_pad("1", pt(0.0, 0.0), net, LayerId::F_CU, "p1"),
            smd_pad("2", pt(10.0, 10.0), net, LayerId::F_CU, "p2"),
            smd_pad("3", pt(5.0, -5.0), net, LayerId::F_CU, "p3"),
        ],
        "fp1",
    ));
    // Main L-shaped line: (0,0) -> (10,0) -> (10,10)
    b.tracks.push(seg(pt(0.0, 0.0), pt(10.0, 0.0), net, LayerId::F_CU, w, false, "main-1"));
    b.tracks.push(seg(pt(10.0, 0.0), pt(10.0, 10.0), net, LayerId::F_CU, w, false, "main-2"));
    // T-join branch meeting the middle of main-1 at (5,0) -> pad 3 at (5,-5)
    b.tracks.push(seg(pt(5.0, 0.0), pt(5.0, -5.0), net, LayerId::F_CU, w, false, "branch"));

    assert!(ticad_conn::ratsnest(&b).is_empty());

    let snap = Snapshot::new(0, Arc::new(b.clone()));
    let lines = assemble_all_lines(&b);
    let ops_list = optimise(&snap, &lines, OptimiserEffort::High);

    let mut after = b.clone();
    apply_ops(&mut after, &ops_list);
    assert!(
        ticad_conn::ratsnest(&after).is_empty(),
        "optimise must not break T-join connectivity"
    );
}

#[test]
fn off_center_annulus_via_is_not_removed() {
    let mut b = base_board();
    let w = 250_000;
    let net = NetId(1);
    b.footprints.push(make_footprint(
        "U1",
        vec![
            smd_pad("1", pt(0.0, 0.0), net, LayerId::F_CU, "p1"),
            smd_pad("2", pt(10.0, 0.0), net, LayerId::F_CU, "p2"),
            smd_pad("3", pt(5.15, 5.0), net, LayerId::B_CU, "p3"),
        ],
        "fp1",
    ));
    b.tracks.push(seg(pt(0.0, 0.0), pt(5.0, 0.0), net, LayerId::F_CU, w, false, "f1"));
    b.tracks.push(seg(pt(5.0, 0.0), pt(10.0, 0.0), net, LayerId::F_CU, w, false, "f2"));
    // Via at (5.0, 0.0) with size 0.6 mm (radius 0.3 mm).
    b.vias.push(via(pt(5.0, 0.0), net, "v-offcenter"));
    // Track on B.Cu ending at (5.15, 0.0) — inside the via annulus, but off-center!
    b.tracks.push(seg(pt(5.15, 0.0), pt(5.15, 5.0), net, LayerId::B_CU, w, false, "b1"));

    assert!(ticad_conn::ratsnest(&b).is_empty());

    let snap = Snapshot::new(0, Arc::new(b.clone()));
    let lines = assemble_all_lines(&b);
    let ops_list = optimise(&snap, &lines, OptimiserEffort::High);

    let mut after = b.clone();
    apply_ops(&mut after, &ops_list);
    assert!(
        after.vias.iter().any(|v| v.uuid == "v-offcenter"),
        "via with off-center annulus connection on B.Cu must not be removed"
    );
    assert!(ticad_conn::ratsnest(&after).is_empty());
}
