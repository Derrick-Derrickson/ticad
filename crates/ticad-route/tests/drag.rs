//! Acceptance and unit tests for `ticad_route::drag` (T2.485, REQ_RTE_078, REQ_RTE_079).

use std::sync::Arc;
use ticad_core::{ops, Snapshot};
use ticad_drc::DrcOptions;
use ticad_geom::CopperIndex;
use ticad_model::{
    Board, Footprint, LayerId, LayerSet, NetId, Pad, PadKind, PadShape, Point, Track, TrackGeom,
};
use ticad_route::drag::{drag, DragItem, DragMode};
use ticad_route::ConflictMode;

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
    let mut b = Board::default();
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
        ..Default::default()
    };
    let viols = ticad_drc::run(board, &idx, &opt);
    assert!(
        viols.is_empty(),
        "expected 0 DRC violations, got {}: {:?}",
        viols.len(),
        viols.iter().map(|v| v.describe()).collect::<Vec<_>>()
    );
}

fn is_45_or_90_deg(a: Point, b: Point) -> bool {
    let dx = (b.x - a.x).abs();
    let dy = (b.y - a.y).abs();
    dx == 0 || dy == 0 || (dx - dy).abs() <= 10
}

fn assert_net_octilinear(board: &Board, net: NetId) {
    for t in board.tracks.iter().filter(|t| t.net == net) {
        let (a, b) = t.endpoints();
        assert!(
            is_45_or_90_deg(a, b),
            "track {} from {:?} to {:?} is not 45/90 deg",
            t.uuid,
            a,
            b
        );
    }
}

// req: REQ_RTE_078
#[test]
fn req_rte_078_segment_and_corner_dragged_keeping_45_degree_neighbours_with_shove() {
    let mut b = make_board();
    let layer = LayerId::F_CU;
    let w = 250_000;

    // SIG1: (0,0) -> (5,5) [45 deg] -> (15,5) [0 deg, dragged] -> (20,0) [-45 deg]
    // Anchored at pads at (0,0) and (20,0).
    let fp = Footprint {
        lib_id: "Test:U".into(),
        reference: "U1".to_string(),
        value: "U".into(),
        pos: pt(0.0, 0.0),
        angle: 0.0,
        layer,
        locked: false,
        pads: vec![
            pad(pt(0.0, 0.0), NetId(1), layer, "1", "pad-1"),
            pad(pt(20.0, 0.0), NetId(1), layer, "2", "pad-2"),
            pad(pt(-5.0, 6.5), NetId(2), layer, "3", "pad-3"),
            pad(pt(25.0, 6.5), NetId(2), layer, "4", "pad-4"),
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
        uuid: "fp-u1".to_string(),
    };
    b.footprints.push(fp);

    b.tracks.push(seg(pt(0.0, 0.0), pt(5.0, 5.0), NetId(1), layer, w, false, "t-left"));
    b.tracks.push(seg(pt(5.0, 5.0), pt(15.0, 5.0), NetId(1), layer, w, false, "t-mid"));
    b.tracks.push(seg(pt(15.0, 5.0), pt(20.0, 0.0), NetId(1), layer, w, false, "t-right"));

    // SIG2: victim track at y=6.5 mm, directly in the path of dragging t-mid up by dy=+1.8 mm.
    b.tracks.push(seg(pt(-5.0, 6.5), pt(25.0, 6.5), NetId(2), layer, w, false, "t-victim"));

    let snap = Snapshot::new(0, Arc::new(b));

    // 1. Drag segment t-mid up by (0, +1.8 mm) to y = 6.8 mm with shove (past victim at y = 6.5 mm).
    let ops_seg = drag(
        &snap,
        &[DragItem::segment("t-mid")],
        pt(0.0, 1.8),
        DragMode::shove(),
    )
    .expect("segment drag with shove should succeed");
    assert!(!ops_seg.is_empty(), "segment drag should emit operations");

    let after_seg = apply_ops(&snap.board, &ops_seg);
    assert_drc_clean(&after_seg);
    assert_net_octilinear(&after_seg, NetId(1));

    // The middle segment should now be at y = 6.8 mm, and SIG2 should have been shoved above it.
    let sig1_max_y = after_seg
        .tracks
        .iter()
        .filter(|t| t.net == NetId(1))
        .flat_map(|t| [t.endpoints().0.y, t.endpoints().1.y])
        .max()
        .unwrap();
    assert!(
        (sig1_max_y - 6_800_000).abs() <= 10,
        "dragged segment should reach y=6.8 mm, got {sig1_max_y}"
    );
    let sig2_max_y = after_seg
        .tracks
        .iter()
        .filter(|t| t.net == NetId(2))
        .flat_map(|t| [t.endpoints().0.y, t.endpoints().1.y])
        .max()
        .unwrap();
    assert!(
        sig2_max_y > 7_050_000,
        "victim net SIG2 should be shoved past y=7.05 mm, got {sig2_max_y}"
    );

    // 2. Now drag the corner at (5,5) on the original board by (+1.0, +1.5 mm) with shove.
    let ops_corner = drag(
        &snap,
        &[DragItem::corner(pt(5.0, 5.0))],
        pt(1.0, 1.5),
        DragMode::shove(),
    )
    .expect("corner drag with shove should succeed");
    assert!(!ops_corner.is_empty(), "corner drag should emit operations");

    let after_corner = apply_ops(&snap.board, &ops_corner);
    assert_drc_clean(&after_corner);
    assert_net_octilinear(&after_corner, NetId(1));

    let corner_reached = after_corner
        .tracks
        .iter()
        .filter(|t| t.net == NetId(1))
        .any(|t| t.endpoints().0 == pt(6.0, 6.5) || t.endpoints().1 == pt(6.0, 6.5));
    assert!(
        corner_reached,
        "corner drag should pass through (6, 6.5) mm while keeping 45/90 deg neighbours"
    );

    // 3. Walkaround mode: drag t-mid past a short obstacle track at (9.5, 6.8)->(10.5, 6.8) mm.
    let mut b_walk = make_board();
    let mut fp_walk = snap.board.footprints[0].clone();
    fp_walk.pads = vec![
        pad(pt(0.0, 0.0), NetId(1), layer, "1", "pad-1"),
        pad(pt(20.0, 0.0), NetId(1), layer, "2", "pad-2"),
    ];
    b_walk.footprints.push(fp_walk);
    b_walk.tracks.push(seg(pt(0.0, 0.0), pt(5.0, 5.0), NetId(1), layer, w, false, "t-left"));
    b_walk.tracks.push(seg(pt(5.0, 5.0), pt(15.0, 5.0), NetId(1), layer, w, false, "t-mid"));
    b_walk.tracks.push(seg(pt(15.0, 5.0), pt(20.0, 0.0), NetId(1), layer, w, false, "t-right"));
    b_walk.tracks.push(seg(pt(9.5, 6.8), pt(10.5, 6.8), NetId(2), layer, w, true, "t-obs"));

    let snap_walk = Snapshot::new(0, Arc::new(b_walk));
    let ops_walk = drag(
        &snap_walk,
        &[DragItem::segment("t-mid")],
        pt(0.0, 1.8),
        DragMode::walkaround(),
    )
    .expect("segment drag with walkaround should succeed");
    assert!(!ops_walk.is_empty(), "walkaround drag should emit operations");

    let after_walk = apply_ops(&snap_walk.board, &ops_walk);
    assert_drc_clean(&after_walk);
    let sig1_walk_tracks: Vec<&Track> = after_walk.tracks.iter().filter(|t| t.net == NetId(1)).collect();
    assert!(
        sig1_walk_tracks.len() > 3,
        "walkaround should detour around obstacle track, got {} segments",
        sig1_walk_tracks.len()
    );
    assert!(
        sig1_walk_tracks.iter().any(|t| t.endpoints().0 == pt(0.0, 0.0) || t.endpoints().1 == pt(0.0, 0.0))
            && sig1_walk_tracks.iter().any(|t| t.endpoints().0 == pt(20.0, 0.0) || t.endpoints().1 == pt(20.0, 0.0)),
        "walkaround must keep both end anchors attached"
    );
    let obs_after = after_walk.tracks.iter().find(|t| t.uuid == "t-obs").unwrap();
    assert_eq!(obs_after.endpoints(), (pt(9.5, 6.8), pt(10.5, 6.8)));
}

// req: REQ_RTE_079
#[test]
fn req_rte_079_free_angle_drag_moves_corner_without_45_degree_geometry() {
    let mut b = make_board();
    let layer = LayerId::F_CU;
    let w = 250_000;

    // Corner at (10, 0) between (0, 0)->(10, 0) and (10, 0)->(10, 10).
    b.tracks.push(seg(pt(0.0, 0.0), pt(10.0, 0.0), NetId(1), layer, w, false, "t-h"));
    b.tracks.push(seg(pt(10.0, 0.0), pt(10.0, 10.0), NetId(1), layer, w, false, "t-v"));

    let snap = Snapshot::new(0, Arc::new(b));
    // Drag corner (10, 0) by (-2.0, +3.0 mm) -> (8.0, 3.0 mm) in free-angle mode.
    let ops_free = drag(
        &snap,
        &[DragItem::corner(pt(10.0, 0.0))],
        pt(-2.0, 3.0),
        DragMode::free(ConflictMode::Shove),
    )
    .expect("free-angle corner drag should succeed");

    let after = apply_ops(&snap.board, &ops_free);
    assert_drc_clean(&after);

    let sig1_tracks: Vec<&Track> = after.tracks.iter().filter(|t| t.net == NetId(1)).collect();
    assert_eq!(sig1_tracks.len(), 2, "free-angle drag of one corner keeps 2 segments");

    let expected_corner = pt(8.0, 3.0);
    let has_corner = sig1_tracks
        .iter()
        .all(|t| t.endpoints().0 == expected_corner || t.endpoints().1 == expected_corner);
    assert!(has_corner, "both segments must meet at the moved corner (8, 3)");

    // Verify at least one segment is non-45/90 degree (0,0)->(8,3) has dx=8, dy=3.
    let has_non_octilinear = sig1_tracks
        .iter()
        .any(|t| !is_45_or_90_deg(t.endpoints().0, t.endpoints().1));
    assert!(
        has_non_octilinear,
        "free-angle drag must allow non-45-degree segment geometry"
    );
}

#[test]
fn drag_into_locked_obstacle_stops_at_last_legal_position() {
    let mut b = make_board();
    let layer = LayerId::F_CU;
    let w = 250_000;

    // SIG1: (0,0) -> (0,5) -> (10,5) -> (10,0)
    b.tracks.push(seg(pt(0.0, 0.0), pt(0.0, 5.0), NetId(1), layer, w, false, "t-l"));
    b.tracks.push(seg(pt(0.0, 5.0), pt(10.0, 5.0), NetId(1), layer, w, false, "t-top"));
    b.tracks.push(seg(pt(10.0, 5.0), pt(10.0, 0.0), NetId(1), layer, w, false, "t-r"));

    // Locked SIG2 track at y = 8.0 mm (blocks t-top from reaching y = 10.0 mm).
    b.tracks.push(seg(pt(-2.0, 8.0), pt(12.0, 8.0), NetId(2), layer, w, true, "t-locked"));

    let snap = Snapshot::new(0, Arc::new(b));
    let ops_stop = drag(
        &snap,
        &[DragItem::segment("t-top")],
        pt(0.0, 5.0),
        DragMode::shove(),
    )
    .expect("drag into locked obstacle should stop at last legal position");

    assert!(!ops_stop.is_empty(), "drag should advance up to the locked obstacle");
    let after = apply_ops(&snap.board, &ops_stop);
    assert_drc_clean(&after);

    // Locked track must be untouched.
    let locked = after.tracks.iter().find(|t| t.uuid == "t-locked").unwrap();
    assert_eq!(locked.endpoints(), (pt(-2.0, 8.0), pt(12.0, 8.0)));

    // Dragged top segment must have moved past y=5.0 mm but stopped before 8.0 - (0.25 + 0.2) = 7.55 mm.
    let top_y = after
        .tracks
        .iter()
        .filter(|t| t.net == NetId(1))
        .flat_map(|t| [t.endpoints().0.y, t.endpoints().1.y])
        .max()
        .unwrap();
    assert!(
        top_y > 5_000_000 && top_y < 7_600_000,
        "dragged segment should stop at last legal position (5.0 < y < 7.6 mm), got {top_y}"
    );
}

#[test]
fn segment_drag_keeps_arc_neighbour_attached() {
    let mut b = make_board();
    let layer = LayerId::F_CU;
    let w = 250_000;

    let arc = Track {
        geom: TrackGeom::Arc {
            start: pt(0.0, 0.0),
            mid: pt(2.5, 2.5),
            end: pt(5.0, 0.0),
        },
        width: w,
        layer,
        net: NetId(1),
        locked: false,
        uuid: "t-arc".to_string(),
    };
    b.tracks.push(arc);
    b.tracks.push(seg(pt(5.0, 0.0), pt(15.0, 0.0), NetId(1), layer, w, false, "t-seg"));

    let snap = Snapshot::new(0, Arc::new(b));
    let ops_arc = drag(
        &snap,
        &[DragItem::segment("t-seg")],
        pt(0.0, 2.0),
        DragMode::shove(),
    )
    .expect("segment drag meeting an arc neighbour should succeed");
    assert!(!ops_arc.is_empty());

    let after = apply_ops(&snap.board, &ops_arc);
    assert_drc_clean(&after);

    let arc_after = after.tracks.iter().find(|t| t.uuid == "t-arc").expect("arc must remain");
    assert_eq!(arc_after.endpoints(), (pt(0.0, 0.0), pt(5.0, 0.0)));

    let attached_at_arc_end = after
        .tracks
        .iter()
        .any(|t| t.uuid != "t-arc" && (t.endpoints().0 == pt(5.0, 0.0) || t.endpoints().1 == pt(5.0, 0.0)));
    assert!(
        attached_at_arc_end,
        "dragged segment must remain attached to the arc endpoint (5, 0)"
    );

    let max_y = after
        .tracks
        .iter()
        .filter(|t| t.uuid != "t-arc")
        .flat_map(|t| [t.endpoints().0.y, t.endpoints().1.y])
        .max()
        .unwrap();
    assert!(
        (max_y - 2_000_000).abs() <= 10,
        "dragged segment should reach y=2.0 mm, got {max_y}"
    );
}
