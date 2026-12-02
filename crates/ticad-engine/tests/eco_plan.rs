//! Tests for T2.405: netlist update as plan (`Eco`) and apply, persistent symbol paths,
//! and the documented native netlist format.

use std::path::{Path, PathBuf};
use ticad_engine::eco::{plan_update, ChangeKind, PlanOptions};
use ticad_engine::structure::read_netlist;
use ticad_engine::Engine;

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
	(pad "3" smd rect (at 2.0 0) (size 0.8 0.9) (layers "F.Cu" "F.Paste" "F.Mask"))
)
"#;

struct Scratch(PathBuf);

impl Scratch {
    fn new(tag: &str) -> Scratch {
        let d = std::env::temp_dir().join(format!("ticad-eco-{tag}-{}", std::process::id()));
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

fn setup_lib(dir: &Path) -> Vec<PathBuf> {
    let lib = dir.join("libs").join("Custom.pretty");
    std::fs::create_dir_all(&lib).unwrap();
    std::fs::write(lib.join("FP.kicad_mod"), CUSTOM_FP).unwrap();
    vec![dir.join("libs")]
}

// req: REQ_LIB_157
#[test]
fn req_lib_157_native_netlist_imports_documented_format() {
    let d = Scratch::new("req_lib_157");
    let libs = setup_lib(&d);
    let board = d.join("b.kicad_pcb");
    std::fs::write(&board, BLANK).unwrap();

    // Exercises every construct documented in docs/reference/netlist.md:
    // export/version/design, comp (ref, value, footprint, property, fields/field, libsource,
    // sheetpath+tstamps, path), libparts/libpart/pins/pin (including no_connect),
    // nets/net (code, name, class, node with pinfunction and pintype).
    let netlist_src = r#"(export (version "E")
  (design
    (source "demo.kicad_sch")
    (date "2026-12-01")
    (tool "ticad")
    (sheet (number "1") (name "/") (tstamps "/")))
  (components
    (comp (ref "R1") (value "10k") (footprint "Custom:FP")
      (property (name "LCSC") (value "C25804"))
      (fields (field (name "Manufacturer") "Yageo"))
      (libsource (lib "Device") (part "R") (description "Resistor"))
      (sheetpath (names "/Ch1/") (tstamps "/00001000/"))
      (tstamps "00001001"))
    (comp (ref "R2") (value "4k7") (footprint "Custom:FP")
      (libsource (lib "Device") (part "R"))
      (path "/00002002")))
  (libparts
    (libpart (lib "Device") (part "R")
      (pins
        (pin (num "1") (name "A") (type "passive"))
        (pin (num "2") (name "B") (type "passive"))
        (pin (num "3") (name "~") (type "no_connect")))))
  (nets
    (net (code "1") (name "VCC") (class "Power")
      (node (ref "R1") (pin "1") (pinfunction "PWR_IN") (pintype "power_in"))
      (node (ref "R2") (pin "1")))
    (net (code "2") (name "GND")
      (node (ref "R1") (pin "2"))
      (node (ref "R2") (pin "2")))))
"#;
    let net_path = d.join("b.net");
    std::fs::write(&net_path, netlist_src).unwrap();

    let mut e = Engine::new();
    e.open(&board).unwrap();

    let nl = read_netlist(&net_path).unwrap();
    let opts = PlanOptions {
        libs: libs.clone(),
        board_path: Some(board.clone()),
        ..Default::default()
    };
    let snap = e.snapshot().unwrap();
    let rev_before = snap.rev;
    let eco = plan_update(&snap, &nl, &opts).unwrap();
    // plan_update must not mutate the board.
    assert_eq!(e.snapshot().unwrap().rev, rev_before);
    assert!(e.board().unwrap().footprints.is_empty());

    // Apply the planned ECO in one commit.
    let report = eco.apply(&mut e).unwrap();
    assert!(!report.contains("R1.3"), "no_connect pin 3 must not be reported unused: {report}");

    let b = e.board().unwrap();
    assert_eq!(b.footprints.len(), 2);
    let r1 = b.footprint("R1").unwrap();
    assert_eq!(r1.value, "10k");
    assert_eq!(r1.prop("LCSC"), Some("C25804"));
    assert_eq!(r1.prop("Manufacturer"), Some("Yageo"));
    assert_eq!(r1.symbol_path(), "/00001000/00001001");
    assert_eq!(b.net_name(r1.pads[0].net), "VCC");
    assert_eq!(r1.pads[0].pin_function.as_deref(), Some("PWR_IN"));
    assert_eq!(r1.pads[0].pin_type.as_deref(), Some("power_in"));
    assert_eq!(r1.pads[1].pin_function.as_deref(), Some("B"));
    assert_eq!(r1.pads[1].pin_type.as_deref(), Some("passive"));

    let r2 = b.footprint("R2").unwrap();
    assert_eq!(r2.symbol_path(), "/00002002");

    // Net class "Power" was assigned to "VCC".
    let vcc_id = b.net("VCC").expect("VCC net exists");
    let classes = ticad_model::netclass::classes_of_net(b, vcc_id);
    assert!(
        classes.iter().any(|&ci| b.rules.netclasses()[ci].name == "Power"),
        "VCC should be in netclass Power"
    );

    // Last imported netlist is kept with the project.
    let proj = ticad_project::Project::open(&board).unwrap();
    assert!(proj.last_netlist().unwrap().is_some());
}

// req: REQ_LIB_159
#[test]
fn req_lib_159_reannotated_reference_keeps_link() {
    let d = Scratch::new("req_lib_159");
    let libs = setup_lib(&d);
    let board = d.join("b.kicad_pcb");
    std::fs::write(&board, BLANK).unwrap();

    let net1 = r#"(export (version "E")
  (components
    (comp (ref "R1") (value "10k") (footprint "Custom:FP")
      (sheetpath (names "/") (tstamps "/")) (tstamps "1001")))
  (nets
    (net (code "1") (name "VCC") (node (ref "R1") (pin "1")))
    (net (code "2") (name "GND") (node (ref "R1") (pin "2")))))
"#;
    let net1_path = d.join("v1.net");
    std::fs::write(&net1_path, net1).unwrap();

    let mut e = Engine::new();
    e.open(&board).unwrap();
    e.import_netlist_with(&net1_path, &libs).unwrap();

    let r1_uuid = e.board().unwrap().footprint("R1").unwrap().uuid.clone();
    let r1_pos = e.board().unwrap().footprint("R1").unwrap().pos;
    assert_eq!(e.board().unwrap().footprint("R1").unwrap().symbol_path(), "/1001");

    // Re-annotate R1 -> R7 in the netlist while keeping the same symbol path "/1001".
    let net2 = r#"(export (version "E")
  (components
    (comp (ref "R7") (value "10k") (footprint "Custom:FP")
      (sheetpath (names "/") (tstamps "/")) (tstamps "1001")))
  (nets
    (net (code "1") (name "VCC") (node (ref "R7") (pin "1")))
    (net (code "2") (name "GND") (node (ref "R7") (pin "2")))))
"#;
    let net2_path = d.join("v2.net");
    std::fs::write(&net2_path, net2).unwrap();

    let nl2 = read_netlist(&net2_path).unwrap();
    let opts = PlanOptions {
        libs: libs.clone(),
        board_path: Some(board.clone()),
        ..Default::default()
    };
    let eco = plan_update(&e.snapshot().unwrap(), &nl2, &opts).unwrap();

    let ref_changes: Vec<_> = eco
        .changes
        .iter()
        .filter(|c| matches!(c.kind, ChangeKind::ChangeReference { .. }))
        .collect();
    let adds_or_removes: Vec<_> = eco
        .changes
        .iter()
        .filter(|c| matches!(c.kind, ChangeKind::AddFootprint { .. } | ChangeKind::RemoveFootprint { .. }))
        .collect();

    assert_eq!(ref_changes.len(), 1, "expected one ChangeReference, got: {:?}", eco.changes);
    assert!(adds_or_removes.is_empty(), "must not remove and re-add on re-annotation: {:?}", eco.changes);

    eco.apply(&mut e).unwrap();
    let b = e.board().unwrap();
    assert!(b.footprint("R1").is_none());
    let r7 = b.footprint("R7").expect("R7 present after re-annotation");
    assert_eq!(r7.uuid, r1_uuid, "UUID preserved");
    assert_eq!(r7.pos, r1_pos, "position preserved");
    assert_eq!(r7.symbol_path(), "/1001");
    assert_eq!(b.net_name(r7.pads[0].net), "VCC");

    // Save and reload: link and reference persist.
    e.save(None).unwrap();
    let mut e2 = Engine::new();
    e2.open(&board).unwrap();
    let r7_reloaded = e2.board().unwrap().footprint("R7").unwrap();
    assert_eq!(r7_reloaded.symbol_path(), "/1001");
}

#[test]
fn eco_plan_then_apply_equals_old_import() {
    let d1 = Scratch::new("eq_old");
    let d2 = Scratch::new("eq_eco");
    let libs1 = setup_lib(&d1);
    let libs2 = setup_lib(&d2);

    let netlist = r#"(export (version "E")
  (components
    (comp (ref "R1") (value "10k") (footprint "Custom:FP")
      (property (name "LCSC") (value "C25804"))
      (sheetpath (names "/") (tstamps "/")) (tstamps "1001"))
    (comp (ref "R2") (value "1k") (footprint "Custom:FP")
      (sheetpath (names "/") (tstamps "/")) (tstamps "1002")))
  (nets
    (net (code "1") (name "VCC") (node (ref "R1") (pin "1")))
    (net (code "2") (name "MID") (node (ref "R1") (pin "2")) (node (ref "R2") (pin "1")))
    (net (code "3") (name "GND") (node (ref "R2") (pin "2")))))
"#;

    let b1_path = d1.join("b.kicad_pcb");
    let b2_path = d2.join("b.kicad_pcb");
    std::fs::write(&b1_path, BLANK).unwrap();
    std::fs::write(&b2_path, BLANK).unwrap();
    std::fs::write(d1.join("b.net"), netlist).unwrap();
    std::fs::write(d2.join("b.net"), netlist).unwrap();

    // Use deterministic UUIDs so both runs produce identical board bytes.
    let mut e1 = Engine::new();
    e1.open(&b1_path).unwrap();
    let rep1 = ticad_core::with_uuid_sequence((0x1234_5678, 0), || {
        e1.import_netlist_with(&d1.join("b.net"), &libs1).unwrap()
    });
    e1.save(None).unwrap();

    let mut e2 = Engine::new();
    e2.open(&b2_path).unwrap();
    let rep2 = ticad_core::with_uuid_sequence((0x1234_5678, 0), || {
        let nl = read_netlist(&d2.join("b.net")).unwrap();
        let opts = PlanOptions {
            libs: libs2,
            board_path: Some(b2_path.clone()),
            ..Default::default()
        };
        let eco = plan_update(&e2.snapshot().unwrap(), &nl, &opts).unwrap();
        eco.apply(&mut e2).unwrap()
    });
    e2.save(None).unwrap();

    assert_eq!(rep1, rep2);
    let bytes1 = std::fs::read_to_string(&b1_path).unwrap();
    let bytes2 = std::fs::read_to_string(&b2_path).unwrap();
    assert_eq!(bytes1, bytes2);
}
