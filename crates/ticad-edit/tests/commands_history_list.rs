use std::path::PathBuf;
use std::sync::Arc;
use ticad_core::Session;
use ticad_edit::commands::history;
use ticad_engine::command::Params;
use ticad_engine::Engine;
use ticad_model::*;

/// A copy of the corpus board in its own temp directory, removed on drop. The commands under test
/// never save, but the state helper does, so the corpus board itself is never opened for writing.
struct TempBoard {
    dir: PathBuf,
    pcb: PathBuf,
}

impl TempBoard {
    fn new(tag: &str) -> TempBoard {
        let rel = "corpus/boards/pic_programmer/pic_programmer.kicad_pcb";
        let here = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        let src = here.ancestors().map(|a| a.join(rel)).find(|p| p.exists()).expect("corpus board not found");
        let dir = std::env::temp_dir().join(format!("ticad_hist_{tag}_{}_{}", std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
        std::fs::create_dir_all(&dir).unwrap();
        let pcb = dir.join("pic_programmer.kicad_pcb");
        std::fs::copy(&src, &pcb).unwrap();
        TempBoard { dir, pcb }
    }
}

impl Drop for TempBoard {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.dir).ok();
    }
}

fn engine(t: &TempBoard) -> Engine {
    let mut r = ticad_edit::Registry::new();
    history::register(&mut r).unwrap();
    let mut e = Engine::new();
    e.set_dispatch(Arc::new(r));
    e.open(&t.pcb).unwrap();
    e
}

/// The board as saved KiCad text (the in-memory board has hash maps with no stable order).
fn state(e: &mut Engine, t: &TempBoard) -> String {
    let p = t.dir.join("state.kicad_pcb");
    e.save(Some(&p)).unwrap();
    std::fs::read_to_string(&p).unwrap()
}

/// Add one track at a distinct place; each call is a different commit.
fn add_track(s: &Session, n: usize) -> ticad_core::ops::Op {
    let net = s.board.tracks[0].net;
    ticad_core::ops::Op::AddTrack(Track {
        geom: TrackGeom::Segment { a: Point::mm(10.0 + n as f64, 90.0), b: Point::mm(12.0 + n as f64, 90.0) },
        width: 250_000,
        layer: LayerId::F_CU,
        net,
        locked: false,
        uuid: String::new(),
    })
}

/// Make a named commit (titled `Step n`) and return its entry ID.
fn commit(e: &mut Engine, n: usize) -> u64 {
    let s = e.s_mut().unwrap();
    let op = add_track(s, n);
    s.apply_named(&format!("Step {n}"), vec![op]).unwrap();
    s.entries().last().unwrap().id
}

fn int(name: &str, v: i64) -> Params {
    Params::new().with(name, ticad_engine::command::Value::Int(v))
}

/// Position of a list line in the reply: the first line containing `needle`.
fn line_of(text: &str, needle: &str) -> usize {
    text.lines().position(|l| l.contains(needle)).unwrap_or_else(|| panic!("no line with {needle}: {text}"))
}

// req: REQ_UI_178
#[test]
fn req_ui_178_history_jump_command_restores_state() {
    let t = TempBoard::new("jump");
    let mut e = engine(&t);
    let mut ids = Vec::new();
    let mut states = Vec::new();
    for n in 1..=5 {
        ids.push(commit(&mut e, n));
        states.push(state(&mut e, &t));
    }
    let before = e.s().unwrap().entries();
    // jump back to entry 2: the board is the state recorded at that entry
    let r = e.invoke("history.jump", int("entry", ids[1] as i64));
    assert!(!r.is_error, "{}", r.text);
    assert!(state(&mut e, &t) == states[1], "board after jump differs from the state at entry 2");
    // jump forward again past undone entries, then to the newest one
    assert!(!e.invoke("history.jump", int("entry", ids[4] as i64)).is_error);
    assert!(state(&mut e, &t) == states[4]);
    // a jump is not a new history entry: the entries and their IDs are unchanged
    assert_eq!(e.s().unwrap().entries().iter().map(|x| x.id).collect::<Vec<_>>(), before.iter().map(|x| x.id).collect::<Vec<_>>());
    assert_eq!(e.s().unwrap().redo_len(), 0);
    // unknown entries are refused and change nothing
    let r = e.invoke("history.jump", int("entry", 9_999_999));
    assert!(r.is_error);
    assert!(state(&mut e, &t) == states[4]);
}

// req: REQ_UI_175
#[test]
fn req_ui_175_history_depth_command() {
    let t = TempBoard::new("depth");
    let mut e = engine(&t);
    assert!(!e.invoke("history.depth", int("n", 3)).is_error);
    for n in 1..=5 {
        commit(&mut e, n);
    }
    // only the three newest entries are kept
    assert_eq!(e.s().unwrap().entries().len(), 3);
    let mut undone = 0;
    while e.invoke("edit.undo", Params::new()).text == "undone" {
        undone += 1;
    }
    assert_eq!(undone, 3);
    // the setting reads back its value
    assert_eq!(e.invoke("history.depth", Params::new()).text.trim(), "3");
    // raising the depth affects new commits only: dropped entries are not restored
    assert!(!e.invoke("history.depth", int("n", 10)).is_error);
    assert_eq!(e.s().unwrap().entries().len(), 3);
    // (the undone entries were dropped by the first new commit)
    for n in 6..=17 {
        commit(&mut e, n);
    }
    assert_eq!(e.s().unwrap().entries().len(), 10);
    assert_eq!(e.invoke("history.depth", Params::new()).text.trim(), "10");
    // a depth below one is refused
    assert!(e.invoke("history.depth", int("n", 0)).is_error);
    // the depth is a user setting, not a board setting: it survives opening the board again...
    let before = state(&mut e, &t);
    assert!(!e.invoke("history.depth", int("n", 4)).is_error);
    // ...and setting it writes nothing into the board file
    assert!(state(&mut e, &t) == before, "setting the depth changed the saved board");
    e.open(&t.pcb).unwrap();
    assert_eq!(e.invoke("history.depth", Params::new()).text.trim(), "4");
    for n in 20..=25 {
        commit(&mut e, n);
    }
    assert_eq!(e.s().unwrap().entries().len(), 4);
    let mut undone = 0;
    while e.invoke("edit.undo", Params::new()).text == "undone" {
        undone += 1;
    }
    assert_eq!(undone, 4);
}

#[test]
fn history_list_command() {
    let t = TempBoard::new("list");
    let mut e = engine(&t);
    for n in 1..=5 {
        commit(&mut e, n);
    }
    // newest first, with IDs; with every entry applied the position marker sits at the top
    let text = e.invoke("history.list", Params::new()).text;
    let order = ["Step 5", "Step 4", "Step 3", "Step 2", "Step 1"].map(|s| line_of(&text, s));
    assert!(order.windows(2).all(|w| w[0] < w[1]), "{text}");
    assert!(line_of(&text, "current") < order[0], "{text}");
    // undo moves the current position down past the undone entry
    assert_eq!(e.invoke("edit.undo", Params::new()).text, "undone");
    let text = e.invoke("history.list", Params::new()).text;
    assert!(line_of(&text, "Step 5") < line_of(&text, "current"), "{text}");
    assert!(line_of(&text, "current") < line_of(&text, "Step 4"), "{text}");
    assert!(text.lines().nth(line_of(&text, "Step 5")).unwrap().contains("undone"), "{text}");
    // undo twice more: the marker is now above Step 2
    e.invoke("edit.undo", Params::new());
    e.invoke("edit.undo", Params::new());
    let text = e.invoke("history.list", Params::new()).text;
    assert!(line_of(&text, "current") < line_of(&text, "Step 2"), "{text}");
    assert!(line_of(&text, "Step 3") < line_of(&text, "current"), "{text}");
    // a limit shows only the newest entries; the marker is placed from the full list, so it is
    // dropped when it falls below the shown rows (3 undone: it sits under Step 3)
    let text = e.invoke("history.list", int("limit", 2)).text;
    assert!(line_of(&text, "Step 5") < line_of(&text, "Step 4"));
    assert!(!text.contains("Step 3"), "{text}");
    assert!(!text.contains("current position"), "{text}");
    // a limit that ends right above the marker's row puts it at the bottom
    let text = e.invoke("history.list", int("limit", 3)).text;
    assert_eq!(text.lines().last(), Some("---- current position ----"), "{text}");
    assert!(line_of(&text, "Step 4") < line_of(&text, "current"), "{text}");
    // a limit that reaches past the marker puts it above the first row below it
    let text = e.invoke("history.list", int("limit", 4)).text;
    assert!(line_of(&text, "Step 3") < line_of(&text, "current"), "{text}");
    assert!(line_of(&text, "current") < line_of(&text, "Step 2"), "{text}");
    // the structured rows carry the same order and the applied flag
    let rows = history::rows(e.s().unwrap(), None);
    assert_eq!(rows.iter().map(|r| r.title.as_str()).collect::<Vec<_>>(), ["Step 5", "Step 4", "Step 3", "Step 2", "Step 1"]);
    assert_eq!(rows.iter().map(|r| r.applied).collect::<Vec<_>>(), [false, false, false, true, true]);
}
