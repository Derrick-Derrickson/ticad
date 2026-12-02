//! T2.013: Grid model and ordered grid list with one active grid.
//! Tests use a temporary board file removed on drop; nothing touches the corpus.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use ticad_edit::commands::registry;
use ticad_edit::grid::{Grid, GridKind};
use ticad_edit::tl;
use ticad_engine::command::{Params, Value};
use ticad_engine::Engine;
use ticad_mcp::generated::{input_schema, tool_name};
use ticad_model::units::Point;

const BOARD: &str = r#"(kicad_pcb (version 20240108) (generator "pcbnew")
  (general (thickness 1.6))
  (layers (0 "F.Cu" signal) (2 "B.Cu" signal))
  (setup (pad_to_mask_clearance 0))
  (net 0 ""))
"#;

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> TempDir {
        let dir = std::env::temp_dir().join(format!("ticad_grid_test_{}_{tag}", std::process::id()));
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

fn engine(tag: &str) -> (TempDir, PathBuf, Engine) {
    let dir = TempDir::new(tag);
    let path = dir.0.join("b.kicad_pcb");
    std::fs::write(&path, BOARD).unwrap();
    let mut e = Engine::new();
    e.set_dispatch(Arc::new(registry()));
    e.open(&path).unwrap();
    (dir, path, e)
}

fn reopen(e: &mut Engine, path: &Path) -> Engine {
    e.save(Some(path)).unwrap();
    let mut again = Engine::new();
    again.set_dispatch(Arc::new(registry()));
    again.open(path).unwrap();
    again
}

fn invoke_ok(e: &mut Engine, cmd: &str, params: Params) {
    let r = e.invoke(cmd, params);
    assert!(!r.is_error, "{cmd} failed: {}", r.text);
}

// req: REQ_UI_043
#[test]
fn req_ui_043_edit_grid_list() {
    let (_dir, path, mut e) = engine("043");
    let reg = registry();

    // Commands are visible to tl and MCP.
    for cmd in ["grid.add", "grid.edit", "grid.remove", "grid.move", "grid.set"] {
        let spec = reg.get(cmd).unwrap_or_else(|| panic!("missing command {cmd}"));
        assert!(!tl::usage(spec).is_empty());
        let mcp = tool_name(spec);
        assert_eq!(mcp, cmd.replace('.', "_"));
        assert!(input_schema(spec)["properties"].is_object());
    }

    let initial = e.board().unwrap().grids.clone();
    assert_eq!(initial.grids.len(), 1);
    assert_eq!(initial.active, 0);

    // Add two grids.
    invoke_ok(
        &mut e,
        "grid.add",
        Params::new()
            .text("name", "0.5 mm")
            .with("x", Value::Length(500_000))
            .with("y", Value::Length(500_000)),
    );
    invoke_ok(
        &mut e,
        "grid.add",
        Params::new()
            .text("name", "fine")
            .with("x", Value::Length(100_000))
            .with("y", Value::Length(200_000))
            .with("origin_x", Value::Length(1_000_000))
            .with("origin_y", Value::Length(2_000_000))
            .text("kind", "cartesian"),
    );
    assert_eq!(e.board().unwrap().grids.grids.len(), 3);
    assert_eq!(e.board().unwrap().grids.grids[1].name, "0.5 mm");
    assert_eq!(e.board().unwrap().grids.grids[2].name, "fine");

    // Edit "0.5 mm".
    invoke_ok(
        &mut e,
        "grid.edit",
        Params::new()
            .text("name", "0.5 mm")
            .text("new_name", "half-mm")
            .with("x", Value::Length(250_000))
            .with("origin_x", Value::Length(500_000)),
    );
    let edited = &e.board().unwrap().grids.grids[1];
    assert_eq!(edited.name, "half-mm");
    assert_eq!(edited.spacing_x, 250_000);
    assert_eq!(edited.spacing_y, 500_000);
    assert_eq!(edited.origin, Point::new(500_000, 0));

    // Set "fine" as active.
    invoke_ok(&mut e, "grid.set", Params::new().text("name", "fine"));
    assert_eq!(e.board().unwrap().grids.active, 2);
    assert_eq!(e.board().unwrap().grids.active_grid().unwrap().name, "fine");

    // Reorder: move "fine" to index 0; it stays active.
    invoke_ok(&mut e, "grid.move", Params::new().text("name", "fine").with("to", Value::Int(0)));
    assert_eq!(e.board().unwrap().grids.grids[0].name, "fine");
    assert_eq!(e.board().unwrap().grids.active, 0);
    assert_eq!(e.board().unwrap().grids.active_grid().unwrap().name, "fine");

    // Remove "half-mm".
    invoke_ok(&mut e, "grid.remove", Params::new().text("name", "half-mm"));
    assert_eq!(e.board().unwrap().grids.grids.len(), 2);
    assert!(!e.board().unwrap().grids.grids.iter().any(|g| g.name == "half-mm"));
    assert_eq!(e.board().unwrap().grids.active_grid().unwrap().name, "fine");

    // Save and reopen: grid list is saved with the board.
    let again = reopen(&mut e, &path);
    assert_eq!(again.board().unwrap().grids, e.board().unwrap().grids);

    // Undo restores every step in reverse.
    e.undo().unwrap(); // undo remove "half-mm"
    assert_eq!(e.board().unwrap().grids.grids.len(), 3);
    assert_eq!(e.board().unwrap().grids.grids[2].name, "half-mm");

    e.undo().unwrap(); // undo move "fine"
    assert_eq!(e.board().unwrap().grids.grids[2].name, "fine");
    assert_eq!(e.board().unwrap().grids.active, 2);

    e.undo().unwrap(); // undo set "fine"
    assert_eq!(e.board().unwrap().grids.active, 0);

    e.undo().unwrap(); // undo edit "0.5 mm"
    assert_eq!(e.board().unwrap().grids.grids[1].name, "0.5 mm");
    assert_eq!(e.board().unwrap().grids.grids[1].spacing_x, 500_000);

    e.undo().unwrap(); // undo add "fine"
    e.undo().unwrap(); // undo add "0.5 mm"
    assert_eq!(e.board().unwrap().grids, initial);
}

// req: REQ_BRD_068
#[test]
fn req_brd_068_separate_x_and_y_spacing() {
    let g = Grid {
        name: "asym".into(),
        spacing_x: 500_000,
        spacing_y: 200_000,
        origin: Point::new(100_000, -50_000),
        kind: GridKind::Cartesian,
    };

    // Exact grid point stays unchanged.
    assert_eq!(g.nearest(Point::new(1_100_000, 350_000)), Point::new(1_100_000, 350_000));

    // Independent rounding along X (0.5 mm) and Y (0.2 mm) around origin (0.1 mm, -0.05 mm).
    assert_eq!(g.nearest(Point::new(340_000, 60_000)), Point::new(100_000, 150_000));
    assert_eq!(g.nearest(Point::new(360_000, 40_000)), Point::new(600_000, -50_000));

    // Negative coordinates.
    assert_eq!(g.nearest(Point::new(-450_000, -260_000)), Point::new(-400_000, -250_000));

    // Through engine commands with separate X and Y spacing.
    let (_dir, _path, mut e) = engine("068");
    invoke_ok(
        &mut e,
        "grid.add",
        Params::new()
            .text("name", "rect")
            .with("x", Value::Length(500_000))
            .with("y", Value::Length(200_000))
            .with("origin_x", Value::Length(100_000))
            .with("origin_y", Value::Length(-50_000)),
    );
    invoke_ok(&mut e, "grid.set", Params::new().text("name", "rect"));
    let active = e.board().unwrap().grids.active_grid().unwrap().clone();
    assert_eq!(active.spacing_x, 500_000);
    assert_eq!(active.spacing_y, 200_000);
    assert_eq!(active.nearest(Point::new(360_000, 60_000)), Point::new(600_000, 150_000));
}

#[test]
fn noop_grid_commands_do_not_commit() {
    let (_dir, _path, mut e) = engine("noop");
    assert_eq!(e.undo().unwrap(), "nothing to undo");

    // Setting the already-active grid is a no-op.
    invoke_ok(&mut e, "grid.set", Params::new().text("name", "1 mm"));
    assert_eq!(e.undo().unwrap(), "nothing to undo");

    // Moving a grid to its current index is a no-op.
    invoke_ok(&mut e, "grid.move", Params::new().text("name", "1 mm").with("to", Value::Int(0)));
    assert_eq!(e.undo().unwrap(), "nothing to undo");

    // Editing a grid with no changes is a no-op.
    invoke_ok(&mut e, "grid.edit", Params::new().text("name", "1 mm").with("x", Value::Length(1_000_000)));
    assert_eq!(e.undo().unwrap(), "nothing to undo");
}
