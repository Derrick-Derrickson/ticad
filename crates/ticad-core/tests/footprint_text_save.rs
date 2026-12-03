//! A footprint's texts are checked when it is saved: a move carries its user texts, a visible
//! field's text is written from the field, and a text whose content changed is refused. The check
//! also holds when the number of shown texts changed (a field was hidden in the same edit).
use ticad_core::*;
use ticad_core::ops;
use ticad_model::*;

const BOARD: &str = r#"(kicad_pcb (version 20240108) (generator "test") (generator_version "8.0")
  (general (thickness 1.6) (legacy_teardrops no))
  (paper "A4")
  (layers (0 "F.Cu" signal) (2 "B.Cu" signal) (44 "Edge.Cuts" user))
  (setup (pad_to_mask_clearance 0))
  (net 0 "")
  (footprint "Lib:R" (layer "F.Cu") (uuid "fp1") (at 12 22)
    (property "Reference" "R1" (at 0 -2) (layer "F.SilkS") (uuid "r1") (effects (font (size 1 1) (thickness 0.15))))
    (property "Value" "10k" (at 0 3) (layer "F.Fab") (uuid "v1") (effects (font (size 1 1) (thickness 0.15))))
    (fp_text user "PART" (at 0 2) (layer "F.Fab") (uuid "ft1") (effects (font (size 1 1) (thickness 0.15))))
  )
)
"#;

/// A temporary directory, removed when the guard is dropped.
struct Scratch(std::path::PathBuf);

impl Scratch {
    fn new(tag: &str) -> Scratch {
        let d = std::env::temp_dir().join(format!("ticad-footprint-text-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        Scratch(d)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Open the board, move the footprint by one millimetre with its user text, and hide the
/// Reference field (its shown text goes with it). `text` replaces the user text when given.
fn edited(dir: &Scratch, text: Option<&str>) -> Session {
    let src = dir.0.join("in.kicad_pcb");
    std::fs::write(&src, BOARD).unwrap();
    let mut s = Session::open(&src).unwrap();
    let d = Point::mm(1.0, 0.0);
    let fp = s.board.footprints.iter_mut().next().unwrap();
    fp.pos = fp.pos + d;
    for g in fp.graphics.iter_mut() {
        if let GraphicGeom::Text { item, .. } = &mut g.geom
            && item.text == "PART" {
                item.at = item.at + d;
                if let Some(t) = text {
                    item.text = t.to_owned();
                }
            }
    }
    fp.graphics.retain(|g| !matches!(&g.geom, GraphicGeom::Text { item, .. } if item.text == "R1"));
    fp.fields.iter_mut().find(|f| f.name == "Reference").unwrap().visible = false;
    s
}

// req: REQ_BRD_230
#[test]
fn moved_footprint_with_a_hidden_field_saves_and_keeps_its_user_text() {
    let dir = Scratch::new("moved");
    let mut s = edited(&dir, None);
    let out = dir.0.join("out.kicad_pcb");
    s.save(Some(&out)).expect("a move with a hidden field is written");
    let back = Session::open(&out).unwrap();
    let fp = &back.board.footprints[0];
    assert_eq!(fp.pos, Point::mm(13.0, 22.0));
    let part = fp.graphics.iter().find_map(|g| match &g.geom {
        GraphicGeom::Text { item, .. } if item.text == "PART" => Some(item.at),
        _ => None,
    });
    assert_eq!(part, Some(Point::mm(13.0, 24.0)), "the user text moves with the footprint");
    assert!(!fp.fields.iter().find(|f| f.name == "Reference").unwrap().visible);
}

#[test]
fn changed_user_text_with_a_hidden_field_is_refused() {
    let dir = Scratch::new("refused");
    let mut s = edited(&dir, Some("CHANGED"));
    let out = dir.0.join("out.kicad_pcb");
    let err = s.save(Some(&out)).unwrap_err();
    assert!(err.0.contains("a footprint text changed"), "{}", err.0);
    assert!(!out.exists(), "nothing is written for a refused edit");
}

// The uuids of new field nodes are derived, not drawn: the same edit saves the same bytes, every
// time, and so does the same edit made in another order.
#[test]
fn same_field_edit_saves_the_same_bytes() {
    let dir = Scratch::new("determinism");
    let save_with_new_field = |name: &str| {
        let mut s = edited(&dir, None);
        let fp = s.board.footprints.iter_mut().next().unwrap();
        fp.fields.push(Field {
            name: "Datasheet".into(),
            text: "none".into(),
            layer: LayerId::F_FAB,
            position: Point::mm(0.0, 5.0),
            size: (1_000_000, 1_000_000),
            style: FieldStyle::default(),
            visible: false,
        });
        let out = dir.0.join(name);
        s.save(Some(&out)).unwrap();
        std::fs::read(&out).unwrap()
    };
    let first = save_with_new_field("a.kicad_pcb");
    let second = save_with_new_field("b.kicad_pcb");
    assert_eq!(first, second, "the same edit gives the same file");
    assert!(String::from_utf8_lossy(&first).contains("Datasheet"), "the new field is written");
}

/// A user text without a uuid (a KiCad 7 file names it by `tstamp`), at a non-origin offset.
const BOARD_NO_UUID: &str = r#"(kicad_pcb (version 20240108) (generator "test") (generator_version "8.0")
  (general (thickness 1.6) (legacy_teardrops no))
  (paper "A4")
  (layers (0 "F.Cu" signal) (2 "B.Cu" signal) (44 "Edge.Cuts" user))
  (setup (pad_to_mask_clearance 0))
  (net 0 "")
  (footprint "Lib:R" (layer "F.Cu") (uuid "fp1") (at 12 22)
    (property "Reference" "R1" (at 0 -2) (layer "F.SilkS") (uuid "r1") (effects (font (size 1 1) (thickness 0.15))))
    (property "Value" "10k" (at 0 3) (layer "F.Fab") (uuid "v1") (effects (font (size 1 1) (thickness 0.15))))
    (fp_text user "V" (at 0.3 1.7) (layer "F.Fab") (effects (font (size 1 1) (thickness 0.15))))
  )
)
"#;

/// Turning a footprint by `angle` and placing it elsewhere saves when its text has no uuid. The
/// text's localized position comes back a nanometre off after a rotation and its inverse, which
/// is rounding, not a move, so the save does not refuse it.
fn place_and_save_rotated(angle: f64) {
    let dir = Scratch::new(&format!("rotated-{}", angle as i64));
    let src = dir.0.join("in.kicad_pcb");
    std::fs::write(&src, BOARD_NO_UUID).unwrap();
    let mut s = Session::open(&src).unwrap();
    s.apply(vec![ops::Op::PlaceFootprint { reference: "R1".into(), pos: Point::mm(10.0, 10.0), angle }])
        .expect("the footprint is placed");
    let out = dir.0.join("out.kicad_pcb");
    s.save(Some(&out)).unwrap_or_else(|e| panic!("a turn by {angle} degrees saves: {}", e.0));
    let back = Session::open(&out).unwrap();
    let fp = &back.board.footprints[0];
    assert_eq!(fp.pos, Point::mm(10.0, 10.0));
    assert_eq!(fp.angle, angle);
}

#[test]
fn rotated_footprint_with_a_text_without_uuid_saves() {
    place_and_save_rotated(45.0);
    place_and_save_rotated(135.0);
}

#[test]
fn rotated_footprint_with_changed_field_preserves_field_angles() {
    let dir = Scratch::new("rotated-field-angle");
    let src = dir.0.join("in.kicad_pcb");
    std::fs::write(&src, BOARD).unwrap();
    let mut s = Session::open(&src).unwrap();

    let fp = s.board.footprints.iter_mut().next().unwrap();
    fp.angle = 90.0;
    fp.value = "22k".into();
    // Reference rotates with the footprint (0 -> 90).
    let ref_field = fp.fields.iter_mut().find(|f| f.name == "Reference").unwrap();
    ref_field.style.angle = 90.0;
    // Value changes text and explicitly keeps its angle at 0 (not 90).
    let val_field = fp.fields.iter_mut().find(|f| f.name == "Value").unwrap();
    val_field.style.angle = 0.0;

    let out = dir.0.join("out.kicad_pcb");
    s.save(Some(&out)).unwrap();

    let back = Session::open(&out).unwrap();
    let fp = &back.board.footprints[0];
    assert_eq!(fp.angle, 90.0);
    let ref_back = fp.fields.iter().find(|f| f.name == "Reference").unwrap();
    let val_back = fp.fields.iter().find(|f| f.name == "Value").unwrap();
    assert_eq!(ref_back.style.angle, 90.0, "Reference angle should be 90");
    assert_eq!(val_back.text, "22k");
    assert_eq!(val_back.style.angle, 0.0, "Value angle should be preserved at 0");
}
