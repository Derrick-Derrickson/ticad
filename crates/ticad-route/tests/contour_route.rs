//! Acceptance and unit tests for `ticad_route::contour` (T2.484, REQ_RTE_032).

use std::sync::Arc;
use ticad_core::{Op, Snapshot};
use ticad_geom::prim::{seg_arc, ArcC, P};
use ticad_model::region::{BoardRegion, RegionKind};
use ticad_model::stack::LayerStack;
use ticad_model::{
    Board, Graphic, GraphicGeom, LayerId, NetId, Point, Rect, Shape, Track, TrackGeom,
};
use ticad_route::contour::follow;
use ticad_route::line;
use ticad_route::walk::Pending;
use ticad_route::{RouteOptions, RouteSettings};

fn pt(x_mm: f64, y_mm: f64) -> Point {
    Point::new((x_mm * 1_000_000.0).round() as i64, (y_mm * 1_000_000.0).round() as i64)
}

fn edge_seg(a: Point, b: Point, uuid: &str) -> Graphic {
    Graphic {
        geom: GraphicGeom::Simple(Shape::Segment { a, b }),
        layer: LayerId::EDGE_CUTS,
        width: 100_000,
        filled: false,
        net: NetId::NONE,
        uuid: uuid.to_string(),
    }
}

fn edge_arc(start: Point, mid: Point, end: Point, uuid: &str) -> Graphic {
    Graphic {
        geom: GraphicGeom::Simple(Shape::Arc { start, mid, end }),
        layer: LayerId::EDGE_CUTS,
        width: 100_000,
        filled: false,
        net: NetId::NONE,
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

fn add_rounded_rect_edge(b: &mut Board) {
    // 40 x 30 mm board with a 5 mm radius rounded corner at bottom-right (40, 30):
    // (0,0) -> (40,0) -> (40,25) -> arc to (35,30) -> (0,30) -> (0,0).
    let r = 5.0_f64;
    let cx = 35.0_f64;
    let cy = 25.0_f64;
    let mid_x = cx + r * std::f64::consts::FRAC_1_SQRT_2;
    let mid_y = cy + r * std::f64::consts::FRAC_1_SQRT_2;

    b.graphics.push(edge_seg(pt(0.0, 0.0), pt(40.0, 0.0), "edge-top"));
    b.graphics.push(edge_seg(pt(40.0, 0.0), pt(40.0, 25.0), "edge-right"));
    b.graphics.push(edge_arc(pt(40.0, 25.0), pt(mid_x, mid_y), pt(35.0, 30.0), "edge-arc"));
    b.graphics.push(edge_seg(pt(35.0, 30.0), pt(0.0, 30.0), "edge-bottom"));
    b.graphics.push(edge_seg(pt(0.0, 30.0), pt(0.0, 0.0), "edge-left"));
}

fn track_ops(tracks: &[Track]) -> Vec<Op> {
    tracks.iter().cloned().map(Op::AddTrack).collect()
}

fn verify_region(tracks: &[Track]) -> Rect {
    let mut iter = tracks.iter();
    let Some(first) = iter.next() else {
        return Rect::from_points(Point::ZERO, Point::ZERO);
    };
    let (a, b) = first.endpoints();
    let mut r = Rect::from_points(a, b);
    for t in iter {
        let (a, b) = t.endpoints();
        r = r.union(&Rect::from_points(a, b));
    }
    r.inflate(2_000_000)
}

fn dist_pt_to_seg(p: P, a: P, b: P) -> f64 {
    let vx = b.x - a.x;
    let vy = b.y - a.y;
    let len2 = vx * vx + vy * vy;
    if len2 < 1e-12 {
        return (p.x - a.x).hypot(p.y - a.y);
    }
    let t = ((p.x - a.x) * vx + (p.y - a.y) * vy) / len2;
    let t = t.clamp(0.0, 1.0);
    let q = P::new(a.x + t * vx, a.y + t * vy);
    (p.x - q.x).hypot(p.y - q.y)
}

fn min_dist_to_edge(p: Point, b: &Board) -> f64 {
    let pp = P::from(p);
    let mut best = f64::INFINITY;
    for g in b.graphics.iter().filter(|g| g.layer == LayerId::EDGE_CUTS) {
        if let GraphicGeom::Simple(shape) = &g.geom {
            match *shape {
                Shape::Segment { a, b } => {
                    best = best.min(dist_pt_to_seg(pp, P::from(a), P::from(b)));
                }
                Shape::Arc { start, mid, end } => {
                    if let Some(arc) = ArcC::from_3pts(P::from(start), P::from(mid), P::from(end)) {
                        let d = seg_arc(pp, pp, &arc);
                        best = best.min(d);
                    }
                }
                _ => {}
            }
        }
    }
    best
}

// req: REQ_RTE_032
#[test]
fn req_rte_032_route_follows_board_edge_flex_outline_and_existing_route_at_offset() {
    // 1. Follow board edge (with an arc corner) at 1.0 mm offset.
    {
        let mut b = make_board();
        add_rounded_rect_edge(&mut b);
        let snap = Snapshot::new(1, Arc::new(b.clone()));
        let opts = RouteOptions::default();
        let pending = Pending {
            net: NetId(1),
            layer: LayerId::F_CU,
            width: 250_000,
            tracks: &[],
            vias: &[],
            opts: &opts,
        };
        let settings = RouteSettings::default();
        let head = pt(39.0, 10.0);
        let cursor = pt(20.0, 29.0);
        let res = follow(&snap, &pending, head, cursor, "edge", 1_000_000, &settings)
            .expect("follow board edge");
        assert!(!res.tracks.is_empty(), "expected tracks following board edge");
        assert_eq!(res.effective_offset, 1_000_000);
        assert!(
            res.tracks.iter().any(|t| matches!(t.geom, TrackGeom::Arc { .. })),
            "expected arc track where board edge has an arc: {:?}",
            res.tracks
        );
        for tr in &res.tracks {
            let (_, end) = tr.endpoints();
            let d = min_dist_to_edge(end, &b);
            assert!(
                (d - 1_000_000.0).abs() < 30_000.0,
                "track endpoint {end:?} should be ~1.0 mm from board edge, got {d}"
            );
        }
        let violations = line::verify(&snap, &track_ops(&res.tracks), verify_region(&res.tracks))
            .expect("verify board edge follow");
        assert!(violations.is_empty(), "expected 0 DRC violations, got {violations:?}");
    }

    // 2. Follow flex outline at 0.8 mm offset.
    {
        let mut b = make_board();
        // Board outline 0..60 x 0..40 so everything is inside the board.
        b.graphics.push(edge_seg(pt(0.0, 0.0), pt(60.0, 0.0), "e1"));
        b.graphics.push(edge_seg(pt(60.0, 0.0), pt(60.0, 40.0), "e2"));
        b.graphics.push(edge_seg(pt(60.0, 40.0), pt(0.0, 40.0), "e3"));
        b.graphics.push(edge_seg(pt(0.0, 40.0), pt(0.0, 0.0), "e4"));
        b.regions.push(BoardRegion {
            uuid: "flex-tail-uuid".into(),
            name: "flex_tail".into(),
            outline: vec![pt(10.0, 10.0), pt(50.0, 10.0), pt(50.0, 30.0), pt(10.0, 30.0)],
            stack: LayerStack::default(),
            kind: RegionKind::Flex,
        });
        let snap = Snapshot::new(1, Arc::new(b));
        let opts = RouteOptions::default();
        let pending = Pending {
            net: NetId(1),
            layer: LayerId::F_CU,
            width: 250_000,
            tracks: &[],
            vias: &[],
            opts: &opts,
        };
        let settings = RouteSettings::default();
        let head = pt(15.0, 10.8);
        let cursor = pt(48.0, 22.0);
        let res = follow(&snap, &pending, head, cursor, "flex_tail", 800_000, &settings)
            .expect("follow flex outline");
        assert!(!res.tracks.is_empty(), "expected tracks following flex outline");
        assert_eq!(res.effective_offset, 800_000);
        // Should turn the corner inside (50.0 - 0.8, 10.0 + 0.8) = (49.2, 10.8)
        let has_corner = res.tracks.iter().any(|t| {
            let (a, b) = t.endpoints();
            (a.x - 49_200_000).abs() < 30_000 && (a.y - 10_800_000).abs() < 30_000
                || (b.x - 49_200_000).abs() < 30_000 && (b.y - 10_800_000).abs() < 30_000
        });
        assert!(has_corner, "expected corner at (49.2, 10.8) inside flex outline: {:?}", res.tracks);
        let violations = line::verify(&snap, &track_ops(&res.tracks), verify_region(&res.tracks))
            .expect("verify flex follow");
        assert!(violations.is_empty(), "expected 0 DRC violations, got {violations:?}");
    }

    // 3. Follow existing route (with an arc) at 0.7 mm offset.
    {
        let mut b = make_board();
        b.graphics.push(edge_seg(pt(0.0, 0.0), pt(60.0, 0.0), "e1"));
        b.graphics.push(edge_seg(pt(60.0, 0.0), pt(60.0, 40.0), "e2"));
        b.graphics.push(edge_seg(pt(60.0, 40.0), pt(0.0, 40.0), "e3"));
        b.graphics.push(edge_seg(pt(0.0, 40.0), pt(0.0, 0.0), "e4"));

        // Existing route on SIG1: straight (10,10)->(20,10), then 90-deg arc to (25,15), then (25,25).
        let r = 5.0_f64;
        let mid_x = 20.0 + r * std::f64::consts::FRAC_1_SQRT_2;
        let mid_y = 15.0 - r * std::f64::consts::FRAC_1_SQRT_2;
        b.tracks.push(Track {
            geom: TrackGeom::Segment { a: pt(10.0, 10.0), b: pt(20.0, 10.0) },
            width: 250_000,
            layer: LayerId::F_CU,
            net: NetId(1),
            locked: false,
            uuid: "guide-t1".into(),
        });
        b.tracks.push(Track {
            geom: TrackGeom::Arc { start: pt(20.0, 10.0), mid: pt(mid_x, mid_y), end: pt(25.0, 15.0) },
            width: 250_000,
            layer: LayerId::F_CU,
            net: NetId(1),
            locked: false,
            uuid: "guide-t2".into(),
        });
        b.tracks.push(Track {
            geom: TrackGeom::Segment { a: pt(25.0, 15.0), b: pt(25.0, 25.0) },
            width: 250_000,
            layer: LayerId::F_CU,
            net: NetId(1),
            locked: false,
            uuid: "guide-t3".into(),
        });

        let snap = Snapshot::new(1, Arc::new(b));
        let opts = RouteOptions::default();
        let pending = Pending {
            net: NetId(2),
            layer: LayerId::F_CU,
            width: 250_000,
            tracks: &[],
            vias: &[],
            opts: &opts,
        };
        let settings = RouteSettings::default();
        let head = pt(12.0, 9.3);
        let cursor = pt(25.7, 23.0);
        let res = follow(&snap, &pending, head, cursor, "guide-t1", 700_000, &settings)
            .expect("follow existing route");
        assert!(!res.tracks.is_empty(), "expected tracks following existing route");
        assert_eq!(res.effective_offset, 700_000);
        assert!(
            res.tracks.iter().any(|t| matches!(t.geom, TrackGeom::Arc { .. })),
            "expected arc track where guide route has an arc: {:?}",
            res.tracks
        );
        let violations = line::verify(&snap, &track_ops(&res.tracks), verify_region(&res.tracks))
            .expect("verify route follow");
        assert!(violations.is_empty(), "expected 0 DRC violations, got {violations:?}");
    }
}

#[test]
fn follow_clamps_offset_below_resolved_clearance_and_passes_verify() {
    let mut b = make_board();
    add_rounded_rect_edge(&mut b);
    let snap = Snapshot::new(1, Arc::new(b));
    let opts = RouteOptions::default();
    let pending = Pending {
        net: NetId(1),
        layer: LayerId::F_CU,
        width: 250_000,
        tracks: &[],
        vias: &[],
        opts: &opts,
    };
    let settings = RouteSettings::default();
    // Requested 0.05 mm is less than half_width (0.125 mm) + edge_clearance (0.2 mm) = 0.325 mm.
    let res = follow(&snap, &pending, pt(10.0, 1.0), pt(30.0, 1.0), "edge", 50_000, &settings)
        .expect("follow with clamped offset");
    assert!(
        res.effective_offset >= 325_000,
        "expected effective_offset >= 325_000 nm, got {}",
        res.effective_offset
    );
    let violations = line::verify(&snap, &track_ops(&res.tracks), verify_region(&res.tracks))
        .expect("verify clamped offset");
    assert!(violations.is_empty(), "expected 0 DRC violations, got {violations:?}");
}
