//! T1.131: Unicode text in designs. Net names, references, field values, text items, layer
//! names and group names with non-ASCII text are stored as given (no normalisation, no byte-index
//! slicing), survive a save byte-identically, and are drawn: the stroke font gives every character
//! a visible glyph, and the fixture outline font (Lato, SIL OFL) draws the characters it covers.

use std::path::{Path, PathBuf};
use ticad_core::session::Session;
use ticad_model::annot::{HAlign, TextItem, TextStyle, VAlign};
use ticad_model::font::{outline_for, FontDb, TextOutline};
use ticad_model::layer::LayerId;
use ticad_model::units::Point;

/// Net 1 has accented Latin with a combining mark and a Greek word; net 2 has CJK and a
/// full-width digit; net 3 is a right-to-left word. The footprint reference is Greek, its value
/// is CJK with a symbol. Text items carry Greek, CJK and Hebrew together, and a decomposed
/// e + combining acute. Layer 47 has a CJK user name.
const BOARD: &str = r#"(kicad_pcb (version 20240108) (generator "pcbnew")
  (general (thickness 1.6))
  (layers (0 "F.Cu" signal) (2 "B.Cu" signal) (5 "F.SilkS" user) (35 "F.Fab" user) (36 "B.Fab" user) (47 "User.1" user "注释层"))
  (net 0 "")
  (net 1 "Señal_αβ")
  (net 2 "信号１")
  (net 3 "שלום")
  (net 4 "Nét")
  (footprint "Lib:R" (layer "F.Cu") (uuid "11111111-1111-1111-1111-111111111111") (at 10 20)
    (property "Reference" "Ρ1" (at 0 -1.5 90) (layer "F.SilkS") (uuid "11111111-1111-1111-1111-111111111112")
      (effects (font (size 1 1) (thickness 0.15))))
    (property "Value" "抵抗 10kΩ" (at 0 1.5) (layer "F.Fab") (uuid "11111111-1111-1111-1111-111111111113")
      (effects (font (size 1 1) (thickness 0.15))))
    (pad "1" smd rect (at -1 0) (size 1 1) (layers "F.Cu") (net 1 "Señal_αβ") (uuid "11111111-1111-1111-1111-111111111114")))
  (gr_text "Ελληνικά 中文 שלום" (at 30 30) (layer "F.SilkS") (uuid "22222222-2222-2222-2222-222222222221")
    (effects (font (size 1 1) (thickness 0.15))))
  (gr_text "Nét" (at 30 35) (layer "F.SilkS") (uuid "22222222-2222-2222-2222-222222222222")
    (effects (font (size 1 1) (thickness 0.15))))
)
"#;

/// A temporary directory removed on drop.
struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> TempDir {
        let p = std::env::temp_dir().join(format!("ticad-unicode-{}-{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).expect("temp dir");
        TempDir(p)
    }
    fn file(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn fixture_font() -> FontDb {
    FontDb::new(vec![PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/test-font.ttf")])
}

fn text_item(text: &str, font: Option<&str>) -> TextItem {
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

/// Opens BOARD from a file in `dir`.
fn open_board(dir: &TempDir, name: &str, src: &str) -> (Session, PathBuf) {
    let p = dir.file(name);
    std::fs::write(&p, src).unwrap();
    (Session::open(&p).unwrap(), p)
}

/// The board file as saved, through a session opened on `p`.
fn saved_text(p: &Path, out: &Path) -> Vec<u8> {
    let mut s = Session::open(p).unwrap();
    s.save(Some(out)).unwrap();
    std::fs::read(out).unwrap()
}

// req: REQ_UI_261
#[test]
fn req_ui_261_unicode_text_stored_and_displayed() {
    let dir = TempDir::new("store");
    let (s, p) = open_board(&dir, "u.kicad_pcb", BOARD);
    let b = &s.board;

    // Stored exactly as written: no normalisation (the decomposed e + U+0301 stays decomposed).
    assert_eq!(b.nets[1].as_str(), "Señal_αβ");
    assert_eq!(b.nets[2].as_str(), "信号１");
    assert_eq!(b.nets[3].as_str(), "שלום");
    assert_eq!(b.nets[4].as_str(), "Ne\u{301}t");
    assert_eq!(b.net_index.get("信号１").copied(), Some(ticad_model::board::NetId(2)), "net lookup by its Unicode name");
    let f = &b.footprints.iter().next().unwrap();
    assert_eq!(f.field("Reference").unwrap().text, "Ρ1");
    assert_eq!(f.field("Value").unwrap().text, "抵抗 10kΩ");
    let texts: Vec<&str> = b.texts.iter().map(|t| t.text.as_str()).collect();
    assert!(texts.contains(&"Ελληνικά 中文 שלום"), "{texts:?}");
    assert!(texts.contains(&"Ne\u{301}t"), "{texts:?}");
    assert!(b.layers.iter().any(|l| l.user_name.as_deref() == Some("注释层")));

    // Round trip: the saved form is a fixed point (saving it again gives the same bytes), and the
    // Unicode is present as UTF-8, unchanged.
    let out1 = dir.file("save1.kicad_pcb");
    let first = saved_text(&p, &out1);
    let out2 = dir.file("save2.kicad_pcb");
    let second = saved_text(&out1, &out2);
    assert_eq!(first, second, "the second save differs from the first");
    let s_text = String::from_utf8(first.clone()).expect("saved board is UTF-8");
    for needle in ["Señal_αβ", "信号１", "שלום", "Ne\u{301}t", "Ρ1", "抵抗 10kΩ", "Ελληνικά 中文 שלום", "注释层"] {
        assert!(s_text.contains(needle), "saved board lost {needle:?}");
    }

    // Stroke font: every character gets visible strokes, including those the stroke font has no
    // glyph for (a placeholder glyph is drawn, so nothing renders empty).
    let stroke = text_item("Ελληνικά 中文", None).layout(Point::ZERO, 0.0);
    assert!(!stroke.strokes.is_empty(), "stroke layout of Greek and CJK is empty");
    assert!(stroke.strokes.iter().all(|s| !s.is_empty()));

    // Outline font: Greek and CJK text render non-empty glyphs with the fixture font.
    let greek = match outline_for(&fixture_font(), &text_item("Ελληνικά 中文", Some("Lato")), Point::ZERO, 0.0) {
        TextOutline::Outline(polys) => polys,
        other => panic!("expected an outline for Greek and CJK, got {other:?}"),
    };
    assert!(greek.iter().all(|ring| ring.len() >= 3), "degenerate ring");
    let greek_only = match outline_for(&fixture_font(), &text_item("Ελληνικά", Some("Lato")), Point::ZERO, 0.0) {
        TextOutline::Outline(polys) => polys,
        other => panic!("expected an outline for Greek, got {other:?}"),
    };
    assert!(!greek_only.is_empty(), "Greek letters drew no glyph");
    assert!(greek.len() > greek_only.len(), "the CJK characters added no glyph");
}

// req: REQ_UI_261
#[test]
fn req_ui_261_unicode_text_survives_edit_and_save() {
    let dir = TempDir::new("edit");
    let (mut s, _) = open_board(&dir, "e.kicad_pcb", BOARD);
    // Editing one text item to new Unicode leaves the other Unicode objects byte-identical in
    // the saved file, and the edited value is stored as typed.
    let id = s.board.texts.iter_ids().next().map(|(id, _)| id).unwrap();
    let t = s.board.texts.get_mut(id).unwrap();
    t.text = "Ωμέγα ✓ 日本語".into();
    let out = dir.file("edited.kicad_pcb");
    s.save(Some(&out)).unwrap();
    let reopened = Session::open(&out).unwrap();
    let texts: Vec<&str> = reopened.board.texts.iter().map(|t| t.text.as_str()).collect();
    assert!(texts.contains(&"Ωμέγα ✓ 日本語"), "{texts:?}");
    assert!(texts.contains(&"Ne\u{301}t"), "{texts:?}");
    assert_eq!(reopened.board.nets[1].as_str(), "Señal_αβ");
}
