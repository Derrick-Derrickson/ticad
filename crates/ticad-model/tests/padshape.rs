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

    // Real outlines of the 2 x 1 mm pad at the origin (top is -y).
    let poly = |kw: &str, extra: &str| pad_polygon(&load_pad(&board(kw, extra)), 1000.0);
    let near = |v: &[Point], x: i64, y: i64| v.iter().any(|q| (q.x - x).abs() <= 2 && (q.y - y).abs() <= 2);
    let ext = |v: &[Point]| (v.iter().map(|q| q.x).min().unwrap(), v.iter().map(|q| q.x).max().unwrap(), v.iter().map(|q| q.y).min().unwrap(), v.iter().map(|q| q.y).max().unwrap());
    let dist = |q: &Point, cx: i64, cy: i64| (((q.x - cx) as f64).powi(2) + ((q.y - cy) as f64).powi(2)).sqrt();
    // Rectangle: the four corners.
    assert_eq!(poly("rect", ""), vec![Point::new(-1_000_000, -500_000), Point::new(1_000_000, -500_000), Point::new(1_000_000, 500_000), Point::new(-1_000_000, 500_000)]);
    // Trapezoid, rect_delta 0 0.4: the top edge is shorter by 0.4 mm, the bottom longer (as KiCad draws it).
    assert_eq!(
        poly("trapezoid", "(rect_delta 0 0.4)"),
        vec![Point::new(-800_000, -500_000), Point::new(800_000, -500_000), Point::new(1_200_000, 500_000), Point::new(-1_200_000, 500_000)]
    );
    // Circle: radius is half the width.
    let c = poly("circle", "");
    let (x0, x1, y0, y1) = ext(&c);
    assert!([x0 + 1_000_000, 1_000_000 - x1, y0 + 1_000_000, 1_000_000 - y1].iter().all(|e| (0..2_000).contains(e)), "extent {:?}", ext(&c));
    assert!(c.iter().all(|q| (dist(q, 0, 0) - 1e6).abs() < 2.0));
    // Oval: stadium with end-cap radius 0.5 mm about (+-0.5, 0).
    let o = poly("oval", "");
    assert_eq!(ext(&o), (-1_000_000, 1_000_000, -500_000, 500_000));
    assert!(o.iter().all(|q| (dist(q, 500_000, 0).min(dist(q, -500_000, 0)) - 5e5).abs() < 2.0));
    // Rounded rectangle, ratio 0.25 of the short side: radius 0.25 mm, corner centre (0.75, -0.25).
    let r = poly("roundrect", "(roundrect_rratio 0.25)");
    assert_eq!(ext(&r), (-1_000_000, 1_000_000, -500_000, 500_000));
    assert!(!near(&r, 1_000_000, -500_000), "sharp corner is gone");
    assert!(near(&r, 750_000, -500_000) && near(&r, 1_000_000, -250_000));
    let d45 = (250_000.0 * std::f64::consts::FRAC_1_SQRT_2).round() as i64;
    assert!(near(&r, 750_000 + d45, -250_000 - d45), "point on the corner arc");
    assert!(r.iter().filter(|q| q.x > 750_000 && q.y < -250_000).all(|q| (dist(q, 750_000, -250_000) - 250_000.0).abs() < 2.0));
    // Chamfer 0.3 of the short side (0.3 mm) on top_right and bottom_left only.
    let ch = poly("roundrect", "(roundrect_rratio 0) (chamfer_ratio 0.3) (chamfer top_right bottom_left)");
    assert_eq!(ch.len(), 6);
    assert!(near(&ch, 700_000, -500_000) && near(&ch, 1_000_000, -200_000), "top right cut");
    assert!(near(&ch, -1_000_000, 200_000) && near(&ch, -700_000, 500_000), "bottom left cut");
    assert!(near(&ch, -1_000_000, -500_000) && near(&ch, 1_000_000, 500_000), "top left and bottom right kept");
    assert!(!near(&ch, 1_000_000, -500_000) && !near(&ch, -1_000_000, 500_000));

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
    // Line, circle and rectangle primitives are read in board coordinates.
    assert!(matches!(&prims[2].geom, GraphicGeom::Simple(Shape::Circle { center, radius }) if *center == Point::new(2_500_000, 2_000_000) && *radius == 200_000));
    assert!(matches!(&prims[3].geom, GraphicGeom::Simple(Shape::Segment { a, b }) if *a == Point::new(3_000_000, 2_000_000) && *b == Point::new(3_000_000, 1_200_000)));
    assert!(matches!(&prims[4].geom, GraphicGeom::Simple(Shape::Rect { a, b }) if *a == Point::new(3_200_000, 2_200_000) && *b == Point::new(3_400_000, 2_400_000)));
    assert_eq!(prims[3].width, 100_000);
    // The bounding box covers the anchor and the primitives (anchor circle 0.4 mm about (3, 2)).
    let bb = pad_bbox(&p);
    // min x: circle primitive 2.5 - 0.2; max x: polygon corner 4.0; min y: line end 1.2 less half its width;
    // max y: arc end 2.7 plus half its width.
    assert_eq!((bb.min.x, bb.min.y, bb.max.x, bb.max.y), (2_300_000, 1_150_000, 4_000_000, 2_750_000));
    // The arc is used as an arc for distance work: a probe 1 mm radially outside the arc (70 degrees
    // about its centre (3.5, 2.35)) is 1 mm from the arc centreline, less half the 0.1 mm width.
    let a = 70f64.to_radians();
    let probe_at = Point::new((3_500_000.0 + 1_350_000.0 * a.cos()).round() as i64, (2_350_000.0 + 1_350_000.0 * a.sin()).round() as i64);
    let probe = ticad_geom::Prim::cap(probe_at, probe_at, 0);
    let gap = ticad_geom::index::pad_prims(&p).iter().map(|q| ticad_geom::gap(q, &probe)).fold(f64::INFINITY, f64::min);
    assert!((gap - 950_000.0).abs() < 5.0, "gap {gap}");
    // Round trip keeps the primitives exactly (arcs stay arcs).
    let q = round_trip(&p);
    assert_eq!(q.shape, p.shape);
    // And with the pad rotated.
    let p2 = load_pad(&src.replace("(at 3 2 0)", "(at 3 2 90)"));
    let q2 = round_trip(&p2);
    assert_eq!(q2.shape, p2.shape);
}
