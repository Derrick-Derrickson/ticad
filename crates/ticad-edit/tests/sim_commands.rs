//! The `sim.set_*` commands store what they are given with the design (T4.022, ARCH_SIG_005).

use ticad_dsl::exec_line;
use ticad_engine::Engine;
use ticad_signal::simsetup::SimSetup;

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
    (pad "2" smd rect (at 2 0) (size 1 1) (layers "F.Cu") (net 2 "RET") (uuid "pad-2"))
    (pad "2" smd rect (at 4 0) (size 1 1) (layers "F.Cu") (net 2 "RET") (uuid "pad-3")))
)
"#;

#[test]
fn sim_commands_store_their_arguments_with_the_design() {
    let dir = std::env::temp_dir().join(format!("ticad-simcmd-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("board.kicad_pcb");
    std::fs::write(&path, BOARD).unwrap();

    let mut e = Engine::new();
    e.open(&path).unwrap();
    for line in [
        "sim.set_port P1 U1.1 75 U1.2",
        "sim.set_port P2 U1.1",
        "sim.set_source VIN U1.1 -5 U1.2",
        "sim.set_sink LOAD U1.2/2 0.25",
        "sim.set_model U1 models/fake.ibs fake_part",
        "sim.set_power U1 0.75",
        "sim.set_current SIG 1.5",
        "sim.set_port P2 none",
    ] {
        let r = exec_line(&mut e, line).expect("a command").reply;
        assert!(!r.is_error, "{line}: {}", r.text);
    }
    for line in ["sim.set_port P3 U1.9", "sim.set_source V2 U1.1", "sim.set_sink L2 U1.1", "sim.set_current NOPE 1", "sim.set_sink NONE none"] {
        assert!(exec_line(&mut e, line).expect("a command").reply.is_error, "{line} was accepted");
    }
    e.save(None).unwrap();

    let mut reopened = Engine::new();
    reopened.open(&path).unwrap();
    let s = SimSetup::from_board(reopened.board().unwrap()).unwrap();
    let _ = std::fs::remove_dir_all(&dir);

    assert_eq!(s.ports.len(), 1);
    let port = &s.ports[0];
    assert_eq!((port.name.as_str(), port.pad.uuid.as_str(), port.impedance), ("P1", "pad-1", 75.0));
    assert_eq!(port.reference.as_ref().unwrap().uuid, "pad-2");
    let source = &s.sources[0];
    assert_eq!((source.name.as_str(), source.pad.uuid.as_str(), source.voltage), ("VIN", "pad-1", -5.0));
    assert_eq!(source.reference.as_ref().unwrap().uuid, "pad-2");
    let sink = &s.sinks[0];
    assert_eq!((sink.name.as_str(), sink.pad.uuid.as_str(), sink.current), ("LOAD", "pad-3", 0.25));
    assert!(sink.reference.is_none());
    assert_eq!((s.models[0].file.as_str(), s.models[0].model.as_str()), ("models/fake.ibs", "fake_part"));
    assert_eq!(s.power[0].watts, 0.75);
    assert_eq!((s.currents[0].net.as_str(), s.currents[0].amps), ("SIG", 1.5));
}
