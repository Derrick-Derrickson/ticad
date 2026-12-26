//! Simulation setup records stored with the design (T4.022, ARCH_SIG_005).

use ticad_core::ops::{Op, apply};
use ticad_core::save::update_tree;
use ticad_model::{Board, Value, read};
use ticad_signal::simsetup::{SETTING_PATH, SimSetup};

const BOARD: &str = r#"(kicad_pcb (version 20240108) (generator "pcbnew")
  (general (thickness 1.6))
  (paper "A4")
  (layers (0 "F.Cu" signal) (2 "B.Cu" signal) (44 "Edge.Cuts" user))
  (net 0 "")
  (net 1 "SIG")
  (net 2 "RET")
  (footprint "Lib:Two" (layer "F.Cu") (uuid "fp-1") (at 0 0)
    (property "Reference" "U1" (at 0 0) (layer "F.Cu"))
    (pad "1" smd rect (at 0 0) (size 1 1) (layers "F.Cu") (net 1 "SIG") (uuid "pad-1"))
    (pad "2" smd rect (at 2 0) (size 1 1) (layers "F.Cu") (net 2 "RET") (uuid "pad-2")))
)
"#;

fn full(board: &Board) -> SimSetup {
    let mut s = SimSetup::default();
    s.set_port(board, "P1", "U1.1", Some("U1.2"), 50.0).unwrap();
    s.set_source(board, "VIN", "U1.1", Some("U1.2"), 3.3).unwrap();
    s.set_sink(board, "LOAD", "U1.2", None, 0.25).unwrap();
    s.set_model(board, "U1", "models/fake.ibs", "fake_part").unwrap();
    s.set_power(board, "U1", 0.75).unwrap();
    s.set_current(board, "SIG", 1.5).unwrap();
    s
}

#[test]
fn simsetup_round_trips_with_design() {
    let tree = ticad_sexpr::parse(BOARD).unwrap();
    let orig = read::from_sexpr(&tree).unwrap();
    assert_eq!(SimSetup::from_board(&orig).unwrap(), SimSetup::default());

    let setup = full(&orig);
    let mut board = orig.clone();
    let undo = apply(&mut board, Op::SetSetting { path: SETTING_PATH.into(), value: Value::Str(setup.to_text()) }).unwrap();
    let saved = update_tree(&tree, &orig, &board);
    let text = ticad_sexpr::to_compact(&saved);
    assert!(text.contains("ticad:sim_setup"), "{text}");
    let reread = read::from_sexpr(&ticad_sexpr::parse(&text).unwrap()).unwrap();
    assert_eq!(SimSetup::from_board(&reread).unwrap(), setup);

    // Undo empties the setup, and the property leaves the file.
    let before_undo = board.clone();
    apply(&mut board, undo).unwrap();
    let cleared = ticad_sexpr::to_compact(&update_tree(&saved, &before_undo, &board));
    assert!(!cleared.contains("ticad:sim_setup"), "{cleared}");
}

#[test]
fn simsetup_follows_a_renamed_footprint() {
    let board = read::from_sexpr(&ticad_sexpr::parse(BOARD).unwrap()).unwrap();
    let text = full(&board).to_text();
    let mut renamed = read::from_sexpr(&ticad_sexpr::parse(&BOARD.replace("\"U1\"", "\"U7\"")).unwrap()).unwrap();
    renamed.sim_setup = text;
    let s = SimSetup::from_board(&renamed).unwrap();
    assert_eq!(s.ports[0].pad.reference, "U7");
    assert_eq!(s.sinks[0].pad.reference, "U7");
    assert_eq!(s.models[0].component.reference, "U7");
    assert_eq!(s.power[0].component.reference, "U7");
}

#[test]
fn simsetup_replaces_removes_and_refuses() {
    let board = read::from_sexpr(&ticad_sexpr::parse(BOARD).unwrap()).unwrap();
    let mut s = full(&board);
    s.set_port(&board, "P1", "U1.2", None, 75.0).unwrap();
    assert_eq!((s.ports.len(), s.ports[0].pad.number.as_str(), s.ports[0].impedance), (1, "2", 75.0));

    assert!(s.set_port(&board, "P2", "U9.1", None, 50.0).is_err());
    assert!(s.set_port(&board, "P2", "U1.1", None, 0.0).is_err());
    assert!(s.set_port(&board, " ", "U1.1", None, 50.0).is_err());
    assert!(s.set_source(&board, "V2", "U1.1", None, f64::NAN).is_err());
    assert!(s.set_sink(&board, "L2", "U1.1", None, -1.0).is_err());
    assert!(s.set_power(&board, "U1", -0.5).is_err());
    assert!(s.set_current(&board, "NOPE", 1.0).is_err());

    s.remove_port("P1").unwrap();
    s.remove_source("VIN").unwrap();
    s.remove_sink("LOAD").unwrap();
    s.remove_model(&board, "U1").unwrap();
    s.set_power(&board, "U1", 0.0).unwrap();
    s.set_current(&board, "SIG", 0.0).unwrap();
    assert_eq!(s, SimSetup::default());
    assert_eq!(s.to_text(), "");
    assert!(s.remove_port("P1").is_err());

    let mut broken = board.clone();
    broken.sim_setup = "not json".into();
    assert!(SimSetup::from_board(&broken).is_err());
}

#[test]
fn simsetup_replacement_part_takes_over_a_deleted_record() {
    let board = read::from_sexpr(&ticad_sexpr::parse(BOARD).unwrap()).unwrap();
    let text = full(&board).to_text();
    // U1 is deleted and another footprint is placed with the same reference.
    let mut replaced = read::from_sexpr(&ticad_sexpr::parse(&BOARD.replace("fp-1", "fp-2")).unwrap()).unwrap();
    replaced.sim_setup = text;
    let mut s = SimSetup::from_board(&replaced).unwrap();
    s.set_power(&replaced, "U1", 2.0).unwrap();
    s.set_model(&replaced, "U1", "models/other.ibs", "").unwrap();
    assert_eq!((s.power.len(), s.power[0].watts, s.power[0].component.uuid.as_str()), (1, 2.0, "fp-2"));
    assert_eq!((s.models.len(), s.models[0].file.as_str()), (1, "models/other.ibs"));
}
