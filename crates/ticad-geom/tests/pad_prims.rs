//! T1.039: exact pad outlines as primitives for distance work.

use ticad_geom::index::pad_prims;
use ticad_geom::{gap, Prim};
use ticad_model::*;

fn pad(shape: PadShape, angle: f64) -> Pad {
    Pad {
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
        zone_connect: None,
        thermal_gap: None,
        thermal_bridge_width: None,
        thermal_bridge_angle: None,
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
        let (dx, dy) = (2_000_000.0 - 600_000.0, -500_000.0 + 100_000.0);
        let want = (dx * dx + dy * dy as f64).sqrt() - 400_000.0;
        assert!((min_gap(&prims, &probe) - want).abs() < 1.0);
    }
    // Rotated by 90 degrees the same probe sees the short side: the pad's x extent is 0.5 mm.
    let p = pad(PadShape::RoundRect { rratio: 0.4 }, 90.0);
    let prims = pad_prims(&p);
    let side = Prim::cap(Point::new(0, 0), Point::new(0, 0), 0);
    assert!(min_gap(&prims, &side) <= 0.0, "pad contains its centre");
    let far = Prim::cap(Point::new(1_500_000, 0), Point::new(1_500_000, 0), 0);
    assert!((min_gap(&prims, &far) - 1_000_000.0).abs() < 1.0);
}
