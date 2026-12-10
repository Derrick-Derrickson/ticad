//! Acceptance and unit tests for T2.551: pin and gate swap (REQ_LIB_161, REQ_LIB_162).

use std::path::PathBuf;
use ticad_core::Op;
use ticad_engine::eco::BackAnnotationKind;
use ticad_engine::Engine;
use ticad_model::padstack::Padstack;
use ticad_model::{
    DrillInfo, Item, LayerId, Point, Track, TrackGeom, UnusedLayers, Via,
};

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

const QUAD_FP: &str = r#"(footprint "SOIC14"
	(layer "F.Cu")
	(pad "1" smd rect (at -3.0 -2.0) (size 0.6 0.8) (layers "F.Cu" "F.Paste" "F.Mask"))
	(pad "2" smd rect (at -3.0 -0.7) (size 0.6 0.8) (layers "F.Cu" "F.Paste" "F.Mask"))
	(pad "3" smd rect (at -3.0 0.7) (size 0.6 0.8) (layers "F.Cu" "F.Paste" "F.Mask"))
	(pad "4" smd rect (at -3.0 2.0) (size 0.6 0.8) (layers "F.Cu" "F.Paste" "F.Mask"))
	(pad "5" smd rect (at 3.0 2.0) (size 0.6 0.8) (layers "F.Cu" "F.Paste" "F.Mask"))
	(pad "6" smd rect (at 3.0 0.7) (size 0.6 0.8) (layers "F.Cu" "F.Paste" "F.Mask"))
	(pad "7" smd rect (at 3.0 -0.7) (size 0.6 0.8) (layers "F.Cu" "F.Paste" "F.Mask"))
	(pad "8" smd rect (at 3.0 -2.0) (size 0.6 0.8) (layers "F.Cu" "F.Paste" "F.Mask"))
)
"#;

const TWO_PAD_FP: &str = r#"(footprint "R_0603"
	(layer "F.Cu")
	(pad "1" smd rect (at -0.8 0) (size 0.8 0.9) (layers "F.Cu" "F.Paste" "F.Mask"))
	(pad "2" smd rect (at 0.8 0) (size 0.8 0.9) (layers "F.Cu" "F.Paste" "F.Mask"))
)
"#;

const NETLIST_WITH_SWAPS: &str = r#"(export (version "E")
  (components
    (comp (ref "U1") (value "74HC00") (footprint "Custom:SOIC14")
      (libsource (lib "Logic") (part "74HC00"))
      (sheetpath (names "/") (tstamps "/")) (tstamps "1001"))
    (comp (ref "R1") (value "10k") (footprint "Custom:R_0603")
      (libsource (lib "Device") (part "R"))
      (sheetpath (names "/") (tstamps "/")) (tstamps "1002")))
  (libparts
    (libpart (lib "Logic") (part "74HC00")
      (pins
        (pin (num "1") (name "A1") (type "input") (swap_group "IN_A"))
        (pin (num "2") (name "B1") (type "input") (swap_group "IN_A"))
        (pin (num "3") (name "Y1") (type "output"))
        (pin (num "4") (name "A2") (type "input") (swap_group "IN_B"))
        (pin (num "5") (name "B2") (type "input") (swap_group "IN_B"))
        (pin (num "6") (name "Y2") (type "output"))
        (pin (num "7") (name "GND") (type "power_in"))
        (pin (num "8") (name "VCC") (type "power_in")))
      (swap_groups
        (gate "A" "1" "2" "3")
        (gate "B" "4" "5" "6")))
    (libpart (lib "Device") (part "R")
      (pins
        (pin (num "1") (name "1") (type "passive") (swap_group "R"))
        (pin (num "2") (name "2") (type "passive") (swap_group "R")))))
  (nets
    (net (code "1") (name "SIG_1") (node (ref "U1") (pin "1")))
    (net (code "2") (name "SIG_2") (node (ref "U1") (pin "2")))
    (net (code "3") (name "OUT_1") (node (ref "U1") (pin "3")))
    (net (code "4") (name "SIG_4") (node (ref "U1") (pin "4")))
    (net (code "5") (name "SIG_5") (node (ref "U1") (pin "5")))
    (net (code "6") (name "OUT_2") (node (ref "U1") (pin "6")))
    (net (code "7") (name "GND") (node (ref "U1") (pin "7")) (node (ref "R1") (pin "1")))
    (net (code "8") (name "VCC") (node (ref "U1") (pin "8")) (node (ref "R1") (pin "2"))))
)
"#;

struct Scratch(PathBuf);

impl Scratch {
    fn new(tag: &str) -> Scratch {
        let d = std::env::temp_dir().join(format!("ticad-swap-{tag}-{}", std::process::id()));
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

fn setup_board(tag: &str) -> (Scratch, Engine) {
    let s = Scratch::new(tag);
    let lib = s.0.join("libs").join("Custom.pretty");
    std::fs::create_dir_all(&lib).unwrap();
    std::fs::write(lib.join("SOIC14.kicad_mod"), QUAD_FP).unwrap();
    std::fs::write(lib.join("R_0603.kicad_mod"), TWO_PAD_FP).unwrap();
    let pcb = s.0.join("board.kicad_pcb");
    std::fs::write(&pcb, BLANK).unwrap();
    let net_path = s.0.join("board.net");
    std::fs::write(&net_path, NETLIST_WITH_SWAPS).unwrap();

    let mut e = Engine::new();
    e.open(&pcb).unwrap();
    e.import_netlist_with(&net_path, &[s.0.join("libs")]).unwrap();
    e.apply(vec![Op::PlaceFootprint {
        reference: "R1".into(),
        pos: Point::mm(20.0, 0.0),
        angle: 0.0,
    }])
    .unwrap();
    (s, e)
}

fn add_track(e: &mut Engine, net_name: &str, a: Point, b: Point, uuid: &str) {
    let net_id = e.board().unwrap().net(net_name).unwrap();
    e.apply(vec![Op::AddTrack(Track {
        geom: TrackGeom::Segment { a, b },
        width: Point::mm(0.25, 0.0).x,
        layer: LayerId::F_CU,
        net: net_id,
        locked: false,
        uuid: uuid.into(),
    })])
    .unwrap();
}

fn add_via(e: &mut Engine, net_name: &str, pos: Point, uuid: &str) {
    let net_id = e.board().unwrap().net(net_name).unwrap();
    e.apply(vec![Op::AddVia(Via {
        pos,
        size: Point::mm(0.6, 0.0).x,
        drill: Point::mm(0.3, 0.0).x,
        layers: (LayerId::F_CU, LayerId::B_CU),
        unused: UnusedLayers::default(),
        padstack: Padstack::default(),
        net: net_id,
        locked: false,
        uuid: uuid.into(),
        drill_info: DrillInfo::default(),
    })])
    .unwrap();
}

fn pad_pos(e: &Engine, reference: &str, pad_num: &str) -> Point {
    let b = e.board().unwrap();
    let fp = b.footprints.iter().find(|f| f.reference == reference).unwrap();
    fp.pads.iter().find(|p| p.number == pad_num).unwrap().pos
}

fn pad_net(e: &Engine, reference: &str, pad_num: &str) -> String {
    let b = e.board().unwrap();
    let fp = b.footprints.iter().find(|f| f.reference == reference).unwrap();
    let pad = fp.pads.iter().find(|p| p.number == pad_num).unwrap();
    b.net_name(pad.net).to_owned()
}

fn track_net(e: &Engine, uuid: &str) -> String {
    let b = e.board().unwrap();
    let t = b.tracks.iter().find(|t| t.uuid == uuid).unwrap();
    b.net_name(t.net).to_owned()
}

fn via_net(e: &Engine, uuid: &str) -> String {
    let b = e.board().unwrap();
    let v = b.vias.iter().find(|v| v.uuid == uuid).unwrap();
    b.net_name(v.net).to_owned()
}

// req: REQ_LIB_161
#[test]
fn req_lib_161_equivalent_pins_swapped_and_copper_nets_updated() {
    let (_s, mut e) = setup_board("pin_swap");
    let p1 = pad_pos(&e, "U1", "1");
    let p2 = pad_pos(&e, "U1", "2");
    let fan1 = Point::new(p1.x - Point::mm(2.0, 0.0).x, p1.y);
    let fan2 = Point::new(p2.x - Point::mm(2.0, 0.0).x, p2.y);

    add_track(&mut e, "SIG_1", p1, fan1, "trk-1");
    add_via(&mut e, "SIG_1", fan1, "via-1");
    add_track(&mut e, "SIG_2", p2, fan2, "trk-2");

    let msg = e.swap_pins("U1.1", "U1.2").unwrap();
    assert!(msg.contains("U1.1") && msg.contains("U1.2"), "{msg}");

    assert_eq!(pad_net(&e, "U1", "1"), "SIG_2");
    assert_eq!(pad_net(&e, "U1", "2"), "SIG_1");
    assert_eq!(track_net(&e, "trk-1"), "SIG_2");
    assert_eq!(via_net(&e, "via-1"), "SIG_2");
    assert_eq!(track_net(&e, "trk-2"), "SIG_1");

    // No DRC shorts created by the swap.
    let violations = e.drc_violations(None).unwrap();
    let shorts: Vec<_> = violations
        .iter()
        .filter(|v| v.key().to_string().contains("short"))
        .collect();
    assert!(shorts.is_empty(), "unexpected shorts after pin swap: {shorts:?}");

    // Undo restores nets, copper, and removes the swap log entry.
    e.undo().unwrap();
    assert_eq!(pad_net(&e, "U1", "1"), "SIG_1");
    assert_eq!(pad_net(&e, "U1", "2"), "SIG_2");
    assert_eq!(track_net(&e, "trk-1"), "SIG_1");
    assert_eq!(via_net(&e, "via-1"), "SIG_1");
    assert_eq!(track_net(&e, "trk-2"), "SIG_2");
    assert!(e.board().unwrap().swap_log.is_empty());
}

// req: REQ_LIB_162
#[test]
fn req_lib_162_equivalent_gates_swapped_and_copper_nets_updated() {
    let (_s, mut e) = setup_board("gate_swap");
    let p1 = pad_pos(&e, "U1", "1");
    let p3 = pad_pos(&e, "U1", "3");
    let p4 = pad_pos(&e, "U1", "4");
    let fan1 = Point::new(p1.x - Point::mm(2.0, 0.0).x, p1.y);
    let fan3 = Point::new(p3.x - Point::mm(2.0, 0.0).x, p3.y);
    let fan4 = Point::new(p4.x - Point::mm(2.0, 0.0).x, p4.y);

    add_track(&mut e, "SIG_1", p1, fan1, "trk-g1");
    add_track(&mut e, "OUT_1", p3, fan3, "trk-g3");
    add_track(&mut e, "SIG_4", p4, fan4, "trk-g4");

    let msg = e.swap_gates("U1", "A", "B").unwrap();
    assert!(msg.contains("U1") && msg.contains("A") && msg.contains("B"), "{msg}");

    assert_eq!(pad_net(&e, "U1", "1"), "SIG_4");
    assert_eq!(pad_net(&e, "U1", "2"), "SIG_5");
    assert_eq!(pad_net(&e, "U1", "3"), "OUT_2");
    assert_eq!(pad_net(&e, "U1", "4"), "SIG_1");
    assert_eq!(pad_net(&e, "U1", "5"), "SIG_2");
    assert_eq!(pad_net(&e, "U1", "6"), "OUT_1");

    assert_eq!(track_net(&e, "trk-g1"), "SIG_4");
    assert_eq!(track_net(&e, "trk-g3"), "OUT_2");
    assert_eq!(track_net(&e, "trk-g4"), "SIG_1");

    let violations = e.drc_violations(None).unwrap();
    let shorts: Vec<_> = violations
        .iter()
        .filter(|v| v.key().to_string().contains("short"))
        .collect();
    assert!(shorts.is_empty(), "unexpected shorts after gate swap: {shorts:?}");

    e.undo().unwrap();
    assert_eq!(pad_net(&e, "U1", "1"), "SIG_1");
    assert_eq!(pad_net(&e, "U1", "4"), "SIG_4");
    assert_eq!(track_net(&e, "trk-g1"), "SIG_1");
    assert!(e.board().unwrap().swap_log.is_empty());
}

#[test]
fn swap_outside_group_refused() {
    let (_s, mut e) = setup_board("refuse");

    // Pins 1 (IN_A) and 3 (output, no group) are not in the same swap group.
    let err = e.swap_pins("U1.1", "U1.3").unwrap_err();
    assert!(err.0.contains("swap group"), "{err}");

    // Pins 1 (IN_A) and 4 (IN_B) are in different pin swap groups.
    let err = e.swap_pins("U1.1", "U1.4").unwrap_err();
    assert!(err.0.contains("swap group"), "{err}");

    // Unknown gate name is refused.
    let err = e.swap_gates("U1", "A", "C").unwrap_err();
    assert!(err.0.contains("gate") || err.0.contains("swap group"), "{err}");

    // Board unchanged.
    assert_eq!(pad_net(&e, "U1", "1"), "SIG_1");
    assert!(e.board().unwrap().swap_log.is_empty());
}

#[test]
fn swap_appears_in_back_annotation() {
    let (_s, mut e) = setup_board("back_annot");
    e.swap_pins("U1.1", "U1.2").unwrap();
    e.swap_gates("U1", "A", "B").unwrap();

    let cl = e.back_annotation().unwrap();
    assert!(
        cl.changes.iter().any(|c| matches!(
            &c.kind,
            BackAnnotationKind::PinSwap { reference, pin_a, pin_b, .. }
            if reference == "U1" && pin_a == "1" && pin_b == "2"
        )),
        "expected pin swap in back-annotation: {:?}",
        cl.changes
    );
    assert!(
        cl.changes.iter().any(|c| matches!(
            &c.kind,
            BackAnnotationKind::GateSwap { reference, gate_a, gate_b, .. }
            if reference == "U1" && gate_a == "A" && gate_b == "B"
        )),
        "expected gate swap in back-annotation: {:?}",
        cl.changes
    );

    // Undoing the gate swap removes only the gate swap log entry.
    e.undo().unwrap();
    let cl_undo = e.back_annotation().unwrap();
    assert!(!cl_undo
        .changes
        .iter()
        .any(|c| matches!(&c.kind, BackAnnotationKind::GateSwap { .. })));
    assert!(cl_undo
        .changes
        .iter()
        .any(|c| matches!(&c.kind, BackAnnotationKind::PinSwap { .. })));
}

#[test]
fn footprint_property_swap_groups_work_without_netlist() {
    let (_s, mut e) = setup_board("fp_props");
    // Give U1 pads 7,8 a pin_swap_groups property on the footprint itself.
    let mut fp = e.board().unwrap().footprint("U1").unwrap().clone();
    fp.set_prop("pin_swap_groups", "7,8");
    e.apply(vec![Op::Replace(Item::Footprint(fp))]).unwrap();

    e.swap_pins("U1.7", "U1.8").unwrap();
    assert_eq!(pad_net(&e, "U1", "7"), "VCC");
    assert_eq!(pad_net(&e, "U1", "8"), "GND");
}

#[test]
fn copper_reaching_other_pad_is_reported_and_not_shorted() {
    let (_s, mut e) = setup_board("other_pad");
    let p_u1_7 = pad_pos(&e, "U1", "7");
    let p_r1_1 = pad_pos(&e, "R1", "1");
    add_track(&mut e, "GND", p_u1_7, p_r1_1, "trk-gnd");

    let mut fp = e.board().unwrap().footprint("U1").unwrap().clone();
    fp.set_prop("pin_swap_groups", "7,8");
    e.apply(vec![Op::Replace(Item::Footprint(fp))]).unwrap();

    let msg = e.swap_pins("U1.7", "U1.8").unwrap();
    assert!(
        msg.contains("R1.1") || msg.contains("could not be re-netted"),
        "expected warning about copper reaching R1.1: {msg}"
    );
    // Track between U1.7 and R1.1 must not be re-netted to VCC (which would short to R1.1).
    assert_eq!(track_net(&e, "trk-gnd"), "GND");
}
