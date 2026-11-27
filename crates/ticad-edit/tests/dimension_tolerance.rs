//! REQ_OUT_104: symmetric and asymmetric tolerances set through `object.set`, saved through the
//! engine, reopened, and rendered in the dimension text.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use ticad_edit::commands::object;
use ticad_edit::Registry;
use ticad_engine::command::{Params, Value};
use ticad_engine::{Engine, Reply};
use ticad_model::board::Board;

/// Footprint U1 with pad 1 and pad 3 10 mm apart: a dimension between the pads measures 10 mm.
const BOARD: &str = r#"(kicad_pcb (version 20240108) (generator "pcbnew")
  (general (thickness 1.6))
  (layers (0 "F.Cu" signal) (2 "B.Cu" signal) (1 "F.Mask" user) (3 "B.Mask" user) (5 "F.SilkS" user) (7 "B.SilkS" user) (17 "Dwgs.User" user) (25 "Edge.Cuts" user) (35 "F.Fab" user))
  (setup (pad_to_mask_clearance 0))
  (net 0 "")
  (footprint "Lib:X" (layer "F.Cu") (uuid "fp-1") (at 10 20)
    (property "Reference" "U1" (at 0 0) (layer "F.SilkS") (uuid "fp-1-ref"))
    (property "Value" "X" (at 0 0) (layer "F.Fab") (uuid "fp-1-val"))
    (pad "1" smd rect (at 0 0) (size 1 1) (layers "F.Cu" "F.Mask") (uuid "pad-1"))
    (pad "3" smd rect (at 10 0) (size 1 1) (layers "F.Cu" "F.Mask") (uuid "pad-3"))
  )
)"#;

/// A temporary directory, removed (with its contents) when the guard drops, also on failure.
struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> TempDir {
        let p = std::env::temp_dir().join(format!("ticad_dim_tol_{tag}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).unwrap();
        TempDir(p)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn engine(file: &Path) -> Engine {
    let mut r = Registry::new();
    object::register(&mut r).unwrap();
    let mut e = Engine::new();
    e.open(file).unwrap();
    e.set_dispatch(Arc::new(r));
    e
}

fn call(e: &mut Engine, id: &str, args: &[(&str, &str)]) -> Reply {
    let mut p = Params::new();
    for (k, v) in args {
        p = p.with(k, Value::Text((*v).to_string()));
    }
    e.invoke(id, p)
}

/// The UUID an `object.add` reply reports (its last word).
fn added(r: &Reply) -> String {
    assert!(!r.is_error, "{}", r.text);
    r.text.rsplit(' ').next().unwrap().to_string()
}

/// The text a dimension renders.
fn text(b: &Board, uuid: &str) -> String {
    let d = b.dimensions.iter().find(|d| d.uuid == uuid).unwrap_or_else(|| panic!("{uuid} not on the board"));
    d.layout(b).texts[0].1.clone()
}

// req: REQ_OUT_104
#[test]
fn req_out_104_tolerances_set_by_command_saved_reloaded_and_rendered() {
    let dir = TempDir::new("104");
    let src = dir.0.join("board.kicad_pcb");
    let out = dir.0.join("saved.kicad_pcb");
    std::fs::write(&src, BOARD).unwrap();

    let mut e = engine(&src);
    let sym = added(&call(&mut e, "object.add", &[("kind", "dimension"), ("props", "Kind=aligned Anchor_A=p:pad-1 Anchor_B=p:pad-3")]));
    let asym = added(&call(&mut e, "object.add", &[("kind", "dimension"), ("props", "Kind=aligned Anchor_A=p:pad-1 Anchor_B=p:pad-3")]));
    let r = call(&mut e, "object.set", &[("target", &sym), ("props", "Precision=2 Tolerance=±0.05")]);
    assert!(!r.is_error, "{}", r.text);
    let r = call(&mut e, "object.set", &[("target", &asym), ("props", "Precision=2 Tolerance=+0.10/-0.00")]);
    assert!(!r.is_error, "{}", r.text);
    assert_eq!(call(&mut e, "object.get", &[("target", &sym), ("prop", "Tolerance")]).text, "±0.05");
    assert_eq!(call(&mut e, "object.get", &[("target", &asym), ("prop", "Tolerance")]).text, "+0.1/-0");
    // Before saving, the dimensions render the tolerances.
    {
        let b = e.board().unwrap();
        assert_eq!(text(b, &sym), "10.00 ±0.05");
        assert_eq!(text(b, &asym), "10.00 +0.10/-0.00");
    }

    // Save through the engine, reopen the saved file, and render again.
    e.save(Some(out.as_path())).unwrap();
    let back = engine(&out);
    let b = back.board().unwrap();
    assert_eq!(text(b, &sym), "10.00 ±0.05");
    assert_eq!(text(b, &asym), "10.00 +0.10/-0.00");

    // A malformed tolerance is refused, and the dimension keeps its tolerance.
    let bad = call(&mut e, "object.set", &[("target", &sym), ("props", "Tolerance=plus-minus")]);
    assert!(bad.is_error, "{}", bad.text);
    assert_eq!(call(&mut e, "object.get", &[("target", &sym), ("prop", "Tolerance")]).text, "±0.05");

    // Clearing the tolerance removes it from the text.
    let r = call(&mut e, "object.set", &[("target", &sym), ("props", "Tolerance=none")]);
    assert!(!r.is_error, "{}", r.text);
    assert_eq!(text(e.board().unwrap(), &sym), "10.00");
}
