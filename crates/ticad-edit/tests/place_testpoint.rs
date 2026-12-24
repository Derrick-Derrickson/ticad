//! Command-level tests for `place.test_point` and `edit.test_point` through registry, tl, and MCP
//! (T3.031, REQ_BRD_217, REQ_BRD_218).

use std::path::PathBuf;
use ticad_dsl::generated::format_line;
use ticad_edit::commands::registry;
use ticad_engine::command::{Params, Value};
use ticad_engine::Engine;
use ticad_model::pad::FabProperty;
use ticad_testkit::parity_run;

struct Scratch(PathBuf);

impl Scratch {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "ticad_place_testpoint_{}_{}",
            std::process::id(),
            tag
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn new_board_with_net(tag: &str, net_name: &str) -> (Scratch, PathBuf, Engine) {
    let dir = Scratch::new(tag);
    let path = dir.0.join("board.kicad_pcb");
    let pcb = format!(
        "(kicad_pcb (version 20260206) (generator \"ticad\")\n\t(layers\n\t\t(0 \"F.Cu\" signal)\n\t\t(31 \"B.Cu\" signal)\n\t\t(37 \"F.Mask\" user)\n\t\t(38 \"B.Mask\" user)\n\t)\n\t(net 0 \"\")\n\t(net 1 \"{net_name}\")\n)\n"
    );
    std::fs::write(&path, pcb).unwrap();
    let mut e = Engine::new();
    e.open(&path).unwrap();
    (dir, path, e)
}

#[test]
fn place_test_point_pad_and_via_undo_in_one_step() {
    let (_dir, _path, mut e) = new_board_with_net("undo", "SIG");
    let reg = registry();

    let r1 = reg.invoke(
        &mut e,
        "place.test_point",
        Params::new()
            .text("at", "25,30")
            .text("net", "SIG")
            .text("kind", "pad"),
    );
    assert!(!r1.is_error, "place.test_point pad failed: {}", r1.text);
    assert_eq!(e.board().unwrap().footprints.len(), 1);
    assert_eq!(
        e.board().unwrap().footprints[0].pads[0].fab_property,
        FabProperty::TestPoint
    );

    let r2 = reg.invoke(
        &mut e,
        "place.test_point",
        Params::new()
            .text("at", "45,30")
            .text("net", "SIG")
            .text("kind", "via"),
    );
    assert!(!r2.is_error, "place.test_point via failed: {}", r2.text);
    assert_eq!(e.board().unwrap().vias.len(), 1);
    assert!(e.board().unwrap().vias[0].padstack.test_point.is_some());

    // One undo removes the via; a second undo removes the pad footprint.
    e.undo().unwrap();
    assert_eq!(e.board().unwrap().vias.len(), 0);
    assert_eq!(e.board().unwrap().footprints.len(), 1);

    e.undo().unwrap();
    assert_eq!(e.board().unwrap().footprints.len(), 0);
}

#[test]
fn place_test_point_parity_across_registry_tl_and_mcp() {
    let (_dir, path, _e) = new_board_with_net("parity", "VCC");
    let params = Params::new()
        .text("at", "15,20")
        .text("net", "VCC")
        .text("kind", "pad");
    let outcome = parity_run(&registry, &path, &[], "place.test_point", params, |reg, p| {
        format_line(reg, "place.test_point", p).expect("format_line")
    });
    assert_eq!(outcome.steps, 1);

    let params_via = Params::new()
        .text("at", "35,20")
        .text("net", "VCC")
        .text("kind", "via");
    let outcome_via =
        parity_run(&registry, &path, &[], "place.test_point", params_via, |reg, p| {
            format_line(reg, "place.test_point", p).expect("format_line")
        });
    assert_eq!(outcome_via.steps, 1);
}

// req: REQ_BRD_218
#[test]
fn req_brd_218_flag_existing_pad_by_command() {
    let (dir, path, _e) = new_board_with_net("flag", "SIG");
    let text = std::fs::read_to_string(&path).unwrap();
    let footprint = "\t(footprint \"lib:R\" (layer \"F.Cu\") (uuid \"10000000-0000-0000-0000-000000000001\") (at 10 10)\n\t\t(property \"Reference\" \"R1\" (at 0 0) (layer \"F.SilkS\"))\n\t\t(pad \"1\" smd rect (at 0 0) (size 1 1) (layers \"F.Cu\" \"F.Mask\") (net 1 \"SIG\") (uuid \"10000000-0000-0000-0000-000000000002\"))\n\t)\n)\n";
    let with_part = dir.0.join("part.kicad_pcb");
    std::fs::write(&with_part, format!("{}{footprint}", text.strip_suffix(")\n").unwrap())).unwrap();
    let mut e = Engine::new();
    e.open(&with_part).unwrap();
    let reg = registry();
    let property = |e: &Engine| e.board().unwrap().footprints[0].pads[0].fab_property;

    let set = reg.invoke(&mut e, "edit.test_point", Params::new().text("target", "R1.1"));
    assert!(!set.is_error, "flag failed: {}", set.text);
    assert_eq!(property(&e), FabProperty::TestPoint);

    let off = Params::new().text("target", "R1.1").with("on", Value::Bool(false));
    let cleared = reg.invoke(&mut e, "edit.test_point", off);
    assert!(!cleared.is_error, "unflag failed: {}", cleared.text);
    assert_eq!(property(&e), FabProperty::None);

    e.undo().unwrap();
    assert_eq!(property(&e), FabProperty::TestPoint);

    let unknown = reg.invoke(&mut e, "edit.test_point", Params::new().text("target", "R9.1"));
    assert!(unknown.is_error, "an unknown pad must be refused: {}", unknown.text);

    let outcome = parity_run(
        &registry,
        &with_part,
        &[],
        "edit.test_point",
        Params::new().text("target", "R1.1"),
        |reg, p| format_line(reg, "edit.test_point", p).expect("format_line"),
    );
    assert_eq!(outcome.steps, 1);
}
