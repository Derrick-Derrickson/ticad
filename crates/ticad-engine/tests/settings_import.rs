//! T2.424: import set-up categories from another board (`setup.import`).
//! Each test writes only into a fresh directory under the system temp dir and removes it on drop.

use std::path::{Path, PathBuf};
use ticad_core::Op;
use ticad_engine::Engine;
use ticad_model::{NetId, Point, Track, TrackGeom};

const DST_BOARD: &str = r#"(kicad_pcb (version 20240108) (generator "pcbnew")
  (general (thickness 1.6))
  (paper "A4")
  (layers
    (0 "F.Cu" signal)
    (1 "In1.Cu" signal)
    (2 "In2.Cu" signal)
    (31 "B.Cu" signal)
    (37 "F.SilkS" user)
    (49 "F.Fab" user))
  (setup (pad_to_mask_clearance 0.05))
  (net 0 "")
  (net 1 "VCC")
  (segment (start 1 2) (end 10 2) (width 0.25) (layer "F.Cu") (net 1) (uuid "11111111-1111-1111-1111-111111111111")))
"#;

const SRC_BOARD: &str = r#"(kicad_pcb (version 20240108) (generator "pcbnew")
  (general (thickness 1.0))
  (paper "A3")
  (layers
    (0 "F.Cu" signal)
    (31 "B.Cu" signal)
    (37 "F.SilkS" user)
    (44 "Edge.Cuts" user)
    (49 "F.Fab" user)
    (50 "User.Drawings" user "Notes"))
  (setup (pad_to_mask_clearance 0.12))
  (net 0 "")
  (net 1 "GND"))
"#;

const SRC_PRO: &str = r#"{
  "board": {
    "design_settings": {
      "defaults": {
        "board_outline_line_width": 0.15,
        "copper_line_width": 0.3,
        "silk_line_width": 0.18
      },
      "rules": {
        "min_clearance": 0.2,
        "min_track_width": 0.18,
        "min_via_diameter": 0.55
      }
    }
  },
  "net_settings": {
    "classes": [
      {
        "name": "Default",
        "clearance": 0.25,
        "track_width": 0.35,
        "via_diameter": 0.65,
        "via_drill": 0.35
      },
      {
        "name": "Power",
        "clearance": 0.4,
        "track_width": 0.8,
        "via_diameter": 1.0,
        "via_drill": 0.5,
        "patterns": ["VCC*", "GND*"]
      }
    ]
  }
}
"#;

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> TempDir {
        let dir = std::env::temp_dir().join(format!("ticad_settings_import_{}_{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        TempDir(dir)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn setup_boards(tag: &str) -> (TempDir, PathBuf, PathBuf, Engine) {
    let dir = TempDir::new(tag);
    let dst = dir.0.join("dst.kicad_pcb");
    let src = dir.0.join("src.kicad_pcb");
    let src_pro = dir.0.join("src.kicad_pro");
    std::fs::write(&dst, DST_BOARD).unwrap();
    std::fs::write(&src, SRC_BOARD).unwrap();
    std::fs::write(&src_pro, SRC_PRO).unwrap();
    let mut e = Engine::new();
    e.open(&dst).unwrap();
    (dir, dst, src, e)
}

// req: REQ_BRD_081
#[test]
fn req_brd_081_only_selected_categories_imported() {
    let (_dir, _dst, src, mut e) = setup_boards("only_selected");

    let stack_before = e.board().unwrap().stack.clone();
    let rules_clearance_before = e.board().unwrap().rules.clearance;
    let min_clearance_before = e.board().unwrap().rules.min_clearance;
    assert_ne!(min_clearance_before, 200_000);
    let layers_before = e.board().unwrap().layers.clone();
    let defaults_before = e.board().unwrap().text_graphic_defaults.clone();

    let out = e.setup_import(&src, Some("netclasses")).unwrap();
    assert!(out.contains("netclasses"), "expected summary to mention netclasses: {out}");

    let b = e.board().unwrap();
    let names: Vec<&str> = b.rules.netclasses().iter().map(|c| c.name.as_str()).collect();
    assert_eq!(names, vec!["Default", "Power"]);
    assert_eq!(b.rules.netclasses()[1].track_width, Some(800_000));

    // As in KiCad, net classes are the whole net settings: the source's Default class brings
    // its clearance, track width and via size, which are the board's (KiCad's net classes
    // panel copies the net settings, panel_setup_netclasses.cpp ImportSettingsFrom).
    assert_ne!(rules_clearance_before, 250_000);
    assert_eq!(b.rules.clearance, 250_000);
    assert_eq!((b.rules.track_width, b.rules.via_size, b.rules.via_drill), (350_000, 650_000, 350_000));
    // The board minimums are the rules category's.
    assert_eq!(b.rules.min_clearance, min_clearance_before);

    // Other categories must remain completely untouched.
    assert_eq!(b.stack, stack_before);
    assert_eq!(b.layers, layers_before);
    assert_eq!(b.text_graphic_defaults, defaults_before);

    // Now import only defaults and verify rules/stack/layers stay untouched.
    e.setup_import(&src, Some("defaults")).unwrap();
    let b = e.board().unwrap();
    assert_eq!(b.text_graphic_defaults.copper.line_width, 300_000);
    assert_eq!(b.text_graphic_defaults.silk.line_width, 180_000);
    assert_eq!(b.text_graphic_defaults.board_outline_line_width, 150_000);
    assert_eq!(b.stack, stack_before);
    assert_eq!(b.rules.clearance, 250_000);
    assert_eq!(b.layers, layers_before);
}

// req: REQ_BRD_081
#[test]
fn rules_import_keeps_the_board_clearance_and_default_class() {
    // KiCad's constraints import copies the board minimums only, never the Default class
    // values (panel_setup_constraints.cpp ImportSettingsFrom).
    let (_dir, _dst, src, mut e) = setup_boards("rules_only");
    let before = e.board().unwrap().rules.clone();
    assert_ne!(before.clearance, 250_000);
    e.setup_import(&src, Some("rules")).unwrap();
    let b = e.board().unwrap();
    assert_eq!(b.rules.min_clearance, 200_000);
    assert_eq!((b.rules.clearance, b.rules.track_width, b.rules.via_size, b.rules.via_drill), (before.clearance, before.track_width, before.via_size, before.via_drill));
    assert_eq!(b.rules.netclasses(), before.netclasses());
}

#[test]
fn import_is_one_undo_step() {
    let (_dir, _dst, src, mut e) = setup_boards("one_undo");

    let stack_before = e.board().unwrap().stack.clone();
    let layers_before = e.board().unwrap().layers.clone();
    let rules_before = e.board().unwrap().rules.clone();
    let defaults_before = e.board().unwrap().text_graphic_defaults.clone();

    let rev_before = e.s().unwrap().rev();
    e.setup_import(&src, Some("layers,stack,rules,netclasses,defaults")).unwrap();
    assert_eq!(e.s().unwrap().rev(), rev_before + 1, "import must be one undo step");

    let b = e.board().unwrap();
    assert_ne!(b.stack.layers.len(), stack_before.layers.len());
    assert_eq!(b.rules.min_clearance, 200_000);
    assert_eq!(b.rules.pad_to_mask, 120_000);
    assert_eq!(b.rules.netclasses().len(), 2);
    assert_eq!(b.text_graphic_defaults.copper.line_width, 300_000);

    e.undo().unwrap();
    let b = e.board().unwrap();
    assert_eq!(b.stack, stack_before);
    assert_eq!(b.layers, layers_before);
    assert_eq!(b.rules, rules_before);
    assert_eq!(b.text_graphic_defaults, defaults_before);
    assert_eq!(e.undo().unwrap(), "nothing to undo");

    e.redo().unwrap();
    let b = e.board().unwrap();
    assert_eq!(b.rules.min_clearance, 200_000);
    assert_eq!(b.rules.netclasses().len(), 2);
    assert_eq!(b.text_graphic_defaults.copper.line_width, 300_000);
}

#[test]
fn import_from_a_corpus_kicad_board() {
    let corpus_dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .map(|a| a.join("corpus/boards/pic_programmer"))
        .find(|p| p.is_dir())
        .expect("pic_programmer corpus board not found");

    let dir = TempDir::new("corpus");
    for entry in std::fs::read_dir(&corpus_dir).unwrap() {
        let entry = entry.unwrap();
        if entry.file_type().unwrap().is_file() {
            std::fs::copy(entry.path(), dir.0.join(entry.file_name())).unwrap();
        }
    }
    let corpus_copy = dir.0.join("pic_programmer.kicad_pcb");
    let corpus_bytes_before = std::fs::read(&corpus_copy).unwrap();

    let dst = dir.0.join("dst.kicad_pcb");
    std::fs::write(&dst, DST_BOARD).unwrap();
    let mut e = Engine::new();
    e.open(&dst).unwrap();

    // Without categories: lists what the other board holds in each category.
    let listing = e.setup_import(&corpus_copy, None).unwrap();
    for cat in ["layers", "stack", "rules", "netclasses", "defaults"] {
        assert!(listing.contains(cat), "listing missing category {cat}: {listing}");
    }

    // Import rules and netclasses from the corpus board copy.
    e.setup_import(&corpus_copy, Some("rules,netclasses")).unwrap();
    assert!(!e.board().unwrap().rules.netclasses().is_empty());

    // Source file must remain completely unmodified (opened read-only).
    assert_eq!(std::fs::read(&corpus_copy).unwrap(), corpus_bytes_before);
}

#[test]
fn list_without_categories_reports_all_categories_without_modifying() {
    let (_dir, _dst, src, mut e) = setup_boards("list_only");
    let rev_before = e.s().unwrap().rev();
    let rules_before = e.board().unwrap().rules.clone();

    let listing = e.setup_import(&src, None).unwrap();
    assert!(listing.contains("layers"), "missing layers: {listing}");
    assert!(listing.contains("stack"), "missing stack: {listing}");
    assert!(listing.contains("rules"), "missing rules: {listing}");
    assert!(listing.contains("netclasses"), "missing netclasses: {listing}");
    assert!(listing.contains("defaults"), "missing defaults: {listing}");
    assert!(listing.contains("Power"), "listing should mention Power netclass: {listing}");

    assert_eq!(e.s().unwrap().rev(), rev_before, "listing must not create an undo entry");
    assert_eq!(e.board().unwrap().rules, rules_before);
}

#[test]
fn incompatible_stack_is_refused_whole_without_half_applying() {
    let (_dir, _dst, src, mut e) = setup_boards("refuse_whole");

    // Put a track on In1.Cu so importing SRC_BOARD's 2-layer stack (no In1.Cu) must be refused.
    let in1 = e.board().unwrap().layer_by_name("In1.Cu").unwrap();
    e.apply(vec![Op::AddTrack(Track {
        geom: TrackGeom::Segment {
            a: Point::mm(5.0, 5.0),
            b: Point::mm(15.0, 5.0),
        },
        width: 250_000,
        layer: in1,
        net: NetId(1),
        uuid: "22222222-2222-2222-2222-222222222222".into(),
        locked: false,
    })])
    .unwrap();

    let stack_before = e.board().unwrap().stack.clone();
    let netclasses_before = e.board().unwrap().rules.netclasses().to_vec();
    let rev_before = e.s().unwrap().rev();

    let err = e.setup_import(&src, Some("netclasses,stack")).unwrap_err();
    assert!(
        err.0.contains("In1.Cu"),
        "expected error naming blocking layer In1.Cu, got: {}",
        err.0
    );

    // Neither stack nor netclasses may be half-applied.
    assert_eq!(e.board().unwrap().stack, stack_before);
    assert_eq!(e.board().unwrap().rules.netclasses(), netclasses_before.as_slice());
    assert_eq!(e.s().unwrap().rev(), rev_before);

    // Also test unknown category rejection.
    let err = e.setup_import(&src, Some("netclasses,bogus")).unwrap_err();
    assert!(err.0.contains("bogus"), "expected error naming unknown category: {}", err.0);
    assert_eq!(e.board().unwrap().rules.netclasses(), netclasses_before.as_slice());
    assert_eq!(e.s().unwrap().rev(), rev_before);
}
