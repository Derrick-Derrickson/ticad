//! T1.086: a changed pad-to-die length is written to the footprint's extension property on save,
//! and a cleared one is removed.
use std::path::Path;
use ticad_core::*;
use ticad_model::*;

const BOARD: &str = r#"(kicad_pcb (version 20240108) (generator "test") (generator_version "8.0")
  (general (thickness 1.6))
  (paper "A4")
  (layers (0 "F.Cu" signal) (2 "B.Cu" signal) (44 "Edge.Cuts" user))
  (net 0 "") (net 1 "A")
  (footprint "L:R" (layer "F.Cu") (uuid "11111111-1111-1111-1111-111111111111") (at 10 10)
    (fp_text reference "R1" (at 0 0) (layer "F.SilkS"))
    (property "ticad:pad_to_die.21111111-1111-1111-1111-111111111112" "1500000nm")
    (pad "1" smd rect (at 0 0 0) (size 1 1) (layers "F.Cu") (net 1 "A") (uuid "21111111-1111-1111-1111-111111111112"))
    (pad "2" smd rect (at 2 0 0) (size 1 1) (layers "F.Cu") (uuid "21111111-1111-1111-1111-111111111113")))
)
"#;

const KEY: &str = "ticad:pad_to_die.21111111-1111-1111-1111-111111111112";

fn tmp(name: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join("ticad_pad_to_die_save");
    std::fs::create_dir_all(&d).unwrap();
    d.join(name)
}

fn pad_to_die_of(path: &Path) -> Option<Nm> {
    let (b, _) = ticad_model::load(path).unwrap();
    b.footprints[0].pads[0].pad_to_die
}

#[test]
fn changed_pad_to_die_survives_save_reload_and_cleared_one_is_removed() {
    let src = tmp("in.kicad_pcb");
    std::fs::write(&src, BOARD).unwrap();
    let mut s = Session::open(&src).unwrap();
    assert_eq!(s.board.footprints[0].pads[0].pad_to_die, Some(1_500_000));

    // Change the length (no operation sets it yet; the board is edited directly and the save
    // writes the difference against the file as opened).
    s.board.footprints[0].pads[0].pad_to_die = Some(2_250_000);
    let out = tmp("changed.kicad_pcb");
    s.save(Some(&out)).unwrap();
    let text = std::fs::read_to_string(&out).unwrap();
    assert!(text.contains(&format!("\"{KEY}\" \"2250000nm\"")), "{text}");
    assert_eq!(pad_to_die_of(&out), Some(2_250_000));

    // Clear it: the property is removed, and the reload has no length.
    let mut s2 = Session::open(&out).unwrap();
    s2.board.footprints[0].pads[0].pad_to_die = None;
    let cleared = tmp("cleared.kicad_pcb");
    s2.save(Some(&cleared)).unwrap();
    let text = std::fs::read_to_string(&cleared).unwrap();
    assert!(!text.contains(KEY), "{text}");
    assert_eq!(pad_to_die_of(&cleared), None);
}
