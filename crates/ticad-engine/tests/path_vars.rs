//! Footprint lookup through path variables (REQ_UI_223): a board's `fp-lib-table` uses
//! `${VAR}/Lib.pretty`, and `VAR` comes from the design's own `[paths]` in `ticad.toml`.
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use ticad_engine::structure::FootprintLibs;

/// A temporary directory removed when dropped.
struct Tmp(PathBuf);
impl std::ops::Deref for Tmp {
    type Target = Path;
    fn deref(&self) -> &Path {
        &self.0
    }
}
impl Drop for Tmp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn tmp(name: &str) -> Tmp {
    let d = std::env::temp_dir().join(format!("ticad-engine-pathvars-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    Tmp(d)
}

const FP_LIB_TABLE: &str = "(fp_lib_table\n  (version 7)\n  (lib (name \"Lib\")(type \"KiCad\")(uri \"${VAR}/Lib.pretty\")(options \"\")(descr \"\"))\n)\n";

/// A design directory `dir/proj` holding a board, an `fp-lib-table` and a `ticad.toml` whose
/// `[paths]` are `paths`. Returns the board file.
fn make_design(dir: &Path, paths: &str) -> PathBuf {
    std::fs::create_dir_all(dir).unwrap();
    std::fs::write(dir.join("d.kicad_pro"), "{}\n").unwrap();
    std::fs::write(dir.join("ticad.toml"), format!("[paths]\n{paths}")).unwrap();
    std::fs::write(dir.join("fp-lib-table"), FP_LIB_TABLE).unwrap();
    let board = dir.join("d.kicad_pcb");
    std::fs::write(&board, "(kicad_pcb\n)\n").unwrap();
    board
}

// req: REQ_UI_223
#[test]
fn footprint_lookup_uses_each_roots_project_paths() {
    let (root_a, root_b) = (tmp("lookup-a"), tmp("lookup-b"));
    for root in [&*root_a, &*root_b] {
        let lib = root.join("parts/Lib.pretty");
        std::fs::create_dir_all(&lib).unwrap();
        std::fs::write(lib.join("R_0603.kicad_mod"), "(footprint \"R_0603\")\n").unwrap();
        // The design is the same on both machines; only this root's directory differs.
        let vars = format!("VAR = \"{}\"\n", root.join("parts").display());
        let board = make_design(&root.join("proj"), &vars);
        let libs = FootprintLibs::with_user_vars(&[], Some(&board), BTreeMap::new());
        let found = libs.find("Lib:R_0603").unwrap_or_else(|tried| panic!("not found under {}: {tried:?}", root.display()));
        assert_eq!(found, root.join("parts/Lib.pretty/R_0603.kicad_mod"));
        assert!(libs.undefined_note().is_empty());
    }
}

// req: REQ_UI_223
#[test]
fn footprint_lookup_names_undefined_and_cyclic_variables() {
    let d = tmp("lookup-problems");
    // VAR is not defined anywhere the lookup reads: no [paths] entry, no user entry.
    let board = make_design(&d.join("undef"), "");
    let libs = FootprintLibs::with_user_vars(&[], Some(&board), BTreeMap::new());
    assert!(libs.find("Lib:R_0603").is_err());
    assert!(libs.undefined_note().contains("${VAR}"), "note: {}", libs.undefined_note());

    // A variable whose value refers to itself is reported as such, not as undefined.
    let board = make_design(&d.join("cyclic"), "VAR = \"${VAR}/x\"\n");
    let libs = FootprintLibs::with_user_vars(&[], Some(&board), BTreeMap::new());
    assert!(libs.find("Lib:R_0603").is_err());
    let note = libs.undefined_note();
    assert!(note.contains("refer to themselves ${VAR}"), "note: {note}");
    assert!(!note.contains("undefined path variables"), "note: {note}");

    // A user entry supplies the variable when the design does not.
    let user = BTreeMap::from([("VAR".to_string(), d.join("user-parts").display().to_string())]);
    let lib = d.join("user-parts/Lib.pretty");
    std::fs::create_dir_all(&lib).unwrap();
    std::fs::write(lib.join("R_0603.kicad_mod"), "(footprint \"R_0603\")\n").unwrap();
    let board = make_design(&d.join("user"), "");
    let libs = FootprintLibs::with_user_vars(&[], Some(&board), user);
    assert_eq!(libs.find("Lib:R_0603").unwrap(), lib.join("R_0603.kicad_mod"));
}
