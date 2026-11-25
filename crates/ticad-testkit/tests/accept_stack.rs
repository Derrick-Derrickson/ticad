//! Acceptance tests for the layer stack, layer names, regions, bend lines and fabrication
//! parameters, written through the parity kit: each command runs through the registry, tl and MCP
//! on fresh copies of a corpus board, and the three saved boards must be identical. Each test
//! also checks that one undo restores the board's original bytes.
//!
//! Corpus boards are never opened in place: every test works on a copy in its own temporary
//! directory, which a drop guard removes.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use ticad_edit::commands::registry;
use ticad_engine::command::{Params, Value};
use ticad_engine::Engine;
use ticad_testkit::{corpus, parity, saved_bytes};

/// An engine with the board at `path` open and the registry installed, as the front ends run it.
fn open_engine(path: &Path) -> Engine {
    let mut e = Engine::new();
    e.open(path).unwrap_or_else(|err| panic!("open {}: {}", path.display(), err.0));
    e.set_dispatch(Arc::new(registry()));
    e
}

/// A temporary directory removed when dropped.
struct Scratch(PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A copy of the corpus board `name` in a fresh temporary directory, with `steps` (commands that
/// must succeed) applied and the result saved over the copy. The guard owns the directory.
fn scratch_board(name: &str, steps: &[(&str, Params)]) -> (Scratch, PathBuf) {
    static N: AtomicUsize = AtomicUsize::new(0);
    let dir = std::env::temp_dir().join(format!("ticad_accept_stack_{}_{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
    std::fs::create_dir_all(&dir).expect("scratch directory");
    let guard = Scratch(dir.clone());
    let path = dir.join(format!("{name}.kicad_pcb"));
    std::fs::copy(corpus(name), &path).expect("copy corpus board");
    if !steps.is_empty() {
        let mut e = open_engine(&path);
        for (id, p) in steps {
            let r = e.invoke(id, p.clone());
            assert!(!r.is_error, "setup {id} refused: {}", r.text);
        }
        e.save(Some(&path)).unwrap_or_else(|err| panic!("save copy: {}", err.0));
    }
    (guard, path)
}

/// Runs `id` through the parity kit on `board`, then checks that one undo on a fresh engine
/// restores the bytes the board had before the command. Returns the saved bytes after it.
fn accept(board: &Path, id: &str, params: Params) -> Vec<u8> {
    let before = {
        saved_bytes(&mut open_engine(board))
    };
    let after = parity(board, id, params.clone());
    assert!(after != before, "{id} changed nothing");
    let mut e = open_engine(board);
    let reply = e.invoke(id, params);
    assert!(!reply.is_error, "{id} refused: {}", reply.text);
    e.undo().unwrap_or_else(|err| panic!("undo: {}", err.0));
    assert!(saved_bytes(&mut e) == before, "one undo of {id} does not restore the original bytes");
    after
}

/// The refusal text of `id` on `board`; the command must be refused and change nothing.
fn refused(board: &Path, id: &str, params: Params) -> String {
    let mut e = open_engine(board);
    let before = saved_bytes(&mut e);
    let reply = e.invoke(id, params);
    assert!(reply.is_error, "{id} was accepted, expected a refusal");
    assert!(saved_bytes(&mut e) == before, "{id} changed the board although refused");
    reply.text
}

fn library() -> String {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/materials/generic.toml").display().to_string()
}

// req: REQ_BRD_031
#[test]
fn req_brd_031_rename_layer_by_command() {
    let (_g, board) = scratch_board("pic_programmer", &[]);
    let bytes = accept(&board, "layer.rename", Params::new().text("layer", "F.Cu").text("name", "Top Signal"));
    assert!(String::from_utf8_lossy(&bytes).contains("Top Signal"), "the user name is saved");
}

// req: REQ_BRD_032
#[test]
fn req_brd_032_edit_stack_layers_by_command() {
    let (_g, board) = scratch_board("pic_programmer", &[]);
    let core = || Params::new().text("name", "Core 1").text("kind", "dielectric").with("thickness", Value::Length(200_000));
    accept(&board, "stack.insert_layer", core().with("at", Value::Int(1)));
    let (_g2, two) = scratch_board("pic_programmer", &[("stack.insert_layer", core().with("at", Value::Int(1)))]);
    accept(&two, "stack.move_layer", Params::new().text("name", "Core 1").with("to", Value::Int(0)));
    accept(&two, "stack.remove_layer", Params::new().text("name", "Core 1"));
    // A copper layer with objects on it is refused with the count.
    let reason = refused(&board, "stack.remove_layer", Params::new().text("name", "F.Cu"));
    assert!(reason.contains("object"), "refusal names the objects: {reason}");
    // A kind that is not a stack kind is refused.
    let reason = refused(&board, "stack.insert_layer", Params::new().text("name", "X").text("kind", "gold").with("thickness", Value::Length(1_000)));
    assert!(reason.contains("kind"), "{reason}");
}

// req: REQ_BRD_033
#[test]
fn req_brd_033_select_material_into_stack() {
    let (_g, board) = scratch_board("pic_programmer", &[("stack.insert_layer", Params::new().text("name", "Core 1").text("kind", "dielectric").with("thickness", Value::Length(200_000)).with("at", Value::Int(1)))]);
    accept(&board, "stack.set_material", Params::new().text("name", "Core 1").text("material", "Generic FR-4").text("library", &library()));
}

// req: REQ_BRD_040
#[test]
fn req_brd_040_define_via_spans_by_command() {
    let (_g, board) = scratch_board("pic_programmer", &[]);
    accept(&board, "stack.add_span", Params::new().text("name", "thru").text("kind", "through").text("from", "F.Cu").text("to", "B.Cu"));
    // A blind span needs one outer layer and an inner one; two copper layers have none inside.
    let reason = refused(&board, "stack.add_span", Params::new().text("name", "blind1").text("kind", "blind").text("from", "F.Cu").text("to", "B.Cu"));
    assert!(reason.contains("span"), "refusal explains the span: {reason}");
}

// req: REQ_BRD_023
#[test]
fn req_brd_023_define_regions_by_command() {
    let (_g, board) = scratch_board("pic_programmer", &[]);
    accept(&board, "region.add", Params::new().text("name", "tail").text("kind", "flex").text("rect", "10,10,40,30"));
}

// req: REQ_BRD_024
#[test]
fn req_brd_024_define_bend_line_by_command() {
    let (_g, board) = scratch_board("pic_programmer", &[("region.add", Params::new().text("name", "tail").text("kind", "flex").text("rect", "10,10,40,30"))]);
    accept(
        &board,
        "region.bend_line",
        Params::new().text("region", "tail").text("line", "20,10,20,30").with("angle", Value::Angle(90.0)).with("radius", Value::Length(1_000_000)).with("sequence", Value::Int(1)),
    );
    // A bend line outside its flex region is refused.
    let reason = refused(
        &board,
        "region.bend_line",
        Params::new().text("region", "tail").text("line", "80,10,80,30").with("angle", Value::Angle(90.0)).with("radius", Value::Length(1_000_000)).with("sequence", Value::Int(2)),
    );
    assert!(!reason.is_empty());
}

// req: REQ_BRD_055
#[test]
fn req_brd_055_add_user_layer_by_command() {
    let (_g, board) = scratch_board("pic_programmer", &[]);
    let bytes = accept(&board, "layer.add_user", Params::new().text("name", "Courtyard").text("function", "courtyard"));
    assert!(String::from_utf8_lossy(&bytes).contains("Courtyard"));
}

// req: REQ_OUT_181
#[test]
fn req_out_181_set_fabrication_parameters_by_command() {
    let (_g, board) = scratch_board("pic_programmer", &[]);
    accept(&board, "object.set", Params::new().text("target", "design").text("props", "fab.plated_edge=true fab.castellation=false"));
    accept(&board, "object.set", Params::new().text("target", "design").text("props", "stack.copper_finish=ENIG"));
}

