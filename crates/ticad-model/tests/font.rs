//! T1.092: outline fonts. Text is laid out in the stroke font or in a system or file font found by
//! family name; the fixture font is the freely licensed Lato Regular (SIL Open Font License).

use std::path::PathBuf;
use std::sync::Arc;
use ticad_model::annot::{HAlign, TextItem, TextStyle, VAlign};
use ticad_model::font::{outline_for, tessellate, FontDb, TextOutline};
use ticad_model::layer::LayerId;
use ticad_model::units::Point;
use ticad_sexpr::{parse, to_compact};

fn fixture() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/test-font.ttf")
}

fn db() -> FontDb {
    FontDb::new(vec![fixture()])
}

fn item(text: &str, font: Option<&str>) -> TextItem {
    TextItem {
        uuid: "t1".into(),
        text: text.into(),
        at: Point::mm(10.0, 20.0),
        angle: 0.0,
        layer: LayerId::F_SILKS,
        size: (1_000_000, 1_000_000),
        thickness: 150_000,
        h: HAlign::Left,
        v: VAlign::Top,
        style: TextStyle::default(),
        frame: None,
        font: font.map(String::from),
    }
}

// req: REQ_LIB_048
#[test]
fn req_lib_048_text_in_stroke_and_outline_fonts() {
    // The same string in the stroke font and in the fixture font.
    let stroke = item("HI", None).layout(Point::ZERO, 0.0);
    assert!(!stroke.strokes.is_empty());
    let outline = match outline_for(&db(), &item("HI", Some("Lato")), Point::ZERO, 0.0) {
        TextOutline::Outline(polys) => polys,
        other => panic!("expected an outline, got {other:?}"),
    };
    // H and I each give at least one ring; the extent follows the 1 mm em size and the anchor
    // (top-left justified at (10, 20) mm, y grows downwards).
    assert!(outline.len() >= 2);
    let pts: Vec<Point> = outline.iter().flatten().copied().collect();
    let minx = pts.iter().map(|p| p.x).min().unwrap();
    let maxx = pts.iter().map(|p| p.x).max().unwrap();
    let miny = pts.iter().map(|p| p.y).min().unwrap();
    let maxy = pts.iter().map(|p| p.y).max().unwrap();
    assert!(minx >= Point::mm(10.0, 0.0).x, "left edge at the anchor");
    assert!(miny >= Point::mm(0.0, 20.0).y, "top edge below the anchor");
    let cap_height = maxy - miny;
    assert!((600_000..1_000_000).contains(&cap_height), "cap height {cap_height}");
    let width = maxx - minx;
    assert!((700_000..1_000_000).contains(&width), "width of HI {width}");
    // Same string, same anchor: the layout is deterministic.
    assert_eq!(outline, match outline_for(&db(), &item("HI", Some("Lato")), Point::ZERO, 0.0) {
        TextOutline::Outline(p) => p,
        _ => unreachable!(),
    });
}

// req: REQ_LIB_048
#[test]
fn req_lib_048_font_name_round_trip() {
    let t = item("HI", Some("Lato"));
    let src = to_compact(&t.to_node());
    assert!(!src.contains(".ttf"), "no font file path in the board");
    let back = TextItem::from_node(&parse(&src).unwrap()).unwrap();
    assert_eq!(back.font.as_deref(), Some("Lato"));
    assert_eq!(back, t);
    // A stroke-font item writes no face node.
    assert!(!to_compact(&item("HI", None).to_node()).contains("face"));
}

// req: REQ_LIB_048
#[test]
fn font_missing_falls_back_with_note() {
    let t = item("HI", Some("No Such Family Zz"));
    match outline_for(&db(), &t, Point::ZERO, 0.0) {
        TextOutline::Stroke { note: Some(n) } => assert!(n.contains("No Such Family Zz"), "{n}"),
        other => panic!("expected stroke fallback with a note, got {other:?}"),
    }
}

// req: REQ_LIB_048
#[test]
fn font_tessellation_cached() {
    let d = db();
    let face = d.find("Lato").expect("fixture face");
    let a = tessellate(&face, "CACHE", 1_000_000).expect("outline");
    let b = tessellate(&face, "CACHE", 1_000_000).expect("outline");
    assert!(Arc::ptr_eq(&a, &b), "same string and size reuse the tessellation");
    let c = tessellate(&face, "CACHE", 2_000_000).expect("outline");
    assert!(!Arc::ptr_eq(&a, &c), "another size is another tessellation");
}
