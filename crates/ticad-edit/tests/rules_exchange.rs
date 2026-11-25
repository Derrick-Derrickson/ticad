//! Rule exchange through the command registry (REQ_RUL_021): `rules.export` writes a subset of a
//! corpus board's rules, `rules.import` reads it into another board as one commit, and one undo
//! puts the target's rules and net classes back. Both boards are copies in temp directories, which
//! the test removes, also when it fails.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use ticad_edit::commands::registry;
use ticad_engine::command::Params;
use ticad_engine::Engine;
use ticad_model::NetClass;

/// A directory under the system temp dir, removed on drop.
struct TempDir(PathBuf);

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Copies the corpus project `board` (and the files beside it) into a temp dir and returns the
/// dir and the board file in it. The corpus itself is never opened for editing.
fn corpus_copy(board: &str, tag: &str) -> (TempDir, PathBuf) {
    let src = Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .map(|a| a.join("corpus/boards").join(board))
        .find(|p| p.is_dir())
        .expect("corpus board not found");
    let dir = TempDir(std::env::temp_dir().join(format!(
        "ticad_rules_exchange_{}_{tag}",
        std::process::id()
    )));
    std::fs::create_dir_all(&dir.0).unwrap();
    for e in std::fs::read_dir(&src).unwrap() {
        let e = e.unwrap();
        if e.file_type().unwrap().is_file() && !e.file_name().to_string_lossy().starts_with('~') {
            std::fs::copy(e.path(), dir.0.join(e.file_name())).unwrap();
        }
    }
    let pcb = std::fs::read_dir(&dir.0)
        .unwrap()
        .map(|e| e.unwrap().path())
        .find(|p| p.extension().is_some_and(|x| x == "kicad_pcb"))
        .expect("a board file in the copy");
    (dir, pcb)
}

fn engine_on(pcb: &Path) -> Engine {
    let mut e = Engine::new();
    e.set_dispatch(Arc::new(registry()));
    e.open(pcb).unwrap();
    e
}

/// The rules text and the net classes of the open board: what an import changes.
fn rules_state(e: &Engine) -> (String, Vec<NetClass>) {
    let b = e.board().unwrap();
    (b.custom_rules.clone(), b.rules.netclasses().to_vec())
}

// req: REQ_RUL_021
#[test]
fn req_rul_021_export_and_import_commands_round_trip_one_undo() {
    let (src_dir, src_pcb) = corpus_copy("vme-wren", "src");
    let (_dst_dir, dst_pcb) = corpus_copy("jetson-agx-thor-baseboard", "dst");
    let mut src = engine_on(&src_pcb);
    let mut dst = engine_on(&dst_pcb);
    let file = src_dir.0.join("zse.kicad_dru");
    let file_s = file.to_str().unwrap();

    // A term that matches nothing is an error, and writes no file.
    let r = src.invoke(
        "rules.export",
        Params::new().text("file", file_s).text("select", "no_such_rule"),
    );
    assert!(r.is_error, "{}", r.text);
    assert!(r.text.contains("no_such_rule"), "{}", r.text);
    assert!(!file.exists());

    // Two rules and a net class of the source board.
    let r = src.invoke(
        "rules.export",
        Params::new()
            .text("file", file_s)
            .text("select", "zse_50R_outer zse_50R_inner zse_50r"),
    );
    assert!(!r.is_error, "{}", r.text);
    assert_eq!(
        r.text,
        format!("exported 2 rule(s) and 1 net class(es) to {file_s}")
    );
    assert!(file.exists());

    // Import into the other board: the reply names the rules and the class, and nothing clashes.
    let before = rules_state(&dst);
    let r = dst.invoke("rules.import", Params::new().text("file", file_s));
    assert!(!r.is_error, "{}", r.text);
    assert_eq!(
        r.text,
        format!("imported 2 rule(s) and 1 net class(es) from {file_s}")
    );
    let (rules, classes) = rules_state(&dst);
    assert!(rules.contains("zse_50R_outer") && rules.contains("zse_50R_inner"));
    assert!(classes.iter().any(|c| c.name == "zse_50r"));

    // Importing the same file again changes nothing: no clash, no added rule.
    let once = rules_state(&dst);
    let r = dst.invoke("rules.import", Params::new().text("file", file_s));
    assert!(!r.is_error, "{}", r.text);
    assert_eq!(
        r.text,
        format!("imported 0 rule(s) and 0 net class(es) from {file_s}")
    );
    assert_eq!(rules_state(&dst), once);

    // One undo step: the target's rules and net classes come back.
    let r = dst.invoke("edit.undo", Params::new());
    assert!(!r.is_error, "{}", r.text);
    assert_eq!(rules_state(&dst), before);
}

// req: REQ_RUL_021
#[test]
fn req_rul_021_import_rejects_an_unknown_mode_and_a_missing_file() {
    let (_dir, pcb) = corpus_copy("jetson-agx-thor-baseboard", "modes");
    let mut e = engine_on(&pcb);
    let before = rules_state(&e);

    let r = e.invoke(
        "rules.import",
        Params::new().text("file", "/nonexistent/zse.kicad_dru").text("mode", "overwrite"),
    );
    assert!(r.is_error);
    assert!(r.text.contains("overwrite"), "{}", r.text);

    let r = e.invoke("rules.import", Params::new().text("file", "/nonexistent/zse.kicad_dru"));
    assert!(r.is_error);
    assert_eq!(rules_state(&e), before);
}
