//! Bulk remapping of 3D model paths (T4.034): `model.remap_paths` on a board and on a
//! footprint library.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use ticad_edit::commands::registry;
use ticad_engine::command::{Params, Value};
use ticad_engine::{Engine, Reply};
use ticad_lib::model_paths::{board_refs, ModelPathResolver, Rule, Status};

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> TempDir {
        let dir = std::env::temp_dir().join(format!("ticad_model_paths_{}_{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        TempDir(dir)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn model(path: &str) -> String {
    format!("(model \"{path}\" (offset (xyz 1 2 3)) (scale (xyz 1 1 1)) (rotate (xyz 0 0 90)))")
}

fn footprint(i: usize, paths: &[String]) -> String {
    let mut s = format!(
        "(footprint \"L:F\" (layer \"F.Cu\") (uuid \"00000000-0000-0000-0000-{i:012}\") (at {} 10) \
         (property \"Reference\" \"R{i}\" (at 0 0) (layer \"F.SilkS\"))",
        10 + i
    );
    for p in paths {
        s.push_str(&model(p));
    }
    s.push(')');
    s
}

fn board_text(footprints: &[String]) -> String {
    let mut s = String::from(
        "(kicad_pcb (version 20241229) (generator \"pcbnew\") (general (thickness 1.6)) (paper \"A4\") \
         (layers (0 \"F.Cu\" signal) (2 \"B.Cu\" signal) (5 \"F.SilkS\" user) (25 \"Edge.Cuts\" user))",
    );
    for f in footprints {
        let _ = write!(s, "\n{f}");
    }
    s.push_str(")\n");
    s
}

fn open(board: &Path) -> Engine {
    let mut e = Engine::new();
    e.open(board).unwrap();
    e
}

fn run(e: &mut Engine, rules: &str, dry_run: bool, library: Option<&str>) -> Reply {
    let mut p = Params::new().text("rules", rules).with("dry_run", Value::Bool(dry_run));
    if let Some(l) = library {
        p = p.text("library", l);
    }
    let r = registry().invoke(e, "model.remap_paths", p);
    assert!(!r.is_error, "{}", r.text);
    r
}

/// Every model path of the open board, in footprint order.
fn paths(e: &Engine) -> Vec<String> {
    let resolver = ModelPathResolver::for_board(e.board_path().as_deref());
    board_refs(e.board().unwrap(), &resolver).into_iter().map(|r| r.path).collect()
}

/// The reply's lines after the header.
fn listing(r: &Reply) -> Vec<String> {
    r.text.lines().skip(1).map(str::to_owned).collect()
}

fn saved(e: &mut Engine, to: &Path) -> String {
    let r = registry().invoke(e, "board.save", Params::new().text("path", &to.display().to_string()));
    assert!(!r.is_error, "{}", r.text);
    std::fs::read_to_string(to).unwrap()
}

// req: REQ_BRD_192
#[test]
fn req_brd_192_remap_board_model_paths_in_bulk() {
    let dir = TempDir::new("board");
    let board = dir.0.join("b.kicad_pcb");
    let old = |i: usize| format!("${{OLD_3D}}/R.3dshapes/R{i}.step");
    let new = |i: usize| format!("${{KIPRJMOD}}/models/R.3dshapes/R{i}.step");
    let fps: Vec<String> = (0..40).map(|i| footprint(i, &[old(i)])).collect();
    std::fs::write(&board, board_text(&fps)).unwrap();
    let mut e = open(&board);
    let original: Vec<String> = (0..40).map(old).collect();
    let wanted: Vec<String> = (0..40).map(new).collect();
    assert_eq!(paths(&e), original);

    let entries = e.s().unwrap().entries().len();
    let dry = run(&mut e, "prefix:${OLD_3D}/=${KIPRJMOD}/models/", true, None);
    assert_eq!(listing(&dry).len(), 40, "{}", dry.text);
    assert_eq!(paths(&e), original, "a dry run changes nothing");
    assert_eq!(e.s().unwrap().entries().len(), entries);

    let done = run(&mut e, "prefix:${OLD_3D}/=${KIPRJMOD}/models/", false, None);
    assert_eq!(listing(&done), listing(&dry));
    assert_eq!(paths(&e), wanted);
    assert_eq!(e.s().unwrap().entries().len(), entries + 1, "one commit");

    let text = saved(&mut e, &dir.0.join("after.kicad_pcb"));
    assert!(wanted.iter().all(|p| text.contains(&format!("\"{p}\""))), "{text}");
    assert!(!text.contains("OLD_3D"));
    assert_eq!(text.matches("(offset").count(), 40, "the rest of each model node is kept");
    assert_eq!(paths(&open(&dir.0.join("after.kicad_pcb"))), wanted);

    let undo = registry().invoke(&mut e, "edit.undo", Params::new());
    assert!(!undo.is_error, "{}", undo.text);
    assert_eq!(paths(&e), original, "one undo step restores all 40");
    let text = saved(&mut e, &dir.0.join("undone.kicad_pcb"));
    assert_eq!(text.matches("${OLD_3D}").count(), 40);
}

// req: REQ_LIB_119
#[test]
fn req_lib_119_remap_missing_paths_old_library_paths_and_variables() {
    let dir = TempDir::new("lib");
    let new_models = dir.0.join("models");
    std::fs::create_dir_all(new_models.join("New.3dshapes")).unwrap();
    for f in ["a.step", "b.step", "c.step"] {
        std::fs::write(new_models.join("New.3dshapes").join(f), "x").unwrap();
    }
    // A missing absolute path, an old library path, and an old environment variable.
    let before = ["/gone/models/a.step", "${KIPRJMOD}/Old.3dshapes/b.step", "$(TICAD_OLD_3D)/New.3dshapes/c.step"];
    let after = [
        "${KIPRJMOD}/models/New.3dshapes/a.step",
        "${KIPRJMOD}/models/New.3dshapes/b.step",
        "${KIPRJMOD}/models/New.3dshapes/c.step",
    ];
    let rules = "prefix:/gone/models/=${KIPRJMOD}/models/New.3dshapes/; \
                 library:${KIPRJMOD}/Old.3dshapes=${KIPRJMOD}/models/New.3dshapes; \
                 var:TICAD_OLD_3D=${KIPRJMOD}/models";

    let board = dir.0.join("b.kicad_pcb");
    let fps: Vec<String> = before.iter().enumerate().map(|(i, p)| footprint(i, &[(*p).to_owned()])).collect();
    std::fs::write(&board, board_text(&fps)).unwrap();
    let lib = dir.0.join("Mine.pretty");
    std::fs::create_dir_all(&lib).unwrap();
    for (i, p) in before.iter().enumerate() {
        let text = format!("(footprint \"F{i}\" (version 20241229) (generator \"pcbnew\") (layer \"F.Cu\")\n\t{}\n)\n", model(p));
        std::fs::write(lib.join(format!("F{i}.kicad_mod")), text).unwrap();
    }
    let mut e = open(&board);
    let resolver = ModelPathResolver::for_board(Some(&board));
    let missing = |e: &Engine| {
        board_refs(e.board().unwrap(), &resolver).iter().filter(|r| !matches!(r.status, Status::Found(_))).count()
    };
    assert_eq!(missing(&e), 3);

    // The board.
    let dry = run(&mut e, rules, true, None);
    assert_eq!(paths(&e), before);
    let done = run(&mut e, rules, false, None);
    assert_eq!(listing(&dry), listing(&done), "the dry run lists what is applied");
    assert_eq!(paths(&e), after);
    for (line, (old, new)) in listing(&dry).iter().zip(before.iter().zip(&after)) {
        assert!(line.contains(old) && line.contains(new), "{line}");
    }
    assert_eq!(missing(&e), 0);

    // A library: the same rules, the files rewritten and nothing added or removed.
    let read = |i: usize| std::fs::read_to_string(lib.join(format!("F{i}.kicad_mod"))).unwrap();
    let originals: Vec<String> = (0..3).map(read).collect();
    let dry = run(&mut e, rules, true, Some("Mine.pretty"));
    assert_eq!((0..3).map(read).collect::<Vec<_>>(), originals);
    let done = run(&mut e, rules, false, Some("Mine.pretty"));
    assert_eq!(listing(&dry), listing(&done));
    for (i, p) in after.iter().enumerate() {
        assert!(read(i).contains(&format!("\"{p}\"")), "{}", read(i));
        assert!(read(i).contains("(xyz 0 0 90)"));
    }
    assert_eq!(std::fs::read_dir(&lib).unwrap().count(), 3);
}

#[test]
fn missing_only_leaves_paths_that_resolve() {
    let dir = TempDir::new("missing");
    std::fs::create_dir_all(dir.0.join("m")).unwrap();
    std::fs::write(dir.0.join("m/here.step"), "x").unwrap();
    let board = dir.0.join("b.kicad_pcb");
    let fp = footprint(0, &["${KIPRJMOD}/m/here.step".to_owned(), "${KIPRJMOD}/m/gone.step".to_owned()]);
    std::fs::write(&board, board_text(&[fp])).unwrap();
    let mut e = open(&board);
    let p = Params::new().text("rules", "prefix:${KIPRJMOD}/m/=${KIPRJMOD}/n/").with("missing_only", Value::Bool(true));
    let r = registry().invoke(&mut e, "model.remap_paths", p);
    assert!(!r.is_error, "{}", r.text);
    assert_eq!(paths(&e), ["${KIPRJMOD}/m/here.step", "${KIPRJMOD}/n/gone.step"]);
}

#[test]
fn rules_match_the_written_text_and_report_errors() {
    let apply = |r: &str, p: &str| Rule::parse(r).unwrap().apply(p);
    assert_eq!(apply("library:/a/lib=/b", "/a/library/x.step"), None, "whole components only");
    assert_eq!(apply("library:C:\\old=${NEW}", "C:\\old\\x.step").as_deref(), Some("${NEW}/x.step"));
    assert_eq!(apply("var:A=B", "$(A)/x/${AB}/y").as_deref(), Some("${B}/x/${AB}/y"));
    assert_eq!(apply("pattern:\\.wrl$=.step", "${A}/x.wrl").as_deref(), Some("${A}/x.step"));
    assert_eq!(apply("pattern:^\\$\\{KICAD([0-9]+)_3DMODEL_DIR\\}=${V$1}", "${KICAD8_3DMODEL_DIR}/x").as_deref(), Some("${V8}/x"));
    assert_eq!(apply("prefix:/a=/a", "/a/x"), None, "no change is not a change");
    for bad in ["", "prefix", "prefix:=x", "bogus:a=b", "pattern:(=x", "var:${A=x"] {
        assert!(Rule::parse(bad).is_err(), "{bad}");
    }
}

// req: REQ_BRD_192
#[test]
fn listing_says_whether_each_path_resolves_and_changes_nothing() {
    let dir = TempDir::new("list");
    std::fs::write(dir.0.join("here.step"), "x").unwrap();
    let board = dir.0.join("b.kicad_pcb");
    let models = ["${KIPRJMOD}/here.step", "gone.step", "${TICAD_UNSET_3D}/a.step", "kicad-embed://e.step"];
    let fp = footprint(0, &models.map(str::to_owned));
    std::fs::write(&board, board_text(&[fp])).unwrap();
    let mut e = open(&board);
    let entries = e.s().unwrap().entries().len();
    let r = run(&mut e, "", false, None);
    assert!(r.text.starts_with("4 3D model path(s), 2 not resolved"), "{}", r.text);
    let lines = listing(&r);
    assert_eq!(lines.len(), 4, "{}", r.text);
    for (line, (path, status)) in lines.iter().zip(models.iter().zip(["found", "missing: ", "TICAD_UNSET_3D", "embedded"])) {
        assert!(line.starts_with(&format!("R0\t{path}\t")) && line.contains(status), "{line}");
    }
    assert_eq!(e.s().unwrap().entries().len(), entries);
}

#[test]
fn remap_never_rewrites_an_embedded_reference_or_empties_a_path() {
    let dir = TempDir::new("embedded");
    let board = dir.0.join("b.kicad_pcb");
    let fp = footprint(0, &["kicad-embed://e.wrl".to_owned(), "a.wrl".to_owned()]);
    std::fs::write(&board, board_text(&[fp])).unwrap();
    let mut e = open(&board);
    run(&mut e, "pattern:\\.wrl$=.step", false, None);
    assert_eq!(paths(&e), ["kicad-embed://e.wrl", "a.step"]);
    let r = run(&mut e, "prefix:a.step=", false, None);
    assert!(listing(&r).is_empty(), "{}", r.text);
    assert_eq!(paths(&e), ["kicad-embed://e.wrl", "a.step"]);
}
