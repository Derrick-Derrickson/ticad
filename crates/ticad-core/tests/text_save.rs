//! T1.043: board text and footprint text are read, edited, saved in KiCad's syntax and reloaded.
use ticad_core::*;
use ticad_model::annot::{HAlign, TextItem, TextStyle, VAlign};
use ticad_model::layer::LayerId;
use ticad_model::*;

const BOARD: &str = r#"(kicad_pcb (version 20240108) (generator "test") (generator_version "8.0")
  (general (thickness 1.6) (legacy_teardrops no))
  (paper "A4")
  (layers (0 "F.Cu" signal) (2 "B.Cu" signal) (44 "Edge.Cuts" user))
  (setup (pad_to_mask_clearance 0))
  (net 0 "")
  (gr_rect (start 0 0) (end 40 40) (stroke (width 0.05) (type default)) (fill none) (layer "Edge.Cuts") (uuid "e1"))
  (gr_text "NOTE" (at 5 5 0) (layer "F.SilkS" knockout) (uuid "tx1") (effects (font (size 1.5 1.5) (thickness 0.3) bold) (justify left top)))
  (gr_text_box "BOX" (start 10 10) (end 30 15) (layer "Dwgs.User") (uuid "tb1") (effects (font (size 1 1) (thickness 0.15)) (justify center)))
  (footprint "Lib:R" (layer "F.Cu") (uuid "fp1") (at 12 22 180)
    (property "Reference" "R1" (at 0 -2) (layer "F.SilkS") (uuid "r1") (effects (font (size 1 1) (thickness 0.15))))
    (fp_text user "PART" (at 0 2) (layer "F.Fab") (uuid "ft1") (effects (font (size 1 1) (thickness 0.15))))
  )
)
"#;

/// The files of one test, in a directory that is removed when the test ends (also on panic).
struct Scratch(std::path::PathBuf);

impl Scratch {
    fn new(test: &str) -> Scratch {
        let d = std::env::temp_dir().join(format!("ticad_text_save_{}_{test}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        Scratch(d)
    }
    fn file(&self, name: &str) -> std::path::PathBuf {
        self.0.join(name)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

// req: REQ_BRD_230
#[test]
fn req_brd_230_board_text_is_read_edited_saved_and_reloaded() {
    let scratch = Scratch::new("req_brd_230_board_text_is_read_edited_saved_and_reloaded");
    let src = scratch.file("in.kicad_pcb");
    std::fs::write(&src, BOARD).unwrap();
    let mut s = Session::open(&src).unwrap();

    // Read: both board texts are model items, and the footprint text is a footprint graphic.
    assert_eq!(s.board.texts.len(), 2);
    let note = s.board.texts.iter().find(|t| t.uuid == "tx1").unwrap().clone();
    assert!(note.style.knockout && note.style.bold);
    assert_eq!(note.layer, LayerId::F_SILKS);
    let fp = &s.board.footprints[0];
    assert!(fp.graphics.iter().any(|g| matches!(&g.geom, GraphicGeom::Text { item, .. } if item.text == "PART" && item.style.keep_upright)));

    // Edit one text and add one; the footprint text stays as it was.
    s.board.texts.iter_mut().find(|t| t.uuid == "tx1").unwrap().text = "EDITED".into();
    s.board.texts.push(TextItem {
        uuid: "tx2".into(),
        text: "NEW".into(),
        at: Point::mm(20.0, 30.0),
        angle: 0.0,
        layer: LayerId::DWGS_USER,
        size: (1_000_000, 1_000_000),
        thickness: 150_000,
        h: HAlign::Left,
        v: VAlign::Top,
        style: TextStyle { mirrored: true, ..TextStyle::default() },
        frame: None,
        font: None,
        outline: None,
    });
    let out = scratch.file("out.kicad_pcb");
    s.save(Some(&out)).unwrap();
    let text = std::fs::read_to_string(&out).unwrap();
    assert!(text.contains("\"EDITED\"") && text.contains("\"NEW\"") && !text.contains("\"NOTE\""), "{text}");
    assert!(text.contains("(layer \"F.SilkS\" knockout)"), "{text}");
    assert!(text.contains("(gr_text_box \"BOX\""), "{text}");
    assert!(text.contains("(fp_text user \"PART\""), "{text}");

    // Reload: the same texts come back with their options.
    let (b, _) = ticad_model::load(&out).unwrap();
    assert_eq!(b.texts.len(), 3);
    let edited = b.texts.iter().find(|t| t.uuid == "tx1").unwrap();
    assert_eq!(edited.text, "EDITED");
    assert!(edited.style.knockout && edited.style.bold);
    let new = b.texts.iter().find(|t| t.uuid == "tx2").unwrap();
    assert!(new.style.mirrored);
    assert_eq!(new.layer, LayerId::DWGS_USER);
    let bx = b.texts.iter().find(|t| t.uuid == "tb1").unwrap();
    assert_eq!(bx.frame, Some((20_000_000, 5_000_000)));
    assert_eq!(b.footprints[0].graphics.iter().filter(|g| matches!(&g.geom, GraphicGeom::Text { .. })).count(), 2);
}

// req: REQ_BRD_230
#[test]
fn req_brd_230_removed_board_text_is_dropped_on_save() {
    let scratch = Scratch::new("req_brd_230_removed_board_text_is_dropped_on_save");
    let src = scratch.file("in2.kicad_pcb");
    std::fs::write(&src, BOARD).unwrap();
    let mut s = Session::open(&src).unwrap();
    s.board.texts.retain(|t| t.uuid != "tb1");
    let out = scratch.file("out2.kicad_pcb");
    s.save(Some(&out)).unwrap();
    let text = std::fs::read_to_string(&out).unwrap();
    assert!(!text.contains("gr_text_box"), "{text}");
    assert!(text.contains("\"NOTE\""), "{text}");
    let (b, _) = ticad_model::load(&out).unwrap();
    assert_eq!(b.texts.len(), 1);
}
