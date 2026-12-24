//! `lib.pin`, `lib.unpin` and the recent footprints noted by placements (T3.092).

use std::path::PathBuf;
use ticad_edit::commands::registry;
use ticad_engine::command::{Params, Value};
use ticad_engine::{Engine, Reply};
use ticad_lib::UserLibraries;

struct TempDir(PathBuf);

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

const BLANK: &str = "(kicad_pcb\n\t(version 20260206)\n\t(generator \"pcbnew\")\n\t(general (thickness 1.6))\n\t(layers\n\t\t(0 \"F.Cu\" signal)\n\t\t(2 \"B.Cu\" signal)\n\t\t(25 \"Edge.Cuts\" user)\n\t)\n\t(setup (pad_to_mask_clearance 0))\n\t(net 0 \"\")\n)\n";
const FP: &str = "(footprint \"FP\"\n\t(layer \"F.Cu\")\n\t(pad \"1\" smd rect (at 0 0) (size 0.8 0.9) (layers \"F.Cu\" \"F.Paste\" \"F.Mask\"))\n)\n";

/// A blank board with the project library `Custom` (footprints `FP` and `FP2`) and a netlist
/// placing one of each.
fn project(tag: &str) -> (TempDir, PathBuf) {
    let dir = std::env::temp_dir().join(format!("ticad_lib_favourites_cmd_{}_{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let lib = dir.join("Custom.pretty");
    std::fs::create_dir_all(&lib).unwrap();
    std::fs::write(lib.join("FP.kicad_mod"), FP).unwrap();
    std::fs::write(lib.join("FP2.kicad_mod"), FP.replace("\"FP\"", "\"FP2\"")).unwrap();
    std::fs::write(dir.join("b.kicad_pcb"), BLANK).unwrap();
    std::fs::write(
        dir.join("fp-lib-table"),
        "(fp_lib_table\n\t(lib (name \"Custom\") (type \"KiCad\") (uri \"${KIPRJMOD}/Custom.pretty\"))\n)\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("b.net"),
        "(export (version \"E\") (components (comp (ref \"R1\") (value \"1k\") (footprint \"Custom:FP\")) (comp (ref \"R2\") (value \"1k\") (footprint \"Custom:FP2\"))) (nets))",
    )
    .unwrap();
    let board = dir.join("b.kicad_pcb");
    (TempDir(dir), board)
}

fn ok(r: Reply) -> String {
    assert!(!r.is_error, "{}", r.text);
    r.text
}

fn recent(user: &UserLibraries) -> Vec<String> {
    user.recent(100).iter().map(ToString::to_string).collect()
}

// req: REQ_LIB_075
#[test]
fn req_lib_075_pin_commands_keep_the_users_favourites_outside_the_project() {
    let (dir, board) = project("pin");
    let state = dir.0.join("user_state.json");
    let reg = registry();
    reg.user_libraries().attach(&state);
    let mut e = Engine::new();
    e.open(&board).unwrap();
    let before = std::fs::read_to_string(&board).unwrap();

    let unknown = reg.invoke(&mut e, "lib.pin", Params::new().text("library", "Nope"));
    assert!(unknown.is_error && unknown.text.contains("Nope"), "{}", unknown.text);
    let pinned = ok(reg.invoke(&mut e, "lib.pin", Params::new().text("library", "Custom")));
    assert!(pinned.contains("Custom"), "{pinned}");
    assert_eq!(UserLibraries::open(&state).pinned(), ["Custom"]);
    assert_eq!(std::fs::read_to_string(&board).unwrap(), before);

    // A pin whose library has since left the tables can still be removed.
    std::fs::remove_file(dir.0.join("fp-lib-table")).unwrap();
    ok(reg.invoke(&mut e, "lib.unpin", Params::new().text("library", "Custom")));
    assert!(UserLibraries::open(&state).pinned().is_empty());
}

// req: REQ_LIB_076
#[test]
fn req_lib_076_netlist_placements_enter_the_recent_list_bounded_by_the_preference() {
    for (command, limit, want) in [("netlist.import", 20, vec!["Custom:FP2", "Custom:FP"]), ("netlist.apply", 1, vec!["Custom:FP2"])] {
        let (dir, board) = project(command);
        let reg = registry();
        let mut e = Engine::new();
        e.open(&board).unwrap();
        ok(reg.invoke(&mut e, "prefs.set", Params::new().text("path", "library.recent_footprints").text("value", &limit.to_string())));
        let net = dir.0.join("b.net").display().to_string();
        if command == "netlist.apply" {
            ok(reg.invoke(&mut e, "netlist.plan", Params::new().text("path", &net)));
            assert!(recent(&reg.user_libraries()).is_empty(), "planning places nothing");
            ok(reg.invoke(&mut e, command, Params::new()));
        } else {
            ok(reg.invoke(&mut e, command, Params::new().text("path", &net)));
        }
        assert_eq!(recent(&reg.user_libraries()), want, "{command}");
    }

    // Placing a pending netlist addition is a placement from a library too.
    let (dir, board) = project("pick");
    let reg = registry();
    let mut e = Engine::new();
    e.open(&board).unwrap();
    ok(reg.invoke(&mut e, "netlist.plan", Params::new().text("path", &dir.0.join("b.net").display().to_string())));
    ok(reg.invoke(&mut e, "place.pick", Params::new().text("reference", "R1").with("x", Value::Length(10_000_000)).with("y", Value::Length(10_000_000))));
    assert_eq!(recent(&reg.user_libraries()), ["Custom:FP"]);
}
