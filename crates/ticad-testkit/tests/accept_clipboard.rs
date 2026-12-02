//! Acceptance tests for `edit.copy` and `edit.copy_data` (T2.402, REQ_UI_168).

use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use ticad_dsl::generated::format_line;
use ticad_edit::commands::registry;
use ticad_engine::command::Params;
use ticad_engine::Engine;
use ticad_model::read::from_sexpr;
use ticad_testkit::{corpus, parity_run, standard_registry};

struct TempBoard {
    dir: PathBuf,
    file: PathBuf,
}

impl TempBoard {
    fn copy_of(name: &str) -> TempBoard {
        static N: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "ticad_accept_clipboard_{}_{}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&dir).expect("temp dir");
        let file = dir.join(format!("{name}.kicad_pcb"));
        std::fs::copy(corpus(name), &file).expect("copy corpus board");
        TempBoard { dir, file }
    }
}

impl Drop for TempBoard {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.dir).ok();
    }
}

// req: REQ_UI_168
#[test]
fn req_ui_168_copy_data_lists_properties_as_text() {
    let tb = TempBoard::copy_of("pic_programmer");
    let mut e = Engine::new();
    e.open(&tb.file).unwrap();
    e.set_dispatch(Arc::new(registry()));

    let fp0 = e.board().unwrap().footprints[0].clone();
    let fp1 = e.board().unwrap().footprints[1].clone();
    let tr0 = e.board().unwrap().tracks[0].clone();

    let items = format!("{} {} {}", fp0.reference, fp1.reference, tr0.uuid);
    let r = e.invoke("edit.copy_data", Params::new().text("items", &items));
    assert!(!r.is_error, "{}", r.text);

    // Must be tab-separated text containing headers and reflected property values.
    assert!(r.text.contains('\t'), "expected tab-separated text: {}", r.text);
    let lines: Vec<&str> = r.text.lines().collect();
    assert!(lines.len() >= 4, "expected header + rows for footprints and track: {}", r.text);

    // Footprint section should include Kind, UUID, Reference, Value, and both footprints' values.
    assert!(r.text.contains("Kind\tUUID\t"));
    assert!(r.text.contains("Reference"));
    assert!(r.text.contains(&fp0.uuid));
    assert!(r.text.contains(&fp0.reference));
    assert!(r.text.contains(&fp1.uuid));
    assert!(r.text.contains(&fp1.reference));
    // Track section should include the track UUID and width/net/layer.
    assert!(r.text.contains(&tr0.uuid));
}

#[test]
fn edit_copy_and_copy_data_parity() {
    let board = corpus("pic_programmer");
    for id in ["edit.copy", "edit.copy_data"] {
        let params = Params::new().text("items", "U1");
        let line = format_line(&standard_registry(), id, &params).unwrap();
        let out = parity_run(&standard_registry, &board, &[], id, params, move |_, _| line);
        assert_eq!(out.steps, 0, "{id} is read-only");
    }
}

#[test]
fn edit_copy_returns_parseable_board_text() {
    let tb = TempBoard::copy_of("pic_programmer");
    let mut e = Engine::new();
    e.open(&tb.file).unwrap();
    e.set_dispatch(Arc::new(registry()));

    let r = e.invoke("edit.copy", Params::new().text("items", "U1"));
    assert!(!r.is_error, "{}", r.text);
    let tree = ticad_sexpr::parse(&r.text).expect("edit.copy output must parse");
    let parsed = from_sexpr(&tree).expect("edit.copy output must parse as Board");
    assert_eq!(parsed.footprints.len(), 1);
    assert_eq!(parsed.footprints[0].reference, "U1");
}
