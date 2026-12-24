//! Favourite libraries and recently used footprints (T3.092, REQ_LIB_075, REQ_LIB_076).

use std::path::{Path, PathBuf};
use ticad_lib::{LibId, LibTable, Resolver, TableEntry, UserLibraries};
use ticad_project::PathVars;

/// A temporary directory removed when dropped.
struct TmpDir(PathBuf);

impl Drop for TmpDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn tmp_dir(tag: &str) -> TmpDir {
    let d = std::env::temp_dir().join(format!("ticad-lib-favourites-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    TmpDir(d)
}

/// A resolver whose global table has the library `nickname` at `dir`.
fn resolver(root: &Path, rows: &[(&str, &Path)]) -> Resolver {
    let mut table = LibTable::new();
    for (nickname, dir) in rows {
        table.add(TableEntry::new(*nickname, dir.to_str().unwrap())).unwrap();
    }
    Resolver::new(table, LibTable::new(), PathVars::new(root.to_path_buf(), Default::default(), Default::default()))
}

fn id(text: &str) -> LibId {
    LibId::parse(text).unwrap()
}

fn ids(list: &[LibId]) -> Vec<String> {
    list.iter().map(LibId::to_string).collect()
}

// req: REQ_LIB_075
#[test]
fn req_lib_075_pinned_libraries_persist_between_sessions() {
    let tmp = tmp_dir("pins");
    // The state file's directory does not exist before the first change.
    let file = tmp.0.join("user/library_state.json");

    let first = UserLibraries::open(&file);
    assert!(first.pinned().is_empty());
    assert!(first.pin("Resistor_SMD").unwrap());
    assert!(first.pin("No_Such_Library").unwrap());
    assert!(!first.pin("Resistor_SMD").unwrap(), "pinning twice changes nothing");
    drop(first);

    // A library that is not there stays pinned, without error.
    let second = UserLibraries::open(&file);
    assert_eq!(second.pinned(), ["Resistor_SMD", "No_Such_Library"]);
    assert!(second.unpin("Resistor_SMD").unwrap());
    assert!(!second.unpin("Resistor_SMD").unwrap());
    drop(second);

    assert_eq!(UserLibraries::open(&file).pinned(), ["No_Such_Library"]);

    // A file that cannot be understood reads as empty and is not overwritten.
    std::fs::write(&file, "not json").unwrap();
    let broken = UserLibraries::open(&file);
    assert!(broken.pinned().is_empty());
    assert!(broken.pin("Mine").is_err());
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "not json");
}

// req: REQ_LIB_076
#[test]
fn req_lib_076_recent_list_updates_on_use_and_is_bounded() {
    let tmp = tmp_dir("recent");
    let file = tmp.0.join("library_state.json");
    let user = UserLibraries::open(&file);
    assert!(user.recent(3).is_empty());

    for name in ["L:A", "L:B", "L:C"] {
        user.note_used(&id(name), 3).unwrap();
    }
    assert_eq!(ids(&user.recent(3)), ["L:C", "L:B", "L:A"]);

    // Using one again moves it to the front without listing it twice.
    user.note_used(&id("L:A"), 3).unwrap();
    assert_eq!(ids(&user.recent(3)), ["L:A", "L:C", "L:B"]);

    // The oldest leaves when the list is full.
    user.note_used(&id("L:D"), 3).unwrap();
    assert_eq!(ids(&user.recent(3)), ["L:D", "L:A", "L:C"]);

    // A name with no library did not come from one.
    user.note_used(&id("Loose"), 3).unwrap();
    assert_eq!(ids(&user.recent(3)), ["L:D", "L:A", "L:C"]);

    // Several at once are noted in order, the last one newest.
    user.note_used_all(&[id("L:E"), id("L:F")], 3).unwrap();
    assert_eq!(ids(&user.recent(3)), ["L:F", "L:E", "L:D"]);

    // A shorter length applies at once, and the list is kept between sessions.
    assert_eq!(ids(&user.recent(1)), ["L:F"]);
    assert_eq!(ids(&UserLibraries::open(&file).recent(10)), ["L:F", "L:E", "L:D"]);
    user.note_used(&id("L:G"), 0).unwrap();
    assert!(UserLibraries::open(&file).recent(10).is_empty());
}

// req: REQ_LIB_076
#[test]
fn req_lib_076_missing_footprint_drops_from_recents() {
    let tmp = tmp_dir("missing");
    let file = tmp.0.join("library_state.json");
    let lib = tmp.0.join("Mine.pretty");
    let away = tmp.0.join("Away.pretty");
    std::fs::create_dir_all(&lib).unwrap();
    for name in ["Kept", "Gone"] {
        std::fs::write(lib.join(format!("{name}.kicad_mod")), "(footprint \"x\")").unwrap();
    }
    let libraries = resolver(&tmp.0, &[("Mine", &lib), ("Away", &away)]);

    let user = UserLibraries::open(&file);
    for name in ["Mine:Kept", "Away:Part", "Unlisted:Part", "Mine:Gone"] {
        user.note_used(&id(name), 10).unwrap();
    }
    std::fs::remove_file(lib.join("Gone.kicad_mod")).unwrap();

    // The deleted footprint leaves the list for good. A library that is missing, or that no table
    // names, hides its footprints without error and keeps them.
    assert_eq!(ids(&user.recent_available(&libraries, 10)), ["Mine:Kept"]);
    assert_eq!(ids(&UserLibraries::open(&file).recent(10)), ["Unlisted:Part", "Away:Part", "Mine:Kept"]);

    // The missing library comes back and its footprint is listed again.
    std::fs::create_dir_all(&away).unwrap();
    std::fs::write(away.join("Part.kicad_mod"), "(footprint \"x\")").unwrap();
    assert_eq!(ids(&user.recent_available(&libraries, 10)), ["Away:Part", "Mine:Kept"]);

    // The bound counts listed footprints only.
    assert_eq!(ids(&user.recent_available(&libraries, 1)), ["Away:Part"]);
}
