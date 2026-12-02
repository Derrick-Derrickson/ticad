//! Tests for `netlist.plan` and `netlist.apply` commands (including registry/tl/MCP parity).

use std::path::{Path, PathBuf};
use ticad_edit::commands::registry;
use ticad_engine::command::Params;
use ticad_engine::Engine;

const BLANK: &str = "(kicad_pcb\n\t(version 20260206)\n\t(generator \"pcbnew\")\n\t(general (thickness 1.6))\n\t(layers\n\t\t(0 \"F.Cu\" signal)\n\t\t(2 \"B.Cu\" signal)\n\t\t(25 \"Edge.Cuts\" user)\n\t\t(31 \"F.CrtYd\" user \"F.Courtyard\")\n\t\t(35 \"F.Fab\" user)\n\t\t(5 \"F.SilkS\" user \"F.Silkscreen\")\n\t)\n\t(setup (pad_to_mask_clearance 0))\n\t(net 0 \"\")\n)\n";

const CUSTOM_FP: &str = "(footprint \"FP\"\n\t(layer \"F.Cu\")\n\t(pad \"1\" smd rect (at -0.8 0) (size 0.8 0.9) (layers \"F.Cu\" \"F.Paste\" \"F.Mask\"))\n\t(pad \"2\" smd rect (at 0.8 0) (size 0.8 0.9) (layers \"F.Cu\" \"F.Paste\" \"F.Mask\"))\n)\n";

const NETLIST: &str = r#"(export (version "E")
  (components
    (comp (ref "R1") (value "10k") (footprint "Custom:FP") (sheetpath (names "/") (tstamps "/")) (tstamps "1001"))
    (comp (ref "R2") (value "1k") (footprint "Custom:FP") (sheetpath (names "/") (tstamps "/")) (tstamps "1002")))
  (nets
    (net (code "1") (name "MID") (node (ref "R1") (pin "2")) (node (ref "R2") (pin "1")))))
"#;

struct Scratch(PathBuf);

impl Scratch {
    fn new(tag: &str) -> Scratch {
        let d = std::env::temp_dir().join(format!("ticad_cmd_nl_{tag}_{}", std::process::id()));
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
    type Target = Path;
    fn deref(&self) -> &Path {
        &self.0
    }
}

fn setup_fixture(tag: &str) -> (Scratch, PathBuf, PathBuf, PathBuf) {
    let d = Scratch::new(tag);
    let board = d.join("b.kicad_pcb");
    let net = d.join("b.net");
    let lib_root = d.join("libs");
    let lib = lib_root.join("Custom.pretty");
    std::fs::create_dir_all(&lib).unwrap();
    std::fs::write(&board, BLANK).unwrap();
    std::fs::write(&net, NETLIST).unwrap();
    std::fs::write(lib.join("FP.kicad_mod"), CUSTOM_FP).unwrap();
    (d, board, net, lib_root)
}

#[test]
fn netlist_plan_and_apply_with_exclude() {
    let (_d, board, net, lib_root) = setup_fixture("plan_apply");
    let reg = registry();
    let mut e = Engine::new();
    e.open(&board).unwrap();

    // Calling netlist.apply before netlist.plan returns an error.
    let err = reg.invoke(&mut e, "netlist.apply", Params::new());
    assert!(err.is_error, "expected error before plan: {}", err.text);

    // netlist.plan prints the change list without modifying the board.
    let rev_before = e.snapshot().unwrap().rev;
    let plan_reply = reg.invoke(
        &mut e,
        "netlist.plan",
        Params::new()
            .text("path", &net.to_string_lossy())
            .text("libs", &lib_root.to_string_lossy()),
    );
    assert!(!plan_reply.is_error, "{}", plan_reply.text);
    assert!(plan_reply.text.contains("add:R1"), "{}", plan_reply.text);
    assert!(plan_reply.text.contains("add:R2"), "{}", plan_reply.text);
    assert_eq!(e.snapshot().unwrap().rev, rev_before);
    assert!(e.board().unwrap().footprints.is_empty());

    // Apply while excluding add:R2.
    let apply_reply = reg.invoke(
        &mut e,
        "netlist.apply",
        Params::new().text("exclude", "add:R2"),
    );
    assert!(!apply_reply.is_error, "{}", apply_reply.text);
    let b = e.board().unwrap();
    assert!(b.footprint("R1").is_some());
    assert!(b.footprint("R2").is_none());
}

#[test]
fn netlist_plan_and_apply_parity_across_frontends() {
    let (_d, board, net, lib_root) = setup_fixture("parity");
    let net_s = net.to_string_lossy().into_owned();
    let libs_s = lib_root.to_string_lossy().into_owned();

    // netlist.plan parity (registry, tl, MCP return identical plan text).
    let plan_text = ticad_testkit::parity_reply(
        &board,
        "netlist.plan",
        Params::new().text("path", &net_s).text("libs", &libs_s),
    );
    assert!(plan_text.contains("add:R1") && plan_text.contains("add:R2"), "{plan_text}");

    // netlist.apply parity after netlist.plan (registry, tl, MCP yield byte-identical boards).
    let pre_cmd = format!("netlist.plan path=\"{net_s}\" libs=\"{libs_s}\"");
    let out = ticad_testkit::parity_run(
        &registry,
        &board,
        &[&pre_cmd],
        "netlist.apply",
        Params::new(),
        |_reg, _p| "netlist.apply".to_owned(),
    );
    let text = String::from_utf8_lossy(&out.bytes);
    assert!(text.contains("\"R1\"") && text.contains("\"R2\""), "expected R1 and R2 in board");
}
