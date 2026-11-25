//! T1.120: leaders with callout text, and ordinate dimensions measured from a datum.

use ticad_model::annot::{dimension, leader, Anchor, DimKind, Dimension, Leader, TextItem};
use ticad_model::board::Board;
use ticad_model::read;
use ticad_model::units::Point;
use ticad_sexpr::{parse, to_compact};

/// Same board as the linear dimension tests: footprint U1 at (10, 20) mm, pads 1 (0,0),
/// 2 (5,3), 3 (10,0), 4 (20,0) relative to it. Absolute: pad 1 (10,20), pad 2 (15,23),
/// pad 3 (20,20), pad 4 (30,20).
const BOARD: &str = r#"(kicad_pcb (version 20240108) (generator "pcbnew")
  (general (thickness 1.6))
  (layers (0 "F.Cu" signal) (2 "B.Cu" signal) (1 "F.Mask" user) (3 "B.Mask" user) (5 "F.SilkS" user) (7 "B.SilkS" user) (17 "Dwgs.User" user) (25 "Edge.Cuts" user) (35 "F.Fab" user))
  (setup (pad_to_mask_clearance 0))
  (net 0 "")
  (footprint "Lib:X" (layer "F.Cu") (uuid "fp-1") (at 10 20)
    (property "Reference" "U1" (at 0 0) (layer "F.SilkS") (uuid "fp-1-ref"))
    (property "Value" "X" (at 0 0) (layer "F.Fab") (uuid "fp-1-val"))
    (pad "1" smd rect (at 0 0) (size 1 1) (layers "F.Cu" "F.Mask") (uuid "pad-1"))
    (pad "2" smd rect (at 5 3) (size 1 1) (layers "F.Cu" "F.Mask") (uuid "pad-2"))
    (pad "3" smd rect (at 10 0) (size 1 1) (layers "F.Cu" "F.Mask") (uuid "pad-3"))
    (pad "4" smd rect (at 20 0) (size 1 1) (layers "F.Cu" "F.Mask") (uuid "pad-4"))
  )
)"#;

fn board() -> Board {
    read::from_sexpr(&parse(BOARD).unwrap()).unwrap()
}

fn pad(uuid: &str) -> Anchor {
    Anchor::Pad { uuid: uuid.to_owned() }
}

fn pt(x_mm: i64, y_mm: i64) -> Point {
    Point::new(x_mm * 1_000_000, y_mm * 1_000_000)
}

fn move_pad(b: &mut Board, uuid: &str, d: Point) {
    let p = b.footprints.iter_mut().flat_map(|f| f.pads.iter_mut()).find(|p| p.uuid == uuid).unwrap();
    p.pos = Point::new(p.pos.x + d.x, p.pos.y + d.y);
}

fn callout(text: &str, at: Point) -> TextItem {
    TextItem { uuid: "callout-1".into(), text: text.into(), at, ..Default::default() }
}

fn add_dim(b: &mut Board, uuid: &str, kind: DimKind, a: Anchor, c: Anchor, height: i64) {
    let mut d = Dimension::new(uuid, kind, a, c, height);
    d.refresh(b);
    b.dimensions.push(d);
}

fn dim<'a>(b: &'a Board, uuid: &str) -> &'a Dimension {
    b.dimensions.iter().find(|d| d.uuid == uuid).unwrap()
}

fn value(b: &Board, uuid: &str) -> i64 {
    dim(b, uuid).measure(b).unwrap()
}

// req: REQ_OUT_111
#[test]
fn req_out_111_leader_points_to_board_object_and_follows_it() {
    let mut b = board();
    let mut l = Leader::new("l-1", pad("pad-2"), callout("Pin 2", pt(30, 30)), &b);
    let before = l.layout(&b);
    assert!(before.anchored);
    // The arrow ends at the pad centre (15, 23) mm.
    assert!(before.lines.iter().any(|(_, e)| *e == pt(15, 23)));

    // Moving the pad moves the arrow tip with it; the callout stays where it was.
    move_pad(&mut b, "pad-2", pt(1, 0));
    let after = l.layout(&b);
    assert!(after.anchored);
    assert!(after.lines.iter().any(|(_, e)| *e == pt(16, 23)));
    assert!(!after.lines.iter().any(|(_, e)| *e == pt(15, 23)));
    assert_eq!(after.text, before.text);
    l.refresh(&b);

    // A deleted target leaves the leader unanchored, drawn at its last known tip.
    for fp in b.footprints.iter_mut() {
        fp.pads.retain(|p| p.uuid != "pad-2");
    }
    let gone = l.layout(&b);
    assert!(!gone.anchored);
    assert!(gone.lines.iter().any(|(_, e)| *e == pt(16, 23)));
}

// req: REQ_BRD_226
#[test]
fn req_brd_226_leader_with_callout_text() {
    let mut b = board();
    b.vars.title = "Sensor".into();
    // Callout with a variable and a frame: the text uses the common text layout.
    let mut c = callout("Pin 2 of ${TITLE}", pt(30, 30));
    c.frame = Some((4_000_000, 2_000_000));
    let l = Leader::new("l-1", pad("pad-2"), c.clone(), &b);
    assert_eq!(l.callout_text(&b), "Pin 2 of Sensor");

    let out = l.layout(&b);
    let expected = TextItem { text: "Pin 2 of Sensor".into(), ..c.clone() }.layout(Point::ZERO, 0.0);
    assert_eq!(out.text, expected);
    assert_eq!(out.text.frame.len(), 4);

    // The callout follows a changed title variable.
    b.vars.title = "Power".into();
    let moved = l.layout(&b);
    assert_eq!(moved.text, TextItem { text: "Pin 2 of Power".into(), ..c.clone() }.layout(Point::ZERO, 0.0));
    assert_ne!(out.text.strokes, moved.text.strokes);

    // Save and reload: the leader node, its callout with the frame, and its target come back.
    b.leaders.push(l.clone());
    let mut saved = parse(BOARD).unwrap();
    saved.as_list_mut().unwrap().push(l.to_node());
    leader::write(&b, &mut saved).unwrap();
    let back = read::from_sexpr(&parse(&to_compact(&saved)).unwrap()).unwrap();
    assert_eq!(back.leaders.len(), 1);
    let r = back.leaders.iter().next().unwrap();
    assert_eq!(r.uuid, "l-1");
    assert_eq!(r.target, Some(pad("pad-2")));
    assert_eq!(r.callout, l.callout);
    assert_eq!(r.last, l.last);
    assert_eq!(r.callout.text, "Pin 2 of ${TITLE}");
    assert_eq!(r.callout.frame, Some((4_000_000, 2_000_000)));
}

// req: REQ_OUT_114
#[test]
fn req_out_114_ordinate_on_negative_side_of_datum() {
    let mut b = board();
    // Datum pad 4 (30, 20) mm; pad 1 (10, 20) mm lies 20 mm on the negative side of it.
    add_dim(&mut b, "ox-neg", DimKind::OrdinateX, pad("pad-4"), pad("pad-1"), 1_000_000);
    assert_eq!(value(&b, "ox-neg"), -20_000_000);
    assert_eq!(dim(&b, "ox-neg").layout(&b).texts[0].1, "-20");
}

// req: REQ_OUT_114
#[test]
fn req_out_114_ordinate_dimensions_from_datum() {
    let mut b = board();
    // Three ordinates sharing datum pad 1 (10, 20) mm.
    add_dim(&mut b, "ox-2", DimKind::OrdinateX, pad("pad-1"), pad("pad-2"), 1_000_000);
    add_dim(&mut b, "oy-2", DimKind::OrdinateY, pad("pad-1"), pad("pad-2"), 1_000_000);
    add_dim(&mut b, "ox-4", DimKind::OrdinateX, pad("pad-1"), pad("pad-4"), 1_000_000);
    assert_eq!(value(&b, "ox-2"), 5_000_000);
    assert_eq!(value(&b, "oy-2"), 3_000_000);
    assert_eq!(value(&b, "ox-4"), 20_000_000);
    assert_eq!(dim(&b, "ox-4").layout(&b).texts[0].1, "20");

    // Moving the datum by (1, 2) mm updates every value.
    move_pad(&mut b, "pad-1", pt(1, 2));
    assert_eq!(value(&b, "ox-2"), 4_000_000);
    assert_eq!(value(&b, "oy-2"), 1_000_000);
    assert_eq!(value(&b, "ox-4"), 19_000_000);
    assert_eq!(dim(&b, "ox-4").layout(&b).texts[0].1, "19");

    // Moving a feature moves only its own ordinate.
    move_pad(&mut b, "pad-2", pt(0, 1));
    assert_eq!(value(&b, "oy-2"), 2_000_000);
    assert_eq!(value(&b, "ox-4"), 19_000_000);
}

// req: REQ_OUT_114
#[test]
fn req_out_114_ordinate_kind_survives_save_and_reload() {
    let mut b = board();
    add_dim(&mut b, "ox-2", DimKind::OrdinateX, pad("pad-1"), pad("pad-2"), 1_000_000);
    add_dim(&mut b, "oy-2", DimKind::OrdinateY, pad("pad-1"), pad("pad-2"), 1_000_000);

    let mut root = parse(BOARD).unwrap();
    for d in b.dimensions.iter() {
        root.as_list_mut().unwrap().push(d.to_node());
    }
    dimension::write(&b, &mut root).unwrap();
    let back = read::from_sexpr(&parse(&to_compact(&root)).unwrap()).unwrap();
    assert_eq!(dim(&back, "ox-2").kind, DimKind::OrdinateX);
    assert_eq!(dim(&back, "oy-2").kind, DimKind::OrdinateY);
    assert_eq!(dim(&back, "ox-2"), dim(&b, "ox-2"));
    assert_eq!(dim(&back, "oy-2"), dim(&b, "oy-2"));
    assert_eq!(value(&back, "oy-2"), 3_000_000);
}

// req: REQ_BRD_226
#[test]
fn req_brd_226_kicad_format_leader_node_loads_callout_and_frame() {
    let n = parse(
        r#"(dimension (type leader) (layer "Cmts.User") (uuid "bd89")
  (pts (xy 152.9 67.3) (xy 156.2 63.9))
  (format (prefix "") (suffix "") (units 0) (units_format 0) (precision 4) (override_value "0.3mm Thickness"))
  (style (thickness 0.1) (arrow_length 1.27) (text_position_mode 0) (text_frame 1) (extension_offset 0.5))
  (gr_text "0.3mm Thickness" (at 168.99 63.96 0) (layer "Cmts.User") (uuid "bd89")
    (effects (font (size 1 1) (thickness 0.15)))))"#,
    )
    .unwrap();
    let l = Leader::from_node(&n).unwrap();
    assert_eq!(l.callout.text, "0.3mm Thickness");
    assert_eq!(l.callout.at, Point::new(168_990_000, 63_960_000));
    assert!(l.callout.frame.is_some());
    assert_eq!(l.last, Point::new(152_900_000, 67_300_000));

    // Without gr_text the override value is the text; text_frame 0 means no frame.
    let n2 = parse(
        r#"(dimension (type leader) (layer "Cmts.User") (uuid "x")
  (pts (xy 1 2) (xy 3 4)) (format (override_value "abc")) (style (text_frame 0)))"#,
    )
    .unwrap();
    let l2 = Leader::from_node(&n2).unwrap();
    assert_eq!(l2.callout.text, "abc");
    assert_eq!(l2.callout.frame, None);

    // The written node uses only KiCad's children.
    let out = l.to_node();
    for c in out.args() {
        let h = c.head().unwrap_or("");
        assert!(["type", "layer", "uuid", "pts", "format", "style", "gr_text"].contains(&h), "unexpected {h}");
    }
    assert_eq!(Leader::from_node(&out).unwrap().callout.text, "0.3mm Thickness");
}
