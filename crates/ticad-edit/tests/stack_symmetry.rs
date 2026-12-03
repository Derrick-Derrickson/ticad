//! T2.419: registry command tests for layer stack symmetric editing (REQ_BRD_037).
//! Each test writes only into a fresh directory under the system temp dir and removes it on drop.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use ticad_edit::commands::registry;
use ticad_engine::command::{Params, Value};
use ticad_engine::setup::symmetry::check_symmetry;
use ticad_engine::{Engine, Reply};

const BOARD_4L: &str = r#"(kicad_pcb (version 20240108) (generator "pcbnew")
  (general (thickness 1.6))
  (paper "A4")
  (layers
    (0 "F.Cu" signal)
    (1 "In1.Cu" signal)
    (2 "In2.Cu" signal)
    (31 "B.Cu" signal))
  (setup (pad_to_mask_clearance 0))
  (net 1 "VCC")
  (segment (start 1 2) (end 10 2) (width 0.25) (layer "F.Cu") (net 1) (uuid "11111111-1111-1111-1111-111111111111")))
"#;

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> TempDir {
        let dir = std::env::temp_dir().join(format!("ticad_edit_stack_sym_{}_{tag}", std::process::id()));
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

fn open_board(tag: &str) -> (TempDir, PathBuf, Engine) {
    let dir = TempDir::new(tag);
    let path = dir.0.join("board.kicad_pcb");
    std::fs::write(&path, BOARD_4L).unwrap();
    let mut e = Engine::new();
    e.open(&path).unwrap();
    e.set_dispatch(Arc::new(registry()));
    (dir, path, e)
}

fn run(e: &mut Engine, id: &str, params: Params) -> String {
    let r: Reply = e.invoke(id, params);
    assert!(!r.is_error, "{id} failed: {}", r.text);
    r.text
}

fn run_err(e: &mut Engine, id: &str, params: Params) -> String {
    let r: Reply = e.invoke(id, params);
    assert!(r.is_error, "{id} unexpectedly succeeded: {}", r.text);
    r.text
}

fn library() -> String {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples/materials/generic.toml")
        .display()
        .to_string()
}

// req: REQ_BRD_037
#[test]
fn req_brd_037_edit_mirrored_to_symmetric_layer_in_one_undo_step() {
    let (_dir, path, mut e) = open_board("037");
    assert_eq!(run(&mut e, "setup.get", Params::new().text("name", "stack.symmetric")), "false");

    // Enable symmetric editing on a symmetric stack.
    let msg = run(&mut e, "setup.set", Params::new().text("name", "stack.symmetric").text("value", "true"));
    assert!(!msg.contains("asymmetric"), "unexpected asymmetric warning: {msg}");
    assert_eq!(run(&mut e, "setup.get", Params::new().text("name", "stack.symmetric")), "true");

    // 1. object.set thickness on F.Cu mirrors to B.Cu in one undo step.
    run(&mut e, "object.set", Params::new().text("target", "stack:F.Cu").text("props", "thickness=0.07mm"));
    assert_eq!(e.board().unwrap().stack.layer("F.Cu").unwrap().slab.thickness, 70_000);
    assert_eq!(e.board().unwrap().stack.layer("B.Cu").unwrap().slab.thickness, 70_000);
    assert!(check_symmetry(&e.board().unwrap().stack).is_empty());
    e.undo().unwrap();
    assert_eq!(e.board().unwrap().stack.layer("F.Cu").unwrap().slab.thickness, 35_000);
    assert_eq!(e.board().unwrap().stack.layer("B.Cu").unwrap().slab.thickness, 35_000);

    // 2. object.set epsilon_r on dielectric 1 mirrors to dielectric 3 in one undo step.
    run(&mut e, "object.set", Params::new().text("target", "stack:dielectric 1").text("props", "epsilon_r=3.5"));
    assert_eq!(e.board().unwrap().stack.layer("dielectric 1").unwrap().slab.epsilon_r, Some(3.5));
    assert_eq!(e.board().unwrap().stack.layer("dielectric 3").unwrap().slab.epsilon_r, Some(3.5));
    e.undo().unwrap();
    assert_eq!(e.board().unwrap().stack.layer("dielectric 1").unwrap().slab.epsilon_r, Some(4.5));
    assert_eq!(e.board().unwrap().stack.layer("dielectric 3").unwrap().slab.epsilon_r, Some(4.5));

    // 3. object.set on the centre layer (odd layer count) works cleanly and undoes in one step.
    run(&mut e, "object.set", Params::new().text("target", "stack:dielectric 2").text("props", "thickness=0.5mm"));
    assert_eq!(e.board().unwrap().stack.layer("dielectric 2").unwrap().slab.thickness, 500_000);
    e.undo().unwrap();
    assert_eq!(e.board().unwrap().stack.layer("dielectric 2").unwrap().slab.thickness, 480_000);

    // 4. stack.set_material mirrors to dielectric 3 in one undo step.
    run(
        &mut e,
        "stack.set_material",
        Params::new().text("name", "dielectric 1").text("material", "Generic FR-4").text("library", &library()),
    );
    assert_eq!(e.board().unwrap().stack.layer("dielectric 1").unwrap().slab.material, "Generic FR-4");
    assert_eq!(e.board().unwrap().stack.layer("dielectric 3").unwrap().slab.material, "Generic FR-4");
    assert!(check_symmetry(&e.board().unwrap().stack).is_empty());
    e.undo().unwrap();
    assert_eq!(e.board().unwrap().stack.layer("dielectric 1").unwrap().slab.material, "FR4");
    assert_eq!(e.board().unwrap().stack.layer("dielectric 3").unwrap().slab.material, "FR4");

    // 5. stack.insert_layer inserts both layer and mirror in one undo step.
    let orig_len = e.board().unwrap().stack.layers.len();
    run(
        &mut e,
        "stack.insert_layer",
        Params::new()
            .text("name", "Custom")
            .text("kind", "dielectric")
            .with("thickness", Value::Length(100_000))
            .with("at", Value::Int(1)),
    );
    {
        let st = &e.board().unwrap().stack;
        assert_eq!(st.layers.len(), orig_len + 2);
        assert_eq!(st.layers[1].name, "Custom");
        assert_eq!(st.layers[st.layers.len() - 2].name, "Custom_mirror");
        assert!(check_symmetry(st).is_empty());
    }

    // 6. stack.move_layer moves both Custom and Custom_mirror in one undo step.
    run(&mut e, "stack.move_layer", Params::new().text("name", "Custom").with("to", Value::Int(0)));
    {
        let st = &e.board().unwrap().stack;
        assert_eq!(st.layers[0].name, "Custom");
        assert_eq!(st.layers[st.layers.len() - 1].name, "Custom_mirror");
        assert!(check_symmetry(st).is_empty());
    }
    e.undo().unwrap();
    {
        let st = &e.board().unwrap().stack;
        assert_eq!(st.layers[1].name, "Custom");
        assert_eq!(st.layers[st.layers.len() - 2].name, "Custom_mirror");
    }

    // 7. stack.remove_layer removes both Custom and Custom_mirror in one undo step.
    run(&mut e, "stack.remove_layer", Params::new().text("name", "Custom"));
    {
        let st = &e.board().unwrap().stack;
        assert_eq!(st.layers.len(), orig_len);
        assert!(st.layer("Custom").is_none());
        assert!(st.layer("Custom_mirror").is_none());
        assert!(check_symmetry(st).is_empty());
    }
    e.undo().unwrap();
    {
        let st = &e.board().unwrap().stack;
        assert_eq!(st.layers.len(), orig_len + 2);
        assert!(st.layer("Custom").is_some());
        assert!(st.layer("Custom_mirror").is_some());
    }
    // Undo the insert_layer itself -> both Custom and Custom_mirror vanish.
    e.undo().unwrap();
    assert_eq!(e.board().unwrap().stack.layers.len(), orig_len);

    // Save and reload preserves stack.symmetric.
    e.save(Some(&path)).unwrap();
    let mut reopened = Engine::new();
    reopened.open(&path).unwrap();
    reopened.set_dispatch(Arc::new(registry()));
    assert_eq!(run(&mut reopened, "setup.get", Params::new().text("name", "stack.symmetric")), "true");

    // Switching symmetric mode on for an asymmetric stack reports the asymmetry.
    run(&mut e, "setup.set", Params::new().text("name", "stack.symmetric").text("value", "false"));
    run(&mut e, "object.set", Params::new().text("target", "stack:F.Cu").text("props", "thickness=0.05mm"));
    let warn_msg = run(&mut e, "setup.set", Params::new().text("name", "stack.symmetric").text("value", "true"));
    assert!(warn_msg.contains("asymmetric"), "expected asymmetric notice, got: {warn_msg}");
    let check_msg = run(&mut e, "stack.check_symmetry", Params::new());
    assert!(check_msg.contains("F.Cu") && check_msg.contains("B.Cu"), "{check_msg}");
}

#[test]
fn symmetric_mode_guards_and_kind_matching() {
    let (_dir, _path, mut e) = open_board("guards");
    run(&mut e, "setup.set", Params::new().text("name", "stack.symmetric").text("value", "true"));

    // Non-centre copper insert in symmetric mode is refused.
    let err = run_err(
        &mut e,
        "stack.insert_layer",
        Params::new()
            .text("name", "In1.Cu")
            .text("kind", "copper")
            .with("thickness", Value::Length(35_000))
            .with("at", Value::Int(1)),
    );
    assert!(err.contains("exists") || err.contains("copper"), "{err}");

    // Remove In1.Cu (and In2.Cu mirror) or test with a fresh copper-like refusal:
    // Actually In1.Cu already exists, so test inserting a non-existent board copper layer? No, non-board is rejected for board layer.
    // Remove In1.Cu first (with symmetric off? No, with symmetric on it removes In1.Cu and In2.Cu!).
    run(&mut e, "stack.remove_layer", Params::new().text("name", "In1.Cu"));
    let err = run_err(
        &mut e,
        "stack.insert_layer",
        Params::new()
            .text("name", "In1.Cu")
            .text("kind", "copper")
            .with("thickness", Value::Length(35_000))
            .with("at", Value::Int(1)),
    );
    assert!(err.contains("symmetric"), "{err}");

    // Insert Custom (creates Custom_mirror), then inserting another layer whose _mirror already exists is refused.
    run(
        &mut e,
        "stack.insert_layer",
        Params::new()
            .text("name", "Custom")
            .text("kind", "dielectric")
            .with("thickness", Value::Length(100_000))
            .with("at", Value::Int(1)),
    );
    // Moving a mirrored layer to the centre position of an odd-count stack is refused.
    let mid = (e.board().unwrap().stack.layers.len() / 2) as i64;
    let err = run_err(
        &mut e,
        "stack.move_layer",
        Params::new().text("name", "Custom").with("to", Value::Int(mid)),
    );
    assert!(err.contains("centre"), "{err}");

    // Duplicate mirror name refusal: insert Custom_mirror? No, Custom_mirror exists, so if we had "Foo" and "Foo_mirror" already existed:
    run(
        &mut e,
        "stack.insert_layer",
        Params::new()
            .text("name", "Foo_mirror")
            .text("kind", "dielectric")
            .with("thickness", Value::Length(100_000))
            .with("at", Value::Int(2)),
    );
    let err = run_err(
        &mut e,
        "stack.insert_layer",
        Params::new()
            .text("name", "Foo")
            .text("kind", "dielectric")
            .with("thickness", Value::Length(100_000))
            .with("at", Value::Int(1)),
    );
    assert!(err.contains("Foo_mirror"), "{err}");

    // Asymmetric stack with mismatched kinds at mirror positions: editing one does not mirror to a different kind.
    run(&mut e, "setup.set", Params::new().text("name", "stack.symmetric").text("value", "false"));
    run(
        &mut e,
        "stack.insert_layer",
        Params::new()
            .text("name", "AsymOne")
            .text("kind", "dielectric")
            .with("thickness", Value::Length(100_000))
            .with("at", Value::Int(0)),
    );
    run(&mut e, "setup.set", Params::new().text("name", "stack.symmetric").text("value", "true"));
    let last_name = e.board().unwrap().stack.layers.last().unwrap().name.clone();
    let last_thickness_before = e.board().unwrap().stack.layers.last().unwrap().slab.thickness;
    assert_ne!(e.board().unwrap().stack.layers.last().unwrap().kind, ticad_model::stack::StackKind::Dielectric);
    run(&mut e, "object.set", Params::new().text("target", "stack:AsymOne").text("props", "thickness=0.25mm"));
    assert_eq!(e.board().unwrap().stack.layer("AsymOne").unwrap().slab.thickness, 250_000);
    assert_eq!(e.board().unwrap().stack.layer(&last_name).unwrap().slab.thickness, last_thickness_before);
}
