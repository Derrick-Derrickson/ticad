//! T1.093: a dimension keeps the position it was last drawn at when its anchor is deleted, and
//! saving an anchored dimension keeps the loaded node's other children.

use ticad_core::ops::{ItemRef, Op};
use ticad_core::save;
use ticad_model::annot::{dimension, Anchor, DimKind, DimStyle, Dimension};
use ticad_model::item::ItemKind;
use ticad_model::numeric::LengthUnit;
use ticad_model::read;
use ticad_model::units::Point;
use ticad_sexpr::{parse, to_compact, Sexpr};

/// Footprint U1 at (10, 20) mm; pad 1 (10, 20), pad 3 (20, 20) absolute. The dimension node
/// carries a text, a format and a style, which the save must keep.
const BOARD: &str = r#"(kicad_pcb (version 20240108) (generator "pcbnew")
  (general (thickness 1.6))
  (layers (0 "F.Cu" signal) (2 "B.Cu" signal) (1 "F.Mask" user) (3 "B.Mask" user) (5 "F.SilkS" user) (7 "B.SilkS" user) (17 "Dwgs.User" user) (25 "Edge.Cuts" user) (35 "F.Fab" user))
  (setup (pad_to_mask_clearance 0))
  (net 0 "")
  (footprint "Lib:X" (layer "F.Cu") (uuid "fp-1") (at 10 20)
    (property "Reference" "U1" (at 0 0) (layer "F.SilkS") (uuid "fp-1-ref"))
    (property "Value" "X" (at 0 0) (layer "F.Fab") (uuid "fp-1-val"))
    (pad "1" smd rect (at 0 0) (size 1 1) (layers "F.Cu" "F.Mask") (uuid "pad-1"))
    (pad "3" smd rect (at 10 0) (size 1 1) (layers "F.Cu" "F.Mask") (uuid "pad-3"))
  )
  (dimension (type orthogonal) (layer "Dwgs.User") (uuid "d-h") (pts (xy 10 20) (xy 20 20)) (height 1) (orientation 0)
    (gr_text "10 mm" (at 15 18.5 0) (layer "Dwgs.User") (uuid "d-h-text") (effects (font (size 1 1) (thickness 0.15))))
    (format (prefix "") (suffix " mm") (units 3) (units_format 1) (precision 2))
    (style (thickness 0.1) (arrow_length 1.27) (text_position_mode 0) (extension_height 0.58) (extension_offset 0.5) (keep_text_aligned yes))
    (locked no)
  )
)"#;

/// BOARD without its dimension node: the tests add the dimension themselves.
fn plain() -> String {
    let head = BOARD.split("  (dimension").next().unwrap();
    format!("{head})")
}

fn pt(x_mm: i64, y_mm: i64) -> Point {
    Point::new(x_mm * 1_000_000, y_mm * 1_000_000)
}

/// Adds a horizontal dimension from pad 1 to pad 3, refreshed as the session does on commit.
fn with_dim(text: &str) -> ticad_model::Board {
    let mut b = read::from_sexpr(&parse(text).unwrap()).unwrap();
    let mut d = Dimension::new("d-h", DimKind::Horizontal, Anchor::Pad { uuid: "pad-1".into() }, Anchor::Pad { uuid: "pad-3".into() }, 1_000_000);
    d.refresh(&b);
    b.dimensions.push(d);
    b
}

// req: REQ_OUT_101
#[test]
fn req_out_101_deleted_anchor_keeps_position_it_was_moved_to() {
    let mut b = with_dim(&plain());
    let fp = "U1".to_owned();
    ticad_core::ops::apply(&mut b, Op::PlaceFootprint { reference: fp, pos: pt(11, 22), angle: 0.0 }).unwrap();
    let moved = b.dimensions[0].layout(&b);
    assert!(moved.anchored);

    // Delete pad 3 after the move: the dimension is drawn where it was last, the moved position.
    ticad_core::ops::apply(&mut b, Op::Remove(ItemRef::new(ItemKind::Pad, "pad-3"))).unwrap();
    let d = &b.dimensions[0];
    assert_eq!(d.measure(&b), None);
    assert_eq!(d.last, [pt(11, 22), pt(21, 22)]);
    let gone = d.layout(&b);
    assert!(!gone.anchored);
    assert_eq!(gone.lines, moved.lines);
    assert_eq!(gone.texts, moved.texts);
}

// req: REQ_OUT_101
#[test]
fn req_out_101_saved_anchored_dimension_keeps_its_other_children() {
    // Anchors go in as extension properties, as a saved board carries them.
    let seeded = with_dim(&plain());
    let mut root = parse(BOARD).unwrap();
    dimension::write(&seeded, &mut root).unwrap();
    let anchored_text = to_compact(&root);
    let orig_board = read::from_sexpr(&parse(&anchored_text).unwrap()).unwrap();
    assert!(orig_board.dimensions[0].a.is_some());

    let mut b = orig_board.clone();
    ticad_core::ops::apply(&mut b, Op::PlaceFootprint { reference: "U1".into(), pos: pt(11, 22), angle: 0.0 }).unwrap();

    let tree = save::update_tree(&parse(&anchored_text).unwrap(), &orig_board, &b);
    let node = tree.children("dimension").find(|d| d.child_str("uuid") == Some("d-h")).expect("dimension node");
    let orig_node = parse(BOARD).unwrap();
    let orig_node = orig_node.children("dimension").next().unwrap().clone();

    // The anchored pads moved by (1, 2) mm: the pts follow, the height stays.
    let xy: Vec<(f64, f64)> = node
        .child("pts")
        .unwrap()
        .children("xy")
        .map(|p| (p.arg(0).and_then(Sexpr::as_f64).unwrap(), p.arg(1).and_then(Sexpr::as_f64).unwrap()))
        .collect();
    assert_eq!(xy, vec![(11.0, 22.0), (21.0, 22.0)]);
    assert_eq!(node.child("height").and_then(|h| h.arg(0)).and_then(Sexpr::as_f64), Some(1.0));

    // Reloading the saved tree gives the dimension once, with its anchors and the new end points.
    let back = read::from_sexpr(&parse(&to_compact(&tree)).unwrap()).unwrap();
    assert_eq!(back.dimensions.len(), 1);
    assert_eq!(back.dimensions[0].a, Some(Anchor::Pad { uuid: "pad-1".into() }));
    assert_eq!(back.dimensions[0].last, [pt(11, 22), pt(21, 22)]);

    // Every other child of the loaded node is still there, unchanged.
    for name in ["gr_text", "format", "style", "locked", "type", "layer", "uuid", "orientation"] {
        assert_eq!(node.child(name), orig_node.child(name), "{name}");
    }
}

// req: REQ_OUT_103
#[test]
fn req_out_103_saved_node_takes_the_ticad_style_over_stale_kicad_fields() {
    // The node says millimetres with a suffix and two decimals. The style is changed in ticad to
    // inches with three decimals and no suffix; the save writes it into the node's format block,
    // so KiCad shows what ticad shows.
    let orig = read::from_sexpr(&parse(BOARD).unwrap()).unwrap();
    let mut b = orig.clone();
    b.dimensions[0].style = DimStyle { unit: LengthUnit::In, precision: Some(3), suffix: String::new(), ..DimStyle::default() };

    let tree = save::update_tree(&parse(BOARD).unwrap(), &orig, &b);
    let node = tree.children("dimension").find(|d| d.child_str("uuid") == Some("d-h")).expect("dimension node");
    let format = node.child("format").expect("format block");
    assert_eq!(format.child_f64("units"), Some(0.0));
    assert_eq!(format.child_f64("precision"), Some(3.0));
    assert_eq!(format.child_str("suffix"), Some(""));
    // KiCad's own child of the block stays.
    assert_eq!(format.child_f64("units_format"), Some(1.0));
    // And the saved board reads the style back.
    let back = read::from_sexpr(&parse(&to_compact(&tree)).unwrap()).unwrap();
    assert_eq!(back.dimensions[0].style, b.dimensions[0].style);
}
