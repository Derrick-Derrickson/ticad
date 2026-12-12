//! Net highlight acceptance tests (REQ_UI_127, REQ_UI_128, REQ_UI_129, REQ_RTE_161, UIG-047).

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use ticad_edit::commands::registry;
use ticad_edit::{EditorState, HighlightMode, Registry};
use ticad_engine::command::{Params, Value};
use ticad_engine::{Engine, Reply};
use ticad_model::NetId;

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "ticad_highlight_test_{}_{}_{:?}",
            name,
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Self { path: dir }
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn corpus_board_src() -> PathBuf {
    let rel = "corpus/boards/pic_programmer/pic_programmer.kicad_pcb";
    let here = Path::new(env!("CARGO_MANIFEST_DIR"));
    here.ancestors()
        .map(|a| a.join(rel))
        .find(|p| p.exists())
        .expect("corpus board not found")
}

fn open_corpus_copy(name: &str) -> (TempDir, Engine, Registry, EditorState) {
    let dir = TempDir::new(name);
    let dst = dir.path.join("pic_programmer.kicad_pcb");
    fs::copy(corpus_board_src(), &dst).unwrap();
    let mut eng = Engine::new();
    eng.open(&dst).unwrap();
    let reg = registry();
    let mut state = EditorState::new();
    state.attach_highlight(reg.highlight());
    (dir, eng, reg, state)
}

fn run(reg: &Registry, eng: &mut Engine, id: &str, params: Params) -> Reply {
    reg.invoke(eng, id, params)
}

fn two_named_nets(eng: &Engine) -> (String, String, String) {
    let snap = eng.snapshot().unwrap();
    let names: Vec<String> = snap
        .board
        .nets
        .iter()
        .skip(1)
        .filter(|n| !n.is_empty())
        .cloned()
        .collect();
    assert!(names.len() >= 3, "expected at least 3 named nets on corpus board");
    (names[0].clone(), names[1].clone(), names[2].clone())
}

// req: REQ_UI_127
#[test]
fn req_ui_127_highlight_nets_dim_others() {
    let (_dir, mut eng, reg, state) = open_corpus_copy("highlight_nets");
    let (net_a, net_b, net_c) = two_named_nets(&eng);
    let history_before = eng.history_list(None).unwrap().len();
    let snap_before = eng.snapshot().unwrap();

    // Default dim intensity is 30% (UIG-047) and highlight is initially inactive.
    assert!(!state.highlight().is_active());
    assert_eq!(state.highlight().mode(), HighlightMode::Off);
    assert!((state.highlight().dim_intensity() - 0.30).abs() < 1e-6);

    // Highlight two nets in one command.
    let reply = run(
        &reg,
        &mut eng,
        "highlight.net",
        Params::new().text("names", &format!("{net_a} {net_b}")),
    );
    assert!(!reply.is_error, "{}", reply.text);

    assert!(state.highlight().is_active());
    assert_eq!(state.highlight().mode(), HighlightMode::DimOthers);
    let active_nets = state.highlight().nets();
    assert!(active_nets.contains(&net_a));
    assert!(active_nets.contains(&net_b));
    assert!(!active_nets.contains(&net_c));

    // Feeds the renderer's NetTable: chosen nets highlighted, others dimmed without hue override.
    let snap = eng.snapshot().unwrap();
    let table = state.highlight().to_net_table(&snap.board);
    let id_a = snap.board.net(&net_a).unwrap();
    let id_b = snap.board.net(&net_b).unwrap();
    let id_c = snap.board.net(&net_c).unwrap();
    assert_ne!(id_a, NetId(0));
    assert!(table.has_highlight());
    assert_eq!(table.highlight_color(), None);
    assert!((table.dim_intensity() - 0.30).abs() < 1e-6);
    assert!(table.get(id_a.0).highlighted);
    assert!(table.get(id_b.0).highlighted);
    assert!(!table.get(id_c.0).highlighted);

    // Custom dim intensity setting feeds NetTable as well.
    let dim_reply = run(
        &reg,
        &mut eng,
        "highlight.dim",
        Params::new().with("intensity", Value::Num(0.20)),
    );
    assert!(!dim_reply.is_error, "{}", dim_reply.text);
    let table2 = state.highlight().to_net_table(&snap.board);
    assert!((table2.dim_intensity() - 0.20).abs() < 1e-6);
    assert!(table2.get(id_a.0).highlighted);
    assert!(!table2.get(id_c.0).highlighted);

    // Unknown net is rejected cleanly.
    let bad = run(
        &reg,
        &mut eng,
        "highlight.net",
        Params::new().text("names", "NO_SUCH_NET_XYZ"),
    );
    assert!(bad.is_error);

    // Highlight is view state, never a board change.
    assert_eq!(eng.history_list(None).unwrap().len(), history_before);
    assert!(Arc::ptr_eq(&snap_before, &eng.snapshot().unwrap()));
}

// req: REQ_UI_128
#[test]
fn req_ui_128_toggle_last_highlight() {
    let (_dir, mut eng, reg, state) = open_corpus_copy("toggle_last");
    let (net_a, net_b, _) = two_named_nets(&eng);

    let r = run(
        &reg,
        &mut eng,
        "highlight.net",
        Params::new().text("names", &format!("{net_a},{net_b}")),
    );
    assert!(!r.is_error, "{}", r.text);
    assert!(state.highlight().is_active());

    // First toggle switches the most recent highlight off.
    let off = run(&reg, &mut eng, "highlight.toggle", Params::new());
    assert!(!off.is_error, "{}", off.text);
    assert!(!state.highlight().is_active());
    assert_eq!(state.highlight().mode(), HighlightMode::Off);
    let snap = eng.snapshot().unwrap();
    assert!(!state.highlight().to_net_table(&snap.board).has_highlight());

    // Second toggle switches the most recent highlight back on.
    let on = run(&reg, &mut eng, "highlight.toggle", Params::new());
    assert!(!on.is_error, "{}", on.text);
    assert!(state.highlight().is_active());
    assert!(state.highlight().nets().contains(&net_a));
    assert!(state.highlight().nets().contains(&net_b));
    let table = state.highlight().to_net_table(&snap.board);
    assert!(table.get(snap.board.net(&net_a).unwrap().0).highlighted);
    assert!(table.get(snap.board.net(&net_b).unwrap().0).highlighted);
}

// req: REQ_UI_129
#[test]
fn req_ui_129_clear_highlight() {
    let (_dir, mut eng, reg, state) = open_corpus_copy("clear_highlight");
    let (net_a, _, _) = two_named_nets(&eng);
    let history_before = eng.history_list(None).unwrap().len();

    let r = run(&reg, &mut eng, "highlight.net", Params::new().text("names", &net_a));
    assert!(!r.is_error, "{}", r.text);
    assert!(state.highlight().is_active());

    let clr = run(&reg, &mut eng, "highlight.clear", Params::new());
    assert!(!clr.is_error, "{}", clr.text);
    assert!(!state.highlight().is_active());
    assert!(state.highlight().nets().is_empty());
    assert_eq!(state.highlight().mode(), HighlightMode::Off);

    let snap = eng.snapshot().unwrap();
    let table = state.highlight().to_net_table(&snap.board);
    assert!(!table.has_highlight());
    assert_eq!(eng.history_list(None).unwrap().len(), history_before);
}

// req: REQ_RTE_161
#[test]
fn req_rte_161_toggle_back_to_last_highlighted_net() {
    let (_dir, mut eng, reg, state) = open_corpus_copy("toggle_back_last");
    let (net_a, net_b, _) = two_named_nets(&eng);

    // Highlight net_a, then net_b.
    let r1 = run(&reg, &mut eng, "highlight.net", Params::new().text("names", &net_a));
    assert!(!r1.is_error, "{}", r1.text);
    let r2 = run(&reg, &mut eng, "highlight.net", Params::new().text("names", &net_b));
    assert!(!r2.is_error, "{}", r2.text);
    assert!(state.highlight().nets().contains(&net_b));
    assert!(!state.highlight().nets().contains(&net_a));

    // First toggle switches back to net_a (the last highlighted net before net_b).
    let tog1 = run(&reg, &mut eng, "highlight.toggle", Params::new());
    assert!(!tog1.is_error, "{}", tog1.text);
    assert!(state.highlight().is_active());
    assert_eq!(state.highlight().nets().len(), 1);
    assert!(state.highlight().nets().contains(&net_a));
    assert!(!state.highlight().nets().contains(&net_b));

    let snap = eng.snapshot().unwrap();
    let table1 = state.highlight().to_net_table(&snap.board);
    assert!(table1.get(snap.board.net(&net_a).unwrap().0).highlighted);
    assert!(!table1.get(snap.board.net(&net_b).unwrap().0).highlighted);

    // Second toggle switches back to net_b.
    let tog2 = run(&reg, &mut eng, "highlight.toggle", Params::new());
    assert!(!tog2.is_error, "{}", tog2.text);
    assert!(state.highlight().is_active());
    assert_eq!(state.highlight().nets().len(), 1);
    assert!(state.highlight().nets().contains(&net_b));
    assert!(!state.highlight().nets().contains(&net_a));

    let table2 = state.highlight().to_net_table(&snap.board);
    assert!(table2.get(snap.board.net(&net_b).unwrap().0).highlighted);
    assert!(!table2.get(snap.board.net(&net_a).unwrap().0).highlighted);
}
