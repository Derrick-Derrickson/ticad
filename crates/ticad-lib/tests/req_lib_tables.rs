//! Tests for library tables and the resolver (T3.086, REQ_LIB_069, REQ_LIB_070).
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use ticad_lib::{EntryEdit, LibId, LibTable, Library, Resolver, TableEntry, TableError, TableScope};
use ticad_project::PathVars;

const KICAD_TABLE: &str = include_str!("data/fp-lib-table");
const FOOTPRINT: &str = include_str!("data/R_0603_1608Metric.kicad_mod");

/// A temporary directory removed when dropped.
struct TmpDir(PathBuf);

impl std::ops::Deref for TmpDir {
    type Target = Path;
    fn deref(&self) -> &Path {
        &self.0
    }
}

impl Drop for TmpDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn tmp_dir(tag: &str) -> TmpDir {
    let d = std::env::temp_dir().join(format!("ticad-lib-tables-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    TmpDir(d)
}

fn no_env(_: &str) -> Option<String> {
    None
}

fn resolver(global: LibTable, project: LibTable, dir: &Path) -> Resolver {
    Resolver::new(global, project, PathVars::new(dir, BTreeMap::new(), BTreeMap::new())).with_env(no_env)
}

fn table_of(entries: &[(&str, &str)]) -> LibTable {
    let mut t = LibTable::new();
    for (n, p) in entries {
        t.add(TableEntry::new(*n, *p)).unwrap();
    }
    t
}

/// A `.pretty` directory `name` under `base` holding the footprint `R_0603`.
fn make_pretty(base: &Path, name: &str) -> PathBuf {
    let dir = base.join(name);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("R_0603.kicad_mod"), FOOTPRINT).unwrap();
    dir
}

// req: REQ_LIB_069
#[test]
fn req_lib_069_project_entry_overrides_global_nickname() {
    let tmp = tmp_dir("override");
    let global_dir = make_pretty(&tmp, "global.pretty");
    let project_dir = make_pretty(&tmp, "project.pretty");
    let global = table_of(&[("Shared", global_dir.to_str().unwrap()), ("OnlyGlobal", global_dir.to_str().unwrap())]);
    let project = table_of(&[("Shared", "${KIPRJMOD}/project.pretty"), ("OnlyProject", "${KIPRJMOD}/project.pretty")]);
    let r = resolver(global, project, &tmp);

    assert_eq!(r.library_dir("Shared").unwrap(), project_dir, "the project row wins");
    assert_eq!(r.library_dir("OnlyGlobal").unwrap(), global_dir, "a global-only row still resolves");
    assert_eq!(r.library_dir("OnlyProject").unwrap(), project_dir);
    let rows = r.entries();
    let names: Vec<(&str, TableScope)> = rows.iter().map(|e| (e.entry.nickname.as_str(), e.scope)).collect();
    assert_eq!(names, [("Shared", TableScope::Project), ("OnlyProject", TableScope::Project), ("OnlyGlobal", TableScope::Global)]);
    // The library behind the nickname is the project's, and loads the footprint.
    let lib = r.library(&LibId::new("Shared", "R_0603")).unwrap();
    assert_eq!(lib.dir(), project_dir);
    assert!(lib.list().unwrap().contains(&"R_0603".to_owned()));
    assert_eq!(r.find(&LibId::new("Shared", "R_0603")).unwrap(), project_dir.join("R_0603.kicad_mod"));
}

// req: REQ_LIB_070
#[test]
fn req_lib_070_entry_fields_round_trip_in_fp_lib_table() {
    let tmp = tmp_dir("fields");
    let mut t = LibTable::new();
    let mut e = TableEntry::new("Mine", "${KIPRJMOD}/mine.pretty");
    e.format = "KiCad".into();
    e.options = "a=1".into();
    e.description = "My \"quoted\" parts".into();
    e.enabled = false;
    e.visible = false;
    t.add(e.clone()).unwrap();
    t.add(TableEntry::new("Plain", "/lib/plain.pretty")).unwrap();
    let file = tmp.join("fp-lib-table");
    t.write(&file).unwrap();

    let back = LibTable::read(&file).unwrap();
    assert_eq!(back.entries(), t.entries());
    let got = back.get("Mine").unwrap();
    assert_eq!(got.path, "${KIPRJMOD}/mine.pretty");
    assert_eq!(got.format, "KiCad");
    assert_eq!(got.options, "a=1");
    assert_eq!(got.description, "My \"quoted\" parts");
    assert!(!got.enabled && !got.visible);
    let plain = back.get("Plain").unwrap();
    assert!(plain.enabled && plain.visible);

    // An edit changes only the fields it names.
    let mut back = back;
    back.edit("Mine", &EntryEdit { description: Some("changed".into()), enabled: Some(true), ..Default::default() }).unwrap();
    let g = back.get("Mine").unwrap();
    assert_eq!((g.description.as_str(), g.enabled, g.visible, g.options.as_str()), ("changed", true, false, "a=1"));
    assert!(matches!(back.edit("Nope", &EntryEdit::default()), Err(TableError::NoEntry(_))));
    assert!(matches!(back.add(TableEntry::new("Mine", "x")), Err(TableError::Duplicate(_))));
    back.remove("Plain").unwrap();
    assert!(back.get("Plain").is_none());
}

// req: REQ_LIB_070
#[test]
fn req_lib_070_path_variable_substitution() {
    let tmp = tmp_dir("vars");
    let project_vars = BTreeMap::from([("PARTS".to_owned(), "${KIPRJMOD}/parts".to_owned())]);
    let user_vars = BTreeMap::from([("USERLIBS".to_owned(), "/home/u/libs".to_owned())]);
    let vars = PathVars::new(&*tmp, project_vars, user_vars);
    let project = table_of(&[
        ("A", "${KIPRJMOD}/a.pretty"),
        ("B", "${PARTS}/b.pretty"),
        ("C", "${USERLIBS}/c.pretty"),
        ("D", "${KICADX_FOOTPRINT_DIR}/d.pretty"),
        ("E", "${NOT_DEFINED_ANYWHERE}/e.pretty"),
    ]);
    let r = Resolver::new(LibTable::new(), project, vars).with_env(|n| (n == "KICADX_FOOTPRINT_DIR").then(|| "/share/fp".to_owned()));
    assert_eq!(r.library_dir("A").unwrap(), tmp.join("a.pretty"));
    assert_eq!(r.library_dir("B").unwrap(), tmp.join("parts").join("b.pretty"));
    assert_eq!(r.library_dir("C").unwrap(), PathBuf::from("/home/u/libs/c.pretty"));
    assert_eq!(r.library_dir("D").unwrap(), PathBuf::from("/share/fp/d.pretty"));
    // The message names the entry (UIG-114) and the variable.
    let err = r.library_dir("E").unwrap_err().to_string();
    assert!(err.contains("`E`") && err.contains("NOT_DEFINED_ANYWHERE"), "{err}");
    // The listing carries the same error for that row only.
    let rows = r.entries();
    assert!(rows.iter().find(|e| e.entry.nickname == "E").unwrap().location.is_err());
    assert!(rows.iter().find(|e| e.entry.nickname == "A").unwrap().location.is_ok());
}

// req: REQ_LIB_069
#[test]
fn req_lib_069_disabled_entry_is_not_resolved() {
    let tmp = tmp_dir("disabled");
    let dir = make_pretty(&tmp, "x.pretty");
    let mut project = table_of(&[("On", dir.to_str().unwrap()), ("Off", dir.to_str().unwrap())]);
    project.edit("Off", &EntryEdit { enabled: Some(false), ..Default::default() }).unwrap();
    // A disabled project row also hides the enabled global row of the same nickname.
    let global = table_of(&[("Off", dir.to_str().unwrap())]);
    let r = resolver(global, project, &tmp);
    assert!(r.library_dir("On").is_ok());
    assert!(matches!(r.library_dir("Off"), Err(TableError::Disabled(n)) if n == "Off"));
    assert!(r.library(&LibId::new("Off", "R_0603")).is_err());
    assert!(r.find(&LibId::new("Off", "R_0603")).is_err());
    assert!(r.find(&LibId::new("On", "R_0603")).is_ok());
}

#[test]
fn kicad_fp_lib_table_round_trips_byte_identical() {
    let t = LibTable::parse(KICAD_TABLE).unwrap();
    assert_eq!(t.to_text(), KICAD_TABLE);
    let tmp = tmp_dir("bytes");
    let file = tmp.join("fp-lib-table");
    t.write(&file).unwrap();
    assert_eq!(std::fs::read(&file).unwrap(), KICAD_TABLE.as_bytes());
    // The canonical rendering of a KiCad file is KiCad's own text, even for a table built here.
    let mut rebuilt = LibTable::new();
    for e in t.entries() {
        rebuilt.add(e.clone()).unwrap();
    }
    assert_eq!(rebuilt.to_text(), KICAD_TABLE);
    // The file is replaced in place: no temporary file is left.
    assert_eq!(std::fs::read_dir(&*tmp).unwrap().count(), 1);
}

#[test]
fn unknown_formats_options_and_fields_are_preserved_on_write() {
    let mut t = LibTable::parse(KICAD_TABLE).unwrap();
    let v = t.get("Vendor").unwrap();
    assert_eq!((v.format.as_str(), v.options.as_str(), v.visible), ("Altium", "layer=top;scale=2", false));
    t.edit("Audio_Module", &EntryEdit { description: Some("renamed text".into()), ..Default::default() }).unwrap();
    let text = t.to_text();
    assert!(text.contains("(type \"Altium\") (uri \"/opt/vendor/parts.PcbLib\") (options \"layer=top;scale=2\")"), "{text}");
    assert!(text.contains("(future_field \"kept\" 3)"), "{text}");
    assert!(text.contains("renamed text"));
    // Reading it again keeps everything, and the unreadable format is not resolved.
    let again = LibTable::parse(&text).unwrap();
    assert_eq!(again.entries(), t.entries());
    let r = resolver(LibTable::new(), again, Path::new("/proj"));
    assert!(matches!(r.library_dir("Vendor"), Err(TableError::UnsupportedFormat { .. })));
}

#[test]
fn a_file_that_is_not_a_table_is_an_error_and_a_missing_one_is_empty() {
    let tmp = tmp_dir("bad");
    assert!(LibTable::parse("(sym_lib_table)").is_err());
    assert!(LibTable::parse("(fp_lib_table (lib (type \"KiCad\")))").is_err());
    assert!(LibTable::read(&tmp.join("absent")).unwrap().entries().is_empty());
    std::fs::write(tmp.join("fp-lib-table"), "(not a table").unwrap();
    assert!(matches!(LibTable::read(&tmp.join("fp-lib-table")), Err(TableError::Parse(..))));
    assert!(matches!(LibTable::new().add(TableEntry::new("a:b", "x")), Err(TableError::InvalidNickname(_))));
}

#[test]
fn boards_with_no_tables_use_the_search_directories() {
    let tmp = tmp_dir("fallback");
    make_pretty(&tmp, "Lib.pretty");
    let board = tmp.join("board.kicad_pcb");
    std::fs::write(&board, "(kicad_pcb)").unwrap();
    let libs = ticad_lib::FootprintLibs::with_user_vars(&[tmp.to_path_buf()], Some(&board), BTreeMap::new());
    let r = resolver(LibTable::new(), LibTable::new(), &tmp).with_fallback(libs);
    assert_eq!(r.find(&LibId::new("Lib", "R_0603")).unwrap(), tmp.join("Lib.pretty").join("R_0603.kicad_mod"));
    assert!(r.find(&LibId::new("Missing", "R_0603")).is_err());
}
