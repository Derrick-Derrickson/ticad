//! Acceptance and unit tests for via drag and multi-track drag (T2.541, REQ_RTE_080, REQ_RTE_081).

use std::sync::Arc;
use ticad_core::{ops, Snapshot};
use ticad_drc::DrcOptions;
use ticad_geom::CopperIndex;
use ticad_model::stack::LayerStack;
use ticad_model::{
    Board, Footprint, LayerDef, LayerId, LayerSet, NetId, Pad, PadKind, PadShape, Point, Track,
    TrackGeom, Via,
};
use ticad_route::drag::{drag, DragItem, DragMode};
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

fn via(pos: Point, net: NetId, size: i64, drill: i64, locked: bool, uuid: &str) -> Via {
    Via {
        pos,
        size,
        drill,
        layers: (LayerId::F_CU, LayerId::B_CU),
        net,
        locked,
        unused: Default::default(),
        padstack: Default::default(),
        uuid: uuid.to_string(),
        drill_info: Default::default(),
    }
}

fn footprint(reference: &str, pads: Vec<Pad>, uuid: &str) -> Footprint {
    Footprint {
        lib_id: "Test:U".into(),
        reference: reference.to_string(),
        value: "U".into(),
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
    b.nets = Arc::new(vec![
        String::new(),
        "SIG1".to_string(),
        "SIG2".to_string(),
        "SIG3".to_string(),
        "SIG4".to_string(),
    ]);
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

fn apply_ops(board: &Board, ops_list: &[ticad_core::Op]) -> Board {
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
        "expected 0 DRC violations, got {}:\n{}",
        viols.len(),
        viols
            .iter()
            .map(|v| v.describe())
            .collect::<Vec<_>>()
            .join("\n")
    );
}

fn is_45_or_90_deg(a: Point, b: Point) -> bool {
    let dx = (b.x - a.x).abs();
    let dy = (b.y - a.y).abs();
    dx <= 10 || dy <= 10 || (dx - dy).abs() <= 10
}

// req: REQ_RTE_080
#[test]
fn req_rte_080_via_dragged_with_attached_tracks_following_and_copper_shoved() {
    let mut b = make_board();
    let w = 250_000;

    let fp = footprint(
        "U1",
        vec![
            pad(pt(0.0, 10.0), NetId(1), LayerId::F_CU, "1", "p-sig1-a"),
            pad(pt(20.0, 10.0), NetId(1), LayerId::B_CU, "2", "p-sig1-b"),
            pad(pt(0.0, 11.6), NetId(2), LayerId::F_CU, "3", "p-sig2-a"),
            pad(pt(20.0, 11.6), NetId(2), LayerId::F_CU, "4", "p-sig2-b"),
            pad(pt(0.0, 11.6), NetId(3), LayerId::B_CU, "5", "p-sig3-a"),
            pad(pt(20.0, 11.6), NetId(3), LayerId::B_CU, "6", "p-sig3-b"),
        ],
        "fp-u1",
    );
    b.footprints.push(fp);

    // SIG1: F.Cu track from (0,10) to via (10,10), and B.Cu track from via (10,10) to (20,10).
    b.vias.push(via(pt(10.0, 10.0), NetId(1), 600_000, 300_000, false, "v-sig1"));
    b.tracks.push(seg(
        pt(0.0, 10.0),
        pt(10.0, 10.0),
        NetId(1),
        LayerId::F_CU,
        w,
        false,
        "t-sig1-f",
    ));
    b.tracks.push(seg(
        pt(10.0, 10.0),
        pt(20.0, 10.0),
        NetId(1),
        LayerId::B_CU,
        w,
        false,
        "t-sig1-b",
    ));

    // SIG2 on F.Cu and SIG3 on B.Cu at y=11.6: dragging v-sig1 to (10, 11.5) must shove both.
    b.tracks.push(seg(
        pt(0.0, 11.6),
        pt(20.0, 11.6),
        NetId(2),
        LayerId::F_CU,
        w,
        false,
        "t-sig2",
    ));
    b.tracks.push(seg(
        pt(0.0, 11.6),
        pt(20.0, 11.6),
        NetId(3),
        LayerId::B_CU,
        w,
        false,
        "t-sig3",
    ));

    let snap = Snapshot::new(0, Arc::new(b));
    let ops_list = drag(
        &snap,
        &[DragItem::via("v-sig1")],
        pt(0.0, 1.5),
        DragMode::shove(),
    )
    .expect("via drag with shove should succeed");
    assert!(!ops_list.is_empty());

    let after = apply_ops(&snap.board, &ops_list);
    assert_drc_clean(&after);

    let moved_via = after
        .vias
        .iter()
        .find(|v| v.uuid == "v-sig1")
        .expect("via should still exist");
    assert_eq!(moved_via.pos, pt(10.0, 11.5));

    // Attached tracks on both F.Cu and B.Cu must stay connected to the moved via.
    let f_attached = after
        .tracks
        .iter()
        .any(|t| t.net == NetId(1) && t.layer == LayerId::F_CU && (t.endpoints().0 == pt(10.0, 11.5) || t.endpoints().1 == pt(10.0, 11.5)));
    let b_attached = after
        .tracks
        .iter()
        .any(|t| t.net == NetId(1) && t.layer == LayerId::B_CU && (t.endpoints().0 == pt(10.0, 11.5) || t.endpoints().1 == pt(10.0, 11.5)));
    assert!(f_attached, "F.Cu attached track must follow moved via");
    assert!(b_attached, "B.Cu attached track must follow moved via");

    // Both SIG2 (F.Cu) and SIG3 (B.Cu) must have been shoved out of y=11.6.
    let sig2_max_y = after
        .tracks
        .iter()
        .filter(|t| t.net == NetId(2))
        .flat_map(|t| [t.endpoints().0.y, t.endpoints().1.y])
        .max()
        .unwrap();
    let sig3_max_y = after
        .tracks
        .iter()
        .filter(|t| t.net == NetId(3))
        .flat_map(|t| [t.endpoints().0.y, t.endpoints().1.y])
        .max()
        .unwrap();
    assert!(
        sig2_max_y > 12_000_000,
        "SIG2 on F.Cu should be shoved past the via, got max_y={sig2_max_y}"
    );
    assert!(
        sig3_max_y > 12_000_000,
        "SIG3 on B.Cu should be shoved past the via, got max_y={sig3_max_y}"
    );

    // Connectivity must be preserved for all nets.
    assert!(
        ticad_conn::ratsnest(&after).is_empty(),
        "all nets must remain fully connected after via drag"
    );
}

// req: REQ_RTE_081
#[test]
fn req_rte_081_two_or_more_tracks_dragged_together_with_shove() {
    let mut b = make_board();
    let layer = LayerId::F_CU;
    let w = 250_000;

    let fp = footprint(
        "U1",
        vec![
            pad(pt(0.0, 0.0), NetId(1), layer, "1", "p1a"),
            pad(pt(20.0, 0.0), NetId(1), layer, "2", "p1b"),
            pad(pt(-2.0, 0.0), NetId(2), layer, "3", "p2a"),
            pad(pt(22.0, 0.0), NetId(2), layer, "4", "p2b"),
            pad(pt(-4.0, 8.5), NetId(3), layer, "5", "p3a"),
            pad(pt(24.0, 8.5), NetId(3), layer, "6", "p3b"),
        ],
        "fp-u1",
    );
    b.footprints.push(fp);

    // SIG1 horizontal middle segment at y = 5.0 mm.
    b.tracks.push(seg(pt(0.0, 0.0), pt(5.0, 5.0), NetId(1), layer, w, false, "t1-l"));
    b.tracks.push(seg(pt(5.0, 5.0), pt(15.0, 5.0), NetId(1), layer, w, false, "t1-mid"));
    b.tracks.push(seg(pt(15.0, 5.0), pt(20.0, 0.0), NetId(1), layer, w, false, "t1-r"));

    // SIG2 horizontal middle segment at y = 6.0 mm (1.0 mm spacing from SIG1).
    b.tracks.push(seg(pt(-2.0, 0.0), pt(4.0, 6.0), NetId(2), layer, w, false, "t2-l"));
    b.tracks.push(seg(pt(4.0, 6.0), pt(16.0, 6.0), NetId(2), layer, w, false, "t2-mid"));
    b.tracks.push(seg(pt(16.0, 6.0), pt(22.0, 0.0), NetId(2), layer, w, false, "t2-r"));

    // SIG3 obstacle track at y = 8.5 mm; dragging t1-mid and t2-mid up by +3.0 mm
    // moves them to y = 8.0 and y = 9.0, so SIG3 must be shoved aside.
    b.tracks.push(seg(pt(-4.0, 8.5), pt(24.0, 8.5), NetId(3), layer, w, false, "t3-obs"));

    let snap = Snapshot::new(0, Arc::new(b));
    let ops_list = drag(
        &snap,
        &[DragItem::segment("t1-mid"), DragItem::segment("t2-mid")],
        pt(0.0, 3.0),
        DragMode::shove(),
    )
    .expect("multi-track drag with shove should succeed");
    assert!(!ops_list.is_empty());

    let after = apply_ops(&snap.board, &ops_list);
    assert_drc_clean(&after);

    let sig1_max_y = after
        .tracks
        .iter()
        .filter(|t| t.net == NetId(1))
        .flat_map(|t| [t.endpoints().0.y, t.endpoints().1.y])
        .max()
        .unwrap();
    let sig2_max_y = after
        .tracks
        .iter()
        .filter(|t| t.net == NetId(2))
        .flat_map(|t| [t.endpoints().0.y, t.endpoints().1.y])
        .max()
        .unwrap();

    assert!(
        (sig1_max_y - 8_000_000).abs() <= 10,
        "SIG1 should reach y=8.0 mm, got {sig1_max_y}"
    );
    assert!(
        (sig2_max_y - 9_000_000).abs() <= 10,
        "SIG2 should reach y=9.0 mm (keeping 1.0 mm spacing), got {sig2_max_y}"
    );

    // Every segment of SIG1 and SIG2 must remain 45/90-degree.
    for t in after.tracks.iter().filter(|t| t.net == NetId(1) || t.net == NetId(2)) {
        let (a, c) = t.endpoints();
        assert!(
            is_45_or_90_deg(a, c),
            "multi-track drag must preserve 45/90-degree geometry, got ({a:?} -> {c:?})"
        );
    }

    // SIG3 must have been shoved above y = 9.0 mm + clearance.
    let sig3_max_y = after
        .tracks
        .iter()
        .filter(|t| t.net == NetId(3))
        .flat_map(|t| [t.endpoints().0.y, t.endpoints().1.y])
        .max()
        .unwrap();
    assert!(
        sig3_max_y > 9_400_000,
        "SIG3 should be shoved past SIG2 at y=9.0 mm, got {sig3_max_y}"
    );

    assert!(
        ticad_conn::ratsnest(&after).is_empty(),
        "all nets must remain fully connected after multi-track drag"
    );
}

#[test]
fn zero_violations_after_each() {
    let w = 250_000;
    let layer = LayerId::F_CU;

    // 1. Via drag into a locked obstacle clamps to last legal position with 0 violations.
    let mut b_via = make_board();
    let fp_via = footprint(
        "U1",
        vec![
            pad(pt(0.0, 10.0), NetId(1), LayerId::F_CU, "1", "pv1"),
            pad(pt(20.0, 10.0), NetId(1), LayerId::B_CU, "2", "pv2"),
        ],
        "fp-via",
    );
    b_via.footprints.push(fp_via);
    b_via.vias.push(via(pt(10.0, 10.0), NetId(1), 600_000, 300_000, false, "v1"));
    b_via.tracks.push(seg(pt(0.0, 10.0), pt(10.0, 10.0), NetId(1), LayerId::F_CU, w, false, "tf"));
    b_via.tracks.push(seg(pt(10.0, 10.0), pt(20.0, 10.0), NetId(1), LayerId::B_CU, w, false, "tb"));
    b_via.tracks.push(seg(pt(0.0, 13.0), pt(20.0, 13.0), NetId(2), LayerId::F_CU, w, true, "t-lock"));

    let snap_via = Snapshot::new(0, Arc::new(b_via));
    let ops_via = drag(
        &snap_via,
        &[DragItem::via("v1")],
        pt(0.0, 5.0),
        DragMode::shove(),
    )
    .expect("via drag into locked obstacle should stop at last legal position");
    let after_via = apply_ops(&snap_via.board, &ops_via);
    assert_drc_clean(&after_via);
    let v1_after = after_via.vias.iter().find(|v| v.uuid == "v1").unwrap();
    assert!(
        v1_after.pos.y > 10_000_000 && v1_after.pos.y < 13_000_000,
        "via should advance and stop before locked track at y=13.0, got y={}",
        v1_after.pos.y
    );

    // 2. Three-track drag with shove into a locked obstacle also yields 0 violations.
    let mut b_multi = make_board();
    b_multi.tracks.push(seg(pt(2.0, 4.0), pt(12.0, 4.0), NetId(1), layer, w, false, "m1"));
    b_multi.tracks.push(seg(pt(2.0, 5.0), pt(12.0, 5.0), NetId(2), layer, w, false, "m2"));
    b_multi.tracks.push(seg(pt(2.0, 6.0), pt(12.0, 6.0), NetId(3), layer, w, false, "m3"));
    b_multi.tracks.push(seg(pt(0.0, 8.5), pt(14.0, 8.5), NetId(4), layer, w, true, "m-lock"));

    let snap_multi = Snapshot::new(0, Arc::new(b_multi));
    let ops_multi = drag(
        &snap_multi,
        &[
            DragItem::segment("m1"),
            DragItem::segment("m2"),
            DragItem::segment("m3"),
        ],
        pt(0.0, 4.0),
        DragMode::shove(),
    )
    .expect("3-track drag into locked obstacle should stop at last legal position");
    let after_multi = apply_ops(&snap_multi.board, &ops_multi);
    assert_drc_clean(&after_multi);
}

#[test]
fn via_is_never_dragged_off_needed_layer_transition() {
    let mut b = make_board();
    let w = 250_000;

    // Pad on F.Cu at (10, 10) with via-in-pad v1 connecting F.Cu pad to B.Cu track (10, 10)->(20, 10).
    let fp = footprint(
        "U1",
        vec![
            pad(pt(10.0, 10.0), NetId(1), LayerId::F_CU, "1", "p-f"),
            pad(pt(20.0, 10.0), NetId(1), LayerId::B_CU, "2", "p-b"),
        ],
        "fp-u1",
    );
    b.footprints.push(fp);
    b.vias.push(via(pt(10.0, 10.0), NetId(1), 600_000, 300_000, false, "v-pad"));
    b.tracks.push(seg(
        pt(10.0, 10.0),
        pt(20.0, 10.0),
        NetId(1),
        LayerId::B_CU,
        w,
        false,
        "t-b",
    ));

    let snap = Snapshot::new(0, Arc::new(b));
    assert!(
        ticad_conn::ratsnest(&snap.board).is_empty(),
        "initial board must be connected"
    );

    // Reject mode must refuse dragging the via off the F.Cu pad it transitions from.
    let err = drag(
        &snap,
        &[DragItem::via("v-pad")],
        pt(-5.0, 0.0),
        DragMode::new(ConflictMode::Reject, false),
    );
    assert!(
        err.is_err(),
        "dragging via off its needed F.Cu pad transition must be rejected"
    );

    // Shove mode clamps so connectivity is preserved (ratsnest remains empty).
    if let Ok(ops_clamped) = drag(
        &snap,
        &[DragItem::via("v-pad")],
        pt(-5.0, 0.0),
        DragMode::shove(),
    ) {
        let after = apply_ops(&snap.board, &ops_clamped);
        assert_drc_clean(&after);
        assert!(
            ticad_conn::ratsnest(&after).is_empty(),
            "clamped via drag must preserve layer transition connectivity"
        );
    }
}

#[test]
fn multi_track_drag_adjacent_segments_of_same_net() {
    let mut b = make_board();
    let layer = LayerId::F_CU;
    let w = 250_000;

    let fp = footprint(
        "U1",
        vec![
            pad(pt(0.0, 0.0), NetId(1), layer, "1", "pa"),
            pad(pt(20.0, 0.0), NetId(1), layer, "2", "pb"),
        ],
        "fp-u1",
    );
    b.footprints.push(fp);

    b.tracks.push(seg(pt(0.0, 0.0), pt(5.0, 5.0), NetId(1), layer, w, false, "s0"));
    b.tracks.push(seg(pt(5.0, 5.0), pt(10.0, 5.0), NetId(1), layer, w, false, "s1"));
    b.tracks.push(seg(pt(10.0, 5.0), pt(15.0, 5.0), NetId(1), layer, w, false, "s2"));
    b.tracks.push(seg(pt(15.0, 5.0), pt(20.0, 0.0), NetId(1), layer, w, false, "s3"));

    let snap = Snapshot::new(0, Arc::new(b));
    let ops_list = drag(
        &snap,
        &[DragItem::segment("s1"), DragItem::segment("s2")],
        pt(0.0, 2.0),
        DragMode::shove(),
    )
    .expect("adjacent segments of same net should drag together");
    let after = apply_ops(&snap.board, &ops_list);
    assert_drc_clean(&after);
    assert!(
        ticad_conn::ratsnest(&after).is_empty(),
        "adjacent multi-track drag must preserve connectivity"
    );
}

// Infrastructure test, no requirement (T2.597: drag error starts with a capital and gives a remedy).
#[test]
fn drag_error_is_capitalised_with_remedy() {
    let mut b = make_board();
    let w = 250_000;

    let fp = footprint(
        "U1",
        vec![
            pad(pt(10.0, 10.0), NetId(1), LayerId::F_CU, "1", "p-f"),
            pad(pt(20.0, 10.0), NetId(1), LayerId::B_CU, "2", "p-b"),
        ],
        "fp-u1",
    );
    b.footprints.push(fp);
    b.vias.push(via(pt(10.0, 10.0), NetId(1), 600_000, 300_000, false, "v-pad"));
    b.tracks.push(seg(
        pt(10.0, 10.0),
        pt(20.0, 10.0),
        NetId(1),
        LayerId::B_CU,
        w,
        false,
        "t-b",
    ));

    let snap = Snapshot::new(0, Arc::new(b));
    let err = drag(
        &snap,
        &[DragItem::via("v-pad")],
        pt(-5.0, 0.0),
        DragMode::new(ConflictMode::Reject, false),
    )
    .expect_err("dragging via off its needed F.Cu pad transition must fail");

    let first = err.chars().next().expect("non-empty drag error");
    assert!(
        first.is_uppercase(),
        "drag error must start with a capital letter, got: {err:?}"
    );
    assert!(
        err.contains("Try ") || err.contains("reroute") || err.contains("Reroute"),
        "drag error must include an actionable remedy (UIG-114), got: {err:?}"
    );
}
