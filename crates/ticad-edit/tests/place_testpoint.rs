//! Command-level tests for `place.test_point` through registry, tl, and MCP (T3.031, REQ_BRD_217).

use std::path::PathBuf;
use ticad_dsl::generated::format_line;
use ticad_edit::commands::registry;
use ticad_engine::command::Params;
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
