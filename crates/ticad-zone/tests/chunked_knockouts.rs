//! A tall zone's knockout strips are clipped in chunks of rings (T1.158). A higher-priority fill
//! with holes is one outer ring and many hole rings: the chunks must keep each hole with its
//! outer, or the lower-priority zone loses its fill inside the holes.

use ticad_geom::poly::{self, Polys, Rule};
use ticad_geom::prim::P;
use ticad_model::board::{Board, NetId, Zone, ZoneConnection};
use ticad_model::layer::{LayerId, LayerSet};
use ticad_model::units::Point;

const UM: i64 = 1_000;
const MM: i64 = 1_000_000;

fn rect(x0: i64, y0: i64, x1: i64, y1: i64) -> Vec<Point> {
    vec![Point { x: x0, y: y0 }, Point { x: x1, y: y0 }, Point { x: x1, y: y1 }, Point { x: x0, y: y1 }]
}

fn zone(net: NetId, priority: u32, name: &str, outline: Vec<Vec<Point>>) -> Zone {
    Zone {
        net,
        layers: LayerSet::single(LayerId::F_CU),
        name: name.into(),
        priority,
        outline,
        fills: Default::default(),
        clearance: 0,
        min_thickness: 0,
        thermal_gap: 0,
        thermal_bridge_width: 0,
        keepout: None,
        pad_connection: ZoneConnection::Full,
        // 1 keeps every island: the fill inside the holes is not connected to a pad.
        island_removal: 1,
        min_island_area: 0.0,
        filled: false,
        teardrop: false,
        smoothing: None,
        uuid: name.into(),
    }
}

/// Zone "a" (high priority): a 270 x 10 mm outline with 300 x 11 square holes of 600 um. Zone
/// "b" (other net, low priority) covers it all, so its knockouts are a's fill inflated: one outer
/// ring and 3300 holes, over 600 of them in every 1.25 mm strip of b.
fn board() -> Board {
    let mut b = Board::new();
    let gnd = b.intern_net("GND");
    let vcc = b.intern_net("VCC");
    let mut a = vec![rect(0, 0, 270 * MM, 10 * MM)];
    for gy in 0..11 {
        for gx in 0..300 {
            let (x, y) = (150 * UM + gx * 900 * UM, 150 * UM + gy * 900 * UM);
            a.push(rect(x, y, x + 600 * UM, y + 600 * UM));
        }
    }
    b.zones.push(zone(gnd, 1, "a", a));
    b.zones.push(zone(vcc, 0, "b", vec![rect(-MM, -MM, 271 * MM, 11 * MM)]));
    b
}

fn as_polys(fill: &[(LayerId, Vec<Point>)]) -> Polys {
    let mut p = Polys::new();
    for (_, pts) in fill {
        p.push_ring(&pts.iter().map(|q| P::new(q.x as f64, q.y as f64)).collect::<Vec<_>>());
    }
    poly::union_all(p)
}

fn area(p: &Polys) -> f64 {
    p.rings().iter().map(|r| poly::ring_area(r)).sum()
}

#[test]
fn chunked_knockout_strips_keep_holes_of_higher_priority_fill() {
    let b = board();
    let (unsplit, _) = ticad_zone::fill_all_with_span(&b, i64::MAX);
    // A 5 mm span makes zone b tall: 1.25 mm knockout strips, each with over 512 rings.
    let (split, _) = ticad_zone::fill_all_with_span(&b, 5 * MM);
    let (u, s) = (as_polys(&unsplit[1]), as_polys(&split[1]));
    let a_u = area(&u);
    // b fills the 3300 holes of a (less the clearance, at least 50 um square each), beyond the
    // frame around a.
    let frame = (272.0 * 12.0 - 270.0 * 10.0) * 1e12;
    assert!(a_u > frame + 3300.0 * 2.5e9, "zone b fills inside a's holes: {a_u} nm2, frame {frame}");
    let only_u = poly::difference(u.clone(), s.clone(), Rule::NonZero);
    let only_s = poly::difference(s, u, Rule::NonZero);
    let xor: f64 = poly::union(only_u, only_s, Rule::NonZero).rings().iter().map(|r| poly::ring_area(r).abs()).sum();
    assert!(xor <= a_u * 1e-7, "strip fill differs from the unsplit fill by {xor} nm2 of {a_u}");
}
