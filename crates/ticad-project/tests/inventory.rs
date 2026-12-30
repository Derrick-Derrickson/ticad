use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};
use ticad_project::{FileGroup, FileKind, Inventory, InventoryEntry, InventoryWatcher, Project};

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
    let d = std::env::temp_dir().join(format!("ticad-inventory-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    Tmp(d)
}

fn put(dir: &Path, rel: &str, text: &str) {
    let p = dir.join(rel);
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, text).unwrap();
}

const FP_TABLE: &str = r#"(fp_lib_table
  (version 7)
  (lib (name "Local") (type "KiCad") (uri "${KIPRJMOD}/libs/local.pretty") (options "") (descr ""))
  (lib (name "Gone") (type "KiCad") (uri "${KIPRJMOD}/libs/gone.pretty") (options "") (descr ""))
  (lib (name "Stock") (type "KiCad") (uri "${TICAD_TEST_UNDEFINED}/R.pretty") (options "") (descr ""))
)
"#;
const SYM_TABLE: &str = r#"(sym_lib_table
  (version 7)
  (lib (name "Symbols") (type "KiCad") (uri "${KIPRJMOD}/amp.kicad_sym") (options "") (descr ""))
)
"#;

fn fixture(name: &str) -> Tmp {
    let d = tmp(name);
    for f in ["amp.kicad_pro", "amp.kicad_pcb", "amp.kicad_dru", "amp.kicad_sch", "amp.kicad_sym", "notes.txt", "amp.ticad_job", "release.kicad_jobset"] {
        put(&d, f, "{}");
    }
    put(&d, "fp-lib-table", FP_TABLE);
    put(&d, "sym-lib-table", SYM_TABLE);
    put(&d, "libs/local.pretty/R.kicad_mod", "(footprint)");
    put(&d, "extra.pretty/C.kicad_mod", "(footprint)");
    put(&d, "gerbers/amp-F_Cu.gtl", "G04*");
    put(&d, "gerbers/amp.drl", "M48");
    put(&d, "amp-bom.csv", "ref");
    put(&d, "datasheets/regulator.pdf", "%PDF");
    // Hidden, backup and lock files are not listed.
    put(&d, ".amp.ticad-journal", "x");
    put(&d, ".git/config", "x");
    put(&d, "amp-backups/amp.zip", "x");
    put(&d, "_autosave-amp.kicad_pcb", "x");
    put(&d, "~amp.kicad_pcb.lck", "x");
    put(&d, "amp.kicad_pcb-bak", "x");
    d
}

fn paths(inv: &Inventory, group: FileGroup) -> Vec<&str> {
    inv.group(group).map(|e| e.path.as_str()).collect()
}

fn entry<'a>(inv: &'a Inventory, path: &str) -> &'a InventoryEntry {
    inv.entries.iter().find(|e| e.path == path).unwrap_or_else(|| panic!("no {path} in {inv:#?}"))
}

// req: REQ_UI_238
#[test]
fn req_ui_238_inventory_groups_board_rules_libraries_outputs() {
    let d = fixture("groups");
    let inv = Project::open(&*d).unwrap().inventory();

    assert_eq!(paths(&inv, FileGroup::Boards), ["amp.kicad_pcb"]);
    assert_eq!(paths(&inv, FileGroup::Rules), ["amp.kicad_dru"]);
    assert_eq!(
        paths(&inv, FileGroup::Libraries),
        ["${TICAD_TEST_UNDEFINED}/R.pretty", "amp.kicad_sym", "extra.pretty", "libs/gone.pretty", "libs/local.pretty"]
    );
    assert_eq!(
        paths(&inv, FileGroup::Outputs),
        ["amp-bom.csv", "amp.ticad_job", "gerbers/amp-F_Cu.gtl", "gerbers/amp.drl", "release.kicad_jobset"]
    );
    assert_eq!(
        paths(&inv, FileGroup::Other),
        ["amp.kicad_pro", "amp.kicad_sch", "datasheets/regulator.pdf", "fp-lib-table", "notes.txt", "sym-lib-table"]
    );

    assert_eq!(entry(&inv, "amp.kicad_pcb").kind, FileKind::Board);
    assert_eq!(entry(&inv, "amp.ticad_job").kind, FileKind::OutputJob);
    assert_eq!(entry(&inv, "gerbers/amp.drl").kind, FileKind::Output);
    let local = entry(&inv, "libs/local.pretty");
    assert_eq!((local.kind, local.name.as_deref(), local.missing), (FileKind::FootprintLibrary, Some("Local"), false));
    assert_eq!(entry(&inv, "extra.pretty").name, None);
    assert!(entry(&inv, "libs/gone.pretty").missing);
    assert!(entry(&inv, "${TICAD_TEST_UNDEFINED}/R.pretty").missing);
    let sym = entry(&inv, "amp.kicad_sym");
    assert_eq!((sym.kind, sym.name.as_deref()), (FileKind::SymbolLibrary, Some("Symbols")));
    assert!(inv.entries.iter().all(|e| !e.open && !e.modified && !Path::new(&e.path).is_absolute()));
}

#[test]
fn inventory_lists_a_kicad_project_without_ticad_toml_or_board() {
    let d = tmp("pro-only");
    put(&d, "amp.kicad_pro", "{}");
    let inv = Project::open(&*d).unwrap().inventory();
    assert_eq!(paths(&inv, FileGroup::Other), ["amp.kicad_pro"]);
    assert_eq!(inv.entries.len(), 1);
}

#[test]
fn inventory_keeps_the_written_form_of_a_variable_pointing_outside() {
    let d = tmp("outside");
    put(&d, "amp.kicad_pro", "{}");
    put(&d, "ticad.toml", "[paths]\nTICAD_TEST_STOCK = \"/ticad-test-stock\"\n");
    put(&d, "fp-lib-table", "(fp_lib_table (lib (name \"Stock\") (type \"KiCad\") (uri \"${TICAD_TEST_STOCK}/R.pretty\")))");
    let inv = Project::open(&*d).unwrap().inventory();
    assert_eq!(paths(&inv, FileGroup::Libraries), ["${TICAD_TEST_STOCK}/R.pretty"]);
    let stock = entry(&inv, "${TICAD_TEST_STOCK}/R.pretty");
    assert!(stock.missing);
    // What opens it gets the folder the variable points to.
    assert!(stock.location.as_ref().is_some_and(|l| l.ends_with("ticad-test-stock/R.pretty")));
}

#[test]
fn inventory_marks_open_and_modified_files() {
    let d = fixture("state");
    let mut project = Project::open(&*d).unwrap();
    project.set_rules_text("(version 1)".into());
    let mut inv = project.inventory();
    assert!(entry(&inv, "amp.kicad_dru").modified);
    inv.mark(&[d.join("amp.kicad_pcb")], &[d.join("amp.kicad_pcb")]);
    let board = entry(&inv, "amp.kicad_pcb");
    assert!(board.open && board.modified);
    assert!(!entry(&inv, "amp.kicad_sch").open);
}

fn wait_for(rx: &Receiver<Inventory>, what: &str, ok: impl Fn(&Inventory) -> bool) -> Inventory {
    let deadline = Instant::now() + Duration::from_secs(10);
    while Instant::now() < deadline {
        if let Ok(inv) = rx.recv_timeout(Duration::from_millis(100))
            && ok(&inv)
        {
            return inv;
        }
    }
    panic!("no inventory with {what}");
}

// req: REQ_UI_238
#[test]
fn req_ui_238_inventory_updates_on_file_change() {
    let d = fixture("watch");
    let has = |inv: &Inventory, p: &str| inv.entries.iter().any(|e| e.path == p);
    let (_watcher, rx) = InventoryWatcher::start_with_interval(&*d, Duration::from_millis(20), Arc::new(|| {}));
    wait_for(&rx, "the board", |i| has(i, "amp.kicad_pcb"));

    put(&d, "second.kicad_pcb", "(kicad_pcb)");
    wait_for(&rx, "a new board", |i| has(i, "second.kicad_pcb"));

    std::fs::remove_file(d.join("second.kicad_pcb")).unwrap();
    wait_for(&rx, "the board removed", |i| !has(i, "second.kicad_pcb"));

    // A new folder, then a file inside it.
    std::fs::create_dir(d.join("fab")).unwrap();
    put(&d, "fab/top.gbr", "G04*");
    wait_for(&rx, "an output in a new folder", |i| has(i, "fab/top.gbr"));

    // A library table edited in place.
    put(&d, "fp-lib-table", "(fp_lib_table (lib (name \"Only\") (type \"KiCad\") (uri \"${KIPRJMOD}/libs/only.pretty\")))");
    let inv = wait_for(&rx, "the edited table", |i| has(i, "libs/only.pretty"));
    assert!(entry(&inv, "libs/only.pretty").missing);

    // The library the table names appears.
    std::fs::create_dir(d.join("libs/only.pretty")).unwrap();
    wait_for(&rx, "the library found", |i| i.entries.iter().any(|e| e.path == "libs/only.pretty" && !e.missing));
}
