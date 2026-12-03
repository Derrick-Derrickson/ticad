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
        font: None,
        outline: None,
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

/// Board file form: write a node, parse it back.
fn reparse(t: &TextItem) -> TextItem {
    let src = to_compact(&t.to_node());
    TextItem::from_node(&parse(&src).unwrap()).unwrap()
}

/// Footprint file form: write a footprint text node, parse it back.
fn reparse_fp(t: &TextItem) -> TextItem {
    let src = to_compact(&t.to_fp_node());
    TextItem::from_fp_node(&parse(&src).unwrap()).unwrap()
}

/// Asserts two point lists agree to within `tol` nm, point by point.
fn assert_points_near(a: &[Vec<Point>], b: &[Vec<Point>], tol: i64) {
    assert_eq!(a.len(), b.len());
    for (sa, sb) in a.iter().zip(b) {
        assert_eq!(sa.len(), sb.len());
        for (pa, pb) in sa.iter().zip(sb) {
            assert!((pa.x - pb.x).abs() <= tol && (pa.y - pb.y).abs() <= tol, "{pa:?} vs {pb:?}");
        }
    }
}

// req: REQ_LIB_049
#[test]
fn req_lib_049_text_style_options() {
    let plain = text("HI");
    let base = plain.layout(Point::ZERO, 0.0);
    assert!(!base.strokes.is_empty());
    assert!(!base.knockout);
    let base_ext = extent(&all_points(&base.strokes));

    // Bold with no explicit thickness uses width / 5, while an explicit thickness is honoured
    // (subject to the min(h, w) / 4 cap); the bounding box grows by the extra half pen on each side.
    let bold = TextItem { thickness: 0, style: TextStyle { bold: true, ..plain.style }, ..plain.clone() }.layout(Point::ZERO, 0.0);
    assert_eq!(bold.pen, 200_000);
    assert!(bold.pen > base.pen);
    assert_eq!(bold.strokes.len(), base.strokes.len());
    let base_w = base.bbox[1].x - base.bbox[0].x;
    assert!(bold.bbox[1].x - bold.bbox[0].x > base_w);
    let bold_explicit = TextItem { style: TextStyle { bold: true, ..plain.style }, ..plain.clone() }.layout(Point::ZERO, 0.0);
    assert_eq!(bold_explicit.pen, 150_000);

    // Italic: points shear to the right with height, so the extent widens.
    let italic = TextItem { style: TextStyle { italic: true, ..plain.style }, ..plain.clone() }.layout(Point::ZERO, 0.0);
    assert_ne!(italic.strokes, base.strokes);
    let it_ext = extent(&all_points(&italic.strokes));
    assert!(it_ext.2 - it_ext.0 > base_ext.2 - base_ext.0);
    assert_eq!(italic.strokes.len(), base.strokes.len());

    // Mirrored: the text is laid out on the other side of its anchor, glyphs in reverse order.
    let origin = TextItem { at: Point::ZERO, ..plain.clone() };
    let ab = TextItem { at: Point::ZERO, ..text("AB") };
    let ab_mirror = TextItem { style: TextStyle { mirrored: true, ..ab.style }, ..ab.clone() };
    let plain_0 = extent(&all_points(&origin.layout(Point::ZERO, 0.0).strokes));
    let mirrored = TextItem { style: TextStyle { mirrored: true, ..origin.style }, ..origin.clone() }.layout(Point::ZERO, 0.0);
    let m_ext = extent(&all_points(&mirrored.strokes));
    assert!(plain_0.0 > 0, "left-justified text starts right of its anchor");
    assert!(m_ext.2 < 0, "mirrored text ends left of its anchor");
    // Glyph order: the first stroke belongs to the first glyph, the last stroke to the last.
    let (ab_plain, ab_m) = (ab.layout(Point::ZERO, 0.0).strokes, ab_mirror.layout(Point::ZERO, 0.0).strokes);
    let first = |s: &[Vec<Point>]| s[0][0].x;
    let last = |s: &[Vec<Point>]| s[s.len() - 1][0].x;
    assert!(last(&ab_plain) > first(&ab_plain), "plain text reads left to right");
    assert!(last(&ab_m) < first(&ab_m), "mirrored text reads right to left");

    // Knockout is reported for the renderer; the strokes are unchanged.
    let ko = TextItem { style: TextStyle { knockout: true, ..plain.style }, ..plain.clone() }.layout(Point::ZERO, 0.0);
    assert!(ko.knockout);
    assert_eq!(ko.strokes, base.strokes);

    // Every option round-trips through the board file form.
    let all = TextItem {
        style: TextStyle { bold: true, italic: true, mirrored: true, knockout: true, keep_upright: false },
        h: HAlign::Right,
        v: VAlign::Bottom,
        angle: 90.0,
        ..plain.clone()
    };
    assert_eq!(reparse(&all), all);
    assert_eq!(reparse(&plain), plain);
}

// req: REQ_LIB_049
#[test]
fn req_lib_049_keep_upright_on_footprint_text() {
    // Footprint text at (10, 20) mm in a footprint at (100, 50) mm turned 180 degrees: the anchor
    // maps to (90, 30) and the text is turned back so it reads upright (the same strokes as an
    // unrotated text at that anchor).
    let fp_text = TextItem { at: Point::mm(10.0, 20.0), style: TextStyle { keep_upright: true, ..TextStyle::default() }, ..text("HI") };
    let plain_at = TextItem { at: Point::mm(90.0, 30.0), ..text("HI") };
    let kept = fp_text.layout(Point::mm(100.0, 50.0), 180.0);
    assert_points_near(&kept.strokes, &plain_at.layout(Point::ZERO, 0.0).strokes, 2);
    assert_eq!(fp_text.angle, 0.0, "the stored angle is not changed");

    // Without the option the same text is turned with the footprint.
    let turned = TextItem { style: TextStyle::default(), ..fp_text.clone() }.layout(Point::mm(100.0, 50.0), 180.0);
    assert_ne!(turned.strokes, kept.strokes);

    // A footprint at 90 degrees is not flipped (the text is already readable from the side).
    let side = fp_text.layout(Point::mm(100.0, 50.0), 90.0);
    let side_plain = TextItem { style: TextStyle::default(), ..fp_text.clone() }.layout(Point::mm(100.0, 50.0), 90.0);
    assert_eq!(side.strokes, side_plain.strokes);
}

// req: REQ_LIB_049
#[test]
fn req_lib_049_keep_upright_turns_text_box_inside_its_frame() {
    // A box with its start corner at (10, 20) mm, 20 mm by 8 mm, on a footprint at (100, 50) mm
    // turned 180 degrees. The start corner maps to (90, 30) mm and the box covers x in [70, 90]
    // and y in [22, 30] mm: the real rotation, not a flipped one.
    let boxed = |keep: bool| TextItem {
        at: Point::mm(10.0, 20.0),
        h: HAlign::Left,
        v: VAlign::Top,
        frame: Some((20_000_000, 8_000_000)),
        style: TextStyle { keep_upright: keep, ..TextStyle::default() },
        ..text("SEE")
    };
    let parent = Point::mm(100.0, 50.0);
    let normal = boxed(false).layout(parent, 180.0);
    let kept = boxed(true).layout(parent, 180.0);
    assert_eq!(normal.frame, kept.frame, "keep-upright does not move the frame");
    let frame_pts: Vec<Point> = normal.frame.iter().flat_map(|(a, b)| [*a, *b]).collect();
    assert_eq!(extent(&frame_pts), (70_000_000, 22_000_000, 90_000_000, 30_000_000));

    // The kept text is the unkept text turned 180 degrees about the frame centre (80, 26) mm.
    let centre = Point::mm(80.0, 26.0);
    let turned_about_centre: Vec<Vec<Point>> = normal
        .strokes
        .iter()
        .map(|s| s.iter().map(|p| Point::new(2 * centre.x - p.x, 2 * centre.y - p.y)).collect())
        .collect();
    assert_points_near(&kept.strokes, &turned_about_centre, 5);
    assert_ne!(kept.strokes, normal.strokes);
    assert_eq!(boxed(true).angle, 0.0);
}

// req: REQ_LIB_049
#[test]
fn req_lib_049_text_box_frame_follows_rotation_without_keep_upright() {
    // Box at the origin on a footprint turned 90 degrees (KiCad's clockwise-on-screen sense):
    // the width runs along -y and the height along +x, so x in [0, h] and y in [-w, 0].
    let b = TextItem { at: Point::ZERO, frame: Some((20_000_000, 8_000_000)), ..text("X") };
    let l = b.layout(Point::ZERO, 90.0);
    let pts: Vec<Point> = l.frame.iter().flat_map(|(a, c)| [*a, *c]).collect();
    assert_eq!(extent(&pts), (0, -20_000_000, 8_000_000, 0));
}

// req: REQ_BRD_230
#[test]
fn req_brd_230_knockout_text_is_a_knockout_polygon_input() {
    let ko = TextItem { style: TextStyle { knockout: true, ..TextStyle::default() }, ..text("KO") };
    let l = ko.layout(Point::ZERO, 0.0);
    assert!(l.knockout);
    assert!(!l.strokes.is_empty());
}

#[test]
fn kicad_file_syntax_for_text_and_knockout() {
    let knock = TextItem { style: TextStyle { knockout: true, bold: true, ..TextStyle::default() }, ..text("N") };
    let src = to_compact(&knock.to_node());
    assert!(src.starts_with("(gr_text \"N\""), "{src}");
    assert!(src.contains("(layer \"F.SilkS\" knockout)"), "{src}");
    assert!(src.contains("bold"), "{src}");
    assert!(!src.contains("keep_upright") && !src.contains("box_size"), "{src}");

    let boxed = TextItem { frame: Some((20_000_000, 8_000_000)), angle: 30.0, ..text("B") };
    let src = to_compact(&boxed.to_node());
    assert!(src.starts_with("(gr_text_box \"B\""), "{src}");
    assert!(src.contains("(start 10 20)") && src.contains("(end 30 28)") && src.contains("(angle 30)"), "{src}");
}

#[test]
fn footprint_text_keep_upright_round_trips_through_unlocked() {
    // KiCad: footprint text is upright unless (unlocked yes). Our flag is the reverse.
    let upright = TextItem { style: TextStyle { keep_upright: true, ..TextStyle::default() }, ..text("U") };
    let free = TextItem { style: TextStyle { keep_upright: false, ..TextStyle::default() }, ..text("F") };
    assert!(!to_compact(&upright.to_fp_node()).contains("unlocked"));
    assert!(to_compact(&free.to_fp_node()).contains("(unlocked yes)"));
    assert_eq!(reparse_fp(&upright), upright);
    assert_eq!(reparse_fp(&free), free);
    // A footprint property node (Reference, Value and user fields) reads the same way.
    let field = parse("(property \"Reference\" \"R1\" (at 1 2 90) (layer \"F.SilkS\") (effects (font (size 1 1) (thickness 0.15))))").unwrap();
    let f = TextItem::from_fp_node(&field).unwrap();
    assert_eq!(f.text, "R1");
    assert!(f.style.keep_upright);
    assert_eq!(f.angle, 90.0);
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

// req: REQ_LIB_049
#[test]
fn req_lib_049_footprint_text_angle_is_the_absolute_file_angle() {
    // KiCad writes a footprint text angle as the absolute on-screen angle: a footprint at 90 degrees
    // with text at 270 shows the text vertical. The angle must not be turned a second time.
    use ticad_model::annot::TextItem;
    use ticad_model::read::board_from_tree;
    use ticad_model::board::GraphicGeom;
    let src = "(kicad_pcb (version 20260206) (generator \"pcbnew\") (layers (0 \"F.Cu\" signal) (2 \"B.Cu\" signal) (5 \"F.SilkS\" user)) (net 0 \"\")\n(footprint \"Lib:X\" (layer \"F.Cu\") (at 100 50 90) (uuid \"u1\")\n(fp_text user \"ABCDEF\" (at 0 -8 270) (layer \"F.SilkS\") (effects (font (size 1 1) (thickness 0.15))))))";
    let b = board_from_tree(&parse(src).unwrap(), None).unwrap();
    let item: &TextItem = b.footprints[0]
        .graphics
        .iter()
        .find_map(|g| match &g.geom {
            GraphicGeom::Text { item, .. } => Some(item),
            _ => None,
        })
        .expect("text graphic");
    assert_eq!(item.angle.rem_euclid(360.0), 270.0);
    let l = item.layout(Point::ZERO, 0.0);
    let (x0, y0, x1, y1) = extent(&all_points(&l.strokes));
    assert!(y1 - y0 > x1 - x0, "text is vertical: {} wide, {} tall", x1 - x0, y1 - y0);
}
