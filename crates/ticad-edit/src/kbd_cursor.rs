//! Keyboard cursor movement and key-click commands (`cursor.left|right|up|down`,
//! `cursor.click`, `cursor.double_click`) for REQ_UI_040 and REQ_UI_041 (ARCH_UI_007).

use crate::grid_types::{effective_grid, SnapContext};
use crate::params::{ParamSpec, ParamType};
use crate::registry::{CommandSpec, Registry};
use crate::snap::SnapKind;
use crate::state::{CursorState, EditorState};
use crate::tool::{Input, Modifiers, MouseButton, ToolStep};
use crate::view::{ScreenPoint, ViewState, ViewportSize};
use std::sync::{Arc, Mutex};
use ticad_core::Snapshot;
use ticad_engine::command::{Params, Value};
use ticad_engine::{Engine, Reply};
use ticad_model::units::{Nm, Point};
use ticad_model::Board;

/// Fallback grid step (1 mm) when the board has no active grid.
pub const DEFAULT_CURSOR_STEP_NM: Nm = 1_000_000;

/// Step multiplier when a fast-step modifier (`Shift` or `Ctrl`) or `fast=true` is active.
pub const FAST_STEP_MULTIPLIER: i64 = 10;

/// Cardinal direction for keyboard cursor movement.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CursorDirection {
    Left,
    Right,
    Up,
    Down,
}

/// Kind of click synthesised at the keyboard cursor position.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CursorClickKind {
    Single,
    Double,
}

type ClickHandler = Box<dyn Fn(CursorClickKind) -> bool + Send + Sync>;
type MoveHandler = Box<dyn Fn(Point, Modifiers) + Send + Sync>;

/// Shared handle allowing the active editor front end to receive `cursor.click` and
/// `cursor.double_click` invocations from the command registry (mirrors [`crate::tools::steps::ToolBackHandle`]).
#[derive(Clone, Default)]
pub struct CursorClickHandle(Arc<Mutex<Option<ClickHandler>>>);

impl CursorClickHandle {
    pub fn set_handler<F>(&self, f: F)
    where
        F: Fn(CursorClickKind) -> bool + Send + Sync + 'static,
    {
        *self.0.lock().unwrap() = Some(Box::new(f));
    }

    pub fn clear_handler(&self) {
        *self.0.lock().unwrap() = None;
    }

    pub fn has_handler(&self) -> bool {
        self.0.lock().unwrap().is_some()
    }

    pub fn trigger(&self, kind: CursorClickKind) -> bool {
        let guard = self.0.lock().unwrap();
        guard.as_ref().is_some_and(|f| f(kind))
    }
}

/// Shared handle allowing the active editor front end to receive `cursor.left|right|up|down`
/// movement notifications from the command registry so `EditorState` and the active tool stay
/// in sync with [`crate::view_zoom::ViewHandle::board_cursor`].
#[derive(Clone, Default)]
pub struct CursorMoveHandle(Arc<Mutex<Option<MoveHandler>>>);

impl CursorMoveHandle {
    pub fn set_handler<F>(&self, f: F)
    where
        F: Fn(Point, Modifiers) + Send + Sync + 'static,
    {
        *self.0.lock().unwrap() = Some(Box::new(f));
    }

    pub fn clear_handler(&self) {
        *self.0.lock().unwrap() = None;
    }

    pub fn has_handler(&self) -> bool {
        self.0.lock().unwrap().is_some()
    }

    pub fn trigger(&self, point: Point, modifiers: Modifiers) {
        let guard = self.0.lock().unwrap();
        if let Some(f) = guard.as_ref() {
            f(point, modifiers);
        }
    }
}

/// Active grid `(spacing_x, spacing_y)` in nanometres for `board`, falling back to
/// [`DEFAULT_CURSOR_STEP_NM`] when no grid is configured.
pub fn grid_step_for_board(board: &Board) -> (Nm, Nm) {
    match effective_grid(&board.grids, SnapContext::none()) {
        Some(g) => (g.spacing_x.max(1), g.spacing_y.max(1)),
        None => (DEFAULT_CURSOR_STEP_NM, DEFAULT_CURSOR_STEP_NM),
    }
}

fn sin_cos_exact(deg: f64) -> (f64, f64) {
    match deg.rem_euclid(360.0) {
        0.0 => (0.0, 1.0),
        90.0 => (1.0, 0.0),
        180.0 => (0.0, -1.0),
        270.0 => (-1.0, 0.0),
        d => d.to_radians().sin_cos(),
    }
}

/// Compute the board-space delta for moving one grid step (times `multiplier`) in `dir`,
/// respecting view rotation and horizontal mirroring (`view.mirrored`).
pub fn step_delta(
    dir: CursorDirection,
    view: &ViewState,
    spacing_x: Nm,
    spacing_y: Nm,
    multiplier: i64,
) -> Point {
    let (sx, sy) = match dir {
        CursorDirection::Left => (-1.0, 0.0),
        CursorDirection::Right => (1.0, 0.0),
        CursorDirection::Up => (0.0, -1.0),
        CursorDirection::Down => (0.0, 1.0),
    };
    let (s, c) = sin_cos_exact(view.rotation_deg);
    let mx = sx * c - sy * s;
    let my = sx * s + sy * c;
    let bx = if view.mirrored { -mx } else { mx };
    let by = my;
    let mult = multiplier.max(1) as i128;
    let dx = (bx * (spacing_x.max(1) as i128 * mult) as f64).round() as i128;
    let dy = (by * (spacing_y.max(1) as i128 * mult) as f64).round() as i128;
    Point::new(
        dx.clamp(Nm::MIN as i128, Nm::MAX as i128) as Nm,
        dy.clamp(Nm::MIN as i128, Nm::MAX as i128) as Nm,
    )
}

/// Pan `view` if `cursor` lies outside `viewport`, so the view follows the cursor when it
/// leaves the canvas. Works in normal, rotated, and flipped views.
pub fn follow_cursor(view: &ViewState, cursor: Point, viewport: ViewportSize) -> ViewState {
    if !viewport.width.is_finite()
        || !viewport.height.is_finite()
        || viewport.width <= 0.0
        || viewport.height <= 0.0
    {
        return view.clone();
    }
    let screen = view.board_to_screen(cursor, viewport);
    let clamped_x = screen.x.clamp(0.0, viewport.width);
    let clamped_y = screen.y.clamp(0.0, viewport.height);
    let overshoot_x = screen.x - clamped_x;
    let overshoot_y = screen.y - clamped_y;
    if overshoot_x == 0.0 && overshoot_y == 0.0 {
        return view.clone();
    }
    view.pan_screen(ScreenPoint::new(-overshoot_x, -overshoot_y))
}

/// Update `editor`'s canvas cursor to `point` and notify the active tool with
/// [`Input::PointerMove`].
pub fn apply_cursor_position(
    editor: &mut EditorState,
    point: Point,
    modifiers: Modifiers,
    snapshot: &Snapshot,
) -> ToolStep {
    editor.set_cursor(CursorState {
        raw: point,
        snapped: point,
        snap_kind: SnapKind::Grid,
        snap_target: None,
    });
    editor.on_input(&Input::PointerMove { point, modifiers }, snapshot)
}

/// Move `editor`'s canvas cursor by one grid step (or [`FAST_STEP_MULTIPLIER`] steps when
/// `Shift` or `Ctrl` is held), panning the view if the cursor leaves `viewport`, and notify
/// the active tool with [`Input::PointerMove`].
pub fn move_cursor(
    editor: &mut EditorState,
    dir: CursorDirection,
    modifiers: Modifiers,
    snapshot: &Snapshot,
    viewport: ViewportSize,
) -> Point {
    let start = editor
        .cursor()
        .map(|c| c.snapped)
        .unwrap_or(editor.view.center);
    let (sx, sy) = grid_step_for_board(&snapshot.board);
    let mult = if modifiers.shift || modifiers.ctrl {
        FAST_STEP_MULTIPLIER
    } else {
        1
    };
    let delta = step_delta(dir, &editor.view, sx, sy, mult);
    let next = Point::new(
        start.x.saturating_add(delta.x),
        start.y.saturating_add(delta.y),
    );
    editor.view = follow_cursor(&editor.view, next, viewport);
    let _ = apply_cursor_position(editor, next, modifiers, snapshot);
    next
}

/// Synthesise a left click or double-click at `editor`'s current cursor position and dispatch
/// it to the active tool.
pub fn click_at_cursor(
    editor: &mut EditorState,
    kind: CursorClickKind,
    modifiers: Modifiers,
    snapshot: &Snapshot,
) -> Vec<ToolStep> {
    let point = editor
        .cursor()
        .map(|c| c.snapped)
        .unwrap_or(editor.view.center);
    let count = match kind {
        CursorClickKind::Single => 1,
        CursorClickKind::Double => 2,
    };
    let mut steps = Vec::with_capacity(count * 2);
    for _ in 0..count {
        steps.push(editor.on_input(
            &Input::PointerDown {
                point,
                button: MouseButton::Left,
                modifiers,
            },
            snapshot,
        ));
        steps.push(editor.on_input(
            &Input::PointerUp {
                point,
                button: MouseButton::Left,
                modifiers,
            },
            snapshot,
        ));
    }
    steps
}

fn step_via_registry(
    r_view: &crate::view_zoom::ViewHandle,
    r_move: &CursorMoveHandle,
    dir: CursorDirection,
    e: &mut Engine,
    p: &Params,
) -> Reply {
    let fast = p.bool("fast").unwrap_or(false);
    let mult = if fast { FAST_STEP_MULTIPLIER } else { 1 };
    let (sx, sy) = e
        .board()
        .map(grid_step_for_board)
        .unwrap_or((DEFAULT_CURSOR_STEP_NM, DEFAULT_CURSOR_STEP_NM));

    let (viewport, screen_cursor) = r_view.context();
    let view = r_view.state();
    let start = r_view
        .kbd_cursor()
        .or_else(|| screen_cursor.map(|sp| view.screen_to_board(sp, viewport)))
        .unwrap_or(view.center);
    let delta = step_delta(dir, &view, sx, sy, mult);
    let next = Point::new(
        start.x.saturating_add(delta.x),
        start.y.saturating_add(delta.y),
    );
    let next_view = follow_cursor(&view, next, viewport);
    if next_view != view {
        r_view.set_state(next_view);
    }
    if r_move.has_handler() {
        r_view.set_kbd_cursor(Some(next));
    } else {
        r_view.set_board_cursor(Some(next));
    }
    let modifiers = Modifiers {
        shift: fast,
        ctrl: false,
        alt: false,
    };
    r_move.trigger(next, modifiers);
    Reply::text(format!(
        "cursor ({:.3}, {:.3}) mm",
        next.x as f64 / 1_000_000.0,
        next.y as f64 / 1_000_000.0
    ))
}

/// Register `cursor.left`, `cursor.right`, `cursor.up`, `cursor.down`, `cursor.click`, and
/// `cursor.double_click`.
pub fn register(r: &mut Registry) -> Result<(), String> {
    // Plain arrow keys remain bound to `view.pan_*` in `view_pan.rs`; Alt+Arrows step the
    // keyboard cursor by default without colliding with viewport panning.
    let dirs = [
        (
            "cursor.left",
            "Move cursor left",
            "Move the canvas cursor left by one grid step or a larger step when fast is set.",
            "View/Cursor/Move Left",
            "Alt+Left",
            CursorDirection::Left,
        ),
        (
            "cursor.right",
            "Move cursor right",
            "Move the canvas cursor right by one grid step or a larger step when fast is set.",
            "View/Cursor/Move Right",
            "Alt+Right",
            CursorDirection::Right,
        ),
        (
            "cursor.up",
            "Move cursor up",
            "Move the canvas cursor up by one grid step or a larger step when fast is set.",
            "View/Cursor/Move Up",
            "Alt+Up",
            CursorDirection::Up,
        ),
        (
            "cursor.down",
            "Move cursor down",
            "Move the canvas cursor down by one grid step or a larger step when fast is set.",
            "View/Cursor/Move Down",
            "Alt+Down",
            CursorDirection::Down,
        ),
    ];

    for (id, title, desc, menu, binding, dir) in dirs {
        let view = r.view();
        let cursor_move = r.cursor_move();
        let mut spec = CommandSpec::new(id, title);
        spec.description = desc.into();
        spec.keywords = vec![
            "cursor".into(),
            "grid".into(),
            "move".into(),
            "arrow".into(),
            id.split('.').nth(1).unwrap_or_default().into(),
        ];
        spec.menu = Some(menu.into());
        spec.bindings = vec![binding.into()];
        spec.example = Some(id.into());
        spec.read_only = true;
        spec.params = vec![
            ParamSpec::optional("fast", ParamType::Bool, Value::Bool(false))
                .doc("Move by 10 grid steps instead of 1."),
        ];
        r.register(
            spec,
            Box::new(move |e: &mut Engine, p: &Params| {
                step_via_registry(&view, &cursor_move, dir, e, p)
            }),
        )?;
    }

    for (id, title, desc, menu, binding, kind, reply_msg) in [
        (
            "cursor.click",
            "Click at cursor",
            "Send a left mouse click at the current canvas cursor position to the active tool.",
            "View/Cursor/Click",
            "Alt+Enter",
            CursorClickKind::Single,
            "cursor click",
        ),
        (
            "cursor.double_click",
            "Double-click at cursor",
            "Send a left mouse double-click at the current canvas cursor position to the active tool.",
            "View/Cursor/Double Click",
            "Alt+Shift+Enter",
            CursorClickKind::Double,
            "cursor double click",
        ),
    ] {
        let handle = r.cursor_click();
        let enabled_handle = r.cursor_click();
        let mut spec = CommandSpec::new(id, title);
        spec.description = desc.into();
        spec.keywords = vec!["cursor".into(), "click".into(), "keyboard".into()];
        spec.menu = Some(menu.into());
        spec.bindings = vec![binding.into()];
        spec.example = Some(id.into());
        spec.read_only = true;
        r.register_with(
            spec,
            Box::new(move |_: &mut Engine, _: &Params| {
                if handle.trigger(kind) {
                    Reply::text(reply_msg)
                } else {
                    Reply::error("no active canvas for cursor click")
                }
            }),
            Some(Box::new(move |_| {
                if enabled_handle.has_handler() {
                    Ok(())
                } else {
                    Err("no active canvas".into())
                }
            })),
        )?;
    }

    Ok(())
}
