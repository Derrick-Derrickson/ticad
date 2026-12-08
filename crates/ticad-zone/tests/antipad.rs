//! Via anti-pad override on plane layers (T2.490, REQ_RTE_116).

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
  (layers
    (0 "F.Cu" signal)
    (4 "In1.Cu" power)
    (6 "In2.Cu" signal)
    (2 "B.Cu" signal)
    (44 "Edge.Cuts" user)
  )
  (net 0 "") (net 1 "GND") (net 2 "SIG_P") (net 3 "SIG_N")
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
        outline: vec![square(0, 0, 20, 12)],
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

/// A 22 x 14 mm board outline, which bounds the zone fill.
fn outline(b: &mut Board) {
    let p = |x: i64, y: i64| Point { x: x * MM, y: y * MM };
    b.graphics.push(Graphic {
        geom: GraphicGeom::Simple(Shape::Rect { a: p(-1, -1), b: p(21, 13) }),
        layer: LayerId::EDGE_CUTS,
        width: 100_000,
        filled: false,
        net: NetId::NONE,
        uuid: "edge".into(),
    });
}

fn filled_at(fills: &[(LayerId, Vec<Point>)], layer: LayerId, p: (f64, f64)) -> bool {
    let pt = P::new(p.0 * MM as f64, p.1 * MM as f64);
    let n = fills
        .iter()
        .filter(|(l, pts)| *l == layer && pt_in_poly(pt, &pts.iter().map(|q| P::from(*q)).collect::<Vec<_>>()))
        .count();
    n % 2 == 1
}

// req: REQ_RTE_116
#[test]
fn req_rte_116_enlarged_round_and_oblong_antipad_in_fill() {
    // Two 0.6 mm vias on net SIG_P passing through a GND plane on In1.Cu and a GND zone on B.Cu.
    // Default rule clearance is 0.2 mm, so default knockout diameter is 1.0 mm (radius 0.5 mm).
    let mut b = board_from_text(
        r#"
  (via (at 5 6) (size 0.6) (drill 0.3) (layers "F.Cu" "B.Cu") (net 2) (uuid "v_round"))
  (via (at 13 6) (size 0.6) (drill 0.3) (layers "F.Cu" "B.Cu") (net 2) (uuid "v_oblong"))
"#,
    );
    outline(&mut b);
    let gnd = b.intern_net("GND");
    let layers = LayerSet::single(LayerId::inner(1)).union(LayerSet::single(LayerId::B_CU));
    b.zones.push(zone(gnd, layers, "plane", ZoneConnection::Full));

    // Enlarged round anti-pad (2.4 mm diameter, radius 1.2 mm) on In1.Cu for v_round.
    b.vias[0].padstack = Padstack {
        extra: vec![(
            LayerId::inner(1),
            LayerExtra {
                anti_pad: Some(LayerShape { shape: PadShape::Circle, size: (2_400_000, 2_400_000) }),
                ..Default::default()
            },
        )],
        ..Default::default()
    };

    // Enlarged oblong anti-pad (3.6 x 1.8 mm) on In1.Cu for v_oblong.
    b.vias[1].padstack = Padstack {
        extra: vec![(
            LayerId::inner(1),
            LayerExtra {
                anti_pad: Some(LayerShape { shape: PadShape::Oval, size: (3_600_000, 1_800_000) }),
                ..Default::default()
            },
        )],
        ..Default::default()
    };

    let (fills, stats) = ticad_zone::fill_all(&b);
    assert!(stats.warnings.is_empty(), "valid enlarged anti-pads should not warn: {:?}", stats.warnings);
    let f = &fills[0];

    // Round anti-pad (radius 1.2 mm around (5, 6)): void at 1.0 mm out, filled at 1.4 mm out.
    assert!(!filled_at(f, LayerId::inner(1), (6.0, 6.0)), "inside 1.2 mm round anti-pad must be voided");
    assert!(!filled_at(f, LayerId::inner(1), (5.0, 7.0)), "inside 1.2 mm round anti-pad vertically must be voided");
    assert!(filled_at(f, LayerId::inner(1), (6.4, 6.0)), "outside 1.2 mm round anti-pad must be filled");

    // Oblong anti-pad (3.6 x 1.8 mm around (13, 6)): X half-extent 1.8 mm, Y half-extent 0.9 mm.
    assert!(!filled_at(f, LayerId::inner(1), (14.6, 6.0)), "inside oblong major axis (1.6 mm out) must be voided");
    assert!(filled_at(f, LayerId::inner(1), (15.0, 6.0)), "outside oblong major axis (2.0 mm out) must be filled");
    assert!(!filled_at(f, LayerId::inner(1), (13.0, 6.7)), "inside oblong minor axis (0.7 mm out) must be voided");
    assert!(filled_at(f, LayerId::inner(1), (13.0, 7.1)), "outside oblong minor axis (1.1 mm out) must be filled");

    // B.Cu has no anti-pad override: uses default 0.5 mm radius knockout.
    assert!(filled_at(f, LayerId::B_CU, (6.0, 6.0)), "B.Cu without anti-pad keeps default clearance");
    assert!(filled_at(f, LayerId::B_CU, (14.6, 6.0)), "B.Cu without anti-pad keeps default clearance");
}

// req: REQ_RTE_116
#[test]
fn req_rte_116_via_pair_shares_one_antipad() {
    // Two 0.6 mm vias of a differential pair (SIG_P, SIG_N) at (5, 6) and (6.6, 6) passing
    // through a GND plane on In1.Cu. Without pairing, default 1.0 mm voids leave a 0.6 mm
    // plane copper bridge at (5.8, 6.0). Marked as a pair, they share one void enclosing both.
    let mut b = board_from_text(
        r#"
  (via (at 5 6) (size 0.6) (drill 0.3) (layers "F.Cu" "B.Cu") (net 2) (uuid "vp_a"))
  (via (at 6.6 6) (size 0.6) (drill 0.3) (layers "F.Cu" "B.Cu") (net 3) (uuid "vp_b"))
"#,
    );
    outline(&mut b);
    let gnd = b.intern_net("GND");
    b.zones.push(zone(gnd, LayerSet::single(LayerId::inner(1)), "plane", ZoneConnection::Full));

    // Unpaired baseline: copper bridge exists at midpoint (5.8, 6.0).
    let (unpaired_fills, _) = ticad_zone::fill_all(&b);
    assert!(filled_at(&unpaired_fills[0], LayerId::inner(1), (5.8, 6.0)), "unpaired vias leave plane bridge between them");

    // Mark the two vias as a pair.
    ticad_zone::antipad::mark_via_pair(&mut b, "dp_pair", "vp_a", "vp_b").unwrap();

    let (paired_fills, _) = ticad_zone::fill_all(&b);
    let f = &paired_fills[0];
    assert!(!filled_at(f, LayerId::inner(1), (5.8, 6.0)), "paired vias share one void: midpoint must be voided");
    assert!(!filled_at(f, LayerId::inner(1), (5.8, 6.3)), "paired vias share one void: no cusps above midpoint");
    assert!(!filled_at(f, LayerId::inner(1), (5.0, 6.0)), "via A centre is voided");
    assert!(!filled_at(f, LayerId::inner(1), (6.6, 6.0)), "via B centre is voided");
    assert!(filled_at(f, LayerId::inner(1), (5.8, 7.0)), "plane outside the shared void stays filled");

    // Also test a pair with enlarged round anti-pads (2.0 mm diameter, radius 1.0 mm).
    for v in b.vias.iter_mut() {
        v.padstack = Padstack {
            extra: vec![(
                LayerId::inner(1),
                LayerExtra {
                    anti_pad: Some(LayerShape { shape: PadShape::Circle, size: (2_000_000, 2_000_000) }),
                    ..Default::default()
                },
            )],
            ..Default::default()
        };
    }
    let (enlarged_fills, _) = ticad_zone::fill_all(&b);
    assert!(!filled_at(&enlarged_fills[0], LayerId::inner(1), (5.8, 6.8)), "enlarged shared void covers 0.8 mm off-axis at midpoint");
    assert!(filled_at(&enlarged_fills[0], LayerId::inner(1), (5.8, 7.2)), "plane outside enlarged shared void stays filled");
}

// req: REQ_RTE_116
#[test]
fn req_rte_116_undersized_antipad_ignored_with_warning() {
    // A 0.6 mm via with 0.2 mm rule clearance requires at least a 1.0 mm void (radius 0.5 mm).
    // An anti-pad of 0.7 mm (radius 0.35 mm) is smaller than the rule clearance and must be
    // ignored with a warning, never used.
    let mut b = board_from_text(
        r#"
  (via (at 5 6) (size 0.6) (drill 0.3) (layers "F.Cu" "B.Cu") (net 2) (uuid "v_small"))
"#,
    );
    outline(&mut b);
    let gnd = b.intern_net("GND");
    b.zones.push(zone(gnd, LayerSet::single(LayerId::inner(1)), "plane", ZoneConnection::Full));

    b.vias[0].padstack = Padstack {
        extra: vec![(
            LayerId::inner(1),
            LayerExtra {
                anti_pad: Some(LayerShape { shape: PadShape::Circle, size: (700_000, 700_000) }),
                ..Default::default()
            },
        )],
        ..Default::default()
    };

    let (fills, stats) = ticad_zone::fill_all(&b);
    assert!(!stats.warnings.is_empty(), "undersized anti-pad must produce a warning");
    // At 0.42 mm from via centre: inside the 0.5 mm rule clearance, outside the 0.35 mm anti-pad.
    // Because the undersized anti-pad is ignored, this point must still be voided!
    assert!(!filled_at(&fills[0], LayerId::inner(1), (5.42, 6.0)), "rule clearance must still be enforced");
}

// req: REQ_RTE_116
#[test]
fn req_rte_116_ordinary_two_via_group_is_not_treated_as_pair() {
    let mut b = board_from_text(
        r#"
  (via (at 5 6) (size 0.6) (drill 0.3) (layers "F.Cu" "B.Cu") (net 2) (uuid "va"))
  (via (at 6.6 6) (size 0.6) (drill 0.3) (layers "F.Cu" "B.Cu") (net 3) (uuid "vb"))
"#,
    );
    outline(&mut b);
    let gnd = b.intern_net("GND");
    b.zones.push(zone(gnd, LayerSet::single(LayerId::inner(1)), "plane", ZoneConnection::Full));

    // An ordinary user group containing two vias (e.g., to move them together) must not create a shared void.
    b.add_group(ticad_model::group::Group {
        name: "move_together".into(),
        uuid: String::new(),
        members: vec!["va".into(), "vb".into()],
    })
    .unwrap();

    let (fills, _) = ticad_zone::fill_all(&b);
    assert!(filled_at(&fills[0], LayerId::inner(1), (5.8, 6.0)), "ordinary 2-via group must leave plane bridge");

    // Marking as a via pair uses a generated group of kind "via_pair" and creates the shared void.
    let gen_uuid = ticad_zone::antipad::mark_via_pair(&mut b, "dp_pair", "va", "vb").unwrap();
    assert!(b.generated.iter().any(|g| g.uuid == gen_uuid && g.kind == "via_pair"));
    let (paired_fills, _) = ticad_zone::fill_all(&b);
    assert!(!filled_at(&paired_fills[0], LayerId::inner(1), (5.8, 6.0)), "marked via pair must share void");
}

// req: REQ_RTE_116
#[test]
fn req_rte_116_via_pair_partner_with_remove_unused_connected_on_layer_keeps_pad_clearance() {
    // Partner vb has remove_unused_layers set, but is connected on In1.Cu by a segment,
    // so ticad_conn::copper_on is true and vb keeps its 0.6 mm pad on In1.Cu (0.3 + 0.2 = 0.5 mm void radius)
    // instead of hole-only (0.15 + 0.25 = 0.4 mm void radius).
    let mut b = board_from_text(
        r#"
  (via (at 5 6) (size 0.6) (drill 0.3) (layers "F.Cu" "B.Cu") (net 2) (uuid "va"))
  (via (at 6.6 6) (size 0.6) (drill 0.3) (layers "F.Cu" "B.Cu") (remove_unused_layers) (net 3) (uuid "vb"))
  (segment (start 6.6 6) (end 12 6) (width 0.25) (layer "In1.Cu") (net 3) (uuid "seg_b"))
"#,
    );
    outline(&mut b);
    let gnd = b.intern_net("GND");
    b.zones.push(zone(gnd, LayerSet::single(LayerId::inner(1)), "plane", ZoneConnection::Full));
    ticad_zone::antipad::mark_via_pair(&mut b, "dp_pair", "va", "vb").unwrap();

    let (fills, _) = ticad_zone::fill_all(&b);
    // At (6.6, 6.45): 0.45 mm from vb's centre. Outside hole-only 0.4 mm radius, inside pad+clearance 0.5 mm radius.
    assert!(!filled_at(&fills[0], LayerId::inner(1), (6.6, 6.45)), "connected partner pad clearance (0.5 mm) must be voided");
}
