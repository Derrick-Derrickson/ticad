//! T1.119: angular, radius, diameter and centre-mark dimensions anchored to board geometry.

use ticad_model::annot::{dimension, Anchor, DimKind, DimLayout, Dimension};
use ticad_model::board::{Board, GraphicGeom, Shape};
use ticad_model::read;
use ticad_model::units::Point;
use ticad_sexpr::{parse, to_compact, Sexpr};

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
    assert_eq!(dim(&back, "ang-270").last_c, pt(0, 10));
    assert_eq!(dim(&back, "ang-315").measure(&back), Some(315_000_000));
    assert_eq!(layout(&back, "ang-45"), layout(&b, "ang-45"));
}

// KiCad compatibility of the nodes: exactly two `pts` in every node, the arm of a centre mark is
// its second point, and the kinds KiCad has no type for are read back as the model's.
#[test]
fn kicad_nodes_have_two_points_and_round_trip() {
    let mut b = board();
    add(&mut b, Dimension::angular("ang-90", te("t-a", 1), te("t-a", 0), te("t-b", 1), 0, false));
    add(&mut b, Dimension::radial("c-circ", DimKind::CentreMark, centre("circ-1"), None, 2_000_000));
    add(&mut b, Dimension::radial("d-circ", DimKind::Diameter, centre("circ-1"), None, 0));
    for d in b.dimensions.iter() {
        assert_eq!(d.to_node().child("pts").unwrap().children("xy").count(), 2, "{}", d.uuid);
    }
    // Angular: the ray end and the apex; the third point is in the extension property.
    let ang = dim(&b, "ang-90").to_node();
    assert_eq!(ang.child("type").unwrap().arg(0).and_then(|a| a.as_str()), Some("aligned"));
    let ang_pts: Vec<_> = ang.child("pts").unwrap().children("xy").cloned().collect();
    assert_eq!(ang_pts[0].arg(0).and_then(Sexpr::as_f64), Some(10.0));
    assert_eq!(ang_pts[1].arg(0).and_then(Sexpr::as_f64), Some(0.0));
    // Centre mark: the arm is the distance from the centre to the second point, and the arm length
    // is read back from it (KiCad ignores `height`).
    let cm = dim(&b, "c-circ").to_node();
    let back = Dimension::from_node(&cm).unwrap();
    assert_eq!(back.kind, DimKind::CentreMark);
    assert_eq!(back.height, 2_000_000);
    assert_eq!(back.last[1], pt(22, 20));
    // A centre node from KiCad with height 0: the arm is its real length.
    let kicad = parse(r#"(dimension (type center) (layer "Dwgs.User") (uuid "k-c") (pts (xy 20 20) (xy 23 20)) (height 0))"#).unwrap();
    assert_eq!(Dimension::from_node(&kicad).unwrap().height, 3_000_000);
    // Diameter: a radial node with the diameter mark as its prefix; a radius carries `R`.
    let d = dim(&b, "d-circ").to_node();
    assert!(d.child("prefix").is_none());
    assert_eq!(d.child("format").unwrap().child("prefix").unwrap().arg(0).and_then(|a| a.as_str()), Some("∅"));
    // A centre mark has no value text, so no prefix.
    assert!(dim(&b, "c-circ").to_node().child("format").and_then(|f| f.child("prefix")).is_none());
    let loaded = parse(r#"(dimension (type radial) (layer "Dwgs.User") (uuid "k-d") (pts (xy 20 20) (xy 25 20)) (leader_length 5.25) (format (prefix "4x ∅") (suffix "") (units 3) (units_format 1) (precision 4) (override_value "3.50±0.20")) (style (thickness 0.1)))"#).unwrap();
    assert_eq!(Dimension::from_node(&loaded).unwrap().kind, DimKind::Diameter);
    let loaded_r = parse(r#"(dimension (type radial) (layer "Dwgs.User") (uuid "k-r") (pts (xy 20 20) (xy 25 20)) (format (prefix "R") (suffix "")))"#).unwrap();
    assert_eq!(Dimension::from_node(&loaded_r).unwrap().kind, DimKind::Radius);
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
