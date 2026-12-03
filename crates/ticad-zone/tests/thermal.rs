//! Pad connection styles, spoke geometry, rule/pad/footprint/zone overrides, and dropped spokes.

use ticad_geom::prim::{pt_in_poly, P};
use ticad_model::board::{Board, Graphic, GraphicGeom, NetId, Shape, Zone, ZoneConnection};
use ticad_model::layer::{LayerId, LayerSet};
use ticad_model::read::board_from_tree;
use ticad_model::units::Point;
use ticad_sexpr::parse;

const MM: i64 = 1_000_000;

const HEAD: &str = r#"(kicad_pcb (version 20240108) (generator "test")
  (general (thickness 1.6))
  (layers (0 "F.Cu" signal) (2 "B.Cu" signal) (44 "Edge.Cuts" user))
  (net 0 "") (net 1 "GND") (net 2 "SIG")
"#;

fn board_from_text(body: &str) -> Board {
    let src = format!("{HEAD}{body})\n");
    board_from_tree(&parse(&src).unwrap(), None).unwrap()
}

fn square(x0: i64, y0: i64, x1: i64, y1: i64) -> Vec<Point> {
    let p = |x: i64, y: i64| Point { x: x * MM, y: y * MM };
    vec![p(x0, y0), p(x1, y0), p(x1, y1), p(x0, y1)]
}

fn zone(net: NetId, uuid: &str, pad_connection: ZoneConnection, gap_nm: i64, width_nm: i64) -> Zone {
    Zone {
        net,
        layers: LayerSet::single(LayerId::F_CU),
        name: uuid.into(),
        priority: 0,
        outline: vec![square(0, 0, 20, 20)],
        fills: Default::default(),
        clearance: 200_000,
        min_thickness: 100_000,
        thermal_gap: gap_nm,
        thermal_bridge_width: width_nm,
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

fn outline(b: &mut Board) {
    let p = |x: i64, y: i64| Point { x: x * MM, y: y * MM };
    b.graphics.push(Graphic {
        geom: GraphicGeom::Simple(Shape::Rect { a: p(-1, -1), b: p(21, 21) }),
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

/// Sample around `(cx, cy)` at radius `r` (mm) in 1-degree steps, returning the number of
/// contiguous angular runs of filled copper (each spoke crossing the circle is one run).
fn count_spokes_at_radius(fills: &[(LayerId, Vec<Point>)], layer: LayerId, cx: f64, cy: f64, r: f64) -> usize {
    let samples: Vec<bool> = (0..360)
        .map(|deg| {
            let rad = (deg as f64).to_radians();
            filled_at(fills, layer, (cx + r * rad.cos(), cy - r * rad.sin()))
        })
        .collect();
    let mut runs = 0usize;
    for i in 0..360 {
        if samples[i] && !samples[(i + 359) % 360] {
            runs += 1;
        }
    }
    runs
}

// req: REQ_RTE_137
#[test]
fn req_rte_137_each_of_four_connection_styles_gives_expected_copper() {
    let pads = r#"
      (footprint "F" (layer "F.Cu") (at 10 10) (uuid "f1")
        (pad "1" thru_hole rect (at 0 0) (size 1.0 1.0) (drill 0.5) (layers "*.Cu") (net 1 "GND") (uuid "p_tht"))
        (pad "2" smd rect (at 5 0) (size 1.0 1.0) (layers "F.Cu") (net 1 "GND") (uuid "p_smd")))"#;
    let mut b = board_from_text(pads);
    outline(&mut b);
    let gnd = b.intern_net("GND");

    // 1. Solid (Full): copper fills right up to and across the gap ring at every angle.
    b.zones.push(zone(gnd, "z", ZoneConnection::Full, 400_000, 300_000));
    let (fills, _) = ticad_zone::fill_all(&b);
    let f = &fills[0];
    assert!(filled_at(f, LayerId::F_CU, (10.7, 10.0)), "solid: spoke angle filled");
    assert!(filled_at(f, LayerId::F_CU, (10.5, 10.5)), "solid: off-spoke angle filled");

    // 2. Thermal relief: spokes at 0/90/180/270 deg (rect pad default 90), gap at 45 deg.
    b.zones[0].pad_connection = ZoneConnection::Thermal;
    let (fills, _) = ticad_zone::fill_all(&b);
    let f = &fills[0];
    assert!(filled_at(f, LayerId::F_CU, (10.7, 10.0)), "thermal: spoke filled");
    assert!(!filled_at(f, LayerId::F_CU, (10.5, 10.5)), "thermal: gap empty");
    assert_eq!(count_spokes_at_radius(f, LayerId::F_CU, 10.0, 10.0, 0.7), 4);

    // 3. None: pad is completely isolated by clearance.
    b.zones[0].pad_connection = ZoneConnection::None;
    let (fills, _) = ticad_zone::fill_all(&b);
    let f = &fills[0];
    assert!(!filled_at(f, LayerId::F_CU, (10.6, 10.0)), "none: no spoke");
    assert!(!filled_at(f, LayerId::F_CU, (10.5, 10.5)), "none: clearance empty");
    assert_eq!(count_spokes_at_radius(f, LayerId::F_CU, 10.0, 10.0, 0.6), 0);

    // 4. ThtThermal: through-hole pad (10,10) gets thermal relief, SMD pad (15,10) gets solid.
    b.zones[0].pad_connection = ZoneConnection::ThtThermal;
    let (fills, _) = ticad_zone::fill_all(&b);
    let f = &fills[0];
    assert_eq!(count_spokes_at_radius(f, LayerId::F_CU, 10.0, 10.0, 0.7), 4, "tht_thermal: THT gets thermal");
    assert!(!filled_at(f, LayerId::F_CU, (10.5, 10.5)), "tht_thermal: THT gap empty");
    assert!(filled_at(f, LayerId::F_CU, (15.7, 10.0)), "tht_thermal: SMD solid on axis");
    assert!(filled_at(f, LayerId::F_CU, (15.5, 10.5)), "tht_thermal: SMD solid off axis");
}

// req: REQ_RTE_138
#[test]
fn req_rte_138_spoke_width_count_angle_and_gap_honoured() {
    // Round pad of diameter 1.0 mm (radius 0.5 mm) at (10, 10) mm.
    let pad = r#"
      (footprint "F" (layer "F.Cu") (at 10 10) (uuid "f1")
        (pad "1" smd circle (at 0 0) (size 1.0 1.0) (layers "F.Cu") (net 1 "GND") (uuid "p1")))"#;
    let mut b = board_from_text(pad);
    outline(&mut b);
    let gnd = b.intern_net("GND");
    b.zones.push(zone(gnd, "z", ZoneConnection::Thermal, 500_000, 400_000));
    // Set spoke angle = 0 deg via pad, spoke count = 2 via custom rule.
    b.footprints[0].pads[0].thermal_bridge_angle = Some(0.0);
    b.custom_rules = "(rule \"2spokes\" (constraint thermal_spoke_count (opt 2)))".into();

    let (fills, _) = ticad_zone::fill_all(&b);
    let f = &fills[0];

    // Measure spoke count at mid-gap (r = 0.5 + 0.25 = 0.75 mm).
    assert_eq!(count_spokes_at_radius(f, LayerId::F_CU, 10.0, 10.0, 0.75), 2, "2 spokes");
    // Measure spoke angle: at 0 deg (10.75, 10.0) and 180 deg (9.25, 10.0) filled; 90 deg (10.0, 9.25) empty.
    assert!(filled_at(f, LayerId::F_CU, (10.75, 10.0)), "0 deg spoke present");
    assert!(filled_at(f, LayerId::F_CU, (9.25, 10.0)), "180 deg spoke present");
    assert!(!filled_at(f, LayerId::F_CU, (10.0, 9.25)), "90 deg empty for 2 spokes at 0 deg");

    // Measure spoke width along y at x = 10.75 mm (should be 0.40 mm -> +-0.20 mm around y=10.0).
    assert!(filled_at(f, LayerId::F_CU, (10.75, 10.18)), "inside 0.4mm spoke");
    assert!(!filled_at(f, LayerId::F_CU, (10.75, 10.22)), "outside 0.4mm spoke");

    // Measure gap along 90 deg (y-axis): pad radius 0.50 mm + gap 0.50 mm = 1.00 mm.
    assert!(!filled_at(f, LayerId::F_CU, (10.0, 10.97)), "inside 0.5mm gap");
    assert!(filled_at(f, LayerId::F_CU, (10.0, 11.03)), "outside 0.5mm gap");

    // Now test 8 spokes at 22.5 deg, width 0.20 mm, gap 0.30 mm.
    b.footprints[0].pads[0].thermal_bridge_angle = Some(22.5);
    b.footprints[0].pads[0].thermal_bridge_width = Some(200_000);
    b.footprints[0].pads[0].thermal_gap = Some(300_000);
    b.custom_rules = "(rule \"8spokes\" (constraint thermal_spoke_count (opt 8)))".into();
    let (fills, _) = ticad_zone::fill_all(&b);
    let f = &fills[0];
    assert_eq!(count_spokes_at_radius(f, LayerId::F_CU, 10.0, 10.0, 0.65), 8, "8 spokes");
    let rad = 22.5_f64.to_radians();
    assert!(filled_at(f, LayerId::F_CU, (10.0 + 0.65 * rad.cos(), 10.0 - 0.65 * rad.sin())), "22.5 deg spoke present");
    assert!(!filled_at(f, LayerId::F_CU, (10.0, 10.78)), "inside 0.3mm gap (0.5+0.3=0.8)");
    assert!(filled_at(f, LayerId::F_CU, (10.0, 10.83)), "outside 0.3mm gap");
}

// req: REQ_RTE_139
#[test]
fn req_rte_139_style_overridden_per_pad_footprint_zone_and_rule() {
    let pads = r#"
      (footprint "F" (layer "F.Cu") (at 5 10) (uuid "f1")
        (property "Reference" "U1" (at 0 0) (layer "F.SilkS") (uuid "r1"))
        (pad "1" smd rect (at 0 0) (size 1.0 1.0) (layers "F.Cu") (net 1 "GND") (uuid "p1"))
        (pad "2" smd rect (at 5 0) (size 1.0 1.0) (layers "F.Cu") (net 1 "GND") (uuid "p2")))
      (footprint "F" (layer "F.Cu") (at 15 10) (uuid "f2")
        (property "Reference" "U2" (at 0 0) (layer "F.SilkS") (uuid "r2"))
        (pad "1" smd rect (at 0 0) (size 1.0 1.0) (layers "F.Cu") (net 1 "GND") (uuid "p3")))"#;
    let mut b = board_from_text(pads);
    outline(&mut b);
    let gnd = b.intern_net("GND");
    // Zone default: Thermal.
    b.zones.push(zone(gnd, "z", ZoneConnection::Thermal, 400_000, 250_000));
    // Custom rule: Solid for U1 pads (beats zone default).
    b.custom_rules = r#"(rule "u1 solid" (condition "A.Reference == 'U1'") (constraint zone_connection solid))"#.into();
    // Footprint U1 override: None (beats custom rule).
    b.footprints[0].overrides.zone_connect = Some(ZoneConnection::None);
    // Pad U1.1 override: Thermal (beats footprint override).
    b.footprints[0].pads[0].zone_connect = Some(ZoneConnection::Thermal);

    let (fills, _) = ticad_zone::fill_all(&b);
    let f = &fills[0];
    // U1.1 at (5,10): Pad override (Thermal).
    assert_eq!(count_spokes_at_radius(f, LayerId::F_CU, 5.0, 10.0, 0.7), 4, "pad override -> thermal");
    // U1.2 at (10,10): Footprint override (None).
    assert_eq!(count_spokes_at_radius(f, LayerId::F_CU, 10.0, 10.0, 0.6), 0, "footprint override -> none");
    assert!(!filled_at(f, LayerId::F_CU, (10.6, 10.0)), "footprint override -> isolated");
    // U2.1 at (15,10): Zone default (Thermal).
    assert_eq!(count_spokes_at_radius(f, LayerId::F_CU, 15.0, 10.0, 0.7), 4, "zone default -> thermal");

    // Remove U1 footprint override -> U1.2 now falls back to custom rule (Solid).
    b.footprints[0].overrides.zone_connect = None;
    let (fills, _) = ticad_zone::fill_all(&b);
    let f = &fills[0];
    assert!(filled_at(f, LayerId::F_CU, (10.5, 10.5)), "custom rule -> solid");
}

// req: REQ_RUL_097
#[test]
fn req_rul_097_rule_sets_style_spoke_width_gap_and_count_for_matching_pads() {
    let pads = r#"
      (footprint "F" (layer "F.Cu") (at 6 10) (uuid "f1")
        (property "Reference" "U1" (at 0 0) (layer "F.SilkS") (uuid "r1"))
        (pad "1" smd circle (at 0 0) (size 1.0 1.0) (layers "F.Cu") (net 1 "GND") (uuid "p1")))
      (footprint "F" (layer "F.Cu") (at 14 10) (uuid "f2")
        (property "Reference" "U2" (at 0 0) (layer "F.SilkS") (uuid "r2"))
        (pad "1" smd circle (at 0 0) (size 1.0 1.0) (layers "F.Cu") (net 1 "GND") (uuid "p2")))"#;
    let mut b = board_from_text(pads);
    outline(&mut b);
    let gnd = b.intern_net("GND");
    // Zone default: Full (solid), gap 0.2mm, width 0.2mm.
    b.zones.push(zone(gnd, "z", ZoneConnection::Full, 200_000, 200_000));
    b.custom_rules = r#"
      (rule "u1 thermal"
        (condition "A.Reference == 'U1'")
        (constraint zone_connection thermal)
        (constraint thermal_spoke_width (opt 0.5mm))
        (constraint thermal_relief_gap (opt 0.4mm))
        (constraint thermal_spoke_count (opt 2))
        (constraint thermal_spoke_angle (opt 0)))
    "#.into();

    let (fills, _) = ticad_zone::fill_all(&b);
    let f = &fills[0];

    // U1.1 at (6,10): rule sets thermal, 2 spokes at 0 deg, width 0.5mm, gap 0.4mm.
    assert_eq!(count_spokes_at_radius(f, LayerId::F_CU, 6.0, 10.0, 0.7), 2, "U1 has 2 spokes from rule");
    assert!(filled_at(f, LayerId::F_CU, (6.7, 10.22)), "U1 spoke width 0.5mm");
    assert!(!filled_at(f, LayerId::F_CU, (6.7, 10.28)), "U1 outside 0.5mm spoke");
    assert!(!filled_at(f, LayerId::F_CU, (6.0, 10.85)), "U1 inside 0.4mm gap");
    assert!(filled_at(f, LayerId::F_CU, (6.0, 10.95)), "U1 outside 0.4mm gap");

    // U2.1 at (14,10): does not match rule, keeps zone's Full (solid).
    assert!(filled_at(f, LayerId::F_CU, (14.6, 10.6)), "U2 keeps solid zone connection");
}

#[test]
fn spokes_ending_in_clearance_are_dropped_and_remaining_count_recorded() {
    // GND pad at (10,10), 1.0x1.0mm, 4 spokes at 0/90/180/270 deg.
    // Place a SIG pad at (11.2, 10.0) so the East (0 deg) spoke ends in SIG's clearance knockout.
    let pads = r#"
      (footprint "U1" (layer "F.Cu") (at 10 10) (uuid "f1")
        (pad "1" smd rect (at 0 0) (size 1.0 1.0) (layers "F.Cu") (net 1 "GND") (uuid "p1")))
      (footprint "U2" (layer "F.Cu") (at 11.2 10) (uuid "f2")
        (pad "1" smd rect (at 0 0) (size 0.8 0.8) (layers "F.Cu") (net 2 "SIG") (uuid "p2")))"#;
    let mut b = board_from_text(pads);
    outline(&mut b);
    let gnd = b.intern_net("GND");
    b.zones.push(zone(gnd, "z", ZoneConnection::Thermal, 400_000, 250_000));
    b.footprints[0].pads[0].thermal_bridge_angle = Some(0.0);

    let (fills, stats) = ticad_zone::fill_all(&b);
    let f = &fills[0];
    // East spoke (0 deg) would end in SIG's clearance, so it is dropped; 3 spokes remain.
    assert_eq!(stats.spokes(0, LayerId::F_CU, 0, 0), Some(3), "3 remaining spokes recorded");
    assert_eq!(count_spokes_at_radius(f, LayerId::F_CU, 10.0, 10.0, 0.7), 3, "only 3 spokes in fill");
    assert!(!filled_at(f, LayerId::F_CU, (10.55, 10.0)), "dropped East spoke leaves no stub in gap");
}

#[test]
fn spoke_partly_crossing_fill_is_kept_even_when_tip_is_in_clearance() {
    // Tall GND pad (1.0 x 3.0 mm) at (10,10): reach = 1.5 + 0.4 + 0.2 = 2.1 mm, so East spoke
    // extends to x = 12.1 mm, while the thermal gap along 0 deg ends at x = 10.9 mm.
    // SIG pad (0.8 x 0.8 mm, clearance 0.2 mm) at (11.9, 10.0) puts its knockout at x >= 11.3 mm:
    // the East spoke's tip (12.1 mm) ends in SIG's clearance, yet the spoke crosses fill at
    // [10.9, 11.3] mm and connects the pad to the zone, so it is kept.
    let pads = r#"
      (footprint "U1" (layer "F.Cu") (at 10 10) (uuid "f1")
        (pad "1" smd rect (at 0 0) (size 1.0 3.0) (layers "F.Cu") (net 1 "GND") (uuid "p1")))
      (footprint "U2" (layer "F.Cu") (at 11.9 10) (uuid "f2")
        (pad "1" smd rect (at 0 0) (size 0.8 0.8) (layers "F.Cu") (net 2 "SIG") (uuid "p2")))"#;
    let mut b = board_from_text(pads);
    outline(&mut b);
    let gnd = b.intern_net("GND");
    b.zones.push(zone(gnd, "z", ZoneConnection::Thermal, 400_000, 250_000));
    b.footprints[0].pads[0].thermal_bridge_angle = Some(0.0);

    let (fills, stats) = ticad_zone::fill_all(&b);
    let f = &fills[0];
    assert_eq!(stats.spokes(0, LayerId::F_CU, 0, 0), Some(4), "all 4 spokes connect to fill");
    assert!(filled_at(f, LayerId::F_CU, (10.7, 10.0)), "East spoke kept across gap");
    assert!(filled_at(f, LayerId::F_CU, (11.1, 10.0)), "East spoke reaches fill before clearance");
    assert!(!filled_at(f, LayerId::F_CU, (11.4, 10.0)), "SIG clearance still respected");
}

#[test]
fn spokes_connecting_adjacent_same_net_pads_are_kept() {
    // Two GND pads at 2.3mm pitch, 1.7x1.7mm, thermal_gap 0.508mm -> overlapping thermal gaps
    // (1.7 + 2*0.508 = 2.716 > 2.3) with no fill between them. The spoke bridging them is kept.
    let pads = r#"
      (footprint "U1" (layer "F.Cu") (at 10 10) (uuid "f1")
        (pad "1" smd rect (at 0 0) (size 1.7 1.7) (layers "F.Cu") (net 1 "GND") (uuid "p1")))
      (footprint "U2" (layer "F.Cu") (at 12.3 10) (uuid "f2")
        (pad "1" smd rect (at 0 0) (size 1.7 1.7) (layers "F.Cu") (net 1 "GND") (uuid "p2")))"#;
    let mut b = board_from_text(pads);
    outline(&mut b);
    let gnd = b.intern_net("GND");
    b.zones.push(zone(gnd, "z", ZoneConnection::Thermal, 508_000, 508_000));
    b.footprints[0].pads[0].thermal_bridge_angle = Some(0.0);
    b.footprints[1].pads[0].thermal_bridge_angle = Some(0.0);

    let (fills, stats) = ticad_zone::fill_all(&b);
    let f = &fills[0];
    assert_eq!(stats.spokes(0, LayerId::F_CU, 0, 0), Some(4), "all 4 spokes kept on U1.1");
    assert_eq!(stats.spokes(0, LayerId::F_CU, 1, 0), Some(4), "all 4 spokes kept on U2.1");
    assert!(filled_at(f, LayerId::F_CU, (11.15, 10.0)), "pad-to-pad thermal bridge present");
}

#[test]
fn same_net_track_ending_on_pad_does_not_keep_stub_spokes() {
    // A GND pad near the right edge of the zone has no fill to its East, and a same-net
    // track ends on its centre. Tracks do not keep stub spokes in the zone filler.
    let body = r#"
      (footprint "U1" (layer "F.Cu") (at 10 10) (uuid "f1")
        (pad "1" smd rect (at 0 0) (size 1.7 1.7) (layers "F.Cu") (net 1 "GND") (uuid "p1")))
      (segment (start 10 10) (end 14 10) (width 0.3) (layer "F.Cu") (net 1) (uuid "t1"))"#;
    let mut b = board_from_text(body);
    outline(&mut b);
    let gnd = b.intern_net("GND");
    let mut z = zone(gnd, "z", ZoneConnection::Thermal, 508_000, 508_000);
    let p = |x: i64, y: i64| Point { x, y };
    z.outline = vec![vec![p(0, 0), p(10_800_000, 0), p(10_800_000, 20_000_000), p(0, 20_000_000)]];
    b.zones.push(z);
    b.footprints[0].pads[0].thermal_bridge_angle = Some(0.0);

    let (fills, stats) = ticad_zone::fill_all(&b);
    let f = &fills[0];
    assert_eq!(stats.spokes(0, LayerId::F_CU, 0, 0), Some(3), "East stub spoke dropped despite same-net track");
    assert!(!filled_at(f, LayerId::F_CU, (10.7, 10.0)), "no stub spoke on East side");
}

#[test]
fn misaligned_adjacent_pads_do_not_bridge() {
    // Same geometry as spokes_connecting_adjacent_same_net_pads_are_kept, but U2.1 is rotated
    // 45 deg so its spokes do not mutually overlap U1.1's East spoke tip.
    let pads = r#"
      (footprint "U1" (layer "F.Cu") (at 10 10) (uuid "f1")
        (pad "1" smd rect (at 0 0) (size 1.7 1.7) (layers "F.Cu") (net 1 "GND") (uuid "p1")))
      (footprint "U2" (layer "F.Cu") (at 12.3 10) (uuid "f2")
        (pad "1" smd rect (at 0 0) (size 1.7 1.7) (layers "F.Cu") (net 1 "GND") (uuid "p2")))"#;
    let mut b = board_from_text(pads);
    outline(&mut b);
    let gnd = b.intern_net("GND");
    b.zones.push(zone(gnd, "z", ZoneConnection::Thermal, 508_000, 508_000));
    b.footprints[0].pads[0].thermal_bridge_angle = Some(0.0);
    b.footprints[1].pads[0].thermal_bridge_angle = Some(45.0);

    let (fills, stats) = ticad_zone::fill_all(&b);
    let f = &fills[0];
    assert_eq!(stats.spokes(0, LayerId::F_CU, 0, 0), Some(3), "U1.1 East spoke dropped without mutual bridge");
    assert!(!filled_at(f, LayerId::F_CU, (11.15, 10.0)), "no pad-to-pad bridge when spokes are misaligned");
}
