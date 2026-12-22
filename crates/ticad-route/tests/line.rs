//! Tests for the shared line model (`ticad_route::line`): assembly, splitting, hull, walk-round,
//! fixed-point boundaries (locked tracks, vias, pads), and region verification.

use std::sync::Arc;
use ticad_core::{Op, Snapshot};
use ticad_model::{
    Board, Footprint, LayerId, LayerSet, NetId, Pad, PadKind, PadShape, Point, Rect, Track,
    TrackGeom, Via,
};
use ticad_route::line::{self, Line};
use ticad_route::shove;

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

#[allow(clippy::too_many_arguments)] // test helper constructing a TrackGeom::Arc Track
fn arc(
    start: Point,
    mid: Point,
    end: Point,
    net: NetId,
    layer: LayerId,
    width: i64,
    locked: bool,
    uuid: &str,
) -> Track {
    Track {
        geom: TrackGeom::Arc { start, mid, end },
        width,
        layer,
        net,
        locked,
        uuid: uuid.to_string(),
    }
}

fn make_board() -> Board {
    let mut b = Board::default();
    b.nets = Arc::new(vec![String::new(), "SIG1".to_string(), "SIG2".to_string()]);
    let rules = Arc::make_mut(&mut b.rules);
    rules.clearance = 200_000; // 0.2 mm
    rules.min_track_width = 150_000;
    b
}

#[test]
fn line_assembles_and_splits_back_to_same_tracks() {
    let mut b = make_board();
    let net = NetId(1);
    let layer = LayerId::F_CU;
    let w = 250_000;

    // Chain: pad at (0,0) -> seg1 (0,0)-(5,0) -> arc2 (5,0)-(6,1)-(7,0) -> seg3 (7,0)-(12,0) -> via at (12,0)
    // Plus a locked continuation (12,0)-(15,0) and a locked track meeting at (0,0) -> (-3,0).
    let pad = Pad {
        number: "1".to_string(),
        kind: PadKind::Smd,
        shape: PadShape::Rect,
        pos: pt(0.0, 0.0),
        angle: 0.0,
        size: (1_000_000, 1_000_000),
        drill: None,
        layers: {
            let mut s = LayerSet::single(layer);
            s.insert(LayerId::F_MASK);
            s.insert(LayerId::F_PASTE);
            s
        },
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
        uuid: "pad-1".to_string(),
    };
    b.footprints.push(Footprint {
        lib_id: "Test:R".into(),
        reference: "U1".into(),
        value: "R".into(),
        pos: pt(0.0, 0.0),
        angle: 0.0,
        layer,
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
        embed_orientation: None,
        overrides: Default::default(),
        sheet_path: String::new(),
        symbol_path: String::new(),
        uuid: "fp-1".to_string(),
    });

    b.vias.push(Via {
        pos: pt(12.0, 0.0),
        size: 600_000,
        drill: 300_000,
        layers: (LayerId::F_CU, LayerId::B_CU),
        net,
        locked: false,
        unused: Default::default(),
        padstack: Default::default(),
        uuid: "via-1".to_string(),
        drill_info: Default::default(),
    });

    let t0 = seg(pt(0.0, 0.0), pt(5.0, 0.0), net, layer, w, false, "t0");
    let t1 = arc(pt(5.0, 0.0), pt(6.0, 1.0), pt(7.0, 0.0), net, layer, w, false, "t1");
    let t2 = seg(pt(7.0, 0.0), pt(12.0, 0.0), net, layer, w, false, "t2");
    // Unlocked track continuing past the via (must NOT be part of the line starting at t1)
    let t3 = seg(pt(12.0, 0.0), pt(15.0, 0.0), net, layer, w, false, "t3");
    // Locked track meeting an unlocked track at (20, 0)
    let t4 = seg(pt(15.0, 0.0), pt(20.0, 0.0), net, layer, w, false, "t4");
    let t5_locked = seg(pt(20.0, 0.0), pt(25.0, 0.0), net, layer, w, true, "t5");

    for t in [t0.clone(), t1.clone(), t2.clone(), t3.clone(), t4.clone(), t5_locked.clone()] {
        b.tracks.push(t);
    }

    // Assemble from the middle arc (index 1): should include t0, t1, t2 and stop at pad (0,0) and via (12,0).
    let line = Line::assemble(&b, 1);
    assert_eq!(line.tracks, vec![0, 1, 2]);
    assert_eq!(line.pts, vec![pt(0.0, 0.0), pt(5.0, 0.0), pt(7.0, 0.0), pt(12.0, 0.0)]);

    let split = line.split(&t1);
    assert_eq!(split.len(), 3);
    assert_eq!(split[0].geom, t0.geom);
    assert_eq!(split[1].geom, t1.geom);
    assert_eq!(split[2].geom, t2.geom);
    for t in &split {
        assert_eq!(t.net, net);
        assert_eq!(t.layer, layer);
        assert_eq!(t.width, w);
        assert!(!t.locked);
    }

    // Assemble from t3 (index 3): should include t3 and t4, stopping at via (12,0) and locked track at (20,0).
    let line2 = Line::assemble(&b, 3);
    assert_eq!(line2.tracks, vec![3, 4]);
    assert_eq!(line2.pts, vec![pt(12.0, 0.0), pt(15.0, 0.0), pt(20.0, 0.0)]);

    // Assemble from a locked track itself (index 5): locked tracks are fixed points, never movable.
    let locked_line = Line::assemble(&b, 5);
    assert!(locked_line.tracks.is_empty());
}

#[test]
fn line_hull_clears_obstacle_by_exact_clearance() {
    let a = (0.0, 0.0);
    let b_pt = (10_000_000.0, 0.0);
    let d = 500_000.0; // 0.5 mm
    let h = line::hull(a, b_pt, d);
    assert!(h.len() >= 8);

    // Every hull vertex must be at distance >= d from the segment a..b_pt.
    for &(vx, vy) in &h {
        let cx = vx.clamp(a.0, b_pt.0);
        let cy = 0.0;
        let dist = ((vx - cx).powi(2) + (vy - cy).powi(2)).sqrt();
        assert!(dist + 1e-6 >= d, "hull vertex ({vx}, {vy}) too close: {dist} < {d}");
    }

    // Now test walk-round reshape of a horizontal line around a crossing pusher at exact clearance.
    let mut board = make_board();
    board.graphics.push(ticad_model::Graphic {
        geom: ticad_model::GraphicGeom::Simple(ticad_model::Shape::Rect {
            a: pt(-10.0, -10.0),
            b: pt(30.0, 10.0),
        }),
        layer: LayerId::EDGE_CUTS,
        width: 100_000,
        filled: false,
        net: NetId::NONE,
        uuid: "outline-0".into(),
    });
    let w = 200_000; // 0.2 mm
    let req = 300_000; // 0.3 mm
    let line_track = seg(pt(0.0, 0.0), pt(20.0, 0.0), NetId(1), LayerId::F_CU, w, false, "line-0");
    board.tracks.push(line_track.clone());

    let pusher = seg(pt(10.0, -2.0), pt(10.0, 2.0), NetId(2), LayerId::F_CU, w, false, "push-0");
    let line = Line::assemble(&board, 0);
    let new_pts = line::reshape(&line, &pusher, req).expect("reshape should succeed");
    assert_eq!(new_pts.first().copied(), Some(pt(0.0, 0.0)));
    assert_eq!(new_pts.last().copied(), Some(pt(20.0, 0.0)));
    assert!(new_pts.len() > 2, "line must detour around pusher");

    // Verify with line::verify on a snapshot where both pusher and reshaped tracks exist.
    board.tracks.push(pusher);
    let snap = Snapshot::new(1, Arc::new(board));
    let mut ops = vec![Op::RemoveTrack { uuid: "line-0".to_string() }];
    let new_tracks = line::reassemble(&line_track, &new_pts);
    for t in new_tracks {
        ops.push(Op::AddTrack(t));
    }
    let region = Rect::from_points(pt(-1.0, -5.0), pt(21.0, 5.0));
    let viols = line::verify(&snap, &ops, region).expect("verify should succeed");
    assert!(viols.is_empty(), "expected 0 violations after reshape, got: {viols:?}");
}

#[test]
fn verify_reports_violations_in_region() {
    let mut board = make_board();
    board.tracks.push(seg(pt(0.0, 0.0), pt(10.0, 0.0), NetId(1), LayerId::F_CU, 200_000, false, "t-1"));
    let snap = Snapshot::new(1, Arc::new(board));

    // Adding a track on NetId(2) only 0.1 mm away (needs 0.2 mm clearance + 0.2 mm width = 0.4 mm center-to-center).
    let bad = seg(pt(0.0, 0.1), pt(10.0, 0.1), NetId(2), LayerId::F_CU, 200_000, false, "t-bad");
    let region = Rect::from_points(pt(-1.0, -1.0), pt(11.0, 1.0));
    let viols = line::verify(&snap, &[Op::AddTrack(bad)], region).expect("verify should succeed");
    assert!(!viols.is_empty(), "expected clearance violation");
}

#[test]
fn verify_returns_error_on_invalid_op() {
    let board = make_board();
    let snap = Snapshot::new(1, Arc::new(board));
    let region = Rect::from_points(pt(-1.0, -1.0), pt(11.0, 1.0));
    let res = line::verify(&snap, &[Op::RemoveTrack { uuid: "missing-uuid".to_string() }], region);
    assert!(res.is_err(), "expected Err for invalid op, got: {res:?}");
}

#[test]
fn line_assemble_uses_first_track_width_for_mixed_widths() {
    let mut b = make_board();
    let net = NetId(1);
    let layer = LayerId::F_CU;
    b.tracks.push(seg(pt(0.0, 0.0), pt(5.0, 0.0), net, layer, 400_000, false, "t-first"));
    b.tracks.push(seg(pt(5.0, 0.0), pt(10.0, 0.0), net, layer, 200_000, false, "t-second"));

    let line = Line::assemble(&b, 1);
    assert_eq!(line.tracks, vec![0, 1]);
    assert_eq!(line.width, 400_000, "width must come from the line's first track");
}

#[test]
fn shove_push_preserves_arc_joined_to_pushed_segment() {
    let mut b = make_board();
    let net = NetId(1);
    let layer = LayerId::F_CU;
    let w = 250_000;

    // Segment (0,0)-(10,0) joined to arc (10,0)-(12,2)-(14,0) joined to segment (14,0)-(20,0).
    let s0 = seg(pt(0.0, 0.0), pt(10.0, 0.0), net, layer, w, false, "seg-0");
    let a1 = arc(pt(10.0, 0.0), pt(12.0, 2.0), pt(14.0, 0.0), net, layer, w, false, "arc-1");
    let s2 = seg(pt(14.0, 0.0), pt(20.0, 0.0), net, layer, w, false, "seg-2");
    b.tracks.push(s0);
    b.tracks.push(a1);
    b.tracks.push(s2);

    // Push seg-0 near x=5 (away from the arc at x=10..14).
    let pusher = seg(pt(5.0, -2.0), pt(5.0, 2.0), NetId(2), layer, w, false, "pusher");
    let pushed = shove::push(&b, &[], &[], &pusher, 6).expect("push should succeed");

    assert!(pushed.removed.contains(&"seg-0".to_string()), "seg-0 should be reshaped");
    assert!(!pushed.removed.contains(&"arc-1".to_string()), "arc-1 must not be removed or flattened");
    assert!(!pushed.removed.contains(&"seg-2".to_string()), "seg-2 beyond the arc must stay untouched");
    assert!(!pushed.added.is_empty(), "reshaped segments should be added");
    assert!(
        pushed.added.iter().all(|t| matches!(t.geom, TrackGeom::Segment { .. })),
        "only seg-0 should be replaced by segments"
    );
}

#[test]
fn shove_push_stops_at_locked_track_boundary() {
    let mut b = make_board();
    let net = NetId(1);
    let layer = LayerId::F_CU;
    let w = 250_000;

    let unlocked = seg(pt(0.0, 0.0), pt(10.0, 0.0), net, layer, w, false, "seg-unlocked");
    let locked = seg(pt(10.0, 0.0), pt(20.0, 0.0), net, layer, w, true, "seg-locked");
    b.tracks.push(unlocked);
    b.tracks.push(locked);

    // Push the unlocked segment: must succeed and leave the locked segment untouched.
    let pusher = seg(pt(5.0, -2.0), pt(5.0, 2.0), NetId(2), layer, w, false, "pusher-ok");
    let pushed = shove::push(&b, &[], &[], &pusher, 6).expect("pushing unlocked segment should succeed");
    assert!(pushed.removed.contains(&"seg-unlocked".to_string()));
    assert!(!pushed.removed.contains(&"seg-locked".to_string()), "locked track must not be removed");

    // Pushing directly across the locked segment must fail.
    let pusher_locked = seg(pt(15.0, -2.0), pt(15.0, 2.0), NetId(2), layer, w, false, "pusher-bad");
    let err = shove::push(&b, &[], &[], &pusher_locked, 6).expect_err("pushing locked track must fail");
    assert!(err.contains("locked"), "expected locked-track error, got: {err}");
}
