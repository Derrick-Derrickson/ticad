//! Tests for the `lib.search` command (T3.088).

use std::path::{Path, PathBuf};
use ticad_edit::commands::registry;
use ticad_engine::command::Params;
use ticad_engine::{Engine, Reply};
use ticad_lib::LibraryIndex;

struct TempDir(PathBuf);

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
        // The index cache the command wrote for the test library.
        if let Some(c) = LibraryIndex::cache_file("SearchLib", &self.0.join("SearchLib.pretty")) {
            let _ = std::fs::remove_file(c);
        }
    }
}

fn footprint(name: &str, descr: &str, tags: &str, pads: usize) -> String {
    let mut s = format!("(footprint \"{name}\"\n\t(version 20260206)\n\t(generator \"test\")\n\t(layer \"F.Cu\")\n\t(descr \"{descr}\")\n\t(tags \"{tags}\")\n");
    s.push_str("\t(property \"Reference\" \"REF**\" (at 0 -1 0) (layer \"F.SilkS\"))\n\t(property \"Value\" \"X\" (at 0 1 0) (layer \"F.Fab\"))\n");
    for i in 1..=pads {
        s.push_str(&format!("\t(pad \"{i}\" smd rect (at {i} 0) (size 1 1) (layers \"F.Cu\"))\n"));
    }
    s.push_str(")\n");
    s
}

/// A copy of a corpus board in a temp directory with a project library `SearchLib`.
fn setup(tag: &str) -> (TempDir, PathBuf) {
    let src = Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .map(|a| a.join("corpus/boards/pic_programmer"))
        .find(|p| p.is_dir())
        .expect("corpus board pic_programmer not found");
    let dir = std::env::temp_dir().join(format!("ticad_lib_search_cmd_{}_{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("SearchLib.pretty")).unwrap();
    let dir = std::fs::canonicalize(&dir).unwrap();
    let guard = TempDir(dir.clone());
    std::fs::copy(src.join("pic_programmer.kicad_pcb"), dir.join("pic_programmer.kicad_pcb")).unwrap();
    for (n, d, t, p) in [("R_0603", "Resistor SMD 0603", "resistor", 2), ("SOIC-8", "Small outline, 8 Pin", "SOIC", 8), ("SOIC-14", "Small outline, 14 Pin", "SOIC", 14)] {
        std::fs::write(dir.join("SearchLib.pretty").join(format!("{n}.kicad_mod")), footprint(n, d, t, p)).unwrap();
    }
    (guard, dir.join("pic_programmer.kicad_pcb"))
}

fn run(e: &mut Engine, p: Params) -> Reply {
    registry().invoke(e, "lib.search", p)
}

#[test]
fn lib_search_lists_matches_with_filters() {
    let (_dir, board) = setup("list");
    let mut e = Engine::new();
    e.open(&board).unwrap();
    let add = registry().invoke(&mut e, "lib.table_add", Params::new().text("nickname", "SearchLib").text("path", "${KIPRJMOD}/SearchLib.pretty"));
    assert!(!add.is_error, "{}", add.text);

    let p = || Params::new().text("library", "SearchLib");
    let all = run(&mut e, p());
    assert!(!all.is_error, "{}", all.text);
    let lines: Vec<&str> = all.text.lines().filter(|l| !l.starts_with("warning")).collect();
    assert_eq!(lines, ["SearchLib:R_0603\t2\tResistor SMD 0603", "SearchLib:SOIC-14\t14\tSmall outline, 14 Pin", "SearchLib:SOIC-8\t8\tSmall outline, 8 Pin"], "{}", all.text);

    let r = run(&mut e, p().text("pattern", "soic").text("pads", "8"));
    assert_eq!(r.text.lines().filter(|l| !l.starts_with("warning")).collect::<Vec<_>>(), ["SearchLib:SOIC-8\t8\tSmall outline, 8 Pin"], "{}", r.text);
    let r = run(&mut e, p().text("pattern", "^R_\\d+$").text("regex", "true"));
    assert!(r.text.contains("SearchLib:R_0603") && !r.text.contains("SOIC"), "{}", r.text);
    let r = run(&mut e, p().text("filters", "R_*, SOIC-1?"));
    assert!(r.text.contains("R_0603") && r.text.contains("SOIC-14") && !r.text.contains("SOIC-8"), "{}", r.text);
    let r = run(&mut e, p().text("pattern", "outline").text("limit", "1"));
    assert!(r.text.contains("... 1 more"), "{}", r.text);
    let r = run(&mut e, p().text("pattern", "zzz"));
    assert!(r.text.contains("no footprints found"), "{}", r.text);
}

#[test]
fn lib_search_reports_bad_input_as_messages() {
    let (_dir, board) = setup("bad");
    let mut e = Engine::new();
    e.open(&board).unwrap();
    let r = run(&mut e, Params::new().text("pattern", "(").text("regex", "true"));
    assert!(r.is_error && r.text.contains("invalid regular expression"), "{}", r.text);
    let r = run(&mut e, Params::new().text("pads", "x"));
    assert!(r.is_error && r.text.contains("invalid pad count"), "{}", r.text);
    let r = run(&mut e, Params::new().text("library", "NoSuchLibrary"));
    assert!(r.is_error && r.text.contains("NoSuchLibrary"), "{}", r.text);
}
