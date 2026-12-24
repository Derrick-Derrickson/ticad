//! Acceptance tests for the reference plane properties of the stack layers (REQ_RTE_171): read
//! and overridden through `object.get` and `object.set`, with the override set through the parity
//! kit (registry, tl and MCP give the same board) and undone in one step.
//!
//! The corpus board is never opened in place: the test works on a copy in its own temporary
//! directory, which a drop guard removes.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use ticad_edit::commands::registry;
use ticad_engine::command::{Params, Value};
use ticad_engine::{Engine, Reply};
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

fn run(e: &mut Engine, id: &str, p: Params) -> Reply {
    let r = e.invoke(id, p);
    assert!(!r.is_error, "{id} refused: {}", r.text);
    r
}

fn get(e: &mut Engine, layer: &str, prop: &str) -> String {
    run(e, "object.get", Params::new().text("target", &format!("stack:{layer}")).text("prop", prop)).text
}

fn set(layer: &str, props: &str) -> Params {
    Params::new().text("target", &format!("stack:{layer}")).text("props", props)
}

// req: REQ_RTE_171
#[test]
fn req_rte_171_layer_properties_show_planes_and_take_an_override() {
    let dir = std::env::temp_dir().join(format!("ticad_accept_refplane_{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("scratch directory");
    let _guard = Scratch(dir.clone());
    let board = dir.join("pic_programmer.kicad_pcb");
    std::fs::copy(corpus("pic_programmer"), &board).expect("copy corpus board");

    // Two signal layers: no layer has a reference.
    let mut e = open_engine(&board);
    assert_eq!(get(&mut e, "F.Cu", "reference_below"), "none");
    run(&mut e, "stack.set_copper_count", Params::new().with("count", Value::Int(4)));
    run(&mut e, "stack.set_layer_type", Params::new().text("layer", "In1.Cu").text("kind", "plane"));
    // Recorded per layer as soon as the stack and the types change.
    assert_eq!(get(&mut e, "F.Cu", "reference_below"), "In1.Cu");
    assert_eq!(get(&mut e, "F.Cu", "reference_above"), "none");
    assert_eq!(get(&mut e, "In2.Cu", "reference_above"), "In1.Cu");
    assert_ne!(get(&mut e, "F.Cu", "reference_below_height"), "-");
    let all = run(&mut e, "object.get", Params::new().text("target", "stack:F.Cu")).text;
    assert!(all.contains("reference_below=In1.Cu") && all.contains("reference_below_override=auto"), "{all}");
    // A dielectric has no reference planes.
    let all = run(&mut e, "object.get", Params::new().text("target", "stack:F.Mask")).text;
    assert!(!all.contains("reference_"), "{all}");
    e.save(Some(&board)).unwrap_or_else(|err| panic!("save copy: {}", err.0));

    // The override goes through every front end alike and is one undo step.
    let params = set("F.Cu", "reference_below_override=B.Cu");
    let before = saved_bytes(&mut open_engine(&board));
    let after = parity(&board, "object.set", params.clone());
    assert!(after != before, "the override is saved with the board");
    let mut e = open_engine(&board);
    run(&mut e, "object.set", params);
    assert_eq!(get(&mut e, "F.Cu", "reference_below"), "B.Cu");
    assert_eq!(get(&mut e, "F.Cu", "reference_below_override"), "B.Cu");
    e.undo().unwrap_or_else(|err| panic!("undo: {}", err.0));
    assert!(saved_bytes(&mut e) == before, "one undo restores the original bytes");

    // `auto` returns to the derived plane.
    run(&mut e, "object.set", set("F.Cu", "reference_below_override=none"));
    assert_eq!(get(&mut e, "F.Cu", "reference_below"), "none");
    run(&mut e, "object.set", set("F.Cu", "reference_below_override=auto"));
    assert_eq!(get(&mut e, "F.Cu", "reference_below"), "In1.Cu");
    assert!(saved_bytes(&mut e) == before, "clearing the override leaves nothing behind");

    // The derived properties are read-only, and an override must be on that side.
    for (layer, props, why) in [
        ("F.Cu", "reference_below=B.Cu", "read-only"),
        ("F.Cu", "reference_above_override=In1.Cu", "not a copper layer above"),
        ("F.Mask", "reference_below_override=In1.Cu", "not a copper layer"),
    ] {
        let r = e.invoke("object.set", set(layer, props));
        assert!(r.is_error && r.text.contains(why), "{props}: {}", r.text);
        assert!(saved_bytes(&mut e) == before, "a refused {props} changes nothing");
    }
}
