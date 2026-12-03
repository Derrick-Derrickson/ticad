//! T2.051: Per-object-type grids and override switch.
//! Tests use a temporary board file removed on drop; nothing touches the corpus.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use ticad_edit::commands::registry;
use ticad_edit::grid_types::{effective_grid, snap_point, GridObjectType, SnapContext};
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
        let dir = std::env::temp_dir().join(format!("ticad_grid_types_test_{}_{tag}", std::process::id()));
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

fn add_grid(e: &mut Engine, name: &str, spacing_nm: i64) {
    invoke_ok(
        e,
        "grid.add",
        Params::new()
            .text("name", name)
            .with("x", Value::Length(spacing_nm))
            .with("y", Value::Length(spacing_nm)),
    );
}

// req: REQ_BRD_069
#[test]
fn req_brd_069_separate_grids_per_object_type() {
    let (_dir, path, mut e) = engine("brd_069");
    let reg = registry();

    // Commands are visible to tl and MCP.
    for cmd in ["grid.override", "grid.overrides"] {
        let spec = reg.get(cmd).unwrap_or_else(|| panic!("missing command {cmd}"));
        assert!(!tl::usage(spec).is_empty());
        assert_eq!(tool_name(spec), cmd.replace('.', "_"));
        assert!(input_schema(spec)["properties"].is_object());
    }

    // Add five distinct grids, one for each object type (default active grid remains "1 mm").
    add_grid(&mut e, "comp_grid", 2_500_000);
    add_grid(&mut e, "route_grid", 100_000);
    add_grid(&mut e, "via_grid", 200_000);
    add_grid(&mut e, "text_grid", 500_000);
    add_grid(&mut e, "gfx_grid", 50_000);

    invoke_ok(&mut e, "grid.override", Params::new().text("object_type", "components").text("grid", "comp_grid"));
    invoke_ok(&mut e, "grid.override", Params::new().text("object_type", "routing").text("grid", "route_grid"));
    invoke_ok(&mut e, "grid.override", Params::new().text("object_type", "vias").text("grid", "via_grid"));
    invoke_ok(&mut e, "grid.override", Params::new().text("object_type", "text").text("grid", "text_grid"));
    invoke_ok(&mut e, "grid.override", Params::new().text("object_type", "graphics").text("grid", "gfx_grid"));

    let grids = &e.board().unwrap().grids;
    assert_eq!(effective_grid(grids, SnapContext::none()).unwrap().name, "1 mm");
    assert_eq!(effective_grid(grids, SnapContext::components()).unwrap().name, "comp_grid");
    assert_eq!(effective_grid(grids, SnapContext::routing()).unwrap().name, "route_grid");
    assert_eq!(effective_grid(grids, SnapContext::vias()).unwrap().name, "via_grid");
    assert_eq!(effective_grid(grids, SnapContext::text()).unwrap().name, "text_grid");
    assert_eq!(effective_grid(grids, SnapContext::graphics()).unwrap().name, "gfx_grid");

    // Overrides persist across save and reopen.
    let again = reopen(&mut e, &path);
    assert_eq!(again.board().unwrap().grids, e.board().unwrap().grids);

    // Clearing a single override via "none" reverts that object type to the active board grid.
    invoke_ok(&mut e, "grid.override", Params::new().text("object_type", "vias").text("grid", "none"));
    assert_eq!(effective_grid(&e.board().unwrap().grids, SnapContext::vias()).unwrap().name, "1 mm");
    assert_eq!(effective_grid(&e.board().unwrap().grids, SnapContext::routing()).unwrap().name, "route_grid");

    // Undo restores the cleared override.
    e.undo().unwrap();
    assert_eq!(effective_grid(&e.board().unwrap().grids, SnapContext::vias()).unwrap().name, "via_grid");
}

// req: REQ_UI_046
#[test]
fn req_ui_046_snap_grid_per_object_type() {
    let (_dir, _path, mut e) = engine("ui_046");
    // Board active grid is "1 mm" (1_000_000 nm).
    add_grid(&mut e, "comp_2mm", 2_000_000);
    add_grid(&mut e, "copper_01mm", 100_000);
    add_grid(&mut e, "via_05mm", 500_000);
    add_grid(&mut e, "text_025mm", 250_000);
    add_grid(&mut e, "gfx_02mm", 200_000);

    invoke_ok(&mut e, "grid.override", Params::new().text("object_type", "components").text("grid", "comp_2mm"));
    invoke_ok(&mut e, "grid.override", Params::new().text("object_type", "connected_copper").text("grid", "copper_01mm"));
    invoke_ok(&mut e, "grid.override", Params::new().text("object_type", "vias").text("grid", "via_05mm"));
    invoke_ok(&mut e, "grid.override", Params::new().text("object_type", "text").text("grid", "text_025mm"));
    invoke_ok(&mut e, "grid.override", Params::new().text("object_type", "graphics").text("grid", "gfx_02mm"));

    let grids = &e.board().unwrap().grids;
    let raw = Point::new(1_120_000, 620_000);

    // Each tool snap context snaps the same raw point to its own grid.
    assert_eq!(snap_point(grids, raw, SnapContext::components()), Point::new(2_000_000, 0));
    assert_eq!(snap_point(grids, raw, SnapContext::for_type(GridObjectType::Routing)), Point::new(1_100_000, 600_000));
    assert_eq!(snap_point(grids, raw, SnapContext::vias()), Point::new(1_000_000, 500_000));
    assert_eq!(snap_point(grids, raw, SnapContext::text()), Point::new(1_000_000, 500_000));
    assert_eq!(snap_point(grids, raw, SnapContext::graphics()), Point::new(1_200_000, 600_000));
    // Unspecified context uses the board's active grid (1 mm).
    assert_eq!(snap_point(grids, raw, SnapContext::none()), Point::new(1_000_000, 1_000_000));

    // Unknown grid name is rejected cleanly without modifying the board.
    let err = e.invoke("grid.override", Params::new().text("object_type", "vias").text("grid", "missing"));
    assert!(err.is_error);
}

// req: REQ_UI_047
#[test]
fn req_ui_047_disable_and_enable_all_overrides() {
    let (_dir, path, mut e) = engine("ui_047");
    add_grid(&mut e, "route_01", 100_000);
    add_grid(&mut e, "via_05", 500_000);
    invoke_ok(&mut e, "grid.override", Params::new().text("object_type", "routing").text("grid", "route_01"));
    invoke_ok(&mut e, "grid.override", Params::new().text("object_type", "vias").text("grid", "via_05"));

    let raw = Point::new(1_120_000, 620_000);
    assert!(e.board().unwrap().grids.overrides_enabled);
    assert_eq!(snap_point(&e.board().unwrap().grids, raw, SnapContext::routing()), Point::new(1_100_000, 600_000));

    // Disable all overrides in one command: every context snaps to the active board grid ("1 mm").
    invoke_ok(&mut e, "grid.overrides", Params::new().text("state", "off"));
    assert!(!e.board().unwrap().grids.overrides_enabled);
    assert_eq!(snap_point(&e.board().unwrap().grids, raw, SnapContext::routing()), Point::new(1_000_000, 1_000_000));
    assert_eq!(snap_point(&e.board().unwrap().grids, raw, SnapContext::vias()), Point::new(1_000_000, 1_000_000));

    // Save/reopen preserves the disabled state and the stored override assignments.
    let again = reopen(&mut e, &path);
    assert!(!again.board().unwrap().grids.overrides_enabled);

    // Re-enable all overrides in one command: the previously configured overrides take effect again.
    invoke_ok(&mut e, "grid.overrides", Params::new().text("state", "on"));
    assert!(e.board().unwrap().grids.overrides_enabled);
    assert_eq!(snap_point(&e.board().unwrap().grids, raw, SnapContext::routing()), Point::new(1_100_000, 600_000));
    assert_eq!(snap_point(&e.board().unwrap().grids, raw, SnapContext::vias()), Point::new(1_000_000, 500_000));

    // Undo turns overrides back off, and another undo turns them back on.
    e.undo().unwrap();
    assert!(!e.board().unwrap().grids.overrides_enabled);
    e.undo().unwrap();
    assert!(e.board().unwrap().grids.overrides_enabled);
}
