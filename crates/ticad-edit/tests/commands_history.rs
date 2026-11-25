use std::path::PathBuf;
use std::sync::Arc;
use ticad_edit::commands::history;
use ticad_engine::command::Params;
use ticad_engine::Engine;

fn board() -> PathBuf {
    let rel = "corpus/boards/pic_programmer/pic_programmer.kicad_pcb";
    let here = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    here.ancestors().map(|a| a.join(rel)).find(|p| p.exists()).expect("corpus board not found")
}

/// The board as saved KiCad text (the in-memory board has hash maps with no stable order).
fn state(e: &mut Engine) -> String {
    let p = std::env::temp_dir().join(format!("ticad_commands_history_{}_{:p}.kicad_pcb", std::process::id(), e));
    e.save(Some(&p)).unwrap();
    let s = std::fs::read_to_string(&p).unwrap();
    std::fs::remove_file(&p).ok();
    s
}

fn same_board(a: &mut Engine, b: &mut Engine) {
    assert!(state(a) == state(b), "boards differ");
}

fn engine() -> Engine {
    let mut r = ticad_edit::Registry::new();
    history::register(&mut r).unwrap();
    let mut e = Engine::new();
    e.set_dispatch(Arc::new(r));
    e.open(&board()).unwrap();
    e
}

fn p(name: &str) -> Params {
    Params::new().text("name", name)
}

#[test]
fn commands_history_match_engine_methods() {
    let mut a = engine();
    let mut b = engine();
    // nothing to undo or redo yet
    assert_eq!(a.invoke("edit.undo", Params::new()).text, b.undo().unwrap());
    assert_eq!(a.invoke("redo", Params::new()).text, b.redo().unwrap());
    assert_eq!(a.invoke("ck", p("one")).text, b.checkpoint("one").unwrap());
    a.place("U3", Some(140.0), Some(60.0), None).unwrap();
    b.place("U3", Some(140.0), Some(60.0), None).unwrap();
    assert_eq!(a.invoke("checkpoint.diff", p("one")).text, b.diff("one").unwrap());
    assert_eq!(a.invoke("diff", p("one")).text, b.diff("one").unwrap());
    // undo and redo are not undo steps themselves
    assert_eq!(a.invoke("undo", Params::new()).text, "undone");
    assert_eq!(b.undo().unwrap(), "undone");
    same_board(&mut a, &mut b);
    assert_eq!(a.invoke("redo", Params::new()).text, "redone");
    assert_eq!(b.redo().unwrap(), "redone");
    same_board(&mut a, &mut b);
    assert_eq!(a.invoke("undo", Params::new()).text, "undone");
    assert_eq!(b.undo().unwrap(), "undone");
    assert_eq!(a.invoke("undo", Params::new()).text, "nothing to undo");
    assert_eq!(b.undo().unwrap(), "nothing to undo");
    same_board(&mut a, &mut b);
    a.invoke("edit.redo", Params::new());
    b.redo().unwrap();
    same_board(&mut a, &mut b);
    assert_eq!(a.invoke("rs", p("one")).text, b.restore("one").unwrap());
    same_board(&mut a, &mut b);
    assert_eq!(a.invoke("checkpoint.diff", p("one")).text, b.diff("one").unwrap());
    // errors are errors
    let r = a.invoke("checkpoint.restore", p("missing"));
    assert!(r.is_error);
    assert_eq!(r.text, b.restore("missing").unwrap_err().0);
}

#[test]
fn commands_history_specs_complete() {
    let mut r = ticad_edit::Registry::new();
    history::register(&mut r).unwrap();
    let ids: Vec<_> = r.iter().map(|s| s.id.as_str()).collect();
    assert_eq!(ids, ["checkpoint.diff", "checkpoint.restore", "checkpoint.save", "edit.redo", "edit.undo", "history.depth", "history.jump", "history.list"]);
    for s in r.iter() {
        assert!(!s.title.is_empty() && !s.description.is_empty(), "{}", s.id);
        assert!(s.tl_short.is_some() && s.mcp_name.is_some(), "{}", s.id);
        // every alias, tl word and MCP name resolves to exactly this command
        for n in s.aliases.iter().chain(s.tl_short.iter()).chain(s.mcp_name.iter()) {
            assert_eq!(r.get(n).map(|x| x.id.as_str()), Some(s.id.as_str()), "{n}");
        }
    }
    for (id, alias) in [("edit.undo", "undo"), ("edit.redo", "redo"), ("checkpoint.save", "ck"), ("checkpoint.restore", "rs"), ("checkpoint.diff", "diff")] {
        assert_eq!(r.get(alias).unwrap().id, id);
    }
    assert!(r.get("checkpoint.save").unwrap().params.iter().any(|p| p.name == "name"));
    assert!(r.get("edit.undo").unwrap().params.is_empty());
}
