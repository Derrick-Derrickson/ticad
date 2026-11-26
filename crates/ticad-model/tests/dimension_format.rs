//! T1.118: dimension units, precision, affixes, tolerances, dual units and text and arrow styles.

use ticad_model::annot::{dimension, Anchor, ArrowKind, Cell, DimKind, DimStyle, Dimension, Table, TextOrientation, Tolerance};
use ticad_model::board::Board;
use ticad_model::ext::Value;
use ticad_model::numeric::LengthUnit;
use ticad_model::read;
use ticad_sexpr::parse;

/// Footprint U1 at (10, 20) mm with pad 1 at (0, 0) and pad 3 at (10, 0) relative to it: the
/// pads are 10 mm apart.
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
)"#;

fn board() -> Board {
    read::from_sexpr(&parse(BOARD).unwrap()).unwrap()
}

fn pad(uuid: &str) -> Anchor {
    Anchor::Pad { uuid: uuid.to_owned() }
}

/// An aligned dimension from pad 1 to pad 3 (10 mm) with the given style.
fn dim_with(b: &Board, uuid: &str, style: DimStyle) -> Dimension {
    let mut d = Dimension::new_in(b, uuid, DimKind::Aligned, pad("pad-1"), pad("pad-3"), 0);
    d.style = style;
    d.refresh(b);
    d
}

fn text_of(b: &Board, d: &Dimension) -> String {
    d.layout(b).texts[0].1.clone()
}

// req: REQ_OUT_103
#[test]
fn req_out_103_dimension_units_precision_prefix_suffix() {
    let b = board();
    let mut style = DimStyle { precision: Some(2), prefix: "R".into(), suffix: " typ".into(), ..DimStyle::default() };
    assert_eq!(text_of(&b, &dim_with(&b, "d", style.clone())), "R10.00 typ");
    style.prefix = String::new();
    style.suffix = String::new();
    style.unit = LengthUnit::Mil;
    style.precision = Some(1);
    assert_eq!(text_of(&b, &dim_with(&b, "d", style.clone())), "393.7");
    style.unit = LengthUnit::In;
    style.precision = Some(3);
    assert_eq!(text_of(&b, &dim_with(&b, "d", style.clone())), "0.394");
    // The default (no precision set) keeps the plain millimetre text.
    assert_eq!(text_of(&b, &dim_with(&b, "d", DimStyle::default())), "10");
}

// req: REQ_OUT_104
#[test]
fn req_out_104_symmetric_and_asymmetric_tolerances() {
    let mut b = board();
    let sym_style = DimStyle { precision: Some(2), tolerance: Tolerance::Symmetric(50_000), ..DimStyle::default() };
    let asym_style = DimStyle {
        precision: Some(2),
        tolerance: Tolerance::Asymmetric { plus: 100_000, minus: 0 },
        ..DimStyle::default()
    };
    let sym = dim_with(&b, "sym", sym_style.clone());
    let asym = dim_with(&b, "asym", asym_style.clone());
    assert_eq!(text_of(&b, &sym), "10.00 ±0.05");
    assert_eq!(text_of(&b, &asym), "10.00 +0.10/-0.00");
    // The tolerance is part of the displayed text only: the measured value is unchanged.
    assert_eq!(sym.layout(&b).texts.len(), 1);

    // Both survive a save and reload, and the reloaded dimensions show the same text.
    let mut root = parse(BOARD).unwrap();
    b.dimensions.push(sym.clone());
    b.dimensions.push(asym.clone());
    dimension::write(&b, &mut root).unwrap();
    root.as_list_mut().unwrap().push(sym.to_node());
    root.as_list_mut().unwrap().push(asym.to_node());
    let back = read::from_sexpr(&root).unwrap();
    for (uuid, style) in [("sym", &sym_style), ("asym", &asym_style)] {
        let d = back.dimensions.iter().find(|d| d.uuid == uuid).unwrap_or_else(|| panic!("{uuid} not reloaded"));
        assert_eq!(d.style, *style, "{uuid} style lost on reload");
        let expected = if uuid == "sym" { "10.00 ±0.05" } else { "10.00 +0.10/-0.00" };
        assert_eq!(text_of(&back, d), expected, "{uuid} text after reload");
    }
}

// req: REQ_OUT_105
#[test]
fn req_out_105_dimension_and_table_in_two_units() {
    let b = board();
    let style = DimStyle { precision: Some(2), second_unit: Some(LengthUnit::In), ..DimStyle::default() };
    // The second unit has its own precision (3 decimals for inches), not the primary's 2.
    assert_eq!(text_of(&b, &dim_with(&b, "d", style.clone())), "10.00 [0.394in]");
    // A table length cell holds the same text as a dimension (plain text, no affixes). The table
    // layout that draws cells is the generated-table task's; here the cell content is checked.
    let mut t = Table { column_widths: vec![2_000_000, 2_000_000], row_heights: vec![1_000_000], ..Default::default() };
    t.cells = vec![Cell::new("length"), Cell::new(style.length_text(10_000_000))];
    assert_eq!(t.cell(0, 1).unwrap().text, "10.00 [0.394in]");
    assert_eq!(t.cell(0, 0).unwrap().text, "length");
}

// req: REQ_OUT_106
#[test]
fn req_out_106_default_text_and_arrow_styles_apply_to_new_dimensions() {
    let mut b = board();
    b.dim_defaults = DimStyle {
        arrow: ArrowKind::Tick,
        arrow_size: 500_000,
        text_size: 2_000_000,
        precision: Some(1),
        ..DimStyle::default()
    };
    let mut d1 = Dimension::new_in(&b, "d1", DimKind::Aligned, pad("pad-1"), pad("pad-3"), 0);
    d1.refresh(&b);
    assert_eq!(d1.style, b.dim_defaults);
    // A dimension with a tick arrow at each end: the dimension line and two ticks.
    assert_eq!(d1.layout(&b).lines.len(), 3);
    assert_eq!(d1.layout(&b).text_size, 2_000_000);

    // Changing the defaults does not alter the existing dimension.
    b.dim_defaults.precision = Some(3);
    b.dim_defaults.arrow = ArrowKind::Closed;
    assert_eq!(text_of(&b, &d1), "10.0");
    assert_eq!(d1.layout(&b).lines.len(), 3);
    // A new dimension takes the new defaults: the line and two arrowheads of two wings each.
    let d2 = Dimension::new_in(&b, "d2", DimKind::Aligned, pad("pad-1"), pad("pad-3"), 0);
    assert_eq!(text_of(&b, &d2), "10.000");
    assert_eq!(d2.layout(&b).lines.len(), 5);

    // The style and the defaults survive a save and reload.
    let mut root = parse(BOARD).unwrap();
    b.dimensions.push(d1.clone());
    dimension::write(&b, &mut root).unwrap();
    root.as_list_mut().unwrap().push(d1.to_node());
    let back = read::from_sexpr(&root).unwrap();
    assert_eq!(back.dim_defaults, b.dim_defaults);
    let read_back = back.dimensions.iter().find(|d| d.uuid == "d1").unwrap();
    assert_eq!(read_back.style, d1.style);
}

// KiCad's own fields
// req: REQ_OUT_103
#[test]
fn kicad_format_and_style_blocks_follow_the_style() {
    let b = board();
    let style = DimStyle {
        unit: LengthUnit::In,
        precision: Some(3),
        prefix: "R".into(),
        suffix: " typ".into(),
        arrow_size: 2_000_000,
        ext_offset: 500_000,
        text_orientation: TextOrientation::Horizontal,
        ..DimStyle::default()
    };
    let node = dim_with(&b, "d", style.clone()).to_node();
    // The node carries the style in KiCad's blocks, so KiCad shows it.
    let f = node.child("format").unwrap();
    assert_eq!(f.child_str("prefix"), Some("R"));
    assert_eq!(f.child_str("suffix"), Some(" typ"));
    assert_eq!(f.child_f64("units"), Some(0.0));
    assert_eq!(f.child_f64("precision"), Some(3.0));
    let s = node.child("style").unwrap();
    assert_eq!(s.child_f64("arrow_length"), Some(2.0));
    assert_eq!(s.child_f64("extension_offset"), Some(0.5));
    assert_eq!(s.child_str("keep_text_aligned"), Some("no"));
    // A node read back without an extension property takes the style from those blocks.
    let back = Dimension::from_node(&node).unwrap();
    assert_eq!(back.style.unit, LengthUnit::In);
    assert_eq!(back.style.precision, Some(3));
    assert_eq!(back.style.prefix, "R");
    assert_eq!(back.style.suffix, " typ");
    assert_eq!(back.style.arrow_size, 2_000_000);
    assert_eq!(back.style.ext_offset, 500_000);
    assert_eq!(back.style.text_orientation, TextOrientation::Horizontal);
}

// A loaded precision is clamped, not truncated
// req: REQ_OUT_103
#[test]
fn style_value_precision_is_clamped_to_nine() {
    let Value::Map(mut m) = DimStyle::default().to_value() else { panic!("style is a map") };
    m.insert("precision".to_owned(), Value::Int(12));
    let st = DimStyle::from_value(&Value::Map(m)).unwrap();
    assert_eq!(st.precision, Some(9));
}
