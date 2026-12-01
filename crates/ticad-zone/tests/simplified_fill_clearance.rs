//! A tall zone whose fill has more than 22000 vertices has its opened tiles simplified by up to
//! 2 um (T1.158). The fill may only move away from other-net copper: every edge of the strip fill
//! keeps the clearance to every via and to every higher-priority other-net zone, and the strip
//! fill lies inside the unsplit fill.

use ticad_geom::poly::{self, Polys, Rule};
use ticad_geom::prim::P;
use ticad_model::board::{Board, NetId, Via, Zone, ZoneConnection};
use ticad_model::layer::{LayerId, LayerSet};
use ticad_model::units::Point;
use ticad_model::LayerDef;

const UM: i64 = 1_000;
const MM: i64 = 1_000_000;
/// DRC's tolerance on a measured gap (ticad-drc `DRC_EPSILON`).
const DRC_EPSILON: f64 = 500.0;
const CLEARANCE: i64 = 200 * UM;
const VIA: i64 = 600 * UM;

fn rect(x0: i64, y0: i64, x1: i64, y1: i64) -> Vec<Point> {
    vec![Point { x: x0, y: y0 }, Point { x: x1, y: y0 }, Point { x: x1, y: y1 }, Point { x: x0, y: y1 }]
}

fn zone(net: NetId, priority: u32, name: &str, outline: Vec<Point>) -> Zone {
    Zone {
        net,
        layers: LayerSet::single(LayerId::F_CU),
        name: name.into(),
        priority,
        outline: vec![outline],
        fills: Default::default(),
        clearance: CLEARANCE,
        min_thickness: 100 * UM,
        thermal_gap: 0,
        thermal_bridge_width: 0,
        keepout: None,
        pad_connection: ZoneConnection::Full,
        // 1 keeps every island: no pad connects the fills.
        island_removal: 1,
        min_island_area: 0.0,
        filled: false,
        teardrop: false,
        smoothing: None,
        uuid: name.into(),
    }
}

/// A 64 x 36 mm GND zone (min width 0.1 mm, clearance 0.2 mm) over 1400 VCC vias in overlapping
/// pairs 0.3 mm apart (their knockouts meet in cusps that the opening rounds, so the fill has
/// convex arcs next to the concave runs around the knockouts), and 24 small VCC zones of higher
/// priority: their knockouts are their fills inflated by the clearance, with round corners in fine
/// arc steps that a 2 um simplification would cut across.
fn board() -> (Board, Vec<Point>, usize) {
    let mut b = Board::new();
    for id in [LayerId::F_CU, LayerId::B_CU] {
        b.layers.push(LayerDef { id, kind: "signal".into(), user_name: None, function: None });
    }
    let gnd = b.intern_net("GND");
    let vcc = b.intern_net("VCC");
    let mut vias = Vec::new();
    for gy in 0..20 {
        for gx in 0..35 {
            let (x, y) = (MM + gx * 1_800 * UM, MM + gy * 1_300 * UM + (gx % 3) * UM);
            vias.push(Point { x, y });
            vias.push(Point { x: x + 300 * UM, y });
        }
    }
    for (i, &pos) in vias.iter().enumerate() {
        b.vias.push(Via {
            pos,
            size: VIA,
            drill: 300 * UM,
            layers: (LayerId::F_CU, LayerId::B_CU),
            net: vcc,
            locked: false,
            unused: Default::default(),
            padstack: Default::default(),
            uuid: format!("v{i}"),
            drill_info: Default::default(),
        });
    }
    b.zones.push(zone(gnd, 0, "gnd", rect(0, 0, 64 * MM, 36 * MM)));
    let mut islands = 0;
    for gy in 0..2 {
        for gx in 0..12 {
            let (x, y) = (MM + gx * 5 * MM + gy * 1_234 * UM, 28 * MM + gy * 3 * MM + gx * 7 * UM);
            let r = rect(x, y, x + 3 * MM, y + 1_500 * UM);
            islands += 1;
            b.zones.push(zone(vcc, 1, &format!("vcc{gx}_{gy}"), r));
        }
    }
    (b, vias, islands)
}

fn as_polys(fill: &[(LayerId, Vec<Point>)]) -> Polys {
    let mut p = Polys::new();
    for (_, pts) in fill {
        p.push_ring(&pts.iter().map(|q| P::new(q.x as f64, q.y as f64)).collect::<Vec<_>>());
    }
    poly::union_all(p)
}

fn pt(q: Point) -> P {
    P::new(q.x as f64, q.y as f64)
}

/// Distance from `c` to the segment `a`-`b`.
fn seg_dist(c: P, a: P, b: P) -> f64 {
    let ab = b.sub(a);
    let t = if ab.dot(ab) == 0.0 { 0.0 } else { (c.sub(a).dot(ab) / ab.dot(ab)).clamp(0.0, 1.0) };
    let d = c.sub(a.add(ab.mul(t)));
    d.dot(d).sqrt()
}

/// The edges of the outlines in `fill`.
fn edges(fill: &[(LayerId, Vec<Point>)]) -> Vec<(P, P)> {
    let mut out = Vec::new();
    for (_, pts) in fill {
        for i in 0..pts.len() {
            out.push((pt(pts[i]), pt(pts[(i + 1) % pts.len()])));
        }
    }
    out
}

/// The least gap from a fill edge to a via's pad.
fn via_gap(fill: &[(LayerId, Vec<Point>)], vias: &[Point]) -> f64 {
    let r = VIA as f64 / 2.0;
    let reach = (VIA + 2 * CLEARANCE) as f64;
    let mut best = f64::INFINITY;
    for (a, b) in edges(fill) {
        for v in vias {
            let c = pt(*v);
            if c.x < a.x.min(b.x) - reach || c.x > a.x.max(b.x) + reach || c.y < a.y.min(b.y) - reach || c.y > a.y.max(b.y) + reach {
                continue;
            }
            best = best.min(seg_dist(c, a, b) - r);
        }
    }
    best
}

/// The least gap from an edge of `fill` to an edge of `other` (the fills do not overlap: segment
/// to segment distance is then the least of the endpoint to segment distances).
fn fill_gap(fill: &[(LayerId, Vec<Point>)], other: &[(LayerId, Vec<Point>)]) -> f64 {
    let reach = 2.0 * CLEARANCE as f64;
    let others = edges(other);
    let mut best = f64::INFINITY;
    for (a, b) in edges(fill) {
        for &(c, d) in &others {
            if a.x.max(b.x) < c.x.min(d.x) - reach || a.x.min(b.x) > c.x.max(d.x) + reach || a.y.max(b.y) < c.y.min(d.y) - reach || a.y.min(b.y) > c.y.max(d.y) + reach {
                continue;
            }
            best = best.min(seg_dist(a, c, d)).min(seg_dist(b, c, d)).min(seg_dist(c, a, b)).min(seg_dist(d, a, b));
        }
    }
    best
}

#[test]
fn simplified_tall_fill_keeps_clearance_to_other_net_copper() {
    let (b, vias, islands) = board();
    let (unsplit, _) = ticad_zone::fill_all_with_span(&b, i64::MAX);
    // A 5 mm span makes the zone tall: its opening is cut into tiles, and simplified.
    let (split, _) = ticad_zone::fill_all_with_span(&b, 5 * MM);
    let (u, s) = (&unsplit[0], &split[0]);
    let n: usize = u.iter().map(|(_, p)| p.len()).sum();
    assert!(n > 22_000, "the fill must be large enough to be simplified: {n} vertices");
    let req = CLEARANCE as f64 - DRC_EPSILON;
    let (gu, gs) = (via_gap(u, &vias), via_gap(s, &vias));
    assert!(gu >= req, "unsplit fill: via gap {gu} nm, clearance {CLEARANCE} nm");
    assert!(gs >= req, "strip fill: via gap {gs} nm, clearance {CLEARANCE} nm");
    // The VCC zones are small: filled whole by either path.
    let vcc: Vec<(LayerId, Vec<Point>)> = unsplit[1..].iter().flatten().cloned().collect();
    assert_eq!(vcc.len(), islands);
    let (zu, zs) = (fill_gap(u, &vcc), fill_gap(s, &vcc));
    assert!(zu >= req, "unsplit fill: zone gap {zu} nm, clearance {CLEARANCE} nm");
    assert!(zs >= req, "strip fill: zone gap {zs} nm, clearance {CLEARANCE} nm");
    // The strip fill lies inside the unsplit fill (up to rounding along the edges).
    let (pu, ps) = (as_polys(u), as_polys(s));
    let grown: f64 = poly::difference(ps, pu, Rule::NonZero).rings().iter().map(|r| poly::ring_area(r).abs()).sum();
    let perimeter: f64 = edges(u).iter().map(|(a, b)| b.sub(*a).dot(b.sub(*a)).sqrt()).sum();
    assert!(grown <= perimeter, "the strip fill grows past the unsplit fill by {grown} nm2 (perimeter {perimeter} nm)");
}
