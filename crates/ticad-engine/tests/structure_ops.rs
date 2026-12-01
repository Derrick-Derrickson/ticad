//! Structural edits (netlist import, outline, zone add and change, net class change) are
//! operations: each one is exactly one undo step, and undoing and redoing them gives back the same
//! saved files, byte for byte.
use std::path::{Path, PathBuf};
use ticad_engine::structure::{NetclassSettings, ZoneSettings};
use ticad_engine::{Engine, Outline};
use ticad_model::GraphicGeom;

const BLANK: &str = r#"(kicad_pcb
	(version 20260206)
	(generator "pcbnew")
	(general (thickness 1.6))
	(layers
		(0 "F.Cu" signal)
		(2 "B.Cu" signal)
		(25 "Edge.Cuts" user)
		(31 "F.CrtYd" user "F.Courtyard")
		(35 "F.Fab" user)
		(5 "F.SilkS" user "F.Silkscreen")
		(1 "F.Mask" user)
		(13 "F.Paste" user)
	)
	(setup (pad_to_mask_clearance 0))
	(net 0 "")
)
"#;

const NETLIST: &str = r#"(export (version "E")
  (components
    (comp (ref "R1") (value "10k") (footprint "Resistor_SMD:R_0603_1608Metric"))
    (comp (ref "R2") (value "1k") (footprint "Resistor_SMD:R_0603_1608Metric")))
  (nets
    (net (code "1") (name "VCC") (node (ref "R1") (pin "1")))
    (net (code "2") (name "MID") (node (ref "R1") (pin "2")) (node (ref "R2") (pin "1")))
    (net (code "3") (name "GND") (node (ref "R2") (pin "2")))))
"#;

/// A temporary directory, removed when the guard is dropped (also on a failing assertion).
struct Scratch(PathBuf);

impl Scratch {
    fn new(tag: &str) -> Scratch {
        let d = std::env::temp_dir().join(format!("ticad-structure-ops-{tag}-{}", std::process::id()));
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

fn have_kicad_libs() -> bool {
    Path::new("/usr/share/kicad/footprints/Resistor_SMD.pretty/R_0603_1608Metric.kicad_mod").exists()
}

/// The board file and the project file as a save writes them now.
fn saved(e: &mut Engine, board: &Path) -> (Vec<u8>, Vec<u8>) {
    e.save(None).unwrap();
    let pro = std::fs::read(board.with_extension("kicad_pro")).unwrap_or_default();
    (std::fs::read(board).unwrap(), pro)
}

/// A project file with one netclass, as KiCad writes it (two-space JSON, final newline).
const PROJECT: &str = r#"{
  "meta": {
    "filename": "b.kicad_pro",
    "version": 3
  },
  "net_settings": {
    "classes": [
      {
        "name": "Default",
        "clearance": 0.2,
        "track_width": 0.25,
        "via_diameter": 0.6,
        "via_drill": 0.3,
        "priority": 2147483647
      }
    ],
    "meta": {
      "version": 4
    }
  }
}
"#;

// req: REQ_UI_174
#[test]
fn req_ui_174_structural_edits_undo_and_redo() {
    if !have_kicad_libs() {
        eprintln!("KiCad footprint libraries not installed; skipping");
        return;
    }
    let d = Scratch::new("undo");
    let board = d.0.join("b.kicad_pcb");
    std::fs::write(&board, BLANK).unwrap();
    std::fs::write(board.with_extension("kicad_pro"), PROJECT).unwrap();
    std::fs::write(d.0.join("b.net"), NETLIST).unwrap();
    let mut e = Engine::new();
    e.open(&board).unwrap();

    // Each edit in turn, with the saved files after it: states[i] is the state after edit i.
    let mut states = vec![saved(&mut e, &board)];
    e.set_outline(Outline::Rect { x0: 0.0, y0: 0.0, x1: 30.0, y1: 20.0, r: 1.0 }).unwrap();
    states.push(saved(&mut e, &board));
    e.import_netlist_with(&d.0.join("b.net"), &[]).unwrap();
    states.push(saved(&mut e, &board));
    e.add_zone(Some("GND"), &["F.Cu".to_owned()], None, &ZoneSettings::default()).unwrap();
    states.push(saved(&mut e, &board));
    e.set_netclass("power", &NetclassSettings::parse(&["clearance=0.3", "width=0.4", "nets=VCC,MID"]).unwrap()).unwrap();
    states.push(saved(&mut e, &board));
    e.set_zone("GND", &ZoneSettings::parse(&["clearance=0.3"]).unwrap()).unwrap();
    states.push(saved(&mut e, &board));
    assert_ne!(states[0], states[5], "the edits changed the files");
    assert_ne!(states[3].1, states[4].1, "the net class edit changed the project file");

    // Each edit is exactly one undo step: one undo gives back the state before it.
    for i in (0..5).rev() {
        assert_eq!(e.undo().unwrap(), "undone");
        assert!(saved(&mut e, &board) == states[i], "one undo gives back the state before edit {}", i + 1);
    }
    assert_eq!(e.undo().unwrap(), "nothing to undo", "no undo step is left over the original board");
    // Redo forward, each one step, to the same end files.
    for (i, state) in states.iter().enumerate().skip(1) {
        assert_eq!(e.redo().unwrap(), "redone");
        assert!(saved(&mut e, &board) == *state, "one redo gives back the state after edit {i}");
    }
    assert_eq!(e.redo().unwrap(), "nothing to redo");
}

// A KiCad 6/7 library footprint gives its designator as `fp_text reference`: the placed footprint
// shows one designator, not that text and a second Reference field.
#[test]
fn fp_text_reference_is_the_only_designator() {
    let d = Scratch::new("fptext");
    let lib = d.0.join("Test.pretty");
    std::fs::create_dir_all(&lib).unwrap();
    std::fs::write(
        lib.join("Thing.kicad_mod"),
        r#"(footprint "Thing" (version 20171130) (generator pcbnew) (layer "F.Cu")
  (fp_text reference "REF**" (at 0 -1.5) (layer "F.SilkS") (effects (font (size 1 1) (thickness 0.15))))
  (fp_text value "Thing" (at 0 1.5) (layer "F.Fab") (effects (font (size 1 1) (thickness 0.15))))
  (pad "1" smd rect (at -0.8 0) (size 0.8 0.9) (layers "F.Cu" "F.Paste" "F.Mask"))
  (pad "2" smd rect (at 0.8 0) (size 0.8 0.9) (layers "F.Cu" "F.Paste" "F.Mask")))
"#,
    )
    .unwrap();
    let netlist = d.0.join("b.net");
    std::fs::write(&netlist, NETLIST.replace("Resistor_SMD:R_0603_1608Metric", "Test:Thing")).unwrap();
    let board = d.0.join("b.kicad_pcb");
    std::fs::write(&board, BLANK).unwrap();
    let mut e = Engine::new();
    e.open(&board).unwrap();
    e.import_netlist_with(&netlist, std::slice::from_ref(&d.0)).unwrap();
    let b = e.board().unwrap();
    let fp = b.footprints.iter().find(|f| f.reference == "R1").expect("R1 is placed");
    let shown = fp.fields.iter().filter(|f| f.name == "Reference" && f.visible).count()
        + fp.graphics.iter().filter(|g| matches!(&g.geom, GraphicGeom::Text { item, .. } if item.text == "R1")).count();
    assert_eq!(shown, 1, "one designator is shown for R1");
}
