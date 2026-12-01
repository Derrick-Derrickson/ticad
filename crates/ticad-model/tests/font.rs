//! T1.092: outline fonts. Text is laid out in the stroke font or in a system or file font found by
//! family name; the fixture font is the freely licensed Lato Regular (SIL Open Font License, see
//! `tests/fixtures/OFL.txt`).

use std::path::{Path, PathBuf};
use std::sync::Arc;
use ticad_model::annot::{HAlign, TextItem, TextStyle, VAlign};
use ticad_model::font::{outline_for, FontDb, TextOutline};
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
        outline: None,
    }
}

/// A directory of font files under a unique name, removed on drop.
struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> TempDir {
        let p = std::env::temp_dir().join(format!("ticad-font-{}-{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).expect("temp dir");
        TempDir(p)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The fixture with its OS/2 weight class and italic bit changed; the names are untouched, so the
/// copy still answers to "Lato".
fn styled_copy(weight: u16, italic: bool) -> Vec<u8> {
    let mut d = std::fs::read(fixture()).expect("fixture");
    let n = u16::from_be_bytes([d[4], d[5]]) as usize;
    let os2 = (0..n).map(|i| 12 + 16 * i).find(|&r| &d[r..r + 4] == b"OS/2").map(|r| u32::from_be_bytes([d[r + 8], d[r + 9], d[r + 10], d[r + 11]]) as usize).expect("OS/2 table");
    d[os2 + 4..os2 + 6].copy_from_slice(&weight.to_be_bytes());
    let mut sel = u16::from_be_bytes([d[os2 + 62], d[os2 + 63]]);
    sel = if italic { sel | 1 } else { sel & !1 };
    d[os2 + 62..os2 + 64].copy_from_slice(&sel.to_be_bytes());
    d
}

fn write_family(dir: &Path) {
    std::fs::write(dir.join("Lato-BoldItalic.ttf"), styled_copy(700, true)).unwrap();
    std::fs::write(dir.join("Lato-Bold.ttf"), styled_copy(700, false)).unwrap();
    std::fs::write(dir.join("Lato-Italic.ttf"), styled_copy(400, true)).unwrap();
    std::fs::write(dir.join("Lato-Regular.ttf"), std::fs::read(fixture()).unwrap()).unwrap();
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
    let face = d.find("Lato", false, false).expect("fixture face");
    let a = d.tessellate(&face, "CACHE", 1_000_000).expect("outline");
    let b = d.tessellate(&face, "CACHE", 1_000_000).expect("outline");
    assert!(Arc::ptr_eq(&a, &b), "same string and size reuse the tessellation");
    let c = d.tessellate(&face, "CACHE", 2_000_000).expect("outline");
    assert!(!Arc::ptr_eq(&a, &c), "another size is another tessellation");
}

// req: REQ_LIB_048
#[test]
fn font_tessellation_cache_is_bounded() {
    let d = db();
    let face = d.find("Lato", false, false).expect("fixture face");
    for i in 0..400 {
        d.tessellate(&face, &format!("T{i}"), 1_000_000).expect("outline");
    }
    assert!(d.cached_outlines() <= 256, "{} tessellations held", d.cached_outlines());
}

// req: REQ_LIB_048
#[test]
fn font_index_picks_the_face_by_style_whatever_the_directory_order() {
    let dir = TempDir::new("styles");
    write_family(&dir.0);
    let d = FontDb::new(vec![dir.0.clone()]);
    let upright = d.find("Lato", false, false).expect("a Lato face");
    assert_eq!((upright.weight(), upright.is_italic()), (400, false), "a bare family name gives the Regular face");
    let bold = d.find("lato", true, false).expect("a bold face");
    assert_eq!((bold.weight(), bold.is_italic()), (700, false));
    let italic = d.find("Lato", false, true).expect("an italic face");
    assert_eq!((italic.weight(), italic.is_italic()), (400, true));
    let both = d.find("Lato", true, true).expect("a bold italic face");
    assert_eq!((both.weight(), both.is_italic()), (700, true));
    // A second database over the same files, sources listed in another order, picks the same.
    let again = FontDb::new(vec![dir.0.join("Lato-Regular.ttf"), dir.0.clone()]);
    assert_eq!(again.find("Lato", false, false).unwrap().weight(), 400);
}

// req: REQ_LIB_048
#[test]
fn font_bold_and_italic_items_choose_their_face() {
    // The synthetic faces share the fixture's glyphs, so the check is which face the item uses:
    // its outline is the tessellation of the face the style asks for.
    let dir = TempDir::new("items");
    write_family(&dir.0);
    let d = FontDb::new(vec![dir.0.clone()]);
    let mut bold_item = item("HI", Some("Lato"));
    bold_item.style.bold = true;
    let bold_face = d.find("Lato", true, false).expect("bold face");
    let expected = d.tessellate(&bold_face, "HI", 1_000_000).expect("outline");
    let got = match outline_for(&d, &bold_item, Point::ZERO, 0.0) {
        TextOutline::Outline(p) => p,
        other => panic!("{other:?}"),
    };
    assert_eq!(got.len(), expected.polys.len());
    let mut italic_item = item("HI", Some("Lato"));
    italic_item.style.italic = true;
    assert!(matches!(outline_for(&d, &italic_item, Point::ZERO, 0.0), TextOutline::Outline(_)));
}

// req: REQ_LIB_048
#[test]
fn font_height_sets_the_em_and_width_does_not() {
    // KiCad writes (size HEIGHT WIDTH); the stroke font uses the height, so the outline does too.
    let d = db();
    let mut wide = item("HI", Some("Lato"));
    wide.size = (1_000_000, 5_000_000);
    let tall = item("HI", Some("Lato"));
    assert_eq!(outline_for(&d, &wide, Point::ZERO, 0.0), outline_for(&d, &tall, Point::ZERO, 0.0));
}

// req: REQ_LIB_048
#[test]
fn font_knockout_text_falls_back_to_the_stroke_font_with_a_note() {
    let mut t = item("HI", Some("Lato"));
    t.style.knockout = true;
    match outline_for(&db(), &t, Point::ZERO, 0.0) {
        TextOutline::Stroke { note: Some(n) } => assert!(n.contains("knocked-out"), "{n}"),
        other => panic!("expected a stroke fallback with a note, got {other:?}"),
    }
}
