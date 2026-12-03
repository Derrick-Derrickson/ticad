//! Tests for T2.452: netlist export from the board (`eco::export_netlist`, `netlist.export`).

use std::path::PathBuf;
use ticad_engine::eco::{export_netlist, plan_update, PlanOptions};
use ticad_engine::structure::parse_netlist;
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

const FP_3PAD: &str = r#"(footprint "FP3"
	(layer "F.Cu")
	(pad "1" smd rect (at -1.0 0) (size 0.8 0.9) (layers "F.Cu" "F.Paste" "F.Mask"))
	(pad "2" smd rect (at 0.0 0) (size 0.8 0.9) (layers "F.Cu" "F.Paste" "F.Mask"))
	(pad "10" smd rect (at 1.0 0) (size 0.8 0.9) (layers "F.Cu" "F.Paste" "F.Mask"))
)
"#;

const SOURCE_NETLIST: &str = r#"(export (version "E")
  (components
    (comp (ref "R10") (value "22k") (footprint "Custom:FP3")
      (property (name "MPN") (value "RC0603FR-0722KL"))
      (sheetpath (names "/") (tstamps "/")) (tstamps "1010"))
    (comp (ref "R2") (value "10k") (footprint "Custom:FP3")
      (property (name "MPN") (value "RC0603FR-0710KL"))
      (sheetpath (names "/") (tstamps "/")) (tstamps "1002")))
  (nets
    (net (code "1") (name "N10")
      (node (ref "R10") (pin "1") (pinfunction "A") (pintype "passive"))
      (node (ref "R2") (pin "1") (pinfunction "A") (pintype "passive")))
    (net (code "2") (name "N2")
      (node (ref "R2") (pin "2") (pinfunction "B") (pintype "passive"))))
)
"#;

struct Scratch(PathBuf);

impl Scratch {
    fn new(tag: &str) -> Scratch {
        let d = std::env::temp_dir().join(format!("ticad-nl-export-{tag}-{}", std::process::id()));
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

fn setup_board(tag: &str) -> (Scratch, Engine, Vec<PathBuf>) {
    let d = Scratch::new(tag);
    let lib = d.join("libs").join("Custom.pretty");
    std::fs::create_dir_all(&lib).unwrap();
    std::fs::write(lib.join("FP3.kicad_mod"), FP_3PAD).unwrap();

    let board_path = d.join("b.kicad_pcb");
    std::fs::write(&board_path, BLANK).unwrap();
    let net_path = d.join("b.net");
    std::fs::write(&net_path, SOURCE_NETLIST).unwrap();

    let libs = vec![d.join("libs")];
    let mut e = Engine::new();
    e.open(&board_path).unwrap();
    e.import_netlist_with(&net_path, &libs).unwrap();
    (d, e, libs)
}

// req: REQ_LIB_168
#[test]
fn req_lib_168_exported_netlist_reimports_with_empty_plan() {
    let (d, e, libs) = setup_board("reimport");
    let snap = e.snapshot().unwrap();
    let exported = export_netlist(&snap);

    // Unconnected pads (R2.10, R10.2, R10.10) appear in the "" net, and single-pad net N2 appears.
    assert!(
        exported.contains(r#"(name "")"#),
        "expected unconnected net in:\n{exported}"
    );
    assert!(
        exported.contains(r#"(name "N2")"#),
        "expected single-pad net N2 in:\n{exported}"
    );
    assert!(
        exported.contains(r#"(name "N10")"#),
        "expected net N10 in:\n{exported}"
    );

    // Natural sort order: R2 before R10, N2 before N10, pin 2 before pin 10.
    let r2_pos = exported.find(r#"(ref "R2")"#).unwrap();
    let r10_pos = exported.find(r#"(ref "R10")"#).unwrap();
    assert!(r2_pos < r10_pos, "R2 should precede R10:\n{exported}");

    let n2_pos = exported.find(r#"(name "N2")"#).unwrap();
    let n10_pos = exported.find(r#"(name "N10")"#).unwrap();
    assert!(n2_pos < n10_pos, "N2 should precede N10:\n{exported}");

    // Round-trip: parsing the exported netlist and planning against the board yields 0 changes.
    let nl = parse_netlist(&exported).unwrap();
    let opts = PlanOptions {
        libs,
        board_path: Some(d.join("b.kicad_pcb")),
        ..Default::default()
    };
    let eco = plan_update(&snap, &nl, &opts).unwrap();
    assert!(
        eco.changes.is_empty(),
        "expected empty ECO plan on reimport, got: {:?}",
        eco.changes.iter().map(|c| c.describe()).collect::<Vec<_>>()
    );
}

#[test]
fn export_is_byte_deterministic() {
    let (d, e, _) = setup_board("det");
    let snap = e.snapshot().unwrap();
    let first = export_netlist(&snap);
    let second = export_netlist(&snap);
    assert_eq!(first, second);

    let out_a = d.join("a.net");
    let out_b = d.join("b.net");
    e.export_netlist(&out_a).unwrap();
    e.export_netlist(&out_b).unwrap();
    assert_eq!(
        std::fs::read(&out_a).unwrap(),
        std::fs::read(&out_b).unwrap()
    );
    assert_eq!(std::fs::read_to_string(&out_a).unwrap(), first);
}
