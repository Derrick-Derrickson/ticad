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
use ticad_model::stack::RoughnessModel;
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

/// The board of an engine that is open on `path`, as a clone for reading its fields.
fn board_of(path: &Path) -> ticad_model::board::Board {
    open_engine(path).board().map_err(|x| x.0).expect("open board").clone()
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

// req: REQ_BRD_032
#[test]
fn req_brd_032_inner_layer_passed_through_by_a_via_is_refused() {
    // A blind via from F.Cu to In2.Cu passes through In1.Cu, so In1.Cu carries it and cannot go.
    let via = Params::new().text("kind", "via").text("props", "Start_Layer=F.Cu End_Layer=In2.Cu");
    let remove = || Params::new().text("name", "In1.Cu");
    let (_g0, plain) = scratch_board("kit-dev-coldfire-xilinx_5213", &[]);
    let (_g, board) = scratch_board("kit-dev-coldfire-xilinx_5213", &[("object.add", via)]);
    // The count is the objects on In1.Cu: one more with the via than without it.
    let count = |reason: &str| -> usize {
        let rest = reason.split("carries ").nth(1).unwrap_or_else(|| panic!("no count in: {reason}"));
        rest.split(' ').next().and_then(|n| n.parse().ok()).unwrap_or_else(|| panic!("no count in: {reason}"))
    };
    let without = count(&refused(&plain, "stack.remove_layer", remove()));
    let with = count(&refused(&board, "stack.remove_layer", remove()));
    assert_eq!(with, without + 1, "the via passing through In1.Cu is counted");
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

// req: REQ_BRD_040
#[test]
fn req_brd_040_layer_edits_that_break_a_span_are_refused() {
    // A four-layer board: F.Cu, In1.Cu, In2.Cu, B.Cu. A through span joins the outermost pair.
    let (_g, board) = scratch_board("kit-dev-coldfire-xilinx_5213", &[("stack.add_span", Params::new().text("name", "thru").text("kind", "through").text("from", "F.Cu").text("to", "B.Cu"))]);
    let stack = board_of(&board).stack;
    let f = stack.layers.iter().position(|l| l.name == "F.Cu").expect("F.Cu in the stack");
    // Moving In1.Cu above F.Cu makes it the outer layer, so the through span no longer joins the outermost pair.
    let reason = refused(&board, "stack.move_layer", Params::new().text("name", "In1.Cu").with("to", Value::Int(f as i64)));
    assert!(reason.contains("thru"), "refusal names the broken span: {reason}");
    // A blind span from F.Cu to In1.Cu cannot survive the removal of In1.Cu: the refusal names the
    // span, or the objects still on In1.Cu.
    let (_g2, two) = scratch_board("kit-dev-coldfire-xilinx_5213", &[("stack.add_span", Params::new().text("name", "blind1").text("kind", "blind").text("from", "F.Cu").text("to", "In1.Cu"))]);
    let reason = refused(&two, "stack.remove_layer", Params::new().text("name", "In1.Cu"));
    assert!(reason.contains("object") || reason.contains("blind1"), "refusal names the objects or the span: {reason}");
}

// req: REQ_BRD_023
#[test]
fn req_brd_023_define_regions_by_command() {
    let (_g, board) = scratch_board("pic_programmer", &[]);
    accept(&board, "region.add", Params::new().text("name", "tail").text("kind", "flex").text("rect", "10,10,40,30"));
    // A region that overlaps another is refused, and the refusal names that region.
    let (_g2, two) = scratch_board("pic_programmer", &[("region.add", Params::new().text("name", "tail").text("kind", "flex").text("rect", "10,10,40,30"))]);
    let reason = refused(&two, "region.add", Params::new().text("name", "clash").text("kind", "rigid").text("rect", "30,20,50,40"));
    assert!(reason.contains("overlaps") && reason.contains("tail"), "refusal names the region: {reason}");
    // The new region takes a copy of the board stack: a later change to the board stack does
    // not reach it.
    let mut e = open_engine(&two);
    let r = e.invoke("region.add", Params::new().text("name", "rigid_top").text("kind", "rigid").text("rect", "60,10,70,20"));
    assert!(!r.is_error, "{}", r.text);
    let r = e.invoke("object.set", Params::new().text("target", "stack:F.Cu").text("props", "weight=2"));
    assert!(!r.is_error, "{}", r.text);
    let b = e.board().map_err(|x| x.0).expect("board");
    let region = b.regions.iter().find(|r| r.name == "rigid_top").expect("region added");
    assert_eq!(region.stack.layer("F.Cu").and_then(|l| l.weight), None, "the region keeps its own copy of the stack");
    assert_eq!(b.stack.layer("F.Cu").and_then(|l| l.weight), Some(2.0), "the board stack changed");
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
    // A bend line outside its flex region is refused, and the refusal names the region and the bend line.
    let reason = refused(
        &board,
        "region.bend_line",
        Params::new().text("region", "tail").text("line", "80,10,80,30").with("angle", Value::Angle(90.0)).with("radius", Value::Length(1_000_000)).with("sequence", Value::Int(2)),
    );
    assert!(reason.contains("bend line") && reason.contains("outside"), "refusal names the bend line and the region: {reason}");
    assert!(reason.contains("tail"), "refusal names the region: {reason}");
}

// req: REQ_BRD_055
#[test]
fn req_brd_055_add_user_layer_by_command() {
    let (_g, board) = scratch_board("pic_programmer", &[]);
    let bytes = accept(&board, "layer.add_user", Params::new().text("name", "Courtyard").text("function", "courtyard"));
    assert!(String::from_utf8_lossy(&bytes).contains("Courtyard"));
}

// req: REQ_BRD_048
#[test]
fn req_brd_048_set_copper_weight_and_roughness() {
    let core = Params::new().text("name", "Core1").text("kind", "dielectric").with("thickness", Value::Length(200_000)).with("at", Value::Int(1));
    let (_g, board) = scratch_board("pic_programmer", &[("stack.insert_layer", core)]);
    accept(&board, "object.set", Params::new().text("target", "stack:F.Cu").text("props", "weight=2 roughness_model=hammerstad roughness=0.0015"));
    accept(&board, "object.set", Params::new().text("target", "stack:Core1").text("props", "epsilon_r=4.2 loss_tangent=0.02"));
    accept(&board, "object.set", Params::new().text("target", "design").text("props", "stack.via_plating=0.03mm"));
    // The values read back as set, through the same command.
    let mut e = open_engine(&board);
    let r = e.invoke("object.set", Params::new().text("target", "stack:F.Cu").text("props", "weight=2 roughness_model=hammerstad roughness=0.0015"));
    assert!(!r.is_error, "{}", r.text);
    let b = e.board().map_err(|x| x.0).expect("board");
    let f = b.stack.layer("F.Cu").expect("F.Cu");
    assert_eq!(f.weight, Some(2.0));
    assert_eq!(f.roughness.model, RoughnessModel::Hammerstad);
    assert!((f.roughness.factor - 0.0015).abs() < 1e-12);
    let r = e.invoke("object.set", Params::new().text("target", "stack:Core1").text("props", "epsilon_r=4.2 loss_tangent=0.02"));
    assert!(!r.is_error, "{}", r.text);
    let r = e.invoke("object.set", Params::new().text("target", "design").text("props", "stack.via_plating=0.03mm"));
    assert!(!r.is_error, "{}", r.text);
    let b = e.board().map_err(|x| x.0).expect("board");
    assert_eq!(b.stack.via_plating, 30_000);
    assert_eq!(b.stack.layer("Core1").map(|l| l.slab.epsilon_r), Some(Some(4.2)));
    // Values the stack cannot take are refused and change nothing.
    let reason = refused(&board, "object.set", Params::new().text("target", "stack:F.Cu").text("props", "roughness_model=rough"));
    assert!(reason.contains("roughness_model"), "{reason}");
    let reason = refused(&board, "object.set", Params::new().text("target", "stack:F.Cu").text("props", "weight=-1"));
    assert!(reason.contains("weight"), "{reason}");
    let reason = refused(&board, "object.set", Params::new().text("target", "stack:NoLayer").text("props", "weight=1"));
    assert!(reason.contains("NoLayer"), "{reason}");
}

// req: REQ_OUT_181
#[test]
fn req_out_181_set_fabrication_parameters_by_command() {
    let (_g, board) = scratch_board("pic_programmer", &[]);
    accept(&board, "object.set", Params::new().text("target", "design").text("props", "fab.plated_edge=true fab.castellation=false"));
    accept(&board, "object.set", Params::new().text("target", "design").text("props", "stack.copper_finish=ENIG"));
    // The edge connector, plain or bevelled with its angle, in one command.
    accept(&board, "object.set", Params::new().text("target", "design").text("props", "fab.edge_connector=bevelled fab.edge_bevel_deg=30"));
    accept(&board, "object.set", Params::new().text("target", "design").text("props", "fab.edge_connector=plain"));
    // The bevel angle needs a bevelled connector, and the colours are the stack layers' colours.
    let reason = refused(&board, "object.set", Params::new().text("target", "design").text("props", "fab.edge_bevel_deg=30"));
    assert!(reason.contains("edge_connector"), "{reason}");
    accept(&board, "object.set", Params::new().text("target", "stack:F.Mask").text("props", "color=#1B1B1B"));
    accept(&board, "object.set", Params::new().text("target", "stack:F.SilkS").text("props", "color=#EEEEEE"));
    let mut e = open_engine(&board);
    let r = e.invoke("object.set", Params::new().text("target", "design").text("props", "fab.edge_connector=bevelled fab.edge_bevel_deg=30"));
    assert!(!r.is_error, "{}", r.text);
    for (target, props) in [("stack:F.Mask", "color=#1B1B1B"), ("stack:F.SilkS", "color=#EEEEEE")] {
        let r = e.invoke("object.set", Params::new().text("target", target).text("props", props));
        assert!(!r.is_error, "{}", r.text);
    }
    let b = e.board().map_err(|x| x.0).expect("board");
    assert_eq!(b.fab.edge_connector, Some(ticad_model::fab::EdgeConnector::Bevelled { angle_deg: Some(30) }));
    assert_eq!(ticad_model::fab::mask_colour(b), Some("#1B1B1B"));
    assert_eq!(ticad_model::fab::legend_colour(b), Some("#EEEEEE"));
}
