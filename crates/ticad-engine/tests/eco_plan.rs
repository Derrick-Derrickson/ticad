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
    // A footprint placed by a netlist update records its library (T3.087).
    assert_eq!(ticad_lib::identity_of(r1), Some((ticad_lib::LibId::new("Custom", "FP"), None)));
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
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").canonicalize().unwrap();

    // 1) ecc83.net (from MCP compat fixture) against a temp copy of corpus ecc83-pp.
    let ecc_src = repo.join("corpus/boards/ecc83");
    let ecc_net = r#"(export (version "E")
  (design (source "ecc83-pp.kicad_pcb") (tool "ticad test"))
  (components
    (comp (ref "R1") (value "1.5K") (footprint (lib "Resistor_THT") (name "R_Axial_DIN0207_L6.3mm_D2.5mm_P7.62mm_Horizontal")))
    (comp (ref "R2") (value "1.5K") (footprint (lib "Resistor_THT") (name "R_Axial_DIN0207_L6.3mm_D2.5mm_P7.62mm_Horizontal"))))
  (nets
    (net (code "1") (name "GND") (node (ref "R1") (pin "1")) (node (ref "R2") (pin "1")))))
"#;
    let d_old = Scratch::new("eq_ecc_old");
    let d_new = Scratch::new("eq_ecc_new");
    for d in [&*d_old, &*d_new] {
        for ext in ["kicad_pcb", "kicad_pro", "kicad_prl", "kicad_dru"] {
            let src = ecc_src.join(format!("ecc83-pp.{ext}"));
            if src.exists() {
                std::fs::copy(&src, d.join(format!("ecc83-pp.{ext}"))).unwrap();
            }
        }
        std::fs::write(d.join("ecc83.net"), ecc_net).unwrap();
    }

    // Golden on main's import_netlist_with for ecc83.net on ecc83-pp:
    // R1.1/R2.1 -> GND, R1.2/R2.2 cleared, and pin metadata cleared on R1/R2 pads.
    let mut e_old = Engine::new();
    e_old.open(&d_old.join("ecc83-pp.kicad_pcb")).unwrap();
    e_old
        .apply(vec![
            ticad_core::Op::SetPadPinAt { reference: "R1".into(), index: 0, function: None, pin_type: None },
            ticad_core::Op::SetPadPinAt { reference: "R1".into(), index: 1, function: None, pin_type: None },
            ticad_core::Op::SetPadPinAt { reference: "R2".into(), index: 0, function: None, pin_type: None },
            ticad_core::Op::SetPadPinAt { reference: "R2".into(), index: 1, function: None, pin_type: None },
            ticad_core::Op::SetPadNet { reference: "R1".into(), pad: "1".into(), net: "GND".into() },
            ticad_core::Op::SetPadNet { reference: "R2".into(), pad: "1".into(), net: "GND".into() },
            ticad_core::Op::SetPadNet { reference: "R1".into(), pad: "2".into(), net: String::new() },
            ticad_core::Op::SetPadNet { reference: "R2".into(), pad: "2".into(), net: String::new() },
        ])
        .unwrap();
    e_old.save(None).unwrap();

    let mut e_new = Engine::new();
    e_new.open(&d_new.join("ecc83-pp.kicad_pcb")).unwrap();
    let nl_ecc = read_netlist(&d_new.join("ecc83.net")).unwrap();
    let eco_ecc = plan_update(
        &e_new.snapshot().unwrap(),
        &nl_ecc,
        &PlanOptions {
            board_path: Some(d_new.join("ecc83-pp.kicad_pcb")),
            ..Default::default()
        },
    )
    .unwrap();
    let rep_ecc = eco_ecc.apply(&mut e_new).unwrap();
    e_new.save(None).unwrap();

    // Matches the exact MCP compat fixture output from main.
    assert_eq!(
        rep_ecc,
        "netlist: 2 components, 2 pin assignments; 4 pad nets changed\n  4 pad pin function/type value(s) changed\n  nets cleared from 2 pad(s) the netlist no longer connects: R1.2 (was Net-(U1A-K)) R2.2 (was GND)\n  pads the netlist does not use and the part does not mark no-connect (2): R1.2 R2.2\n  on the board but not in the netlist (13): C1 C2 P5 P6 P7 R4 P2 P3 P4 R3 U1 P1 P8\n  unrouted now: 2"
    );
    assert_eq!(
        std::fs::read_to_string(d_old.join("ecc83-pp.kicad_pcb")).unwrap(),
        std::fs::read_to_string(d_new.join("ecc83-pp.kicad_pcb")).unwrap(),
    );

    // 2) stage1.net fixture against a temp copy of six-layer.kicad_pcb.
    let s1_dir = repo.join("crates/ticad-testkit/fixtures/stage1");
    let d_s1 = Scratch::new("eq_stage1");
    let s1_board = d_s1.join("six-layer.kicad_pcb");
    std::fs::copy(s1_dir.join("six-layer/six-layer.kicad_pcb"), &s1_board).unwrap();

    let mut e_s1 = Engine::new();
    e_s1.open(&s1_board).unwrap();
    let nl_s1 = read_netlist(&s1_dir.join("stage1.net")).unwrap();
    let eco_s1 = plan_update(
        &e_s1.snapshot().unwrap(),
        &nl_s1,
        &PlanOptions {
            libs: vec![s1_dir.join("lib")],
            board_path: Some(s1_board.clone()),
            ..Default::default()
        },
    )
    .unwrap();
    eco_s1.apply(&mut e_s1).unwrap();
    e_s1.save(None).unwrap();
    let actual_s1 = normalize_stage1_for_main_golden(&std::fs::read_to_string(&s1_board).unwrap());
    assert_eq!(actual_s1, STAGE1_SIX_LAYER_MAIN_GOLDEN);
    let b_s1 = e_s1.board().unwrap();
    assert_eq!(b_s1.footprints.len(), 5);
    for (r, val, sp) in [
        ("R1", "10k", "/1001"),
        ("R2", "10k", "/1002"),
        ("R3", "4k7", "/1003"),
        ("C1", "100n", "/1004"),
        ("C2", "100n", "/1005"),
    ] {
        let fp = b_s1.footprint(r).unwrap();
        assert_eq!(fp.value, val);
        assert_eq!(fp.symbol_path(), sp);
    }
    assert_eq!(b_s1.net_name(b_s1.footprint("R1").unwrap().pads[0].net), "GND");
    assert_eq!(b_s1.net_name(b_s1.footprint("R1").unwrap().pads[1].net), "/DATA-0");
    assert_eq!(b_s1.net_name(b_s1.footprint("C2").unwrap().pads[1].net), "/USB_N");
}

#[test]
fn netclass_default_and_pattern_not_duplicated() {
    let d = Scratch::new("nc_default");
    let libs = setup_lib(&d);
    let board = d.join("b.kicad_pcb");
    std::fs::write(&board, BLANK).unwrap();

    let mut e = Engine::new();
    e.open(&board).unwrap();
    // Create a Power netclass matching "VCC*" by pattern; board has no "Default" NetClass.
    e.apply(vec![ticad_core::Op::SetNetclasses {
        classes: vec![ticad_model::NetClass {
            name: "Power".into(),
            clearance: Some(300_000),
            track_width: None,
            via_diameter: None,
            via_drill: None,
            diff_pair_gap: None,
            microvia_diameter: None,
            microvia_drill: None,
            diff_pair_width: None,
            diff_pair_via_gap: None,
            priority: None,
            patterns: vec!["VCC*".into()],
        }],
        net_to_class: Default::default(),
    }])
    .unwrap();

    // KiCad 7/8 netlists write (class "Default") on every regular net.
    let netlist = r#"(export (version "E")
  (components
    (comp (ref "R1") (value "10k") (footprint "Custom:FP")
      (sheetpath (names "/") (tstamps "/")) (tstamps "1001")))
  (nets
    (net (code "1") (name "VCC_3V3") (class "Power") (node (ref "R1") (pin "1")))
    (net (code "2") (name "GND") (class "Default") (node (ref "R1") (pin "2")))))
"#;
    let net_path = d.join("b.net");
    std::fs::write(&net_path, netlist).unwrap();
    let nl = read_netlist(&net_path).unwrap();
    let eco = plan_update(
        &e.snapshot().unwrap(),
        &nl,
        &PlanOptions {
            libs,
            board_path: Some(board.clone()),
            ..Default::default()
        },
    )
    .unwrap();

    let nc_changes: Vec<_> = eco
        .changes
        .iter()
        .filter(|c| matches!(c.kind, ChangeKind::ChangeNetClass { .. }))
        .collect();
    assert!(
        nc_changes.is_empty(),
        "Default and pattern-matched Power must not produce ChangeNetClass: {nc_changes:?}"
    );

    eco.apply(&mut e).unwrap();
    let b = e.board().unwrap();
    assert!(!b.rules.netclasses().iter().any(|c| c.name == "Default"));
    assert!(b.rules.net_to_class().is_empty());
}

#[test]
fn pending_eco_cleared_on_open_and_rejects_stale_rev() {
    let d = Scratch::new("stale_eco");
    let libs = setup_lib(&d);
    let board_a = d.join("a.kicad_pcb");
    let board_b = d.join("b.kicad_pcb");
    std::fs::write(&board_a, BLANK).unwrap();
    std::fs::write(&board_b, BLANK).unwrap();

    let netlist = r#"(export (version "E")
  (components
    (comp (ref "R1") (value "10k") (footprint "Custom:FP")))
  (nets
    (net (code "1") (name "GND") (node (ref "R1") (pin "1")))))
"#;
    let net_path = d.join("a.net");
    std::fs::write(&net_path, netlist).unwrap();

    let mut e = Engine::new();
    e.open(&board_a).unwrap();
    e.plan_netlist_with(&net_path, &libs, false, false).unwrap();

    // Mutate board_a after planning: apply_netlist must refuse due to rev change.
    e.apply(vec![ticad_core::Op::SetNetclasses {
        classes: Vec::new(),
        net_to_class: Default::default(),
    }])
    .unwrap();
    let err = e.apply_netlist(&[]).unwrap_err();
    assert!(err.0.contains("board changed since netlist plan"), "unexpected error: {}", err.0);

    // Plan again on board_a, then open board_b: pending_eco must be cleared.
    e.plan_netlist_with(&net_path, &libs, false, false).unwrap();
    e.open(&board_b).unwrap();
    let err2 = e.apply_netlist(&[]).unwrap_err();
    assert!(err2.0.contains("no planned netlist update"), "unexpected error: {}", err2.0);
}

#[test]
fn last_netlist_uses_ticad_owned_name() {
    let d = Scratch::new("owned_net");
    let libs = setup_lib(&d);
    let board = d.join("proj.kicad_pcb");
    let kicad_net = d.join("proj.net");
    std::fs::write(&board, BLANK).unwrap();
    std::fs::write(&kicad_net, "user-exported-netlist").unwrap();

    let imported = d.join("other.net");
    std::fs::write(
        &imported,
        r#"(export (version "E")
  (components (comp (ref "R1") (value "10k") (footprint "Custom:FP")))
  (nets (net (code "1") (name "GND") (node (ref "R1") (pin "1")))))
"#,
    )
    .unwrap();

    let mut e = Engine::new();
    e.open(&board).unwrap();
    e.import_netlist_with(&imported, &libs).unwrap();

    assert_eq!(std::fs::read_to_string(&kicad_net).unwrap(), "user-exported-netlist");
    let proj = ticad_project::Project::open(&board).unwrap();
    assert!(proj.last_netlist().unwrap().is_some());
    assert!(d.join("proj.ticad.net").exists());
}

fn normalize_stage1_for_main_golden(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut in_footprint = false;
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with("(footprint ") {
            in_footprint = true;
        } else if trimmed.starts_with("(gr_") {
            in_footprint = false;
        }
        if !in_footprint && trimmed.starts_with("(property \"ticad:never_moved\" ") {
            let count = trimmed.split("\\\"").count().saturating_sub(1) / 2;
            let indent_len = line.len() - line.trim_start().len();
            out.push_str(&line[..indent_len]);
            out.push_str(&format!("(property \"ticad:never_moved\" \"<{count} UUIDS>\")\n"));
            continue;
        }
        if in_footprint && trimmed.starts_with("(path \"/") {
            continue;
        }
        if in_footprint && trimmed.starts_with("(uuid \"") && trimmed != "(uuid \"\")" {
            let indent_len = line.len() - line.trim_start().len();
            out.push_str(&line[..indent_len]);
            out.push_str("(uuid \"<UUID>\")\n");
            continue;
        }
        out.push_str(line);
        out.push('\n');
    }
    out
}

/// Footprint positions are those of the initial spread beside the board (T3.080).
const STAGE1_SIX_LAYER_MAIN_GOLDEN: &str = "\
(kicad_pcb
\t(version 20260206)
\t(generator \"ticad\")
\t(generator_version \"0.1\")
\t(general
\t\t(thickness 1.6)
\t\t(legacy_teardrops no)
\t)
\t(paper \"A4\")
\t(layers
\t\t(0 \"F.Cu\" signal)
\t\t(4 \"In1.Cu\" signal)
\t\t(6 \"In2.Cu\" signal)
\t\t(8 \"In3.Cu\" signal)
\t\t(10 \"In4.Cu\" signal)
\t\t(2 \"B.Cu\" signal)
\t\t(9 \"F.Adhes\" user \"F.Adhesive\")
\t\t(11 \"B.Adhes\" user \"B.Adhesive\")
\t\t(13 \"F.Paste\" user)
\t\t(15 \"B.Paste\" user)
\t\t(5 \"F.SilkS\" user \"F.Silkscreen\")
\t\t(7 \"B.SilkS\" user \"B.Silkscreen\")
\t\t(1 \"F.Mask\" user)
\t\t(3 \"B.Mask\" user)
\t\t(17 \"Dwgs.User\" user \"User.Drawings\")
\t\t(19 \"Cmts.User\" user \"User.Comments\")
\t\t(25 \"Edge.Cuts\" user)
\t\t(27 \"Margin\" user)
\t\t(31 \"F.CrtYd\" user \"F.Courtyard\")
\t\t(29 \"B.CrtYd\" user \"B.Courtyard\")
\t\t(35 \"F.Fab\" user)
\t\t(33 \"B.Fab\" user)
\t)
\t(setup
\t\t(pad_to_mask_clearance 0)
\t\t(allow_soldermask_bridges_in_footprints no)
\t)
\t(property \"ticad:never_moved\" \"<5 UUIDS>\")
\t(footprint \"Stage1:R_Pair\"
\t\t(layer \"F.Cu\")
\t\t(uuid \"<UUID>\")
\t\t(at 65.825 1.671145)
\t\t(property \"Value\" \"100n\"
\t\t\t(at 0 0)
\t\t\t(layer \"F.Fab\")
\t\t\t(hide yes)
\t\t\t(uuid \"<UUID>\")
\t\t\t(effects
\t\t\t\t(font
\t\t\t\t\t(size 1 1)
\t\t\t\t\t(thickness 0.15)
\t\t\t\t)
\t\t\t)
\t\t)
\t\t(descr \"Two 0603-size pads one millimetre apart, for the stage 1 scenario\")
\t\t(attr smd)
\t\t(fp_text user \"C1\"
\t\t\t(at 0 -1.2 0)
\t\t\t(layer \"F.SilkS\")
\t\t\t(uuid \"\")
\t\t\t(effects
\t\t\t\t(font
\t\t\t\t\t(size 0.8 0.8)
\t\t\t\t\t(thickness 0.12)
\t\t\t\t)
\t\t\t)
\t\t)
\t\t(pad \"1\" smd rect
\t\t\t(at -0.5 0)
\t\t\t(size 0.6 0.6)
\t\t\t(layers \"F.Cu\" \"F.Mask\" \"F.Paste\")
\t\t\t(net \"GND\")
\t\t)
\t\t(pad \"2\" smd rect
\t\t\t(at 0.5 0)
\t\t\t(size 0.6 0.6)
\t\t\t(layers \"F.Cu\" \"F.Mask\" \"F.Paste\")
\t\t\t(net \"/USB_P\")
\t\t)
\t)
\t(footprint \"Stage1:R_Pair\"
\t\t(layer \"F.Cu\")
\t\t(uuid \"<UUID>\")
\t\t(at 65.825 4.66729)
\t\t(property \"Value\" \"10k\"
\t\t\t(at 0 0)
\t\t\t(layer \"F.Fab\")
\t\t\t(hide yes)
\t\t\t(uuid \"<UUID>\")
\t\t\t(effects
\t\t\t\t(font
\t\t\t\t\t(size 1 1)
\t\t\t\t\t(thickness 0.15)
\t\t\t\t)
\t\t\t)
\t\t)
\t\t(descr \"Two 0603-size pads one millimetre apart, for the stage 1 scenario\")
\t\t(attr smd)
\t\t(fp_text user \"R2\"
\t\t\t(at 0 -1.2 0)
\t\t\t(layer \"F.SilkS\")
\t\t\t(uuid \"\")
\t\t\t(effects
\t\t\t\t(font
\t\t\t\t\t(size 0.8 0.8)
\t\t\t\t\t(thickness 0.12)
\t\t\t\t)
\t\t\t)
\t\t)
\t\t(pad \"1\" smd rect
\t\t\t(at -0.5 0)
\t\t\t(size 0.6 0.6)
\t\t\t(layers \"F.Cu\" \"F.Mask\" \"F.Paste\")
\t\t\t(net \"GND\")
\t\t)
\t\t(pad \"2\" smd rect
\t\t\t(at 0.5 0)
\t\t\t(size 0.6 0.6)
\t\t\t(layers \"F.Cu\" \"F.Mask\" \"F.Paste\")
\t\t\t(net \"/DATA-1\")
\t\t)
\t)
\t(footprint \"Stage1:R_Pair\"
\t\t(layer \"F.Cu\")
\t\t(uuid \"<UUID>\")
\t\t(at 68.425 1.671145)
\t\t(property \"Value\" \"100n\"
\t\t\t(at 0 0)
\t\t\t(layer \"F.Fab\")
\t\t\t(hide yes)
\t\t\t(uuid \"<UUID>\")
\t\t\t(effects
\t\t\t\t(font
\t\t\t\t\t(size 1 1)
\t\t\t\t\t(thickness 0.15)
\t\t\t\t)
\t\t\t)
\t\t)
\t\t(descr \"Two 0603-size pads one millimetre apart, for the stage 1 scenario\")
\t\t(attr smd)
\t\t(fp_text user \"C2\"
\t\t\t(at 0 -1.2 0)
\t\t\t(layer \"F.SilkS\")
\t\t\t(uuid \"\")
\t\t\t(effects
\t\t\t\t(font
\t\t\t\t\t(size 0.8 0.8)
\t\t\t\t\t(thickness 0.12)
\t\t\t\t)
\t\t\t)
\t\t)
\t\t(pad \"1\" smd rect
\t\t\t(at -0.5 0)
\t\t\t(size 0.6 0.6)
\t\t\t(layers \"F.Cu\" \"F.Mask\" \"F.Paste\")
\t\t\t(net \"/USB_P\")
\t\t)
\t\t(pad \"2\" smd rect
\t\t\t(at 0.5 0)
\t\t\t(size 0.6 0.6)
\t\t\t(layers \"F.Cu\" \"F.Mask\" \"F.Paste\")
\t\t\t(net \"/USB_N\")
\t\t)
\t)
\t(footprint \"Stage1:R_Pair\"
\t\t(layer \"F.Cu\")
\t\t(uuid \"<UUID>\")
\t\t(at 68.425 4.66729)
\t\t(property \"Value\" \"4k7\"
\t\t\t(at 0 0)
\t\t\t(layer \"F.Fab\")
\t\t\t(hide yes)
\t\t\t(uuid \"<UUID>\")
\t\t\t(effects
\t\t\t\t(font
\t\t\t\t\t(size 1 1)
\t\t\t\t\t(thickness 0.15)
\t\t\t\t)
\t\t\t)
\t\t)
\t\t(descr \"Two 0603-size pads one millimetre apart, for the stage 1 scenario\")
\t\t(attr smd)
\t\t(fp_text user \"R3\"
\t\t\t(at 0 -1.2 0)
\t\t\t(layer \"F.SilkS\")
\t\t\t(uuid \"\")
\t\t\t(effects
\t\t\t\t(font
\t\t\t\t\t(size 0.8 0.8)
\t\t\t\t\t(thickness 0.12)
\t\t\t\t)
\t\t\t)
\t\t)
\t\t(pad \"1\" smd rect
\t\t\t(at -0.5 0)
\t\t\t(size 0.6 0.6)
\t\t\t(layers \"F.Cu\" \"F.Mask\" \"F.Paste\")
\t\t\t(net \"/DATA-0\")
\t\t)
\t\t(pad \"2\" smd rect
\t\t\t(at 0.5 0)
\t\t\t(size 0.6 0.6)
\t\t\t(layers \"F.Cu\" \"F.Mask\" \"F.Paste\")
\t\t\t(net \"/DATA-1\")
\t\t)
\t)
\t(footprint \"Stage1:R_Pair\"
\t\t(layer \"F.Cu\")
\t\t(uuid \"<UUID>\")
\t\t(at 71.025 1.671145)
\t\t(property \"Value\" \"10k\"
\t\t\t(at 0 0)
\t\t\t(layer \"F.Fab\")
\t\t\t(hide yes)
\t\t\t(uuid \"<UUID>\")
\t\t\t(effects
\t\t\t\t(font
\t\t\t\t\t(size 1 1)
\t\t\t\t\t(thickness 0.15)
\t\t\t\t)
\t\t\t)
\t\t)
\t\t(descr \"Two 0603-size pads one millimetre apart, for the stage 1 scenario\")
\t\t(attr smd)
\t\t(fp_text user \"R1\"
\t\t\t(at 0 -1.2 0)
\t\t\t(layer \"F.SilkS\")
\t\t\t(uuid \"\")
\t\t\t(effects
\t\t\t\t(font
\t\t\t\t\t(size 0.8 0.8)
\t\t\t\t\t(thickness 0.12)
\t\t\t\t)
\t\t\t)
\t\t)
\t\t(pad \"1\" smd rect
\t\t\t(at -0.5 0)
\t\t\t(size 0.6 0.6)
\t\t\t(layers \"F.Cu\" \"F.Mask\" \"F.Paste\")
\t\t\t(net \"GND\")
\t\t)
\t\t(pad \"2\" smd rect
\t\t\t(at 0.5 0)
\t\t\t(size 0.6 0.6)
\t\t\t(layers \"F.Cu\" \"F.Mask\" \"F.Paste\")
\t\t\t(net \"/DATA-0\")
\t\t)
\t)
\t(gr_arc
\t\t(start 0 2)
\t\t(mid 0.585786 0.585786)
\t\t(end 2 0)
\t\t(stroke
\t\t\t(width 0.05)
\t\t\t(type default)
\t\t)
\t\t(layer \"Edge.Cuts\")
\t\t(uuid \"207347fc-613d-4465-98de-9a24065722da\")
\t)
\t(gr_arc
\t\t(start 2 45)
\t\t(mid 0.585786 44.414214)
\t\t(end 0 43)
\t\t(stroke
\t\t\t(width 0.05)
\t\t\t(type default)
\t\t)
\t\t(layer \"Edge.Cuts\")
\t\t(uuid \"68205372-8b02-48fa-a05f-6174941885f2\")
\t)
\t(gr_arc
\t\t(start 58 0)
\t\t(mid 59.414214 0.585786)
\t\t(end 60 2)
\t\t(stroke
\t\t\t(width 0.05)
\t\t\t(type default)
\t\t)
\t\t(layer \"Edge.Cuts\")
\t\t(uuid \"810a79ee-225b-44fc-be4d-929d7f565508\")
\t)
\t(gr_arc
\t\t(start 60 43)
\t\t(mid 59.414214 44.414214)
\t\t(end 58 45)
\t\t(stroke
\t\t\t(width 0.05)
\t\t\t(type default)
\t\t)
\t\t(layer \"Edge.Cuts\")
\t\t(uuid \"3ccbac0a-25ba-4b07-bf9e-2d025512aa7b\")
\t)
\t(gr_line
\t\t(start 0 43)
\t\t(end 0 2)
\t\t(stroke
\t\t\t(width 0.05)
\t\t\t(type default)
\t\t)
\t\t(layer \"Edge.Cuts\")
\t\t(uuid \"4a701ed2-5dc5-47b5-8793-328703f9cb39\")
\t)
\t(gr_line
\t\t(start 2 0)
\t\t(end 58 0)
\t\t(stroke
\t\t\t(width 0.05)
\t\t\t(type default)
\t\t)
\t\t(layer \"Edge.Cuts\")
\t\t(uuid \"60b37d08-5476-4c1b-a222-7d908d10bcfc\")
\t)
\t(gr_line
\t\t(start 58 45)
\t\t(end 2 45)
\t\t(stroke
\t\t\t(width 0.05)
\t\t\t(type default)
\t\t)
\t\t(layer \"Edge.Cuts\")
\t\t(uuid \"589d7a6b-8b8d-4bbc-a996-15c7e2531cf4\")
\t)
\t(gr_line
\t\t(start 60 2)
\t\t(end 60 43)
\t\t(stroke
\t\t\t(width 0.05)
\t\t\t(type default)
\t\t)
\t\t(layer \"Edge.Cuts\")
\t\t(uuid \"f8d3d1d9-6ccf-494a-b145-e8777e8e142e\")
\t)
)
";

#[test]
fn save_last_netlist_failure_warns_without_failing_apply() {
    let d = Scratch::new("ro_last_net");
    let libs = setup_lib(&d);
    let ro_dir = d.join("ro_board");
    std::fs::create_dir_all(&ro_dir).unwrap();
    let board = ro_dir.join("b.kicad_pcb");
    std::fs::write(&board, BLANK).unwrap();

    let net_path = d.join("in.net");
    std::fs::write(
        &net_path,
        r#"(export (version "E")
  (components (comp (ref "R1") (value "10k") (footprint "Custom:FP")))
  (nets (net (code "1") (name "GND") (node (ref "R1") (pin "1")))))
"#,
    )
    .unwrap();

    struct RestorePerms(PathBuf);
    impl Drop for RestorePerms {
        fn drop(&mut self) {
            let _ = ticad_platform::set_dir_write_protected(&self.0, false);
        }
    }
    if !ticad_platform::set_dir_write_protected(&ro_dir, true).unwrap() {
        return; // no write-protected directories on this platform
    }
    let _guard = RestorePerms(ro_dir.clone());

    let mut e = Engine::new();
    e.open(&board).unwrap();
    e.plan_netlist_with(&net_path, &libs, false, false).unwrap();
    let report = e.apply_netlist(&[]).unwrap();
    assert!(
        report.contains("WARNING: could not save last netlist:"),
        "expected warning in report, got:\n{report}"
    );
    let b = e.board().unwrap();
    let r1 = b.footprint("R1").expect("board update must still commit");
    assert_eq!(b.net_name(r1.pads[0].net), "GND");
    assert!(!ro_dir.join("b.ticad.net").exists());
}
