//! Stored routing priority and corner style, read by the finishing router (ARCH_RULE_001).
use ticad_model::read::from_sexpr;
use ticad_model::{Board, NetId, Point, Track, TrackGeom};
use ticad_route::finish::{finish, FinishOptions};
use ticad_rules::stored::{corner_style, stored_rules, CornerStyle};
use ticad_sexpr::parse;

// Two unrouted two-pad nets: HI is long (30 mm), LO is short (4 mm), so without a rule the
// shorter LO connection is attempted first.
const PCB: &str = r#"(kicad_pcb (version 20240108) (generator "pcbnew")
  (layers (0 "F.Cu" signal) (31 "B.Cu" signal))
  (net 0 "") (net 1 "HI") (net 2 "LO")
  (footprint "L:h1" (layer "F.Cu") (uuid "00000000-0000-0000-0000-000000000201") (at 0 0)
    (pad "1" smd rect (at 0 0 0) (size 0.5 0.5) (layers "F.Cu") (net 1 "HI") (uuid "00000000-0000-0000-0000-000000000202")))
  (footprint "L:h2" (layer "F.Cu") (uuid "00000000-0000-0000-0000-000000000203") (at 30 0)
    (pad "1" smd rect (at 0 0 0) (size 0.5 0.5) (layers "F.Cu") (net 1 "HI") (uuid "00000000-0000-0000-0000-000000000204")))
  (footprint "L:l1" (layer "F.Cu") (uuid "00000000-0000-0000-0000-000000000205") (at 0 5)
    (pad "1" smd rect (at 0 0 0) (size 0.5 0.5) (layers "F.Cu") (net 2 "LO") (uuid "00000000-0000-0000-0000-000000000206")))
  (footprint "L:l2" (layer "F.Cu") (uuid "00000000-0000-0000-0000-000000000207") (at 4 5)
    (pad "1" smd rect (at 0 0 0) (size 0.5 0.5) (layers "F.Cu") (net 2 "LO") (uuid "00000000-0000-0000-0000-000000000208")))
)"#;

fn board(rules: &str) -> Board {
    let mut b = from_sexpr(&parse(PCB).unwrap()).unwrap();
    b.custom_rules = rules.to_owned();
    b
}

fn net_id(b: &Board, name: &str) -> NetId {
    NetId(b.nets.iter().position(|n| n == name).unwrap() as u32)
}

/// The net of the first connection the finishing router attempts.
fn first_net(b: &Board) -> String {
    let f = finish(b, &FinishOptions { rip: false, ..Default::default() });
    let line = f.log.first().expect("no connection attempted");
    line.trim_start_matches('[').split(']').next().unwrap().to_owned()
}

// req: REQ_RUL_142
#[test]
fn req_rul_142_routing_priority_orders_autorouting() {
    // No rule: the shorter LO connection is routed first.
    assert_eq!(first_net(&board("")), "LO");
    // A priority on HI (lower number routes first) moves HI to the front.
    let b = board("(rule \"hi first\" (condition \"A.NetName == 'HI'\") (constraint routing_priority (value 1)))");
    assert_eq!(first_net(&b), "HI");
}

// req: REQ_RUL_143
#[test]
fn req_rul_143_corner_style_stored_and_read_by_router() {
    // The rounded style is stored for the DIAG net only (the board's net 0 has no rule).
    let mut b = from_sexpr(&parse(DIAG).unwrap()).unwrap();
    b.custom_rules = "(rule \"diag rounded\" (condition \"A.NetName == 'DIAG'\") (constraint routing_corners (value rounded)))".to_owned();
    let rules = stored_rules(&b);
    assert_eq!(corner_style(&rules, &b, net_id(&b, "DIAG")), Some(CornerStyle::Rounded));
    assert_eq!(corner_style(&rules, &b, NetId(0)), None);
    // The routed geometry: the 45-degree corner of the path is an arc, tangent to both
    // segments it joins (the arc's ends are the segments' ends), and no corner is left sharp.
    let f = finish(&b, &FinishOptions { rip: false, ..Default::default() });
    assert_eq!(f.routed, 1, "{:?}", f.log);
    assert!(f.log.iter().all(|l| !l.contains("not produced")), "{:?}", f.log);
    let arcs: Vec<&Track> = f.added_tracks.iter().filter(|t| matches!(t.geom, TrackGeom::Arc { .. })).collect();
    assert_eq!(arcs.len(), 1, "{:?}", f.added_tracks);
    let TrackGeom::Arc { start, mid, end } = arcs[0].geom else { unreachable!() };
    let ends = |p: Point| f.added_tracks.iter().filter(|t| matches!(t.geom, TrackGeom::Segment { .. }) && (t.endpoints().0 == p || t.endpoints().1 == p)).count();
    assert_eq!(ends(start), 1, "the arc starts where one straight track ends");
    assert_eq!(ends(end), 1, "the arc ends where one straight track starts");
    // Tangency: the arc's circle has the 1 mm fillet radius, and at each end the radius is
    // perpendicular to the straight track it leaves, so the arc continues that track's direction.
    let c = circle_centre(start, mid, end).expect("the arc is not a straight line");
    let r = dist(c, to_f(start));
    assert!((r - 1e6).abs() < 1e3, "radius {r} nm, expected 1 mm");
    for p in [start, end] {
        let seg = f.added_tracks.iter().find(|t| matches!(t.geom, TrackGeom::Segment { .. }) && (t.endpoints().0 == p || t.endpoints().1 == p)).unwrap();
        let (a, e) = seg.endpoints();
        let other = if a == p { e } else { a };
        let (dx, dy) = (to_f(p).0 - to_f(other).0, to_f(p).1 - to_f(other).1);
        let (rx, ry) = (to_f(p).0 - c.0, to_f(p).1 - c.1);
        let cos = (dx * rx + dy * ry) / (dx.hypot(dy) * rx.hypot(ry));
        assert!(cos.abs() < 1e-4, "the arc meets the straight track at {p:?} with an angle (cos {cos})");
    }
    // The routed rounded track is DRC clean (the arc is the only new copper).
    assert_eq!(clearance_hits(&b, &f), Vec::<&str>::new());
    // The same board with no rule keeps the sharp 45-degree corner: no arc at all.
    let mut plain = from_sexpr(&parse(DIAG).unwrap()).unwrap();
    plain.custom_rules = String::new();
    let g = finish(&plain, &FinishOptions { rip: false, ..Default::default() });
    assert!(g.added_tracks.iter().all(|t| matches!(t.geom, TrackGeom::Segment { .. })), "{:?}", g.added_tracks);
}

// A pad pair offset by (10, 7) mm: a 45-degree route has a diagonal track, a 90-degree one none.
const DIAG: &str = r#"(kicad_pcb (version 20240108) (generator "pcbnew")
  (layers (0 "F.Cu" signal) (31 "B.Cu" signal))
  (net 0 "") (net 1 "DIAG")
  (footprint "L:d1" (layer "F.Cu") (uuid "00000000-0000-0000-0000-000000000301") (at 0 0)
    (pad "1" smd rect (at 0 0 0) (size 0.5 0.5) (layers "F.Cu") (net 1 "DIAG") (uuid "00000000-0000-0000-0000-000000000302")))
  (footprint "L:d2" (layer "F.Cu") (uuid "00000000-0000-0000-0000-000000000303") (at 10 7)
    (pad "1" smd rect (at 0 0 0) (size 0.5 0.5) (layers "F.Cu") (net 1 "DIAG") (uuid "00000000-0000-0000-0000-000000000304")))
)"#;

fn diagonal_tracks(f: &ticad_route::finish::Finished) -> usize {
    f.added_tracks.iter().filter(|t| {
        let (a, e) = t.endpoints();
        a.x != e.x && a.y != e.y
    }).count()
}

// A 90-degree net is routed with axis-aligned tracks only
// req: REQ_RUL_143
#[test]
fn req_rul_143_deg90_net_routes_orthogonal_only() {
    let mut b = from_sexpr(&parse(DIAG).unwrap()).unwrap();
    b.custom_rules = "(rule \"diag 90\" (condition \"A.NetName == 'DIAG'\") (constraint routing_corners (value 90)))".to_owned();
    let f = finish(&b, &FinishOptions { rip: false, ..Default::default() });
    assert_eq!(f.routed, 1, "{:?}", f.log);
    assert!(!f.added_tracks.is_empty());
    assert_eq!(diagonal_tracks(&f), 0, "{:?}", f.added_tracks);
    // The same board without the rule takes the 45-degree search, which does cut a diagonal.
    let mut plain = from_sexpr(&parse(DIAG).unwrap()).unwrap();
    plain.custom_rules = String::new();
    let g = finish(&plain, &FinishOptions { rip: false, ..Default::default() });
    assert_eq!(g.routed, 1, "{:?}", g.log);
    assert!(diagonal_tracks(&g) > 0, "{:?}", g.added_tracks);
}

fn to_f(p: Point) -> (f64, f64) {
    (p.x as f64, p.y as f64)
}

fn dist(a: (f64, f64), b: (f64, f64)) -> f64 {
    (a.0 - b.0).hypot(a.1 - b.1)
}

/// Centre of the circle through three points, or None if they are collinear.
fn circle_centre(a: Point, m: Point, e: Point) -> Option<(f64, f64)> {
    let ((ax, ay), (mx, my), (ex, ey)) = (to_f(a), to_f(m), to_f(e));
    let d = 2.0 * (ax * (my - ey) + mx * (ey - ay) + ex * (ay - my));
    if d.abs() < 1e-6 {
        return None;
    }
    let (a2, m2, e2) = (ax * ax + ay * ay, mx * mx + my * my, ex * ex + ey * ey);
    Some(((a2 * (my - ey) + m2 * (ey - ay) + e2 * (ay - my)) / d, (a2 * (ex - mx) + m2 * (ax - ex) + e2 * (mx - ax)) / d))
}

/// The clearance violations of the board `b` with the finished route `f` applied.
fn clearance_hits(b: &Board, f: &ticad_route::finish::Finished) -> Vec<&'static str> {
    let mut out = b.clone();
    out.tracks.retain(|t| !f.removed_tracks.contains(&t.uuid));
    for t in &f.added_tracks {
        out.tracks.push(t.clone());
    }
    out.vias.retain(|v| !f.removed_vias.contains(&v.uuid));
    for v in &f.added_vias {
        out.vias.push(v.clone());
    }
    let idx = ticad_geom::index::CopperIndex::build(&out);
    ticad_drc::run(&out, &idx, &ticad_drc::DrcOptions::default()).iter().map(|v| v.kind).filter(|k| k.contains("clearance")).collect()
}

/// DIAG with a 0.2 mm pad of another net (OBS) at (`x`, `y`) mm: the route must bend around it.
fn diag_with_obstacle(x: f64, y: f64) -> String {
    let base = DIAG.trim_end().strip_suffix(')').unwrap().replacen("(net 1 \"DIAG\")", "(net 1 \"DIAG\") (net 2 \"OBS\")", 1);
    format!(
        "{base}  (footprint \"L:o\" (layer \"F.Cu\") (uuid \"00000000-0000-0000-0000-000000000401\") (at {x} {y})\n    (pad \"1\" smd rect (at 0 0 0) (size 0.2 0.2) (layers \"F.Cu\") (net 2 \"OBS\") (uuid \"00000000-0000-0000-0000-000000000402\")))\n)"
    )
}

// req: REQ_RUL_143
#[test]
fn req_rul_143_rounded_route_around_obstacle_is_drc_clean() {
    // The obstacle sits on the inside of the 45-degree bend of the route: the fillet would cut
    // into its clearance, so the corner must stay sharp (and the route stay clean).
    let mut b = from_sexpr(&parse(&diag_with_obstacle(7.30, 6.55)).unwrap()).unwrap();
    b.custom_rules = "(rule \"diag rounded\" (condition \"A.NetName == 'DIAG'\") (constraint routing_corners (value rounded)))".to_owned();
    let f = finish(&b, &FinishOptions { rip: false, ..Default::default() });
    assert_eq!(f.routed, 1, "{:?}", f.log);
    assert!(f.log.iter().any(|l| l.contains("kept sharp")), "{:?}", f.log);
    assert_eq!(clearance_hits(&b, &f), Vec::<&str>::new(), "{:?}", f.added_tracks);
}
