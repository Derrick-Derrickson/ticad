//! Tests for the library and footprint editing commands (T3.089): the library table rows follow
//! the directories.

use std::path::{Path, PathBuf};
use ticad_edit::commands::registry;
use ticad_engine::command::{Params, Value};
use ticad_engine::{Engine, Reply};

struct TempDir(PathBuf);

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A board copy in a temp dir, open.
fn project(tag: &str) -> (TempDir, Engine) {
    let src = Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .map(|a| a.join("corpus/boards/pic_programmer/pic_programmer.kicad_pcb"))
        .find(|p| p.is_file())
        .expect("corpus board pic_programmer not found");
    let dir = std::env::temp_dir().join(format!("ticad_lib_ops_cmd_{}_{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let guard = TempDir(dir.clone());
    std::fs::copy(src, dir.join("pic_programmer.kicad_pcb")).unwrap();
    let mut e = Engine::new();
    e.open(&dir.join("pic_programmer.kicad_pcb")).unwrap();
    (guard, e)
}

fn run(e: &mut Engine, id: &str, p: Params) -> Reply {
    registry().invoke(e, id, p)
}

fn ok(e: &mut Engine, id: &str, p: Params) -> String {
    let r = run(e, id, p);
    assert!(!r.is_error, "{id}: {}", r.text);
    r.text
}

fn params(pairs: &[(&str, &str)]) -> Params {
    pairs.iter().fold(Params::new(), |p, (k, v)| p.text(k, v))
}

#[test]
fn library_commands_keep_the_table_in_step() {
    let (dir, mut e) = project("table");
    let root = &dir.0;
    let table = || std::fs::read_to_string(root.join("fp-lib-table")).unwrap();

    ok(&mut e, "lib.create", params(&[("path", "${KIPRJMOD}/Mine")]));
    assert!(root.join("Mine.pretty").is_dir());
    assert!(table().contains("(name \"Mine\") (type \"KiCad\") (uri \"${KIPRJMOD}/Mine.pretty\")"), "{}", table());
    let again = run(&mut e, "lib.create", params(&[("path", "other/Mine")]));
    assert!(again.is_error && again.text.contains("exists"), "{}", again.text);
    assert!(!root.join("other/Mine.pretty").exists(), "a refused command changes nothing");

    // a relative path is beside the board, and is written that way
    ok(&mut e, "lib.create", params(&[("path", "Second")]));
    assert!(table().contains("${KIPRJMOD}/Second.pretty"), "{}", table());

    ok(&mut e, "lib.rename", params(&[("library", "Mine"), ("name", "Ours")]));
    assert!(root.join("Ours.pretty").is_dir() && !root.join("Mine.pretty").exists());
    assert!(table().contains("(name \"Ours\") (type \"KiCad\") (uri \"${KIPRJMOD}/Ours.pretty\")"), "{}", table());
    assert!(run(&mut e, "lib.rename", params(&[("library", "Ours"), ("name", "Second")])).is_error);

    ok(&mut e, "lib.footprint_create", params(&[("footprint", "Ours:Part")]));
    ok(&mut e, "lib.copy", params(&[("library", "Ours"), ("path", "Backup")]));
    assert!(root.join("Backup.pretty/Part.kicad_mod").is_file() && root.join("Ours.pretty").is_dir());

    ok(&mut e, "lib.save_as", params(&[("library", "Ours"), ("path", "Saved")]));
    assert!(table().contains("(name \"Ours\") (type \"KiCad\") (uri \"${KIPRJMOD}/Saved.pretty\")"), "{}", table());
    assert!(root.join("Saved.pretty/Part.kicad_mod").is_file() && root.join("Ours.pretty/Part.kicad_mod").is_file());

    ok(&mut e, "lib.move", params(&[("library", "Ours"), ("path", "parts/Ours")]));
    assert!(root.join("parts/Ours.pretty/Part.kicad_mod").is_file() && !root.join("Saved.pretty").exists());
    assert!(table().contains("${KIPRJMOD}/parts/Ours.pretty"), "{}", table());

    // clipboard: cut from one library, paste into another
    let text = ok(&mut e, "lib.footprint_cut", params(&[("footprint", "Ours:Part")]).with("permanent", Value::Bool(true)));
    assert!(!root.join("parts/Ours.pretty/Part.kicad_mod").exists());
    let pasted = ok(&mut e, "lib.footprint_paste", params(&[("library", "Second"), ("text", &text)]));
    assert!(pasted.contains("Second:Part"), "{pasted}");
    ok(&mut e, "lib.footprint_move", params(&[("footprint", "Second:Part"), ("to", "Ours:Moved")]));
    assert!(root.join("parts/Ours.pretty/Moved.kicad_mod").is_file());

    ok(&mut e, "lib.delete", params(&[("library", "Second")]).with("permanent", Value::Bool(true)));
    assert!(!root.join("Second.pretty").exists() && !table().contains("Second"), "{}", table());
    assert_eq!(e.s().unwrap().history().len(), 0, "library files are not the board");
}

#[test]
fn a_refused_library_command_leaves_table_and_files() {
    let (dir, mut e) = project("refused");
    let root = &dir.0;
    // a table row that points at the project directory must never take it away
    ok(&mut e, "lib.table_add", params(&[("nickname", "Here"), ("path", "${KIPRJMOD}")]));
    let before = std::fs::read_to_string(root.join("fp-lib-table")).unwrap();
    for (id, p) in [
        ("lib.delete", params(&[("library", "Here")]).with("permanent", Value::Bool(true))),
        ("lib.move", params(&[("library", "Here"), ("path", "gone")])),
        ("lib.rename", params(&[("library", "Here"), ("name", "Gone")])),
    ] {
        let r = run(&mut e, id, p);
        assert!(r.is_error && r.text.contains("not a .pretty directory"), "{id}: {}", r.text);
        assert_eq!(std::fs::read_to_string(root.join("fp-lib-table")).unwrap(), before, "{id}");
    }
    assert!(root.join("pic_programmer.kicad_pcb").is_file());
    let r = run(&mut e, "lib.footprint_delete", params(&[("footprint", "Part")]));
    assert!(r.is_error && r.text.contains("library:name"), "{}", r.text);
}

/// `lib.from_board` makes a new library with its table row, and takes the selection or the whole
/// board into an existing one.
// req: REQ_LIB_078
#[test]
fn req_lib_078_command_makes_a_library_from_the_selection_and_the_board() {
    let (dir, mut e) = project("from_board");
    let lib = dir.0.join("Picked.pretty");
    let count = || std::fs::read_dir(&lib).unwrap().count();
    let r = registry();
    let before = e.s().unwrap().history().len();

    let none = r.invoke(&mut e, "lib.from_board", params(&[("target", "${KIPRJMOD}/Picked"), ("scope", "selection")]));
    assert!(none.is_error && !lib.exists(), "nothing selected: {}", none.text);
    r.selection().add(e.board().unwrap().footprints[0].uuid.clone());
    let one = r.invoke(&mut e, "lib.from_board", params(&[("target", "${KIPRJMOD}/Picked"), ("scope", "selection")]));
    assert!(!one.is_error, "{}", one.text);
    assert_eq!(count(), 1);
    let table = std::fs::read_to_string(dir.0.join("fp-lib-table")).unwrap();
    assert!(table.contains("${KIPRJMOD}/Picked.pretty"), "{table}");

    let all = r.invoke(&mut e, "lib.from_board", params(&[("target", "Picked")]));
    assert!(!all.is_error && all.text.contains("already there 1"), "{}", all.text);
    assert!(count() > 10);
    let unknown = r.invoke(&mut e, "lib.from_board", params(&[("target", "Nope")]));
    assert!(unknown.is_error && unknown.text.contains("unknown library"), "{}", unknown.text);
    assert_eq!(e.s().unwrap().history().len(), before, "the board is not changed");
}

/// `lib.import` writes a foreign library into a new native one with its table row, and returns the
/// loss log that it writes beside it.
#[test]
fn lib_import_command_writes_the_library_and_returns_the_log() {
    let (dir, mut e) = project("import");
    let root = &dir.0;
    let lbr = "<eagle><drawing><library><packages><package name=\"CHIP\"><smd name=\"1\" x=\"0\" y=\"0\" dx=\"1\" dy=\"1\" layer=\"1\"/><dimension x1=\"0\" y1=\"0\" x2=\"1\" y2=\"0\" x3=\"0\" y3=\"1\"/></package></packages></library></drawing></eagle>";
    std::fs::write(root.join("vendor.lbr"), lbr).unwrap();
    std::fs::write(root.join("junk.txt"), "not a library").unwrap();

    let bad = run(&mut e, "lib.import", params(&[("source", "junk.txt"), ("to", "${KIPRJMOD}/Vendor")]));
    assert!(bad.is_error && bad.text.contains("not recognised"), "{}", bad.text);
    assert!(!root.join("Vendor.pretty").exists() && !root.join("fp-lib-table").exists(), "a refused import changes nothing");

    let text = ok(&mut e, "lib.import", params(&[("source", "vendor.lbr"), ("to", "${KIPRJMOD}/Vendor")]));
    assert!(text.contains("imported 1 footprint(s)") && text.contains("CHIP/dimension"), "{text}");
    assert!(root.join("Vendor.pretty/CHIP.kicad_mod").is_file());
    let log = std::fs::read_to_string(root.join("Vendor.import-vendor.lbr.log")).unwrap();
    assert!(text.contains(log.trim_end()), "{text}");
    let table = std::fs::read_to_string(root.join("fp-lib-table")).unwrap();
    assert!(table.contains("${KIPRJMOD}/Vendor.pretty"), "{table}");

    // by nickname: the footprint is there already, unless overwriting
    let again = run(&mut e, "lib.import", params(&[("source", "vendor.lbr"), ("to", "Vendor"), ("format", "eagle")]));
    assert!(again.is_error && again.text.contains("already has"), "{}", again.text);
    let over = ok(&mut e, "lib.import", params(&[("source", "vendor.lbr"), ("to", "Vendor")]).with("overwrite", Value::Bool(true)));
    assert!(!over.contains("note:"), "{over}");

    // the same directory again has its row already; another of that name gets none, and says so
    let same = ok(&mut e, "lib.import", params(&[("source", "vendor.lbr"), ("to", "${KIPRJMOD}/Vendor")]).with("overwrite", Value::Bool(true)));
    assert!(!same.contains("note:"), "{same}");
    let other = ok(&mut e, "lib.import", params(&[("source", "vendor.lbr"), ("to", "${KIPRJMOD}/other/Vendor")]));
    assert!(other.contains("note: the nickname `Vendor` already names another library"), "{other}");
    assert!(root.join("other/Vendor.pretty/CHIP.kicad_mod").is_file());
    assert_eq!(std::fs::read_to_string(root.join("fp-lib-table")).unwrap(), table, "no row is added or changed");
    assert_eq!(e.s().unwrap().history().len(), 0, "library files are not the board");
}

/// `lib.upgrade` takes the libraries of the tables by nickname, from tl too.
// req: REQ_LIB_083
#[test]
fn req_lib_083_command_upgrades_the_named_libraries() {
    let (dir, mut e) = project("upgrade");
    let r = registry();
    ok(&mut e, "lib.create", params(&[("path", "Mine")]));
    ok(&mut e, "lib.create", params(&[("path", "Other")]));
    let old = "(module Old (layer F.Cu) (fp_text reference REF** (at 0 0) (layer F.SilkS)))";
    for lib in ["Mine", "Other"] {
        std::fs::write(dir.0.join(format!("{lib}.pretty/Old.kicad_mod")), old).unwrap();
    }
    let read = |lib: &str| std::fs::read_to_string(dir.0.join(format!("{lib}.pretty/Old.kicad_mod"))).unwrap();
    let line = |e: &mut Engine, line: &str| {
        let (id, p) = ticad_edit::tl::parse_line(&r, line).unwrap().unwrap();
        r.invoke(e, &id, p)
    };

    let dry = line(&mut e, "lib.upgrade Mine Other dry_run=true");
    assert!(!dry.is_error && dry.text.starts_with("dry run: 2 would be upgraded"), "{}", dry.text);
    assert_eq!((read("Mine"), read("Other")), (old.to_owned(), old.to_owned()));
    let one = line(&mut e, "lib.upgrade Mine");
    assert!(!one.is_error && one.text.starts_with("1 upgraded, 0 unchanged, 0 failed"), "{}", one.text);
    assert!(read("Mine").starts_with("(footprint \"Old\""), "{}", read("Mine"));
    assert_eq!(read("Other"), old, "only the named library");
    let unknown = line(&mut e, "lib.upgrade Nope");
    assert!(unknown.is_error && unknown.text.contains("unknown library `Nope`"), "{}", unknown.text);
    assert_eq!(e.s().unwrap().history().len(), 0, "library files are not the board");
}

/// `lib.check` and `lib.report` take a library of the tables by nickname, from tl and the
/// registry alike, write their report files beside the board and change nothing.
// req: REQ_LIB_057
#[test]
fn req_lib_057_command_checks_and_reports_a_library() {
    let (dir, mut e) = project("check");
    let r = registry();
    ok(&mut e, "lib.create", params(&[("path", "Mine")]));
    let part = "(footprint \"Bare\" (version 20241229) (layer \"F.Cu\") (descr \"a, b\") (pad \"1\" smd rect (at 0 0) (size 1 1) (layers \"F.Cu\" \"F.Paste\" \"F.Mask\")))";
    std::fs::write(dir.0.join("Mine.pretty/Bare.kicad_mod"), part).unwrap();
    std::fs::write(dir.0.join("lib.kicad_dru"), "(version 1)\n(rule \"names\" (constraint footprint_name (allowed \"R_.*\")))\n").unwrap();
    let line = |e: &mut Engine, line: &str| {
        let (id, p) = ticad_edit::tl::parse_line(&r, line).unwrap().unwrap();
        r.invoke(e, &id, p)
    };
    let read = |file: &str| std::fs::read_to_string(dir.0.join(file)).unwrap();

    let by_tl = line(&mut e, "lib.check Mine rules=lib.kicad_dru");
    assert!(!by_tl.is_error, "{}", by_tl.text);
    for part in ["1 footprints, 1 with violations", "footprint_missing_courtyard", "library_footprint_name"] {
        assert!(by_tl.text.contains(part), "{part}: {}", by_tl.text);
    }
    let by_registry = r.invoke(&mut e, "lib.check", params(&[("library", "Mine"), ("rules", "lib.kicad_dru")]));
    assert_eq!(by_tl.text, by_registry.text);

    let written = line(&mut e, "lib.check Mine out=check.csv");
    assert!(!written.is_error && written.text.contains("written to"), "{}", written.text);
    assert!(read("check.csv").contains("Bare,warning,footprint_missing_courtyard,"), "{}", read("check.csv"));
    let report = line(&mut e, "lib.report Mine out=${KIPRJMOD}/report.csv");
    assert!(!report.is_error, "{}", report.text);
    assert!(read("report.csv").contains("Bare,\"a, b\",,1,1,1,,\"0 errors, 1 warnings\""), "{}", read("report.csv"));
    assert!(line(&mut e, "lib.report Mine").text.contains("description: a, b"));

    for (command, says) in [
        ("lib.check Nope", "unknown library `Nope`"),
        ("lib.check Mine out=Mine.pretty/Bare.kicad_mod", "must end in .txt, .csv or .json"),
        ("lib.check Mine rules=none.kicad_dru", "cannot read"),
        ("lib.report Nope", "unknown library `Nope`"),
    ] {
        let reply = line(&mut e, command);
        assert!(reply.is_error && reply.text.contains(says), "{command}: {}", reply.text);
    }
    assert_eq!(read("Mine.pretty/Bare.kicad_mod"), part, "the library is not changed");
    assert_eq!(e.s().unwrap().history().len(), 0, "a check is not a change");
}
