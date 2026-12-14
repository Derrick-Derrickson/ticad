//! T3.012: break a track (REQ_RTE_083, ARCH_ROUTE_006).

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use ticad_core::Op;
use ticad_geom::{CopperIndex, ItemRef};
use ticad_model::{Board, Item, LayerId, NetId, Point, Track, TrackGeom};
use ticad_route::edit::{break_at, BreakError};

fn mm(x: f64, y: f64) -> Point {
    Point::new((x * 1e6).round() as i64, (y * 1e6).round() as i64)
}

fn track(geom: TrackGeom) -> Track {
    Track { geom, width: 250_000, layer: LayerId::F_CU, net: NetId(1), locked: true, uuid: "orig".into() }
}

/// The two tracks of a break.
fn parts(ops: &[Op]) -> (Track, Track) {
    match ops {
        [Op::Replace(Item::Track(a)), Op::AddTrack(b)] => (a.clone(), b.clone()),
        other => panic!("unexpected ops {other:?}"),
    }
}

/// Which pads are connected to which: the groups of pads sharing a cluster.
fn pad_groups(b: &Board) -> (BTreeSet<Vec<(u32, u32)>>, usize) {
    let idx = CopperIndex::build(b);
    let conn = ticad_conn::compute(b, &idx);
    let mut groups: BTreeMap<u32, Vec<(u32, u32)>> = BTreeMap::new();
    for (i, it) in idx.items.iter().enumerate() {
        if let ItemRef::Pad { fp, pad } = it.item {
            groups.entry(conn.cluster[i]).or_default().push((fp, pad));
        }
    }
    let set = groups.into_values().map(|mut v| {
        v.sort();
        v.dedup();
        v
    });
    (set.collect(), conn.ratsnest.len())
}

// req: REQ_RTE_083
#[test]
fn req_rte_083_break_segment_keeps_connectivity() {
    let rel = "corpus/boards/pic_programmer/pic_programmer.kicad_pcb";
    let Some(path) = Path::new(env!("CARGO_MANIFEST_DIR")).ancestors().map(|a| a.join(rel)).find(|p| p.exists()) else {
        eprintln!("corpus board not available, skipping");
        return;
    };
    let (mut b, _) = ticad_model::load(path).unwrap();
    let before = pad_groups(&b);
    let n = b.tracks.len();

    // A long straight track with a net, broken near its middle from a point off to one side.
    let (i, t) = b
        .tracks
        .iter()
        .enumerate()
        .find(|(_, t)| {
            let (s, e) = t.endpoints();
            matches!(t.geom, TrackGeom::Segment { .. }) && !t.net.is_none() && (s.x - e.x).abs() + (s.y - e.y).abs() > 2_000_000
        })
        .map(|(i, t)| (i, t.clone()))
        .unwrap();
    let (s, e) = t.endpoints();
    let mid = Point::new((s.x + e.x) / 2 + 300_000, (s.y + e.y) / 2 - 200_000);
    let ops = break_at(&t, mid).unwrap();
    let (first, second) = parts(&ops);

    // The parts meet at a point on the track, keep its properties and the first keeps its UUID.
    assert_eq!(first.uuid, t.uuid);
    assert_ne!(second.uuid, t.uuid);
    assert!(!second.uuid.is_empty());
    let (fa, fb) = first.endpoints();
    let (sa, sb) = second.endpoints();
    assert_eq!((fa, sb), (s, e));
    assert_eq!(fb, sa, "the parts are joined");
    let (dx, dy) = ((e.x - s.x) as f64, (e.y - s.y) as f64);
    let cross = (fb.x - s.x) as f64 * dy - (fb.y - s.y) as f64 * dx;
    assert!(cross.abs() / dx.hypot(dy) <= 1.0, "the break point is on the track");
    for p in [&first, &second] {
        assert_eq!((p.net, p.width, p.layer, p.locked), (t.net, t.width, t.layer, t.locked));
    }

    for op in ops {
        ticad_core::ops::apply(&mut b, op).unwrap();
    }
    assert_eq!(b.tracks.len(), n + 1);
    assert_eq!(b.tracks.nth(i).unwrap().uuid, t.uuid, "the first part stays where the original was");
    assert_eq!(pad_groups(&b), before, "pads connected exactly as before, same ratsnest");
}

fn radius(c: (f64, f64), q: Point) -> f64 {
    (q.x as f64 - c.0).hypot(q.y as f64 - c.1)
}

// req: REQ_RTE_083
#[test]
fn req_rte_083_break_arc_keeps_radius() {
    // A half circle of radius 5 mm about (10, 10), in both turning directions.
    let c = (10e6, 10e6);
    for (start, mid, end) in [(mm(5.0, 10.0), mm(10.0, 5.0), mm(15.0, 10.0)), (mm(15.0, 10.0), mm(10.0, 5.0), mm(5.0, 10.0))] {
        let t = track(TrackGeom::Arc { start, mid, end });
        // A point outside the circle, a third of the way round from the start.
        let ang = |q: Point| (q.y as f64 - c.1).atan2(q.x as f64 - c.0);
        let pi = std::f64::consts::PI;
        let to_mid = (ang(mid) - ang(start) + pi).rem_euclid(2.0 * pi) - pi;
        let a = ang(start) + to_mid * 2.0 / 3.0;
        let at = Point::new((c.0 + 7e6 * a.cos()) as i64, (c.1 + 7e6 * a.sin()) as i64);
        let (first, second) = parts(&break_at(&t, at).unwrap());
        let (TrackGeom::Arc { start: s1, mid: m1, end: e1 }, TrackGeom::Arc { start: s2, mid: m2, end: e2 }) = (first.geom, second.geom) else {
            panic!("arcs stay arcs");
        };
        assert_eq!((s1, e2), (start, end));
        assert_eq!(e1, s2, "the parts are joined");
        for q in [m1, e1, m2] {
            assert!((radius(c, q) - 5e6).abs() <= 1.0, "{q:?} is on the circle: r = {}", radius(c, q));
        }
        // The break point is where the radial line through `at` meets the arc.
        let off = (ang(e1) - a + pi).rem_euclid(2.0 * pi) - pi;
        assert!(off.abs() < 1e-6, "{} vs {a}", ang(e1));
        // Each part keeps the original's turning direction: its mid lies between its ends.
        let side = |s: Point, m: Point, e: Point| ((m.x - s.x) as f64 * (e.y - s.y) as f64 - (m.y - s.y) as f64 * (e.x - s.x) as f64).signum();
        assert_eq!(side(s1, m1, e1), side(start, mid, end));
        assert_eq!(side(s2, m2, e2), side(start, mid, end));
        assert_eq!(first.uuid, "orig");
        assert!(second.locked && first.locked);
    }
}

#[test]
fn break_at_end_point_is_refused() {
    let seg = track(TrackGeom::Segment { a: mm(0.0, 0.0), b: mm(10.0, 0.0) });
    assert_eq!(break_at(&seg, mm(0.0, 0.0)), Err(BreakError::AtEndPoint));
    assert_eq!(break_at(&seg, mm(10.0, 1.0)), Err(BreakError::AtEndPoint), "snapped onto the end");
    assert_eq!(break_at(&seg, mm(14.0, 0.0)), Err(BreakError::AtEndPoint), "beyond the end snaps to it");
    assert_eq!(break_at(&seg, mm(-3.0, 2.0)), Err(BreakError::AtEndPoint));
    assert!(break_at(&seg, mm(0.001, 0.0)).is_ok(), "a micron in is a break");

    let arc = track(TrackGeom::Arc { start: mm(5.0, 10.0), mid: mm(10.0, 5.0), end: mm(15.0, 10.0) });
    assert_eq!(break_at(&arc, mm(15.0, 10.0)), Err(BreakError::AtEndPoint));
    assert_eq!(break_at(&arc, mm(16.0, 11.0)), Err(BreakError::AtEndPoint), "outside the sweep, nearer the end");
    assert_eq!(break_at(&arc, mm(4.0, 11.0)), Err(BreakError::AtEndPoint), "outside the sweep, nearer the start");

    let dot = track(TrackGeom::Segment { a: mm(1.0, 1.0), b: mm(1.0, 1.0) });
    assert_eq!(break_at(&dot, mm(1.0, 1.0)), Err(BreakError::Degenerate));
    assert!(BreakError::AtEndPoint.to_string().contains("between its ends"));
}
