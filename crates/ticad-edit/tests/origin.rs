//! T2.054: Grid origin, relative origin, Y-axis direction, and readout origin choice.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use ticad_edit::commands::registry;
use ticad_edit::origin::{
    display_coords, model_coords, model_delta, readout_origin, set_readout_origin,
    set_y_axis_direction, y_axis_direction, PREF_READOUT_ORIGIN, PREF_Y_AXIS_DIRECTION,
    ReadoutOrigin, YAxisDirection,
};
use ticad_engine::command::{Params, Value};
use ticad_engine::Engine;
use ticad_model::layerdefs::Origins;
use ticad_model::units::Point;

const BOARD: &str = r#"(kicad_pcb (version 20240108) (generator "pcbnew")
  (general (thickness 1.6))
  (layers (0 "F.Cu" signal) (2 "B.Cu" signal))
  (setup (pad_to_mask_clearance 0))
  (net 0 "")
  (segment (start 1.25 2.5) (end 30 2.5) (width 0.25) (layer "F.Cu") (net 0) (uuid "22222222-2222-2222-2222-222222222222")))
"#;

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("ticad_origin_{}_{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn engine(tag: &str) -> (TempDir, PathBuf, Engine, Arc<ticad_edit::Registry>) {
    let dir = TempDir::new(tag);
    let path = dir.0.join("b.kicad_pcb");
    std::fs::write(&path, BOARD).unwrap();
    let reg = Arc::new(registry());
    let mut e = Engine::new();
    e.set_dispatch(reg.clone());
    e.open(&path).unwrap();
    (dir, path, e, reg)
}

fn reopen(path: &Path) -> Engine {
    let mut e = Engine::new();
    e.set_dispatch(Arc::new(registry()));
    e.open(path).unwrap();
    e
}

// req: REQ_UI_053
#[test]
fn req_ui_053_set_and_reset_grid_origin() {
    let (_dir, path, mut e, _reg) = engine("053");
    let tracks_before = e.board().unwrap().tracks.clone();
    assert_eq!(e.board().unwrap().origins.grid, Point::default());

    let r = e.invoke(
        "grid.origin_set",
        Params::new()
            .with("x", Value::Length(10_000_000))
            .with("y", Value::Length(20_000_000)),
    );
    assert!(!r.is_error, "grid.origin_set failed: {}", r.text);
    assert_eq!(e.board().unwrap().origins.grid, Point::mm(10.0, 20.0));
    assert_eq!(e.board().unwrap().tracks, tracks_before);

    e.save(Some(&path)).unwrap();
    let reloaded = reopen(&path);
    assert_eq!(reloaded.board().unwrap().origins.grid, Point::mm(10.0, 20.0));

    let r = e.invoke("grid.origin_reset", Params::new());
    assert!(!r.is_error, "grid.origin_reset failed: {}", r.text);
    assert_eq!(e.board().unwrap().origins.grid, Point::default());

    e.undo().unwrap();
    assert_eq!(e.board().unwrap().origins.grid, Point::mm(10.0, 20.0));
}

// req: REQ_UI_054
#[test]
fn req_ui_054_relative_origin() {
    let (_dir, _path, mut e, reg) = engine("054");
    let rev_before = e.s_mut().unwrap().rev();

    let r = e.invoke(
        "origin.relative_set",
        Params::new()
            .with("x", Value::Length(5_000_000))
            .with("y", Value::Length(-3_000_000)),
    );
    assert!(!r.is_error, "origin.relative_set failed: {}", r.text);
    assert_eq!(e.s_mut().unwrap().rev(), rev_before, "relative origin is editor state, not a board edit");
    assert_eq!(reg.relative_origin().get(), Point::mm(5.0, -3.0));

    let origins = e.board().unwrap().origins;
    let p = Point::mm(12.0, 4.0);
    let dc = display_coords(p, &origins, reg.relative_origin().get(), ReadoutOrigin::Page, YAxisDirection::Down);
    assert_eq!(dc.x, 12_000_000);
    assert_eq!(dc.y, 4_000_000);
    assert_eq!(dc.dx, 7_000_000);
    assert_eq!(dc.dy, 7_000_000);
}

// req: REQ_UI_055
#[test]
fn req_ui_055_y_axis_direction() {
    let (_dir, _path, mut e, reg) = engine("055");
    let prefs = reg.prefs();
    assert_eq!(y_axis_direction(&prefs), YAxisDirection::Down);

    let origins = Origins {
        grid: Point::mm(2.0, 3.0),
        aux: Point::default(),
        drill: Point::default(),
    };
    let rel = Point::mm(1.0, 1.0);
    let p = Point::mm(10.0, 25.0);

    let down = display_coords(p, &origins, rel, ReadoutOrigin::Grid, YAxisDirection::Down);
    assert_eq!(down.x, 8_000_000);
    assert_eq!(down.y, 22_000_000);
    assert_eq!(down.dx, 9_000_000);
    assert_eq!(down.dy, 24_000_000);
    assert_eq!(model_coords(down.x, down.y, &origins, ReadoutOrigin::Grid, YAxisDirection::Down), p);
    assert_eq!(model_delta(down.dx, down.dy, YAxisDirection::Down), (9_000_000, 24_000_000));

    let r = e.invoke(
        "prefs.set",
        Params::new().text("path", PREF_Y_AXIS_DIRECTION).text("value", "up"),
    );
    assert!(!r.is_error, "prefs.set y_axis_direction failed: {}", r.text);
    assert_eq!(y_axis_direction(&prefs), YAxisDirection::Up);

    let up = display_coords(p, &origins, rel, ReadoutOrigin::Grid, y_axis_direction(&prefs));
    assert_eq!(up.x, 8_000_000);
    assert_eq!(up.y, -22_000_000);
    assert_eq!(up.dx, 9_000_000);
    assert_eq!(up.dy, -24_000_000);
    assert_eq!(model_coords(up.x, up.y, &origins, ReadoutOrigin::Grid, YAxisDirection::Up), p);
    assert_eq!(model_delta(up.dx, up.dy, YAxisDirection::Up), (9_000_000, 24_000_000));

    set_y_axis_direction(&prefs, YAxisDirection::Down).unwrap();
    assert_eq!(y_axis_direction(&prefs), YAxisDirection::Down);
}

// req: REQ_UI_056
#[test]
fn req_ui_056_readout_origin_choice() {
    let (_dir, _path, mut e, reg) = engine("056");
    let prefs = reg.prefs();
    assert_eq!(readout_origin(&prefs), ReadoutOrigin::Page);

    let origins = Origins {
        grid: Point::mm(-4.0, 8.0),
        aux: Point::mm(10.0, 5.0),
        drill: Point::default(),
    };
    let p = Point::mm(15.0, 12.0);
    let rel = Point::default();

    let page_dc = display_coords(p, &origins, rel, readout_origin(&prefs), YAxisDirection::Down);
    assert_eq!((page_dc.x, page_dc.y), (15_000_000, 12_000_000));
    assert_eq!(model_coords(page_dc.x, page_dc.y, &origins, ReadoutOrigin::Page, YAxisDirection::Down), p);

    let r = e.invoke(
        "prefs.set",
        Params::new().text("path", PREF_READOUT_ORIGIN).text("value", "aux"),
    );
    assert!(!r.is_error, "prefs.set readout_origin=aux failed: {}", r.text);
    assert_eq!(readout_origin(&prefs), ReadoutOrigin::Aux);
    let aux_dc = display_coords(p, &origins, rel, readout_origin(&prefs), YAxisDirection::Down);
    assert_eq!((aux_dc.x, aux_dc.y), (5_000_000, 7_000_000));
    assert_eq!(model_coords(aux_dc.x, aux_dc.y, &origins, ReadoutOrigin::Aux, YAxisDirection::Down), p);

    set_readout_origin(&prefs, ReadoutOrigin::Grid).unwrap();
    assert_eq!(readout_origin(&prefs), ReadoutOrigin::Grid);
    let grid_dc = display_coords(p, &origins, rel, readout_origin(&prefs), YAxisDirection::Down);
    assert_eq!((grid_dc.x, grid_dc.y), (19_000_000, 4_000_000));
    assert_eq!(model_coords(grid_dc.x, grid_dc.y, &origins, ReadoutOrigin::Grid, YAxisDirection::Down), p);
}
