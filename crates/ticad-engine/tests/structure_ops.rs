//! Structural edits (netlist import, outline, zone add and change) are operations: each one is
//! an undo step, and undoing and redoing them gives back the same saved file, byte for byte.
use std::path::{Path, PathBuf};
use ticad_engine::structure::ZoneSettings;
use ticad_engine::{Engine, Outline};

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

/// The board file as a save writes it now.
fn saved(e: &mut Engine, board: &Path) -> Vec<u8> {
    e.save(None).unwrap();
    std::fs::read(board).unwrap()
}

/// Undo (or redo) until the saved file equals `want`; at most a few steps, since one edit can be
/// two commits (a zone is added, then filled).
fn step_until(e: &mut Engine, board: &Path, want: &[u8], redo: bool) {
    for _ in 0..4 {
        if saved(e, board) == want {
            return;
        }
        let r = if redo { e.redo() } else { e.undo() }.unwrap();
        assert!(r == "undone" || r == "redone", "{r}");
    }
    assert!(saved(e, board) == want, "after stepping {} the saved file differs", if redo { "forward" } else { "back" });
}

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
    std::fs::write(d.0.join("b.net"), NETLIST).unwrap();
    let mut e = Engine::new();
    e.open(&board).unwrap();

    // Each edit in turn, with the saved file after it: states[i] is the file after edit i.
    let mut states = vec![saved(&mut e, &board)];
    e.set_outline(Outline::Rect { x0: 0.0, y0: 0.0, x1: 30.0, y1: 20.0, r: 1.0 }).unwrap();
    states.push(saved(&mut e, &board));
    e.import_netlist_with(&d.0.join("b.net"), &[]).unwrap();
    states.push(saved(&mut e, &board));
    // The netlist import is exactly one undo step: one undo gives the outline state back, one
    // redo the imported board.
    assert_eq!(e.undo().unwrap(), "undone");
    assert!(saved(&mut e, &board) == states[1], "one undo reverts the whole import");
    assert_eq!(e.redo().unwrap(), "redone");
    assert!(saved(&mut e, &board) == states[2], "one redo restores the whole import");
    e.add_zone(Some("GND"), &["F.Cu".to_owned()], None, &ZoneSettings::default()).unwrap();
    states.push(saved(&mut e, &board));
    e.set_zone("GND", &ZoneSettings::parse(&["clearance=0.3"]).unwrap()).unwrap();
    states.push(saved(&mut e, &board));
    assert_ne!(states[0], states[4], "the edits changed the file");

    // Undo each in turn back to the original board, then redo forward to the same end file.
    for i in (0..4).rev() {
        step_until(&mut e, &board, &states[i], false);
    }
    assert_eq!(e.undo().unwrap(), "nothing to undo", "no undo step is left over the original board");
    for i in 1..=4 {
        step_until(&mut e, &board, &states[i], true);
    }
    assert_eq!(e.redo().unwrap(), "nothing to redo");
    assert!(saved(&mut e, &board) == states[4], "the end file is the same after redo");
}
