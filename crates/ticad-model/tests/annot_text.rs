//! T1.043: text and text boxes with style options, on any layer.

use ticad_model::annot::{HAlign, TextItem, TextStyle, VAlign};
use ticad_model::layer::LayerId;
use ticad_model::reflect::{Reflect, Value};
use ticad_model::units::Point;
use ticad_sexpr::{parse, to_compact};

fn text(s: &str) -> TextItem {
    TextItem {
        uuid: "t1".into(),
        text: s.into(),
        at: Point::mm(10.0, 20.0),
        angle: 0.0,
        layer: LayerId::F_SILKS,
        size: (1_000_000, 1_000_000),
        thickness: 150_000,
        h: HAlign::Left,
        v: VAlign::Top,
        style: TextStyle::default(),
        frame: None,
    }
}

/// Extent of a layout's points: (min x, min y, max x, max y).
fn extent(pts: &[Point]) -> (i64, i64, i64, i64) {
    let xs = pts.iter().map(|p| p.x);
    let ys = pts.iter().map(|p| p.y);
    (xs.clone().min().unwrap(), ys.clone().min().unwrap(), xs.max().unwrap(), ys.max().unwrap())
}

fn all_points(strokes: &[Vec<Point>]) -> Vec<Point> {
    strokes.iter().flatten().copied().collect()
}

fn reparse(t: &TextItem) -> TextItem {
    let src = to_compact(&t.to_node());
    TextItem::from_node(&parse(&src).unwrap()).unwrap()
}

// req: REQ_LIB_049
#[test]
fn req_lib_049_text_style_options() {
    let plain = text("HI");
    let base = plain.layout(Point::ZERO, 0.0);
    assert!(!base.strokes.is_empty());
    assert!(!base.knockout);
    let base_ext = extent(&all_points(&base.strokes));

    // Bold: the pen gets wider (size / 5 when that exceeds the stored thickness), the layout's
    // pen reports it, and the bounding box grows by the extra half pen on each side.
    let bold = TextItem { style: TextStyle { bold: true, ..plain.style }, ..plain.clone() }.layout(Point::ZERO, 0.0);
    assert_eq!(bold.pen, 200_000);
    assert!(bold.pen > base.pen);
    assert_eq!(bold.strokes.len(), base.strokes.len());
    let bold_bb = bold.bbox;
    let base_w = base.bbox[1].x - base.bbox[0].x;
    assert!(bold_bb[1].x - bold_bb[0].x > base_w);

    // Italic: points shear to the right with height, so the extent widens.
    let italic = TextItem { style: TextStyle { italic: true, ..plain.style }, ..plain.clone() }.layout(Point::ZERO, 0.0);
    assert_ne!(italic.strokes, base.strokes);
    let it_ext = extent(&all_points(&italic.strokes));
    assert!(it_ext.2 - it_ext.0 > base_ext.2 - base_ext.0);
    assert_eq!(italic.strokes.len(), base.strokes.len());

    // Mirrored: the text is laid out on the other side of its anchor.
    let origin = TextItem { at: Point::ZERO, ..plain.clone() };
    let plain_0 = extent(&all_points(&origin.layout(Point::ZERO, 0.0).strokes));
    let mirrored = TextItem { style: TextStyle { mirrored: true, ..origin.style }, ..origin.clone() }.layout(Point::ZERO, 0.0);
    let m_ext = extent(&all_points(&mirrored.strokes));
    assert!(plain_0.0 > 0, "left-justified text starts right of its anchor");
    assert!(m_ext.2 < 0, "mirrored text ends left of its anchor");

    // Knockout is reported for the caller; the strokes are unchanged.
    let ko = TextItem { style: TextStyle { knockout: true, ..plain.style }, ..plain.clone() }.layout(Point::ZERO, 0.0);
    assert!(ko.knockout);
    assert_eq!(ko.strokes, base.strokes);

    // Keep-upright: a footprint turned by 180 degrees keeps its text upright, while the stored
    // angle stays 0 and the same text without the option is turned.
    let at_origin = TextItem { at: Point::ZERO, ..plain.clone() };
    let upright = TextItem { style: TextStyle { keep_upright: true, ..at_origin.style }, ..at_origin.clone() };
    let turned = at_origin.layout(Point::ZERO, 180.0);
    let kept = upright.layout(Point::ZERO, 180.0);
    assert_eq!(kept.strokes, at_origin.layout(Point::ZERO, 0.0).strokes);
    assert_ne!(turned.strokes, kept.strokes);
    assert_eq!(upright.angle, 0.0);

    // Every option round-trips through the board file form.
    let all = TextItem {
        style: TextStyle { bold: true, italic: true, mirrored: true, knockout: true, keep_upright: true },
        h: HAlign::Right,
        v: VAlign::Bottom,
        angle: 90.0,
        ..plain.clone()
    };
    assert_eq!(reparse(&all), all);
    assert_eq!(reparse(&plain), plain);
}

// req: REQ_BRD_230
#[test]
fn req_brd_230_text_and_text_boxes_on_documentation_layers() {
    // A plain text on a user documentation layer and a text box on a mechanical layer.
    let note = TextItem { layer: LayerId::DWGS_USER, ..text("ASSEMBLY NOTE") };
    let boxed = TextItem {
        uuid: "box1".into(),
        layer: LayerId::CMTS_USER,
        h: HAlign::Center,
        v: VAlign::Center,
        frame: Some((20_000_000, 8_000_000)),
        ..text("SEE DRAWING")
    };

    // Save and reload through the file form: both items come back unchanged.
    let note_back = reparse(&note);
    let box_back = reparse(&boxed);
    assert_eq!(note_back, note);
    assert_eq!(box_back, boxed);
    assert_eq!(note_back.layer, LayerId::DWGS_USER);
    assert_eq!(box_back.layer, LayerId::CMTS_USER);

    // Render: the reloaded text lays out to strokes; the box adds its four frame edges.
    let note_out = note_back.layout(Point::ZERO, 0.0);
    assert!(!note_out.strokes.is_empty());
    assert!(note_out.frame.is_empty());
    let box_out = box_back.layout(Point::ZERO, 0.0);
    assert!(!box_out.strokes.is_empty());
    assert_eq!(box_out.frame.len(), 4);

    // The text sits inside the box: centred in it, so its extent is within the frame.
    let (fx0, fy0, fx1, fy1) = extent(&box_out.frame.iter().flat_map(|(a, b)| [*a, *b]).collect::<Vec<_>>());
    let (tx0, ty0, tx1, ty1) = extent(&all_points(&box_out.strokes));
    assert!(tx0 > fx0 && tx1 < fx1 && ty0 > fy0 && ty1 < fy1);
}

#[test]
fn text_item_reflect_round_trips() {
    let item = TextItem { style: TextStyle { bold: true, ..TextStyle::default() }, frame: Some((5_000_000, 2_000_000)), ..text("R") };
    let mut copy = TextItem::default();
    for p in TextItem::properties() {
        let v = item.get(p.name).unwrap();
        match p.set {
            Some(_) => copy.set(p.name, v).unwrap(),
            None => assert_eq!(copy.set(p.name, v), Err(ticad_model::reflect::ValueError::ReadOnly(p.name))),
        }
    }
    assert_eq!(copy.get("Text").unwrap(), Value::Str("R".into()));
    assert_eq!(copy.get("Bold").unwrap(), Value::Bool(true));
    assert_eq!(copy.get("Box_Size").unwrap(), Value::Size(5_000_000, 2_000_000));
    assert_eq!(copy.text, "R");
    assert!(copy.style.bold);
    assert_eq!(copy.frame, Some((5_000_000, 2_000_000)));
}
