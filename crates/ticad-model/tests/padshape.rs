//! T1.039: standard pad shapes and custom pads from primitives.

use ticad_model::geom::{pad_bbox, pad_polygon};
use ticad_model::padshape::{shape_nodes, CORNER_BL, CORNER_TR};
use ticad_model::*;
use ticad_sexpr::{parse, to_compact};

fn board(shape: &str, extra: &str) -> String {
    format!(
        r#"(kicad_pcb (version 20240108) (generator "pcbnew")
  (layers (0 "F.Cu" signal) (31 "B.Cu" signal))
  (net 0 "")
  (footprint "L:X" (layer "F.Cu") (uuid "11111111-1111-1111-1111-111111111111") (at 0 0)
    (pad "1" smd {shape} (at 0 0 0) (size 2 1) (layers "F.Cu") {extra} (uuid "11111111-1111-1111-1111-111111111112"))))"#
    )
}

fn load_pad(src: &str) -> Pad {
    let b = read::from_sexpr(&parse(src).unwrap()).unwrap();
    b.footprints[0].pads[0].clone()
}

/// Write the pad's shape nodes into a fresh board and read it back.
fn round_trip(p: &Pad) -> Pad {
    let extra: String = shape_nodes(p).iter().map(to_compact).collect::<Vec<_>>().join(" ");
    let mut src = board(p.shape.kicad_name(), &extra);
    src = src.replace("(at 0 0 0) (size 2 1)", &format!("(at {} {} {}) (size {} {})", p.pos.x as f64 / 1e6, p.pos.y as f64 / 1e6, p.angle, p.size.0 as f64 / 1e6, p.size.1 as f64 / 1e6));
    load_pad(&src)
}

fn same_outline(a: &Pad, b: &Pad) {
    assert_eq!(pad_polygon(a, 1000.0), pad_polygon(b, 1000.0));
}

// req: REQ_LIB_001
#[test]
fn req_lib_001_standard_pad_shapes() {
    let cases: Vec<(&str, &str, PadShape, usize)> = vec![
        ("circle", "", PadShape::Circle, 0),
        ("rect", "", PadShape::Rect, 4),
        ("oval", "", PadShape::Oval, 0),
        ("roundrect", "(roundrect_rratio 0.25)", PadShape::RoundRect { rratio: 0.25 }, 0),
        ("trapezoid", "(rect_delta 0 0.4)", PadShape::Trapezoid { delta: Point::new(0, 400_000) }, 4),
        (
            "roundrect",
            "(roundrect_rratio 0) (chamfer_ratio 0.3) (chamfer top_right bottom_left)",
            PadShape::ChamferedRect { rratio: 0.0, chamfer_ratio: 0.3, corners: CORNER_TR | CORNER_BL },
            6,
        ),
    ];
    for (kw, extra, want, n) in cases {
        let p = load_pad(&board(kw, extra));
        assert_eq!(p.shape, want, "{kw}");
        if n != 0 {
            assert_eq!(pad_polygon(&p, 1000.0).len(), n, "{kw}");
        }
        let q = round_trip(&p);
        assert_eq!(q.shape, p.shape, "{kw} round trip");
        same_outline(&p, &q);
    }

    // Octagon: eight vertices, chamfer 0.2929 of the short side, equal legs.
    let mut o = load_pad(&board("rect", ""));
    o.shape = PadShape::octagon();
    let poly = pad_polygon(&o, 1000.0);
    assert_eq!(poly.len(), 8);
    let c = (0.292_893 * 1e6_f64).round() as i64;
    assert!(poly.contains(&Point::new(-1_000_000, -500_000 + c)));
    assert!(poly.contains(&Point::new(-1_000_000 + c, -500_000)));
    let q = round_trip(&o);
    assert_eq!(q.shape, o.shape);
    same_outline(&o, &q);

    // Rounded rectangle: absolute radius equals the ratio form and is clamped to half the side.
    let mut r = load_pad(&board("rect", ""));
    r.shape = PadShape::round_rect_abs(150_000);
    assert_eq!(r.shape.corner_radius(r.size), 150_000);
    let mut ratio = r.clone();
    ratio.shape = PadShape::RoundRect { rratio: 0.15 };
    same_outline(&r, &ratio);
    assert_eq!(round_trip(&r).shape, PadShape::RoundRect { rratio: 0.15 });
    assert_eq!(PadShape::round_rect_abs(9_000_000).corner_radius((2_000_000, 1_000_000)), 500_000);
}

// req: REQ_LIB_002
#[test]
fn req_lib_002_custom_pad_from_primitives() {
    let prims = "(options (clearance outline) (anchor circle)) (primitives \
        (gr_arc (start 0.5 0) (mid 0.85 0.35) (end 0.5 0.7) (width 0.1) (fill no)) \
        (gr_poly (pts (xy 0 0) (xy 1 0) (xy 1 0.5)) (width 0) (fill yes)) \
        (gr_circle (center -0.5 0) (end -0.3 0) (width 0) (fill yes)) \
        (gr_line (start 0 0) (end 0 -0.8) (width 0.1)) \
        (gr_rect (start 0.2 0.2) (end 0.4 0.4) (width 0) (fill yes)))";
    let src = board("custom", prims).replace("(at 0 0 0) (size 2 1)", "(at 3 2 0) (size 0.8 0.8)");
    let p = load_pad(&src);
    let PadShape::Custom { anchor_circle, prims } = &p.shape else { panic!("not custom") };
    assert!(*anchor_circle);
    assert_eq!(prims.len(), 5);
    // Anchor position and size.
    assert_eq!(p.pos, Point::new(3_000_000, 2_000_000));
    assert_eq!(p.size, (800_000, 800_000));
    // The arc is kept as an arc, in board coordinates, and the polygon keeps its points.
    assert!(matches!(&prims[0].geom, GraphicGeom::Simple(Shape::Arc { start, .. }) if *start == Point::new(3_500_000, 2_000_000)));
    assert!(matches!(&prims[1].geom, GraphicGeom::Poly(v) if v.len() == 3 && v[1] == Point::new(4_000_000, 2_000_000)));
    // The bounding box covers the anchor and the primitives.
    let bb = pad_bbox(&p);
    assert!(bb.max.x >= 4_000_000 && bb.min.y <= 2_000_000 - 800_000);
    // Round trip keeps the primitives exactly (arcs stay arcs).
    let q = round_trip(&p);
    assert_eq!(q.shape, p.shape);
    // And with the pad rotated.
    let p2 = load_pad(&src.replace("(at 3 2 0)", "(at 3 2 90)"));
    let q2 = round_trip(&p2);
    assert_eq!(q2.shape, p2.shape);
}
