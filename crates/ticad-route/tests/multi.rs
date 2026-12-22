//! Tests for multi-track route session core (`MultiRoute`, `shove::push_set`, `drag_set`).

use std::sync::Arc;
use ticad_core::{ops, Snapshot};
use ticad_geom::CopperIndex;
use ticad_model::stack::LayerStack;
use ticad_model::{
    Board, Footprint, LayerDef, LayerId, LayerSet, NetId, Pad, PadKind, PadShape, Point, Track,
    TrackGeom, Zone, ZoneConnection,
};
use ticad_route::drag::{DragItem, DragMode};
use ticad_route::multi::{drag_set, MultiRoute};
use ticad_route::shove::{push_set, ShoveOptions};
use ticad_route::{ConflictMode, Outcome, Route, Start};

fn pt(x_mm: f64, y_mm: f64) -> Point {
    Point::new(
        (x_mm * 1_000_000.0).round() as i64,
        (y_mm * 1_000_000.0).round() as i64,
    )
}

fn make_board() -> Board {
    let mut b = Board::new();
    for (id, kind) in [
        (LayerId::F_CU, "signal"),
        (LayerId::B_CU, "signal"),
        (LayerId::F_MASK, "user"),
        (LayerId::B_MASK, "user"),
        (LayerId::F_PASTE, "user"),
        (LayerId::B_PASTE, "user"),
        (LayerId::EDGE_CUTS, "user"),
    ] {
        b.layers.push(LayerDef {
            id,
            kind: kind.into(),
            user_name: None,
            function: None,
        });
    }
    b.stack = LayerStack::default_for(&["F.Cu".to_owned(), "B.Cu".to_owned()], 1_600_000);
    b.intern_net("DP");
    b.intern_net("DN");
    b.intern_net("OBS");
    let rules = Arc::make_mut(&mut b.rules);
    rules.clearance = 150_000;
    rules.min_track_width = 150_000;
    rules.track_width = 200_000;
    rules.via_size = 600_000;
    rules.via_drill = 300_000;
    b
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

fn smd_pad(pos: Point, net: NetId, number: &str, uuid: &str) -> Pad {
    let mut layers = LayerSet::single(LayerId::F_CU);
    layers.insert(LayerId::F_MASK);
    layers.insert(LayerId::F_PASTE);
    Pad {
        number: number.to_string(),
        kind: PadKind::Smd,
        shape: PadShape::Rect,
        pos,
        size: (600_000, 600_000),
        angle: 0.0,
        drill: None,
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
        uuid: uuid.to_string(),
    }
}

fn make_fp(reference: &str, pads: Vec<Pad>, uuid: &str) -> Footprint {
    Footprint {
        lib_id: "Test:U".into(),
        reference: reference.to_string(),
        value: "U".into(),
        pos: Point::ZERO,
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

/// Perpendicular distance from point `p` to the infinite line through `a` and `b`.
fn perp_dist(a: Point, b: Point, p: Point) -> f64 {
    let dx = (b.x - a.x) as f64;
    let dy = (b.y - a.y) as f64;
    let len = (dx * dx + dy * dy).sqrt();
    assert!(len > 0.0);
    ((p.x - a.x) as f64 * (-dy) + (p.y - a.y) as f64 * dx).abs() / len
}

#[test]
fn multi_route_two_members_keep_offset_round_45_corner() {
    let b = make_board();
    let idx = CopperIndex::build(&b);
    let offset = 300_000; // 0.3 mm each side => 0.6 mm centre-to-centre

    let r0 = Route::begin(
        &b,
        &idx,
        Start::Point { at: pt(0.0, 0.3), layer: LayerId::F_CU, net: Some("DP") },
        Some(LayerId::F_CU),
        Some(200_000),
    )
    .unwrap();
    let r1 = Route::begin(
        &b,
        &idx,
        Start::Point { at: pt(0.0, -0.3), layer: LayerId::F_CU, net: Some("DN") },
        Some(LayerId::F_CU),
        Some(200_000),
    )
    .unwrap();

    let mut mr = MultiRoute::new(vec![r0, r1], vec![offset, -offset], pt(0.0, 0.0)).unwrap();

    // Horizontal segment then 45-degree turn up-right.
    let o1 = mr.to(&b, &idx, pt(10.0, 0.0));
    assert!(matches!(o1, Outcome::Accepted { .. }), "step 1 failed: {o1:?}");

    let o2 = mr.to(&b, &idx, pt(15.0, 5.0));
    assert!(matches!(o2, Outcome::Accepted { .. }), "step 2 failed: {o2:?}");

    // Both members must have 2 connected segments, and their perpendicular spacing
    // on both the horizontal run and the 45-degree run must stay 0.6 mm (within 2 nm rounding).
    let t0 = &mr.routes()[0].tracks;
    let t1 = &mr.routes()[1].tracks;
    assert_eq!(t0.len(), 2);
    assert_eq!(t1.len(), 2);

    // Continuity at corner for each member.
    assert_eq!(t0[0].endpoints().1, t0[1].endpoints().0);
    assert_eq!(t1[0].endpoints().1, t1[1].endpoints().0);

    // Spacing on segment 0 (horizontal).
    let (a0, b0) = t0[0].endpoints();
    let (c0, d0) = t1[0].endpoints();
    assert!((perp_dist(a0, b0, c0) - 600_000.0).abs() <= 5.0);
    assert!((perp_dist(a0, b0, d0) - 600_000.0).abs() <= 5.0);

    // Spacing on segment 1 (45-degree).
    let (a1, b1) = t0[1].endpoints();
    let (c1, d1) = t1[1].endpoints();
    assert!((perp_dist(a1, b1, c1) - 600_000.0).abs() <= 5.0);
    assert!((perp_dist(a1, b1, d1) - 600_000.0).abs() <= 5.0);
}

#[test]
fn multi_route_reject_names_member_and_blocker() {
    let mut b = make_board();
    // Place an obstacle pad on net OBS directly in the path of member 1 (y = -0.3 mm).
    b.footprints.push(make_fp(
        "U1",
        vec![smd_pad(pt(6.0, -0.3), NetId(3), "1", "pad-obs")],
        "fp-u1",
    ));
    let idx = CopperIndex::build(&b);
    let offset = 300_000;

    let mut r0 = Route::begin(
        &b,
        &idx,
        Start::Point { at: pt(0.0, 0.3), layer: LayerId::F_CU, net: Some("DP") },
        Some(LayerId::F_CU),
        Some(200_000),
    )
    .unwrap();
    let mut r1 = Route::begin(
        &b,
        &idx,
        Start::Point { at: pt(0.0, -0.3), layer: LayerId::F_CU, net: Some("DN") },
        Some(LayerId::F_CU),
        Some(200_000),
    )
    .unwrap();
    r0.settings.conflict_mode = ConflictMode::Reject;
    r1.settings.conflict_mode = ConflictMode::Reject;

    let mut mr = MultiRoute::new(vec![r0, r1], vec![offset, -offset], pt(0.0, 0.0)).unwrap();

    let out = mr.to(&b, &idx, pt(10.0, 0.0));
    match out {
        Outcome::Rejected { blocker, furthest } => {
            assert!(
                blocker.what.contains("DN") || blocker.what.contains("member 1"),
                "reject should name member: {}",
                blocker.what
            );
            assert!(
                blocker.what.contains("U1.1") || blocker.what.contains("OBS"),
                "reject should name blocker: {}",
                blocker.what
            );
            assert!(
                furthest.x > 0 && furthest.x < pt(6.0, 0.0).x,
                "furthest legal point should stop before obstacle, got {:?}",
                furthest
            );
        }
        other => panic!("expected Rejected, got {other:?}"),
    }
    // No partial tracks committed on reject.
    assert_eq!(mr.pending_len(), 0);
    assert!(mr.routes()[0].tracks.is_empty());
    assert!(mr.routes()[1].tracks.is_empty());
}

#[test]
fn push_set_moves_obstacle_once_for_both_members() {
    let mut b = make_board();
    // Obstacle track on net OBS running horizontally at y = 0.0 mm (right between the two members).
    b.tracks.push(seg(
        pt(0.0, 0.0),
        pt(10.0, 0.0),
        NetId(3),
        LayerId::F_CU,
        200_000,
        false,
        "obs-track",
    ));
    // Anchor ends of obs-track outside x = 1..9 so it has fixed ends.
    b.tracks.push(seg(
        pt(0.0, 3.0),
        pt(0.0, 0.0),
        NetId(3),
        LayerId::F_CU,
        200_000,
        true,
        "obs-anchor-l",
    ));
    b.tracks.push(seg(
        pt(10.0, 0.0),
        pt(10.0, 3.0),
        NetId(3),
        LayerId::F_CU,
        200_000,
        true,
        "obs-anchor-r",
    ));

    let m0 = seg(pt(1.0, 0.3), pt(9.0, 0.3), NetId(1), LayerId::F_CU, 200_000, false, "m0");
    let m1 = seg(pt(1.0, -0.3), pt(9.0, -0.3), NetId(2), LayerId::F_CU, 200_000, false, "m1");

    let pushed = push_set(
        &b,
        &[],
        &[],
        &[m0.clone(), m1.clone()],
        &[],
        ShoveOptions { max_lines: 6, shove_vias: true },
    )
    .expect("push_set should succeed");

    // The obstacle line should be reshaped ONCE for both members, not once per member.
    assert_eq!(pushed.lines, 1, "expected obstacle line to be pushed once, got {}", pushed.lines);
    assert!(pushed.removed.contains(&"obs-track".to_string()));

    // Apply ops to board and verify both members clear all OBS tracks.
    let mut after = b.clone();
    after.tracks.retain(|t| !pushed.removed.contains(&t.uuid));
    for t in &pushed.added {
        after.tracks.push(t.clone());
    }
    after.tracks.push(m0);
    after.tracks.push(m1);

    let idx = CopperIndex::build(&after);
    let viols = ticad_drc::copper_clearance(
        &after,
        &idx,
        &ticad_drc::DrcOptions {
            region: None,
            skip_unconnected: true,
            mode: ticad_drc::DrcMode::Online,
        },
    );
    assert!(viols.is_empty(), "expected clean DRC after push_set, got: {viols:?}");
}

#[test]
fn multi_route_undo_steps_all_members() {
    let b = make_board();
    let idx = CopperIndex::build(&b);
    let offset = 500_000;

    let r0 = Route::begin(
        &b,
        &idx,
        Start::Point { at: pt(0.0, 0.5), layer: LayerId::F_CU, net: Some("DP") },
        Some(LayerId::F_CU),
        Some(200_000),
    )
    .unwrap();
    let r1 = Route::begin(
        &b,
        &idx,
        Start::Point { at: pt(0.0, -0.5), layer: LayerId::F_CU, net: Some("DN") },
        Some(LayerId::F_CU),
        Some(200_000),
    )
    .unwrap();

    let mut mr = MultiRoute::new(vec![r0, r1], vec![offset, -offset], pt(0.0, 0.0)).unwrap();

    assert!(matches!(mr.to(&b, &idx, pt(10.0, 0.0)), Outcome::Accepted { .. }));
    let head_after_1_m0 = mr.routes()[0].head;
    let head_after_1_m1 = mr.routes()[1].head;

    assert!(matches!(mr.to(&b, &idx, pt(15.0, 5.0)), Outcome::Accepted { .. }));
    assert!(matches!(mr.via(&b, &idx, LayerId::B_CU), Outcome::Accepted { .. }));
    assert_eq!(mr.pending_len(), 3);
    assert_eq!(mr.layer(), LayerId::B_CU);

    // Undo via step.
    assert_eq!(mr.undo(1), 1);
    assert_eq!(mr.pending_len(), 2);
    assert_eq!(mr.layer(), LayerId::F_CU);
    assert!(mr.routes()[0].vias.is_empty());
    assert!(mr.routes()[1].vias.is_empty());

    // Undo 45-degree corner step: both members must restore their pre-corner endpoints.
    assert_eq!(mr.undo(1), 1);
    assert_eq!(mr.pending_len(), 1);
    assert_eq!(mr.routes()[0].tracks.len(), 1);
    assert_eq!(mr.routes()[1].tracks.len(), 1);
    assert_eq!(mr.routes()[0].head, head_after_1_m0);
    assert_eq!(mr.routes()[1].head, head_after_1_m1);
    assert_eq!(mr.routes()[0].tracks[0].endpoints().1, head_after_1_m0);
    assert_eq!(mr.routes()[1].tracks[0].endpoints().1, head_after_1_m1);

    // Undo first step.
    assert_eq!(mr.undo(1), 1);
    assert_eq!(mr.pending_len(), 0);
    assert!(mr.routes()[0].tracks.is_empty());
    assert!(mr.routes()[1].tracks.is_empty());
    assert!(mr.commit_ops().is_empty());
}

#[test]
fn drag_set_moves_coupled_segments_and_pushes_obstacle_once() {
    let mut b = make_board();
    // Coupled pair segments at y = 0.3 and y = -0.3, from x = 2 to x = 8.
    b.tracks.push(seg(pt(2.0, 0.3), pt(8.0, 0.3), NetId(1), LayerId::F_CU, 200_000, false, "pair-0"));
    b.tracks.push(seg(pt(2.0, -0.3), pt(8.0, -0.3), NetId(2), LayerId::F_CU, 200_000, false, "pair-1"));
    // Obstacle track above at y = 1.0, anchored at both ends.
    b.tracks.push(seg(pt(2.0, 1.0), pt(8.0, 1.0), NetId(3), LayerId::F_CU, 200_000, false, "obs-mid"));
    b.tracks.push(seg(pt(0.0, 4.0), pt(2.0, 1.0), NetId(3), LayerId::F_CU, 200_000, true, "obs-l"));
    b.tracks.push(seg(pt(8.0, 1.0), pt(10.0, 4.0), NetId(3), LayerId::F_CU, 200_000, true, "obs-r"));

    let snap = Snapshot::new(0, Arc::new(b));
    let ops_list = drag_set(
        &snap,
        &[DragItem::segment("pair-0"), DragItem::segment("pair-1")],
        pt(0.0, 0.8),
        DragMode::shove(),
    )
    .expect("drag_set should succeed");

    let mut after = (*snap.board).clone();
    for op in ops_list {
        ops::apply(&mut after, op).unwrap();
    }
    let idx = CopperIndex::build(&after);
    let viols = ticad_drc::copper_clearance(
        &after,
        &idx,
        &ticad_drc::DrcOptions {
            region: None,
            skip_unconnected: true,
            mode: ticad_drc::DrcMode::Online,
        },
    );
    assert!(viols.is_empty(), "expected clean DRC after drag_set, got: {viols:?}");
}

#[test]
fn multi_route_shove_and_commit_ops_are_drc_clean() {
    let mut b = make_board();
    b.tracks.push(seg(
        pt(0.0, 0.0),
        pt(10.0, 0.0),
        NetId(3),
        LayerId::F_CU,
        200_000,
        false,
        "obs-track",
    ));
    b.tracks.push(seg(
        pt(0.0, 3.0),
        pt(0.0, 0.0),
        NetId(3),
        LayerId::F_CU,
        200_000,
        true,
        "obs-anchor-l",
    ));
    b.tracks.push(seg(
        pt(10.0, 0.0),
        pt(10.0, 3.0),
        NetId(3),
        LayerId::F_CU,
        200_000,
        true,
        "obs-anchor-r",
    ));

    let idx = CopperIndex::build(&b);
    let offset = 300_000;
    let r0 = Route::begin(
        &b,
        &idx,
        Start::Point { at: pt(1.0, 0.3), layer: LayerId::F_CU, net: Some("DP") },
        Some(LayerId::F_CU),
        Some(200_000),
    )
    .unwrap();
    let r1 = Route::begin(
        &b,
        &idx,
        Start::Point { at: pt(1.0, -0.3), layer: LayerId::F_CU, net: Some("DN") },
        Some(LayerId::F_CU),
        Some(200_000),
    )
    .unwrap();

    let mut mr = MultiRoute::new(vec![r0, r1], vec![offset, -offset], pt(1.0, 0.0)).unwrap();
    mr.set_conflict_mode(ConflictMode::Shove);

    let o = mr.to(&b, &idx, pt(9.0, 0.0));
    assert!(matches!(o, Outcome::Accepted { .. }), "shove step failed: {o:?}");

    let mut after = b.clone();
    for op in mr.commit_ops() {
        ops::apply(&mut after, op).unwrap();
    }
    let idx_after = CopperIndex::build(&after);
    let viols = ticad_drc::copper_clearance(
        &after,
        &idx_after,
        &ticad_drc::DrcOptions {
            region: None,
            skip_unconnected: true,
            mode: ticad_drc::DrcMode::Online,
        },
    );
    assert!(viols.is_empty(), "expected clean DRC after MultiRoute shove, got: {viols:?}");
}

#[test]
fn multi_route_permitted_layer_reject_in_ignore_and_shove_keeps_members_in_step() {
    let mut b = make_board();
    // Rule area across member 1's path (y in [-1.5, -0.1], x in [8, 14]) forbidding F.Cu for DN.
    b.zones.push(Zone {
        net: NetId::NONE,
        layers: LayerSet::single(LayerId::F_CU),
        name: "NO_FCU_DN".into(),
        priority: 0,
        outline: vec![vec![
            pt(8.0, -1.5),
            pt(14.0, -1.5),
            pt(14.0, -0.1),
            pt(8.0, -0.1),
        ]],
        fills: Default::default(),
        clearance: 0,
        min_thickness: 0,
        thermal_gap: 0,
        thermal_bridge_width: 0,
        keepout: None,
        pad_connection: ZoneConnection::Thermal,
        island_removal: 0,
        min_island_area: 0.0,
        filled: false,
        teardrop: false,
        smoothing: None,
        uuid: "zone-no-fcu-dn".into(),
    });
    b.custom_rules = r#"(version 1)
(rule "dn_no_fcu_in_area"
    (layer F.Cu)
    (condition "A.NetName == 'DN' && A.insideArea('NO_FCU_DN')")
    (constraint disallow track))
"#
    .into();
    let idx = CopperIndex::build(&b);
    let offset = 500_000;

    for mode in [ConflictMode::Ignore, ConflictMode::Shove] {
        let r0 = Route::begin(
            &b,
            &idx,
            Start::Point { at: pt(0.0, 0.5), layer: LayerId::F_CU, net: Some("DP") },
            Some(LayerId::F_CU),
            Some(200_000),
        )
        .unwrap();
        let r1 = Route::begin(
            &b,
            &idx,
            Start::Point { at: pt(0.0, -0.5), layer: LayerId::F_CU, net: Some("DN") },
            Some(LayerId::F_CU),
            Some(200_000),
        )
        .unwrap();

        let mut mr = MultiRoute::new(vec![r0, r1], vec![offset, -offset], pt(0.0, 0.0)).unwrap();
        mr.set_conflict_mode(mode);

        // First step is outside the rule area: both members extend.
        assert!(matches!(mr.to(&b, &idx, pt(5.0, 0.0)), Outcome::Accepted { .. }));
        assert_eq!(mr.pending_len(), 1);
        assert_eq!(mr.routes()[0].tracks.len(), 1);
        assert_eq!(mr.routes()[1].tracks.len(), 1);

        // Second step crosses NO_FCU_DN on member 1 (DN): must reject in both Ignore and Shove,
        // without extending member 0 or pushing a history record.
        let out = mr.to(&b, &idx, pt(12.0, 0.0));
        match &out {
            Outcome::Rejected { blocker, .. } => {
                assert!(
                    blocker.what.contains("member 1") && blocker.what.contains("DN"),
                    "expected member 1 [DN] in blocker, got: {}",
                    blocker.what
                );
            }
            Outcome::Accepted { .. } => {
                panic!("expected rejection when member 1 crosses NO_FCU_DN in mode {mode:?}");
            }
        }
        assert_eq!(mr.pending_len(), 1);
        assert_eq!(mr.head(), pt(5.0, 0.0));
        assert_eq!(mr.routes()[0].tracks.len(), 1);
        assert_eq!(mr.routes()[1].tracks.len(), 1);
        assert_eq!(mr.routes()[0].head, pt(5.0, 0.5));
        assert_eq!(mr.routes()[1].head, pt(5.0, -0.5));

        // Undo must cleanly remove step 1 from both members.
        assert_eq!(mr.undo(1), 1);
        assert_eq!(mr.pending_len(), 0);
        assert_eq!(mr.head(), pt(0.0, 0.0));
        assert!(mr.routes()[0].tracks.is_empty());
        assert!(mr.routes()[1].tracks.is_empty());
    }
}
