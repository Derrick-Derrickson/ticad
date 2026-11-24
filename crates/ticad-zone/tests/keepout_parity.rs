//! Keep-out zones in the zone filler: a keep-out that forbids copper pours removes fill, and a
//! keep-in mark on the same zone changes nothing (one object, several variants).

use ticad_geom::prim::{pt_in_poly, P};
use ticad_model::area::KeepIn;
use ticad_model::board::{Board, Graphic, GraphicGeom, Keepout, NetId, Shape, Zone, ZoneConnection};
use ticad_model::layer::{LayerId, LayerSet};
use ticad_model::units::Point;

const MM: i64 = 1_000_000;

fn square(x0: i64, y0: i64, x1: i64, y1: i64) -> Vec<Point> {
    let p = |x: i64, y: i64| Point { x: x * MM, y: y * MM };
    vec![p(x0, y0), p(x1, y0), p(x1, y1), p(x0, y1)]
}

fn zone(net: NetId, layers: LayerSet, name: &str, uuid: &str, outline: Vec<Vec<Point>>, keepout: Option<Keepout>) -> Zone {
    Zone {
        net,
        layers,
        name: name.into(),
        priority: 0,
        outline,
        fills: Default::default(),
        clearance: 0,
        min_thickness: 0,
        thermal_gap: 0,
        thermal_bridge_width: 0,
        keepout,
        pad_connection: ZoneConnection::Full,
        // 1 keeps every island: none of the test zone's fill is connected to a pad.
        island_removal: 1,
        min_island_area: 0.0,
        filled: false,
        teardrop: false,
        smoothing: None,
        uuid: uuid.into(),
    }
}

/// A 10 x 10 mm copper zone on F.Cu, with a 4 x 4 mm keep-out at its centre when `ko` is given.
fn board(ko: Option<Keepout>) -> Board {
    let mut b = Board::new();
    // A board outline (the fill is bounded by it), 12 x 12 mm.
    let p = |x: i64, y: i64| Point { x: x * MM, y: y * MM };
    b.graphics.push(Graphic {
        geom: GraphicGeom::Simple(Shape::Rect { a: p(-1, -1), b: p(12, 12) }),
        layer: LayerId::EDGE_CUTS,
        width: 100_000,
        filled: false,
        net: NetId::NONE,
        uuid: "edge".into(),
    });
    let net = b.intern_net("GND");
    let f = LayerSet::single(LayerId::F_CU);
    b.zones.push(zone(net, f, "cu", "cu", vec![square(0, 0, 10, 10)], None));
    if let Some(k) = ko {
        b.zones.push(zone(NetId::NONE, f, "ko", "ko", vec![square(3, 3, 7, 7)], Some(k)));
    }
    b
}

/// Whether `p` (mm) is in the filled copper of zone `zi` on F.Cu (even-odd over the rings).
fn filled_at(fills: &[(LayerId, Vec<Point>)], p: (f64, f64)) -> bool {
    let pt = P::new(p.0 * MM as f64, p.1 * MM as f64);
    let n = fills.iter().filter(|(l, pts)| *l == LayerId::F_CU && pt_in_poly(pt, &pts.iter().map(|q| P::from(*q)).collect::<Vec<_>>())).count();
    n % 2 == 1
}

fn fill_of(b: &Board) -> Vec<(LayerId, Vec<Point>)> {
    let (fills, _) = ticad_zone::fill_all(b);
    fills[0].clone()
}

#[test]
fn keepout_forbidding_pour_removes_zone_fill() {
    let plain = fill_of(&board(None));
    assert!(filled_at(&plain, (5.0, 5.0)), "the copper zone fills its centre without a keep-out");
    let k = Keepout { copperpour: true, ..Default::default() };
    let cut = fill_of(&board(Some(k.clone())));
    assert!(!filled_at(&cut, (5.0, 5.0)), "a keep-out that forbids pours leaves its area unfilled");
    assert!(filled_at(&cut, (1.0, 1.0)), "the rest of the zone stays filled");
}

#[test]
fn keepout_that_does_not_forbid_pour_leaves_fill_alone() {
    let plain = fill_of(&board(None));
    let k = Keepout { tracks: true, footprints: true, ..Default::default() };
    assert_eq!(fill_of(&board(Some(k))), plain);
}

#[test]
fn keep_in_mark_on_keepout_does_not_change_fill() {
    // The same zone, with and without the keep-in mark: identical fill, in both kinds of mark.
    for mark in [KeepIn::Placement, KeepIn::Routing] {
        let base = Keepout { copperpour: true, ..Default::default() };
        let marked = Keepout { keep_in: Some(mark), ..base.clone() };
        assert_eq!(fill_of(&board(Some(marked))), fill_of(&board(Some(base))), "{mark:?}");
    }
}

