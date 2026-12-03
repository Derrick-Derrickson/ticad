//! Tests for T2.451: back-annotation change list, swap log interface, and documented text form.

use std::path::PathBuf;
use ticad_core::ops::ItemRef;
use ticad_core::Op;
use ticad_engine::eco::{
    append_swap_op, back_annotation, BackAnnotationKind,
};
use ticad_engine::structure::read_netlist;
use ticad_engine::Engine;
use ticad_model::swap_log::{SwapKind, SwapLogEntry};
use ticad_model::{Item, ItemKind};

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

const CUSTOM_FP: &str = r#"(footprint "FP"
	(layer "F.Cu")
	(pad "1" smd rect (at -0.8 0) (size 0.8 0.9) (layers "F.Cu" "F.Paste" "F.Mask"))
	(pad "2" smd rect (at 0.8 0) (size 0.8 0.9) (layers "F.Cu" "F.Paste" "F.Mask"))
)
"#;

const NETLIST: &str = r#"(export (version "E")
  (components
    (comp (ref "R1") (value "10k") (footprint "Custom:FP")
      (property (name "MPN") (value "RC0603FR-0710KL"))
      (sheetpath (names "/") (tstamps "/")) (tstamps "1001"))
    (comp (ref "U1") (value "74HC00") (footprint "Custom:FP")
      (sheetpath (names "/") (tstamps "/")) (tstamps "1002")))
  (nets
    (net (code "1") (name "VCC") (node (ref "R1") (pin "1")))
    (net (code "2") (name "SIG_A") (node (ref "R1") (pin "2")) (node (ref "U1") (pin "1")))
    (net (code "3") (name "SIG_B") (node (ref "U1") (pin "2"))))
)
"#;

struct Scratch(PathBuf);

impl Scratch {
    fn new(tag: &str) -> Scratch {
        let d = std::env::temp_dir().join(format!("ticad-ba-{tag}-{}", std::process::id()));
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

impl std::ops::Deref for Scratch {
    type Target = PathBuf;
    fn deref(&self) -> &PathBuf {
        &self.0
    }
}

fn setup_board(tag: &str) -> (Scratch, Engine, PathBuf) {
    let d = Scratch::new(tag);
    let lib = d.join("libs").join("Custom.pretty");
    std::fs::create_dir_all(&lib).unwrap();
    std::fs::write(lib.join("FP.kicad_mod"), CUSTOM_FP).unwrap();
    std::fs::write(lib.join("FP_ALT.kicad_mod"), CUSTOM_FP).unwrap();

    let board_path = d.join("b.kicad_pcb");
    std::fs::write(&board_path, BLANK).unwrap();
    let net_path = d.join("b.net");
    std::fs::write(&net_path, NETLIST).unwrap();

    let mut e = Engine::new();
    e.open(&board_path).unwrap();
    e.import_netlist_with(&net_path, &[d.join("libs")]).unwrap();
    (d, e, net_path)
}

#[test]
fn unchanged_board_gives_empty_list() {
    let (_d, e, net_path) = setup_board("unchanged");
    let snap = e.snapshot().unwrap();
    let nl = read_netlist(&net_path).unwrap();
    let cl = back_annotation(&snap, &nl);
    assert!(cl.is_empty(), "expected empty change list, got: {:?}", cl.changes);
    assert!(e.back_annotation().unwrap().is_empty());
}

// req: REQ_LIB_160
#[test]
fn req_lib_160_change_list_covers_reference_footprint_value_fields_nets_and_swaps_and_is_reviewable() {
    let (d, mut e, net_path) = setup_board("req_lib_160");

    // Modify R1: reference, footprint assignment, value, user field, and pad net.
    let mut fp_r1 = e.board().unwrap().footprint("R1").unwrap().clone();
    fp_r1.reference = "R10".into();
    fp_r1.lib_id = "Custom:FP_ALT".into();
    fp_r1.value = "22k".into();
    fp_r1.set_prop("MPN", "RC0603FR-0722KL");
    fp_r1.set_prop("Tolerance", "1%");
    e.apply(vec![
        Op::Replace(Item::Footprint(fp_r1)),
        Op::SetPadNet {
            reference: "R10".into(),
            pad: "1".into(),
            net: "GND".into(),
        },
    ])
    .unwrap();

    // Log a pin swap and a gate swap on U1.
    let pin_swap = SwapLogEntry {
        symbol_path: "/1002".into(),
        reference: "U1".into(),
        kind: SwapKind::Pin {
            pin_a: "1".into(),
            pin_b: "2".into(),
            net_a: "SIG_A".into(),
            net_b: "SIG_B".into(),
        },
    };
    let gate_swap = SwapLogEntry {
        symbol_path: "/1002".into(),
        reference: "U1".into(),
        kind: SwapKind::Gate {
            gate_a: "A".into(),
            gate_b: "B".into(),
            pins: vec![("1".into(), "4".into()), ("2".into(), "5".into())],
        },
    };
    let op1 = append_swap_op(e.board().unwrap(), pin_swap);
    e.apply(vec![op1]).unwrap();
    let op2 = append_swap_op(e.board().unwrap(), gate_swap);
    e.apply(vec![op2]).unwrap();

    let snap = e.snapshot().unwrap();
    let nl = read_netlist(&net_path).unwrap();
    let cl = back_annotation(&snap, &nl);

    assert!(cl.changes.iter().any(|c| c.symbol_path == "/1001"
        && matches!(&c.kind, BackAnnotationKind::Reference { old_ref, new_ref } if old_ref == "R1" && new_ref == "R10")));
    assert!(cl.changes.iter().any(|c| c.symbol_path == "/1001"
        && matches!(&c.kind, BackAnnotationKind::Footprint { old_footprint, new_footprint, .. } if old_footprint == "Custom:FP" && new_footprint == "Custom:FP_ALT")));
    assert!(cl.changes.iter().any(|c| c.symbol_path == "/1001"
        && matches!(&c.kind, BackAnnotationKind::Value { old_value, new_value, .. } if old_value == "10k" && new_value == "22k")));
    assert!(cl.changes.iter().any(|c| c.symbol_path == "/1001"
        && matches!(&c.kind, BackAnnotationKind::Field { name, old_value, new_value, .. } if name == "MPN" && old_value.as_deref() == Some("RC0603FR-0710KL") && new_value == "RC0603FR-0722KL")));
    assert!(cl.changes.iter().any(|c| c.symbol_path == "/1001"
        && matches!(&c.kind, BackAnnotationKind::Field { name, old_value, new_value, .. } if name == "Tolerance" && old_value.is_none() && new_value == "1%")));
    assert!(cl.changes.iter().any(|c| c.symbol_path == "/1001"
        && matches!(&c.kind, BackAnnotationKind::Net { pad, old_net, new_net, .. } if pad == "1" && old_net == "VCC" && new_net == "GND")));
    assert!(cl.changes.iter().any(|c| c.symbol_path == "/1002"
        && matches!(&c.kind, BackAnnotationKind::PinSwap { pin_a, pin_b, .. } if pin_a == "1" && pin_b == "2")));
    assert!(cl.changes.iter().any(|c| c.symbol_path == "/1002"
        && matches!(&c.kind, BackAnnotationKind::GateSwap { gate_a, gate_b, .. } if gate_a == "A" && gate_b == "B")));

    // Reviewable text form and parseable S-expression file form.
    let review = cl.format_review();
    assert!(review.contains("/1001") && review.contains("R10"), "{review}");
    assert!(review.contains("/1002") && review.contains("pin swap"), "{review}");

    let out_file = d.join("back_annot.txt");
    let report = e.back_annotation_report(Some(&out_file)).unwrap();
    assert!(out_file.exists(), "{report}");
    let file_text = std::fs::read_to_string(&out_file).unwrap();
    let parsed = ticad_sexpr::parse(&file_text).unwrap();
    assert_eq!(parsed.head(), Some("ticad_back_annotation"));
    assert!(file_text.contains("(kind \"reference\")"));
    assert!(file_text.contains("(kind \"pin_swap\")"));
    assert!(file_text.contains("(kind \"gate_swap\")"));

    // Undo removes the last swap log entry.
    e.undo().unwrap();
    let cl_after_undo = e.back_annotation().unwrap();
    assert!(!cl_after_undo.changes.iter().any(|c| matches!(&c.kind, BackAnnotationKind::GateSwap { .. })));
    assert!(cl_after_undo.changes.iter().any(|c| matches!(&c.kind, BackAnnotationKind::PinSwap { .. })));

    // Keep unused import check clean if ItemRef is not used.
    let _ = ItemKind::Footprint;
    let _ = ItemRef { kind: ItemKind::Footprint, uuid: String::new() };
}

// req: REQ_BRD_136
#[test]
fn req_brd_136_reannotated_references_back_annotated() {
    let (_d, mut e, _net_path) = setup_board("req_brd_136");
    let mut fp = e.board().unwrap().footprint("R1").unwrap().clone();
    fp.reference = "R42".into();
    e.apply(vec![Op::Replace(Item::Footprint(fp))]).unwrap();

    let cl = e.back_annotation().unwrap();
    assert_eq!(cl.len(), 1, "{:?}", cl.changes);
    assert_eq!(cl.changes[0].symbol_path, "/1001");
    assert_eq!(
        cl.changes[0].kind,
        BackAnnotationKind::Reference {
            old_ref: "R1".into(),
            new_ref: "R42".into(),
        }
    );
}

// req: REQ_BRD_182
#[test]
fn req_brd_182_footprint_change_back_annotated() {
    let (_d, mut e, _net_path) = setup_board("req_brd_182");
    let mut fp = e.board().unwrap().footprint("R1").unwrap().clone();
    fp.lib_id = "Resistor_SMD:R_0805_2012Metric".into();
    e.apply(vec![Op::Replace(Item::Footprint(fp))]).unwrap();

    let cl = e.back_annotation().unwrap();
    assert_eq!(cl.len(), 1, "{:?}", cl.changes);
    assert_eq!(cl.changes[0].symbol_path, "/1001");
    assert_eq!(
        cl.changes[0].kind,
        BackAnnotationKind::Footprint {
            reference: "R1".into(),
            old_footprint: "Custom:FP".into(),
            new_footprint: "Resistor_SMD:R_0805_2012Metric".into(),
        }
    );
}
