//! T1.154: the render cache a board file gives an outline-font text is the text's outline: it is
//! read, placed with the text, and dropped once the text's shape changes.

use ticad_model::annot::TextItem;
use ticad_model::units::{Point, Rect};
use ticad_sexpr::parse;

const SRC: &str = r#"(gr_text "AB" (at 10 20 0) (layer "F.SilkS")
    (effects (font (face "FreeMono") (size 1 1) (thickness 0.1)))
    (render_cache "AB" 0
        (polygon (pts (xy 9 19) (xy 11 19) (xy 11 21) (xy 9 21)))
        (polygon (pts (xy 9.5 19.5) (xy 10.5 19.5) (xy 10 20.5))))
    (uuid "u-outline"))"#;

fn item() -> TextItem {
    TextItem::from_node(&parse(SRC).unwrap()).unwrap()
}

fn corners(r: Rect) -> [Point; 4] {
    [Point::new(r.min.x, r.min.y), Point::new(r.max.x, r.min.y), Point::new(r.max.x, r.max.y), Point::new(r.min.x, r.max.y)]
}

// req: REQ_LIB_049
#[test]
fn render_cache_outline_is_read_and_placed_with_the_text() {
    let t = item();
    let l = t.layout(Point::ZERO, 0.0);
    // The file's polygons, as they are.
    assert_eq!(l.outline.len(), 2);
    assert_eq!(l.outline[0], vec![Point::mm(9.0, 19.0), Point::mm(11.0, 19.0), Point::mm(11.0, 21.0), Point::mm(9.0, 21.0)]);
    // The bounding box of the text is the bounding box of its outline.
    let mut r = Rect::EMPTY;
    for p in l.outline.iter().flatten() {
        r.add_point(*p);
    }
    assert_eq!(l.bbox, corners(r));
    // Moving the text moves the outline with it.
    let mut moved = t.clone();
    moved.at = Point::mm(30.0, 40.0);
    let m = moved.layout(Point::ZERO, 0.0);
    assert_eq!(m.outline[0][0], Point::mm(29.0, 39.0));
    assert_eq!(m.outline[0][2], Point::mm(31.0, 41.0));
    // Changing the text's shape drops the stale outline; the strokes are still drawn.
    let mut edited = t.clone();
    edited.text = "ABC".into();
    let e = edited.layout(Point::ZERO, 0.0);
    assert!(e.outline.is_empty());
    assert!(!e.strokes.is_empty());
}

// req: REQ_BRD_230
#[test]
fn render_cache_outline_survives_a_reread_of_the_same_text() {
    let t = item();
    let again = TextItem::from_node(&parse(SRC).unwrap()).unwrap();
    assert_eq!(t.layout(Point::ZERO, 0.0).outline, again.layout(Point::ZERO, 0.0).outline);
    // A text without a render cache has no outline.
    let plain = TextItem { text: "AB".into(), ..TextItem::default() };
    assert!(plain.layout(Point::ZERO, 0.0).outline.is_empty());
}
