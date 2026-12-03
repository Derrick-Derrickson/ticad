//! T2.050: Grid presets and quick switching (`grid.next`, `grid.prev`, `grid.fast1`, `grid.fast2`).
//! Tests use a temporary board file removed on drop; nothing touches the corpus.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use ticad_edit::commands::registry;
use ticad_edit::keymap::{Context, Key, KeyEvent, KeySequence, Keymap, Modifiers, Resolve};
use ticad_edit::tl;
use ticad_engine::command::{Params, Value};
use ticad_engine::Engine;
use ticad_mcp::generated::{input_schema, tool_name};

const BOARD: &str = r#"(kicad_pcb (version 20240108) (generator "pcbnew")
  (general (thickness 1.6))
  (layers (0 "F.Cu" signal) (2 "B.Cu" signal))
  (setup (pad_to_mask_clearance 0))
  (net 0 ""))
"#;

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> TempDir {
        let dir = std::env::temp_dir().join(format!("ticad_grid_switch_test_{}_{tag}", std::process::id()));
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

fn resolve_char(km: &mut Keymap, ch: char) -> String {
    let ev = KeyEvent::char(ch);
    match km.resolve(ev, Context::Canvas) {
        Resolve::Command(cmd) => cmd.to_string(),
        other => panic!("expected Command for '{ch}', got {other:?}"),
    }
}

// req: REQ_BRD_067
#[test]
fn req_brd_067_grid_presets_switch_by_shortcut() {
    let (_dir, path, mut e) = engine("brd_067");
    let reg = registry();

    // All four quick-switch commands are registered and visible to tl and MCP.
    for cmd in ["grid.next", "grid.prev", "grid.fast1", "grid.fast2"] {
        let spec = reg.get(cmd).unwrap_or_else(|| panic!("missing command {cmd}"));
        assert!(!tl::usage(spec).is_empty());
        assert_eq!(tool_name(spec), cmd.replace('.', "_"));
        assert!(input_schema(spec)["properties"].is_object());
    }

    // Store user-defined grid presets on the board.
    add_grid(&mut e, "coarse", 2_540_000);
    add_grid(&mut e, "fine", 100_000);

    // Bind single-key shortcuts in the keymap.
    let mut km = Keymap::new();
    km.bind(Context::Canvas, KeySequence::parse("N").unwrap(), "grid.next").unwrap();
    km.bind(Context::Canvas, KeySequence::parse("P").unwrap(), "grid.prev").unwrap();
    km.bind(Context::Canvas, KeySequence::parse("1").unwrap(), "grid.fast1").unwrap();
    km.bind(Context::Canvas, KeySequence::parse("2").unwrap(), "grid.fast2").unwrap();

    // Assign fast presets and switch via single-key shortcuts.
    invoke_ok(&mut e, "grid.fast1", Params::new().text("name", "fine"));
    invoke_ok(&mut e, "grid.fast2", Params::new().text("name", "coarse"));

    // Save and reopen: user-defined grid presets and fast grid assignments persist.
    let mut e = reopen(&mut e, &path);
    assert_eq!(e.board().unwrap().grids.grids.len(), 3);
    assert_eq!(e.board().unwrap().grids.active_grid().unwrap().name, "coarse");

    let cmd = resolve_char(&mut km, '1');
    invoke_ok(&mut e, &cmd, Params::new());
    assert_eq!(e.board().unwrap().grids.active_grid().unwrap().name, "fine");

    let cmd = resolve_char(&mut km, 'N');
    invoke_ok(&mut e, &cmd, Params::new());
    assert_eq!(e.board().unwrap().grids.active_grid().unwrap().name, "1 mm");

    let cmd = resolve_char(&mut km, 'P');
    invoke_ok(&mut e, &cmd, Params::new());
    assert_eq!(e.board().unwrap().grids.active_grid().unwrap().name, "fine");

    // Undo restores the previous active grid.
    invoke_ok(&mut e, "edit.undo", Params::new());
    assert_eq!(e.board().unwrap().grids.active_grid().unwrap().name, "1 mm");
}

// req: REQ_UI_044
#[test]
fn req_ui_044_next_and_previous_grid() {
    let (_dir, _path, mut e) = engine("ui_044");
    add_grid(&mut e, "0.5 mm", 500_000);
    add_grid(&mut e, "0.1 mm", 100_000);

    // Starts at index 0 ("1 mm").
    assert_eq!(e.board().unwrap().grids.active_grid().unwrap().name, "1 mm");

    // Step forward through the list and wrap around from the last to the first.
    invoke_ok(&mut e, "grid.next", Params::new());
    assert_eq!(e.board().unwrap().grids.active_grid().unwrap().name, "0.5 mm");

    invoke_ok(&mut e, "grid.next", Params::new());
    assert_eq!(e.board().unwrap().grids.active_grid().unwrap().name, "0.1 mm");

    invoke_ok(&mut e, "grid.next", Params::new());
    assert_eq!(e.board().unwrap().grids.active_grid().unwrap().name, "1 mm");

    // Step backward wraps from the first to the last, then steps back.
    invoke_ok(&mut e, "grid.prev", Params::new());
    assert_eq!(e.board().unwrap().grids.active_grid().unwrap().name, "0.1 mm");

    invoke_ok(&mut e, "grid.prev", Params::new());
    assert_eq!(e.board().unwrap().grids.active_grid().unwrap().name, "0.5 mm");

    // Undo restores the prior active grid.
    invoke_ok(&mut e, "edit.undo", Params::new());
    assert_eq!(e.board().unwrap().grids.active_grid().unwrap().name, "0.1 mm");
}

// req: REQ_UI_045
#[test]
fn req_ui_045_two_fast_grids() {
    let (_dir, path, mut e) = engine("ui_045");
    add_grid(&mut e, "routing", 50_000);
    add_grid(&mut e, "placement", 1_270_000);

    // Invoking fast1/fast2 before they are assigned reports a clear error.
    let r1 = e.invoke("grid.fast1", Params::new());
    assert!(r1.is_error);
    let r2 = e.invoke("grid.fast2", Params::new());
    assert!(r2.is_error);

    // Assign the two user-chosen grids.
    invoke_ok(&mut e, "grid.fast1", Params::new().text("name", "routing"));
    assert_eq!(e.board().unwrap().grids.active_grid().unwrap().name, "routing");
    invoke_ok(&mut e, "grid.fast2", Params::new().text("name", "placement"));
    assert_eq!(e.board().unwrap().grids.active_grid().unwrap().name, "placement");

    // Switch back to the default grid, then jump directly to fast1 and fast2 via hotkeys.
    invoke_ok(&mut e, "grid.set", Params::new().text("name", "1 mm"));
    assert_eq!(e.board().unwrap().grids.active_grid().unwrap().name, "1 mm");

    let mut km = Keymap::new();
    km.bind(Context::Canvas, KeySequence::parse("Alt+1").unwrap(), "grid.fast1").unwrap();
    km.bind(Context::Canvas, KeySequence::parse("Alt+2").unwrap(), "grid.fast2").unwrap();

    let ev1 = KeyEvent::new(Key::Char('1'), Modifiers::ALT);
    let Resolve::Command(cmd1) = km.resolve(ev1, Context::Canvas) else {
        panic!("Alt+1 did not resolve");
    };
    let cmd1 = cmd1.to_string();
    invoke_ok(&mut e, &cmd1, Params::new());
    assert_eq!(e.board().unwrap().grids.active_grid().unwrap().name, "routing");

    let ev2 = KeyEvent::new(Key::Char('2'), Modifiers::ALT);
    let Resolve::Command(cmd2) = km.resolve(ev2, Context::Canvas) else {
        panic!("Alt+2 did not resolve");
    };
    let cmd2 = cmd2.to_string();
    invoke_ok(&mut e, &cmd2, Params::new());
    assert_eq!(e.board().unwrap().grids.active_grid().unwrap().name, "placement");

    // Reopening preserves fast1 and fast2.
    let mut e = reopen(&mut e, &path);
    invoke_ok(&mut e, "grid.fast1", Params::new());
    assert_eq!(e.board().unwrap().grids.active_grid().unwrap().name, "routing");
}
