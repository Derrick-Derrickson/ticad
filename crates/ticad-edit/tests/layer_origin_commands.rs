//! T1.162: the layer pair and origin commands. Each test changes the value through the registry,
//! checks it, saves, opens the saved file again and checks the value there, and undoes the change.
//! The board is written into a temp dir and removed on drop: nothing here touches the corpus.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use ticad_edit::commands::registry;
use ticad_engine::command::{Params, Value};
use ticad_engine::Engine;
use ticad_model::layer::LayerId;
use ticad_model::layerdefs::Origins;
use ticad_model::units::Point;

const BOARD: &str = r#"(kicad_pcb (version 20240108) (generator "pcbnew")
  (general (thickness 1.6))
  (layers (0 "F.Cu" signal) (2 "B.Cu" signal))
  (setup (pad_to_mask_clearance 0))
  (net 0 "")
  (segment (start 1.25 2.5) (end 30 2.5) (width 0.25) (layer "F.Cu") (net 0) (uuid "22222222-2222-2222-2222-222222222222")))
"#;

/// A directory under the system temp dir, removed on drop.
struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> TempDir {
        let dir = std::env::temp_dir().join(format!("ticad_layer_origin_{}_{tag}", std::process::id()));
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

/// An engine on a new board file in a temp dir, with the registry.
fn engine(tag: &str) -> (TempDir, PathBuf, Engine) {
    let dir = TempDir::new(tag);
    let path = dir.0.join("b.kicad_pcb");
    std::fs::write(&path, BOARD).unwrap();
    let mut e = Engine::new();
    e.set_dispatch(Arc::new(registry()));
    e.open(&path).unwrap();
    (dir, path, e)
}

/// Save to `path` and open the saved file in a new engine.
fn reopen(e: &mut Engine, path: &Path) -> Engine {
    e.save(Some(path)).unwrap();
    let mut again = Engine::new();
    again.set_dispatch(Arc::new(registry()));
    again.open(path).unwrap();
    again
}

fn origin_set(e: &mut Engine, origin: &str, x_nm: i64, y_nm: i64) -> bool {
    let p = Params::new().text("origin", origin).with("x", Value::Length(x_nm)).with("y", Value::Length(y_nm));
    let r = e.invoke("origin.set", p);
    assert!(!r.is_error, "origin.set {origin}: {}", r.text);
    r.is_error
}

// req: REQ_BRD_056
#[test]
fn req_brd_056_layer_pair_set_by_command_round_trips() {
    let (_dir, path, mut e) = engine("056");
    assert!(!e.invoke("layer.add_user", Params::new().text("name", "TopNote").text("function", "front note")).is_error);
    assert!(!e.invoke("layer.add_user", Params::new().text("name", "BottomNote").text("function", "back note")).is_error);
    let top = e.board().unwrap().layer_by_name("TopNote").unwrap();
    let bottom = e.board().unwrap().layer_by_name("BottomNote").unwrap();
    assert_eq!(e.board().unwrap().flipped(top), top, "a new user layer has no partner");

    let r = e.invoke("layer.pair", Params::new().text("a", "TopNote").text("b", "BottomNote"));
    assert!(!r.is_error, "layer.pair: {}", r.text);
    assert_eq!(e.board().unwrap().flipped(top), bottom);
    assert_eq!(e.board().unwrap().flipped(bottom), top);
    // The pair the board starts with is replaced only where a layer was paired again.
    assert_eq!(e.board().unwrap().flipped(LayerId::F_CU), LayerId::B_CU);

    let again = reopen(&mut e, &path);
    assert_eq!(again.board().unwrap().flipped(top), bottom, "the pair survives a save and reload");
    assert_eq!(again.board().unwrap().flipped(LayerId::F_CU), LayerId::B_CU);
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(text.contains("layer_pairs"), "{text}");

    let undone = e.undo();
    assert!(undone.is_ok());
    assert_eq!(e.board().unwrap().flipped(top), top, "one undo removes the pair");
    assert_eq!(e.board().unwrap().flipped(bottom), bottom);
}

// req: REQ_BRD_056
#[test]
fn req_brd_056_layer_pair_refuses_a_layer_with_itself() {
    let (_dir, _path, mut e) = engine("056b");
    assert!(!e.invoke("layer.add_user", Params::new().text("name", "Mid").text("function", "note")).is_error);
    let before = e.board().unwrap().layer_pairs.clone();
    let r = e.invoke("layer.pair", Params::new().text("a", "Mid").text("b", "Mid"));
    assert!(r.is_error, "a layer paired with itself is refused");
    assert_eq!(e.board().unwrap().layer_pairs, before);
}

// req: REQ_BRD_063
#[test]
fn req_brd_063_origins_set_by_command_round_trip() {
    let (_dir, path, mut e) = engine("063");
    let tracks = e.board().unwrap().tracks.clone();
    assert_eq!(e.board().unwrap().origins, Origins::default());

    assert!(!origin_set(&mut e, "grid", 10_000_000, 20_000_000));
    assert!(!origin_set(&mut e, "aux", -5_000, 7_000));
    assert!(!origin_set(&mut e, "drill", 3_000, 4_000));
    let want = Origins { grid: Point { x: 10_000_000, y: 20_000_000 }, aux: Point { x: -5_000, y: 7_000 }, drill: Point { x: 3_000, y: 4_000 } };
    assert_eq!(e.board().unwrap().origins, want);
    // Setting an origin moves no item and leaves the absolute origin where it is.
    assert_eq!(e.board().unwrap().tracks, tracks);
    assert_eq!(Origins::ABSOLUTE, Point::default());

    let again = reopen(&mut e, &path);
    assert_eq!(again.board().unwrap().origins, want, "the origins survive a save and reload");
    assert_eq!(again.board().unwrap().tracks, tracks);
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(text.contains("(grid_origin 10 20)") && text.contains("(aux_axis_origin -0.005 0.007)"), "{text}");

    // Undo steps back one origin at a time.
    assert!(e.undo().is_ok());
    assert_eq!(e.board().unwrap().origins.drill, Point { x: 0, y: 0 });
    assert_eq!(e.board().unwrap().origins.aux, Point { x: -5_000, y: 7_000 });
}

// req: REQ_BRD_063
#[test]
fn req_brd_063_absolute_origin_cannot_be_set() {
    let (_dir, _path, mut e) = engine("063b");
    let r = e.invoke("origin.set", Params::new().text("origin", "absolute").with("x", Value::Length(1_000)).with("y", Value::Length(1_000)));
    assert!(r.is_error, "the absolute origin is fixed");
    assert_eq!(e.board().unwrap().origins, Origins::default());
}
