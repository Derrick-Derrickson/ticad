//! T1.119: angular, radius, diameter and centre-mark dimensions anchored to board geometry.

use ticad_model::annot::{dimension, Anchor, DimKind, DimLayout, Dimension};
use ticad_model::board::{Board, GraphicGeom, Shape};
use ticad_model::read;
use ticad_model::units::Point;
use ticad_sexpr::{parse, to_compact};

/// Two track segments meeting at (0, 0)
/// (`t-a` to (10, 0) mm, `t-b` to (0, 10) mm), an edge line `edge-1` from (0, 0) to (10, 10) mm,
/// a circle `circ-1` centred at (20, 20) mm with radius 5 mm, and an arc `arc-1` through
/// (50, 0), (40, 10), (30, 0) mm, so its centre is (40, 0) mm and its radius 10 mm.
const BOARD: &str = r#"(kicad_pcb (version 20240108) (generator "pcbnew")
  (general (thickness 1.6))
  (layers (0 "F.Cu" signal) (2 "B.Cu" signal) (1 "F.Mask" user) (3 "B.Mask" user) (5 "F.SilkS" user) (7 "B.SilkS" user) (17 "Dwgs.User" user) (25 "Edge.Cuts" user) (35 "F.Fab" user))
  (setup (pad_to_mask_clearance 0))
  (net 0 "")
  (segment (start 0 0) (end 10 0) (width 0.25) (layer "F.Cu") (net 0) (uuid "t-a"))
  (segment (start 0 0) (end 0 10) (width 0.25) (layer "F.Cu") (net 0) (uuid "t-b"))
  (gr_line (start 0 0) (end 10 10) (layer "Edge.Cuts") (width 0.1) (uuid "edge-1"))
  (gr_circle (center 20 20) (end 25 20) (layer "Edge.Cuts") (width 0.1) (fill no) (uuid "circ-1"))
  (gr_arc (start 50 0) (mid 40 10) (end 30 0) (layer "Edge.Cuts") (width 0.1) (uuid "arc-1"))
)"#;

fn board() -> Board {
    read::from_sexpr(&parse(BOARD).unwrap()).unwrap()
}

/// Millimetres to a point.
fn pt(x_mm: i64, y_mm: i64) -> Point {
    Point::new(x_mm * 1_000_000, y_mm * 1_000_000)
}

fn te(uuid: &str, end: u8) -> Anchor {
    Anchor::TrackEnd { uuid: uuid.to_owned(), end }
}

fn vx(uuid: &str, index: u32) -> Anchor {
    Anchor::Vertex { uuid: uuid.to_owned(), index }
}

fn centre(uuid: &str) -> Anchor {
    Anchor::ArcCentre { uuid: uuid.to_owned() }
}

fn add(b: &mut Board, d: Dimension) {
    let mut d = d;
    d.refresh(b);
    b.dimensions.push(d);
}

fn dim<'a>(b: &'a Board, uuid: &str) -> &'a Dimension {
    b.dimensions.iter().find(|d| d.uuid == uuid).unwrap()
}

fn layout(b: &Board, uuid: &str) -> DimLayout {
    dim(b, uuid).layout(b)
}

fn text(b: &Board, uuid: &str) -> String {
    layout(b, uuid).texts[0].1.clone()
}

fn graphic_geom<'a>(b: &'a mut Board, uuid: &str) -> &'a mut GraphicGeom {
    &mut b.graphics.iter_mut().find(|g| g.uuid == uuid).unwrap().geom
}

// req: REQ_OUT_108
#[test]
fn req_out_108_angular_dimension_between_two_edges() {
    let mut b = board();
    // Track t-a (apex at its start) and track t-b: 90 degrees.
    add(&mut b, Dimension::angular("ang-90", te("t-a", 1), te("t-a", 0), te("t-b", 1), 0, false));
    // Track t-a and the edge line: 45 degrees.
    add(&mut b, Dimension::angular("ang-45", te("t-a", 1), te("t-a", 0), vx("edge-1", 1), 0, false));
    assert_eq!(dim(&b, "ang-90").measure(&b), Some(90_000_000));
    assert_eq!(dim(&b, "ang-45").measure(&b), Some(45_000_000));

    // The reflex case is selectable: the same rays, the larger angle.
    add(&mut b, Dimension::angular("ang-270", te("t-a", 1), te("t-a", 0), te("t-b", 1), 0, true));
    add(&mut b, Dimension::angular("ang-315", te("t-a", 1), te("t-a", 0), vx("edge-1", 1), 0, true));
    assert_eq!(dim(&b, "ang-270").measure(&b), Some(270_000_000));
    assert_eq!(dim(&b, "ang-315").measure(&b), Some(315_000_000));

    // The layout: an arc at the default radius of 1 mm starting on the first ray, labelled.
    let l = layout(&b, "ang-90");
    assert!(l.anchored);
    assert_eq!(l.lines[0].0, pt(1, 0));
    assert_eq!(text(&b, "ang-90"), "90.000 deg");
    assert_eq!(text(&b, "ang-270"), "270.000 deg");
    assert_eq!(text(&b, "ang-45"), "45.000 deg");

    // A degenerate angle (a ray of no length) has no value.
    add(&mut b, Dimension::angular("ang-bad", te("t-a", 1), te("t-a", 0), te("t-a", 0), 0, false));
    assert_eq!(dim(&b, "ang-bad").measure(&b), None);

    // The kind, the reflex choice and the third anchor survive a save and a reload.
    let mut root = parse(BOARD).unwrap();
    for d in b.dimensions.iter() {
        root.as_list_mut().unwrap().push(d.to_node());
    }
    dimension::write(&b, &mut root).unwrap();
    let back = read::from_sexpr(&parse(&to_compact(&root)).unwrap()).unwrap();
    assert_eq!(dim(&back, "ang-270").kind, DimKind::Angular);
    assert!(dim(&back, "ang-270").reflex);
    assert!(!dim(&back, "ang-90").reflex);
    assert_eq!(dim(&back, "ang-270").c, Some(te("t-b", 1)));
    assert_eq!(dim(&back, "ang-45").c, Some(vx("edge-1", 1)));
    assert_eq!(dim(&back, "ang-315").measure(&back), Some(315_000_000));
    assert_eq!(layout(&back, "ang-45"), layout(&b, "ang-45"));
}

// req: REQ_OUT_109
#[test]
fn req_out_109_radius_and_diameter_dimensions_follow_arc() {
    let mut b = board();
    add(&mut b, Dimension::radial("r-circ", DimKind::Radius, centre("circ-1"), None, 0));
    add(&mut b, Dimension::radial("r-arc", DimKind::Radius, centre("arc-1"), None, 0));
    add(&mut b, Dimension::radial("d-arc", DimKind::Diameter, centre("arc-1"), None, 0));
    assert_eq!(dim(&b, "r-circ").measure(&b), Some(5_000_000));
    assert_eq!(dim(&b, "r-arc").measure(&b), Some(10_000_000));
    assert_eq!(dim(&b, "d-arc").measure(&b), Some(20_000_000));
    assert_eq!(text(&b, "r-circ"), "R5");
    assert_eq!(text(&b, "d-arc"), "D20");

    // Enlarge the arc through (60, 0), (40, 20), (20, 0) mm: the centre stays at (40, 0), the
    // radius becomes 20 mm, and the radius and diameter follow.
    *graphic_geom(&mut b, "arc-1") = GraphicGeom::Simple(Shape::Arc { start: pt(60, 0), mid: pt(40, 20), end: pt(20, 0) });
    assert_eq!(dim(&b, "r-arc").measure(&b), Some(20_000_000));
    assert_eq!(dim(&b, "d-arc").measure(&b), Some(40_000_000));
    assert_eq!(text(&b, "r-arc"), "R20");
    assert_eq!(layout(&b, "r-arc").lines[0], (pt(40, 0), pt(60, 0)));

    // Shrink the circle to 7 mm: the radius follows.
    *graphic_geom(&mut b, "circ-1") = GraphicGeom::Simple(Shape::Circle { center: pt(20, 20), radius: 7_000_000 });
    assert_eq!(dim(&b, "r-circ").measure(&b), Some(7_000_000));
    assert_eq!(text(&b, "r-circ"), "R7");
}

// req: REQ_BRD_223
#[test]
fn req_brd_223_place_radius_and_diameter_dimensions() {
    let mut b = board();
    // A radius with a named rim point, a diameter and a radius on the default rim.
    add(&mut b, Dimension::radial("r-arc", DimKind::Radius, centre("arc-1"), Some(vx("arc-1", 0)), 0));
    add(&mut b, Dimension::radial("d-circ", DimKind::Diameter, centre("circ-1"), None, 0));
    add(&mut b, Dimension::radial("r-circ", DimKind::Radius, centre("circ-1"), None, 0));
    assert!(layout(&b, "r-arc").anchored);
    assert_eq!(text(&b, "r-arc"), "R10");
    assert_eq!(text(&b, "d-circ"), "D10");

    // Save: nodes for the dimensions, anchors as extension properties.
    let mut root = parse(BOARD).unwrap();
    for d in b.dimensions.iter() {
        root.as_list_mut().unwrap().push(d.to_node());
    }
    dimension::write(&b, &mut root).unwrap();
    let text_out = to_compact(&root);
    assert!(text_out.contains("(type radial)"));

    // Reload: the same kinds, anchors, values and drawings.
    let back = read::from_sexpr(&parse(&text_out).unwrap()).unwrap();
    assert_eq!(back.dimensions.len(), 3);
    for uuid in ["r-arc", "d-circ", "r-circ"] {
        assert_eq!(dim(&back, uuid), dim(&b, uuid), "{uuid}");
        assert_eq!(layout(&back, uuid), layout(&b, uuid), "{uuid}");
        assert_eq!(dim(&back, uuid).measure(&back), dim(&b, uuid).measure(&b), "{uuid}");
    }
    assert_eq!(dim(&back, "d-circ").kind, DimKind::Diameter);
    assert_eq!(dim(&back, "r-arc").b, Some(vx("arc-1", 0)));
}

// req: REQ_OUT_110
#[test]
fn req_out_110_centre_marks_on_arcs_and_circles() {
    let mut b = board();
    // A cross of arm 2 mm on the circle, and the default arm (1 mm) on the arc's centre (40, 0).
    add(&mut b, Dimension::radial("c-circ", DimKind::CentreMark, centre("circ-1"), None, 2_000_000));
    add(&mut b, Dimension::radial("c-arc", DimKind::CentreMark, centre("arc-1"), None, 0));
    let l = layout(&b, "c-circ");
    assert!(l.anchored);
    assert_eq!(l.lines, vec![(pt(18, 20), pt(22, 20)), (pt(20, 18), pt(20, 22))]);
    assert!(l.texts.is_empty());
    assert_eq!(layout(&b, "c-arc").lines[0], (pt(39, 0), pt(41, 0)));

    // The value of a centre mark is the radius of the item it marks.
    assert_eq!(dim(&b, "c-circ").measure(&b), Some(5_000_000));
    assert_eq!(dim(&b, "c-arc").measure(&b), Some(10_000_000));

    // Move the circle's centre to (30, 20): the mark moves with it.
    *graphic_geom(&mut b, "circ-1") = GraphicGeom::Simple(Shape::Circle { center: pt(30, 20), radius: 5_000_000 });
    assert_eq!(layout(&b, "c-circ").lines[0], (pt(28, 20), pt(32, 20)));
}
