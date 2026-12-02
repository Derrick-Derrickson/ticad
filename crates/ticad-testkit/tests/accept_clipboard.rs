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
    // Track section should include the track UUID and reflected properties (width/net/layer).
    let b = e.board().unwrap();
    let tr_width = ticad_engine::mm(tr0.width);
    let tr_layer = tr0.layer.name();
    let tr_net = b.net_name(tr0.net);
    let track_row = r
        .text
        .lines()
        .find(|l| l.starts_with("track\t") && l.contains(&tr0.uuid))
        .unwrap_or_else(|| panic!("expected track row for {} in:\n{}", tr0.uuid, r.text));
    assert!(track_row.contains(&tr_width), "expected width '{tr_width}' in track row: {track_row}");
    assert!(track_row.contains(&tr_layer), "expected layer '{tr_layer}' in track row: {track_row}");
    if !tr_net.is_empty() {
        assert!(track_row.contains(tr_net), "expected net '{tr_net}' in track row: {track_row}");
    }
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

#[test]
fn edit_copy_rejects_pad_and_non_board_kinds() {
    let tb = TempBoard::copy_of("pic_programmer");
    let mut e = Engine::new();
    e.open(&tb.file).unwrap();
    e.set_dispatch(Arc::new(registry()));

    let pad_ref = {
        let b = e.board().unwrap();
        let fp = b.footprints.iter().find(|f| !f.pads.is_empty()).expect("footprint with pads");
        format!("{}.{}", fp.reference, fp.pads[0].number)
    };

    let r = e.invoke("edit.copy", Params::new().text("items", &pad_ref));
    assert!(r.is_error, "edit.copy on pad {pad_ref} must fail: {}", r.text);
    assert!(r.text.contains("pad"), "error should mention pad: {}", r.text);

    let r_stack = e.invoke("edit.copy", Params::new().text("items", "stackup"));
    assert!(r_stack.is_error, "edit.copy on stackup must fail: {}", r_stack.text);

    // edit.copy_data still supports pads.
    let r_data = e.invoke("edit.copy_data", Params::new().text("items", &pad_ref));
    assert!(!r_data.is_error, "edit.copy_data on pad {pad_ref} should succeed: {}", r_data.text);
    assert!(r_data.text.contains("pad\t"), "expected pad row: {}", r_data.text);
}
