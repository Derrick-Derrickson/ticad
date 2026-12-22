//! T1.039: exact pad outlines as primitives for distance work.

use ticad_geom::index::pad_prims;
use ticad_geom::{gap, Prim};
use ticad_model::*;

fn pad(shape: PadShape, angle: f64) -> Pad {
    Pad {
        mask_paste: Default::default(),
        number: "1".into(),
        kind: PadKind::Smd,
        shape,
        pos: Point::new(0, 0),
        angle,
        size: (2_000_000, 1_000_000),
        drill: None,
        layers: LayerSet::EMPTY,
        net: NetId(1),
        clearance: None,
        mask_margin: None,
        unused: UnusedLayers::default(),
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
        uuid: "p".into(),
    }
}

fn min_gap(a: &[Prim], b: &Prim) -> f64 {
    a.iter().map(|p| gap(p, b)).fold(f64::INFINITY, f64::min)
}

// req: REQ_LIB_001
#[test]
fn rounded_rect_prims_are_exact() {
    // A 0.1 mm track end point 1 mm right of the pad's right edge, level with a corner: the
    // clearance is measured to the true arc, not to a polygon approximation.
    let probe = Prim::cap(Point::new(2_000_000, -500_000), Point::new(2_000_000, -500_000), 0);
    for shape in [PadShape::RoundRect { rratio: 0.4 }, PadShape::round_rect_abs(400_000)] {
        let p = pad(shape, 0.0);
        let prims = pad_prims(&p);
        // Corner centre (600000, -100000), radius 400000.
        let (dx, dy): (f64, f64) = (2_000_000.0 - 600_000.0, -500_000.0 + 100_000.0);
        let want = (dx * dx + dy * dy).sqrt() - 400_000.0;
        assert!((min_gap(&prims, &probe) - want).abs() < 1.0);
    }
    // Rotated by 90 degrees the same probe sees the short side: the pad's x extent is 0.5 mm.
    let p = pad(PadShape::RoundRect { rratio: 0.4 }, 90.0);
    let prims = pad_prims(&p);
    let centre = Prim::cap(Point::new(0, 0), Point::new(0, 0), 0);
    assert!(min_gap(&prims, &centre) <= 0.0, "pad contains its centre");
    let far = Prim::cap(Point::new(1_500_000, 0), Point::new(1_500_000, 0), 0);
    assert!((min_gap(&prims, &far) - 1_000_000.0).abs() < 1.0);
}

/// Clearance from the pad on net A to each neighbour on net B in `data/pad_clearance.kicad_pcb`,
/// as KiCad 9 reports it (`kicad-cli pcb drc` with `(rule probe (constraint clearance (min 5mm)))`,
/// "actual" values, mm to four places). Six groups 20 mm apart: trapezoid (rect_delta 0 0.4),
/// chamfered (top_right bottom_left, 0.3), rounded rectangle 0.25, oval, circle, trapezoid (rect_delta 0.4 0); each pad is 2 x 1 mm
/// at the group origin with a 0.5 mm square neighbour up-right (1.9, -1.3) and one down-right (1.7, 1.2).
// req: REQ_LIB_001
#[test]
fn clearance_to_neighbour_matches_kicad() {
    let src = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/pad_clearance.kicad_pcb")).unwrap();
    let b = ticad_model::read::from_sexpr(&ticad_sexpr::parse(&src).unwrap()).unwrap();
    let kicad: [(&str, f64, f64); 6] = [
        ("trapezoid", 1.0124, 0.5148),
        ("chamfered", 1.0607, 0.6364),
        ("roundrect", 0.9542, 0.7399),
        ("oval", 1.0572, 0.8435),
        ("circle", 0.9558, 0.7335),
        ("trapezoid x", 0.9925, 0.7906),
    ];
    for (k, (name, up, down)) in kicad.iter().enumerate() {
        let pads: Vec<&Pad> = (3 * k..3 * k + 3).map(|i| &b.footprints[i]).map(|f| &f.pads[0]).collect();
        let main = pad_prims(pads[0]);
        for (nb, want) in [(pads[1], up), (pads[2], down)] {
            let got = min_gap(&main, &pad_prims(nb)[0]) / 1e6;
            // KiCad prints four decimals: 0.05 um rounding, plus a little slack for nm rounding.
            assert!((got - want).abs() < 0.00006, "{name}: ours {got}, KiCad {want}");
        }
    }
}
