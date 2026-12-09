//! Anti-pad and thermal relief shapes of a padstack, as the zone filler uses them.

use ticad_geom::prim::{pt_in_poly, P};
use ticad_model::board::{Board, Graphic, GraphicGeom, NetId, Shape, Zone, ZoneConnection};
use ticad_model::layer::{LayerId, LayerSet};
use ticad_model::padstack::{LayerExtra, LayerShape, Padstack};
use ticad_model::read::board_from_tree;
use ticad_model::units::Point;
use ticad_model::PadShape;
use ticad_sexpr::parse;

const MM: i64 = 1_000_000;

const HEAD: &str = r#"(kicad_pcb (version 20240108) (generator "test")
  (general (thickness 1.6))
  (layers (0 "F.Cu" signal) (4 "In1.Cu" signal) (2 "B.Cu" signal) (44 "Edge.Cuts" user))
  (net 0 "") (net 1 "GND") (net 2 "A")
"#;

fn board_from_text(body: &str) -> Board {
    let src = format!("{HEAD}{body})\n");
    board_from_tree(&parse(&src).unwrap(), None).unwrap()
}

fn square(x0: i64, y0: i64, x1: i64, y1: i64) -> Vec<Point> {
    let p = |x: i64, y: i64| Point { x: x * MM, y: y * MM };
    vec![p(x0, y0), p(x1, y0), p(x1, y1), p(x0, y1)]
}

fn zone(net: NetId, layers: LayerSet, uuid: &str, pad_connection: ZoneConnection) -> Zone {
    Zone {
        net,
        layers,
        name: uuid.into(),
        priority: 0,
        outline: vec![square(0, 0, 10, 10)],
        fills: Default::default(),
        clearance: 0,
        min_thickness: 0,
        thermal_gap: 500_000,
        thermal_bridge_width: 250_000,
        keepout: None,
        pad_connection,
        island_removal: 1,
        min_island_area: 0.0,
        filled: false,
        teardrop: false,
        smoothing: None,
        uuid: uuid.into(),
    }
}

/// A 12 x 12 mm board outline, which bounds the zone fill.
fn outline(b: &mut Board) {
    let p = |x: i64, y: i64| Point { x: x * MM, y: y * MM };
    b.graphics.push(Graphic {
        geom: GraphicGeom::Simple(Shape::Rect { a: p(-1, -1), b: p(12, 12) }),
        layer: LayerId::EDGE_CUTS,
        width: 100_000,
        filled: false,
        net: NetId::NONE,
        uuid: "edge".into(),
    });
}

fn fill_on(b: &Board) -> Vec<(LayerId, Vec<Point>)> {
    let (fills, _) = ticad_zone::fill_all(b);
    fills[0].clone()
}

/// Whether `p` (mm) is in the filled copper of `layer` (even-odd over the rings).
fn filled_at(fills: &[(LayerId, Vec<Point>)], layer: LayerId, p: (f64, f64)) -> bool {
    let pt = P::new(p.0 * MM as f64, p.1 * MM as f64);
    let n = fills.iter().filter(|(l, pts)| *l == layer && pt_in_poly(pt, &pts.iter().map(|q| P::from(*q)).collect::<Vec<_>>())).count();
    n % 2 == 1
}

fn square_shape(side_mm: i64) -> LayerShape {
    LayerShape { shape: PadShape::Rect, size: (side_mm * MM, side_mm * MM) }
}

// A thru-hole pad of net GND at (5, 5) mm, 1.6 mm copper, 0.8 mm drill.
const GND_PAD: &str = r#"(footprint "F" (layer "F.Cu") (at 5 5) (uuid "f1")
  (pad "1" thru_hole circle (at 0 0) (size 1.6 1.6) (drill 0.8) (layers "*.Cu") (net 1 "GND") (uuid "p1")))"#;

// req: REQ_LIB_006
#[test]
fn req_lib_006_anti_pad_overrides_plane_clearance() {
    // A GND plane on F.Cu and B.Cu with a via of net A at (5, 5) mm. Without a shape the plane
    // is cut by the rule clearance around the 0.6 mm via, which leaves (6.0, 5.0) filled.
    let mut b = board_from_text(&format!("{GND_PAD}\n  (via (at 5 5) (size 0.6) (drill 0.3) (layers \"F.Cu\" \"B.Cu\") (net 2) (uuid \"v1\"))"));
    outline(&mut b);
    let gnd = b.intern_net("GND");
    let both = LayerSet::single(LayerId::F_CU).union(LayerSet::single(LayerId::B_CU));
    b.zones.push(zone(gnd, both, "plane", ZoneConnection::Full));
    assert!(filled_at(&fill_on(&b), LayerId::F_CU, (6.0, 5.0)), "no anti-pad: the rule clearance is the cut-out");

    // A 3 x 3 mm square anti-pad on F.Cu only.
    b.vias.iter_mut().next().unwrap().padstack = Padstack { extra: vec![(LayerId::F_CU, LayerExtra { anti_pad: Some(square_shape(3)), ..Default::default() })], ..Default::default() };
    let fills = fill_on(&b);
    assert!(!filled_at(&fills, LayerId::F_CU, (6.0, 5.0)), "the anti-pad replaces the rule cut-out on F.Cu");
    assert!(!filled_at(&fills, LayerId::F_CU, (6.4, 5.0)), "the whole square is cut");
    assert!(filled_at(&fills, LayerId::F_CU, (6.8, 5.0)), "the plane outside the square stays filled");
    assert!(filled_at(&fills, LayerId::B_CU, (6.0, 5.0)), "the anti-pad is on one layer only");
}

// req: REQ_LIB_006
#[test]
fn req_lib_006_pad_anti_pad_enlarges_plane_void() {
    // A GND plane on F.Cu and B.Cu with an other-net thru-hole pad at (5, 5) mm. Without an
    // anti-pad the plane is cut by the rule clearance around the 0.6 mm pad, leaving (6.0, 5.0)
    // filled.
    let mut b = board_from_text(
        r#"(footprint "F" (layer "F.Cu") (at 5 5) (uuid "f2")
  (pad "1" thru_hole circle (at 0 0) (size 0.6 0.6) (drill 0.3) (layers "*.Cu") (net 2 "A") (uuid "p2")))"#,
    );
    outline(&mut b);
    let gnd = b.intern_net("GND");
    let both = LayerSet::single(LayerId::F_CU).union(LayerSet::single(LayerId::B_CU));
    b.zones.push(zone(gnd, both, "plane", ZoneConnection::Full));
    assert!(filled_at(&fill_on(&b), LayerId::F_CU, (6.0, 5.0)), "no anti-pad: the rule clearance is the cut-out");

    // A 3 x 3 mm square anti-pad on F.Cu only enlarges the void around the pad.
    b.footprints[0].pads[0].padstack = Padstack {
        extra: vec![(LayerId::F_CU, LayerExtra { anti_pad: Some(square_shape(3)), ..Default::default() })],
        ..Default::default()
    };
    let fills = fill_on(&b);
    assert!(!filled_at(&fills, LayerId::F_CU, (6.0, 5.0)), "the pad anti-pad replaces the rule cut-out on F.Cu");
    assert!(!filled_at(&fills, LayerId::F_CU, (6.4, 5.0)), "the whole square is cut");
    assert!(filled_at(&fills, LayerId::F_CU, (6.8, 5.0)), "the plane outside the square stays filled");
    assert!(filled_at(&fills, LayerId::B_CU, (6.0, 5.0)), "the anti-pad is on one layer only");
}

// req: REQ_LIB_007
#[test]
fn req_lib_007_thermal_shape_overrides_rule_relief() {
    // A same-net pad of GND joined to the GND plane by thermal relief. The rule gap ring is
    // 0.5 mm around the 1.6 mm pad, so (6.5, 5.0) mm is filled.
    let mut b = board_from_text(GND_PAD);
    outline(&mut b);
    let gnd = b.intern_net("GND");
    b.zones.push(zone(gnd, LayerSet::single(LayerId::F_CU), "plane", ZoneConnection::Thermal));
    assert_eq!(b.footprints[0].pads[0].net, gnd);
    assert!(filled_at(&fill_on(&b), LayerId::F_CU, (6.5, 5.0)), "the rule relief leaves (6.5, 5.0) filled");

    // A 4 x 4 mm square thermal shape on F.Cu replaces the gap ring.
    b.footprints[0].pads[0].padstack = Padstack {
        extra: vec![(LayerId::F_CU, LayerExtra { thermal: Some(square_shape(4)), ..Default::default() })],
        ..Default::default()
    };
    let fills = fill_on(&b);
    assert!(!filled_at(&fills, LayerId::F_CU, (6.5, 5.0)), "the thermal shape cuts (6.5, 5.0) out");
    assert!(filled_at(&fills, LayerId::F_CU, (7.5, 5.0)), "outside the thermal shape the plane is filled");

    // The spokes still join the pad to the plane: the round pad's spokes run at 45 degrees,
    // along the diagonal of the 4 x 4 mm square whose corner is 2 sqrt(2) = 2.83 mm out. A point
    // on the spoke just inside that corner (2.7 mm out, centre-line) is filled; the old reach
    // (pad radius plus rule gap, 0.8 mm here) left it cut out.
    let d = 2.7 / std::f64::consts::SQRT_2;
    assert!(filled_at(&fills, LayerId::F_CU, (5.0 + d, 5.0 + d)), "the 45-degree spoke reaches the thermal shape's corner");
    assert!(!filled_at(&fills, LayerId::F_CU, (6.9, 5.0)), "the spokes do not fill the cut-out between them");
}
