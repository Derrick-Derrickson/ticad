//! `lib.filter` (T4.033, REQ_LIB_102) over a project library table.

use std::path::PathBuf;

use ticad_edit::commands::registry;
use ticad_engine::command::{Params, Value};
use ticad_engine::Engine;

struct TempDir(PathBuf);

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn run(e: &mut Engine, p: Params) -> (bool, String) {
    let r = registry().invoke(e, "lib.filter", p);
    (!r.is_error, r.text)
}

// req: REQ_LIB_102
#[test]
fn lib_filter_command_lists_matching_parts() {
    let dir = TempDir(std::env::temp_dir().join(format!("ticad-lib-filter-cmd-{}", std::process::id())));
    let lib = dir.0.join("caps.pretty");
    std::fs::create_dir_all(&lib).unwrap();
    // Keep this machine's global library table out: CI's KiCad writes one.
    let config = dir.0.join("config");
    std::fs::create_dir_all(&config).unwrap();
    // SAFETY: this binary has one test, so no other thread reads the environment.
    unsafe {
        for name in ["XDG_CONFIG_HOME", "HOME", "APPDATA"] {
            std::env::set_var(name, &config);
        }
    }
    for (name, value) in [("C1", "10nF"), ("C2", "100nF"), ("C3", "1uF")] {
        let src = format!("(footprint \"{name}\" (layer \"F.Cu\") (property \"Capacitance\" \"{value}\" (at 0 0 0) (layer \"F.Fab\")))\n");
        std::fs::write(lib.join(format!("{name}.kicad_mod")), src).unwrap();
    }
    let board = dir.0.join("b.kicad_pcb");
    std::fs::write(&board, "(kicad_pcb (version 20241229) (generator \"test\"))\n").unwrap();
    std::fs::write(
        dir.0.join("fp-lib-table"),
        "(fp_lib_table (lib (name \"T4033Caps\") (type \"KiCad\") (uri \"${KIPRJMOD}/caps.pretty\") (options \"\") (descr \"\")) (lib (name \"T4033Gone\") (type \"KiCad\") (uri \"${T4033_UNDEFINED}/gone.pretty\") (options \"\") (descr \"\")))\n",
    )
    .unwrap();
    let mut e = Engine::new();
    e.open(&board).expect("board opens");
    let only = || Params::new().text("library", "T4033Caps");

    let (ok, text) = run(&mut e, only().text("filter", "capacitance >= 100 nF"));
    assert!(ok, "{text}");
    assert_eq!(text, "T4033Caps:C2\tcapacitance=100nF\nT4033Caps:C3\tcapacitance=1uF");

    let (ok, text) = run(&mut e, only().text("filter", "capacitance >= 100 nF").with("limit", Value::Int(1)));
    assert!(ok, "{text}");
    assert!(text.starts_with("T4033Caps:C2\t") && text.ends_with("1 more parts match; raise `limit` to list them"), "{text}");

    let (ok, text) = run(&mut e, only().text("filter", "capacitance > 1 F"));
    assert!(ok && text == "no parts match", "{text}");

    let (ok, text) = run(&mut e, only().text("filter", "capacitance >= 1 nF").with("limit", Value::Int(-1)));
    assert!(!ok && text.contains("negative"), "{text}");

    let (ok, text) = run(&mut e, Params::new().text("filter", "name ~ C").text("library", "NoSuch"));
    assert!(!ok && text.starts_with("no readable library `NoSuch` in the library tables: "), "{text}");

    // A command line: the filter's own `=` is not taken for a named parameter.
    let line = "lib.filter capacitance>=100nF && name=C2 library=T4033Caps";
    let (id, params) = ticad_edit::tl::parse_line(&registry(), line).unwrap().unwrap();
    let reply = registry().invoke(&mut e, &id, params);
    assert_eq!(reply.text, "T4033Caps:C2\tcapacitance=100nF");

    let (ok, text) = run(&mut e, only().text("filter", "capacitance >= lots"));
    assert!(!ok && text.contains("number"), "{text}");
}
