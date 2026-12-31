//! Zoom commands (`view.zoom_in`, `view.zoom_out`, `view.zoom`, `view.zoom_preset_next`,
//! `view.zoom_preset_prev`), preset zoom levels, and wheel-zoom preferences
//! (REQ_UI_022, REQ_UI_025, REQ_UI_033, ARCH_UI_005, ARCH_UI_004).
//!
//! All operations act on editor/view state only and never reach the commit thread.

use crate::params::{ParamSpec, ParamType};
use crate::prefs::{PrefValue, PrefsHandle, Schema as PrefSchema, SettingDef};
use crate::registry::{CommandSpec, Registry};
use crate::view::{MAX_NM_PER_PX, MIN_NM_PER_PX, ScreenPoint, ViewState, ViewportSize};
use crate::view_history::{NamedViews, ViewHistory};
use std::sync::{Arc, Mutex};
use ticad_engine::{Engine, Reply};

/// Preference path for wheel zoom speed multiplier.
pub const PREF_ZOOM_SPEED: &str = "view.zoom_speed";
/// Preference path for non-linear wheel zoom acceleration.
pub const PREF_ZOOM_ACCELERATION: &str = "view.zoom_acceleration";
/// Preference path for reversing mouse wheel zoom direction.
pub const PREF_ZOOM_REVERSE_SCROLL: &str = "view.zoom_reverse_scroll";

/// Default step factor for `view.zoom_in` and `view.zoom_out` (`1.25` in, `0.8` out).
pub const ZOOM_STEP_FACTOR: f64 = 1.25;

/// Physical 1:1 scale at 96 logical DPI (`25.4 mm / 96 px` in nanometres per pixel).
pub const BASE_NM_PER_PX: f64 = 25_400_000.0 / 96.0;

/// Preset zoom levels in percent (`100.0` = 1:1 physical size at 96 DPI).
pub const PRESET_ZOOM_LEVELS: &[f64] = &[
    10.0, 25.0, 50.0, 100.0, 150.0, 200.0, 400.0, 800.0, 1600.0, 3200.0,
];

const BASE_WHEEL_SENSITIVITY: f64 = 0.002;
const MIN_ZOOM_SPEED: f64 = 0.1;
const MAX_ZOOM_SPEED: f64 = 10.0;
const MAX_WHEEL_EXPONENT: f64 = 4.0;
const MIN_ZOOM_LEVEL_PCT: f64 = 0.01;
const MAX_ZOOM_LEVEL_PCT: f64 = 100_000_000.0;
const PRESET_EPSILON_PCT: f64 = 1e-3;

/// Mouse wheel zoom settings read from preferences.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ZoomSettings {
    /// Speed multiplier applied to wheel scroll deltas (default `1.0`, clamped to `0.1..=10.0`).
    pub speed: f64,
    /// When `true`, larger wheel deltas accelerate zoom non-linearly.
    pub acceleration: bool,
    /// When `true`, reverse the wheel zoom direction.
    pub reverse_scroll: bool,
}

impl Default for ZoomSettings {
    fn default() -> Self {
        Self {
            speed: 1.0,
            acceleration: false,
            reverse_scroll: false,
        }
    }
}

impl ZoomSettings {
    /// Read zoom settings from a [`PrefsHandle`], falling back to defaults for missing/invalid values.
    pub fn from_prefs(prefs: &PrefsHandle) -> Self {
        let speed = prefs
            .get(PREF_ZOOM_SPEED)
            .and_then(|v| v.as_float())
            .filter(|v| v.is_finite())
            .map(|v| v.clamp(MIN_ZOOM_SPEED, MAX_ZOOM_SPEED))
            .unwrap_or(1.0);
        let acceleration = prefs
            .get(PREF_ZOOM_ACCELERATION)
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        let reverse_scroll = prefs
            .get(PREF_ZOOM_REVERSE_SCROLL)
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        Self {
            speed,
            acceleration,
            reverse_scroll,
        }
    }
}

/// Default grid visibility shared between [`crate::EditorState`] and [`ViewHandle`].
pub const DEFAULT_GRID_VISIBLE: bool = true;

#[derive(Clone, Debug)]
pub(crate) struct ViewShared {
    pub(crate) state: ViewState,
    pub(crate) viewport: ViewportSize,
    pub(crate) cursor: Option<ScreenPoint>,
    pub(crate) board_cursor: Option<ticad_model::units::Point>,
    pub(crate) board_cursor_pending: bool,
    pub(crate) kbd_cursor: Option<ticad_model::units::Point>,
    pub(crate) rev: u64,
    pub(crate) history: ViewHistory,
    pub(crate) named_views: NamedViews,
    pub(crate) status_message: Option<String>,
    pub(crate) zoom_rect_active: bool,
    pub(crate) scrollbars: bool,
    pub(crate) rulers: bool,
    pub(crate) sheet: bool,
    pub(crate) grid: bool,
    pub(crate) density_map: ticad_engine::place_auto::density::DensityMode,
    /// The camera while the view is in its 3D mode (`view3d.open`); `None` in 2D.
    pub(crate) camera3d: Option<ticad_3d::Camera>,
}

impl Default for ViewShared {
    fn default() -> Self {
        Self {
            state: ViewState::default(),
            viewport: ViewportSize::new(1280.0, 720.0),
            cursor: None,
            board_cursor: None,
            board_cursor_pending: false,
            kbd_cursor: None,
            rev: 0,
            history: ViewHistory::default(),
            named_views: NamedViews::default(),
            status_message: None,
            zoom_rect_active: false,
            scrollbars: false,
            rulers: false,
            sheet: false,
            grid: DEFAULT_GRID_VISIBLE,
            density_map: ticad_engine::place_auto::density::DensityMode::Off,
            camera3d: None,
        }
    }
}

/// Shared, thread-safe handle to the active canvas view state and cursor/viewport context.
///
/// View commands (`view.zoom_in`, `view.zoom_out`, `view.zoom`) update this handle without
/// touching the engine commit thread.
#[derive(Clone, Debug, Default)]
pub struct ViewHandle(pub(crate) Arc<Mutex<ViewShared>>);

impl ViewHandle {
    pub fn new() -> Self {
        Self::default()
    }

    /// Create an independent [`ViewHandle`] initialized with a snapshot of this handle's state.
    pub fn clone_independent(&self) -> Self {
        let shared = self.0.lock().unwrap().clone();
        Self(Arc::new(Mutex::new(shared)))
    }

    /// Copy all view state, history, and toggles from `other` into `self`.
    pub fn copy_from(&self, other: &Self) {
        if Arc::ptr_eq(&self.0, &other.0) {
            return;
        }
        let shared = other.0.lock().unwrap().clone();
        *self.0.lock().unwrap() = shared;
    }

    /// Current [`ViewState`].
    pub fn state(&self) -> ViewState {
        self.0.lock().unwrap().state.clone()
    }

    /// Monotonic revision incremented whenever [`ViewState`] changes.
    pub fn rev(&self) -> u64 {
        self.0.lock().unwrap().rev
    }

    /// Replace the active [`ViewState`] and return the new revision number.
    ///
    /// Settles any pending continuous pan/zoom gesture before updating the state.
    pub fn set_state(&self, state: ViewState) -> u64 {
        let mut guard = self.0.lock().unwrap();
        guard.history.settle();
        if guard.state != state {
            guard.state = state;
            guard.rev = guard.rev.saturating_add(1);
        }
        guard.rev
    }

    /// Update the current viewport dimensions and cursor position (`None` when not over canvas).
    pub fn set_context(&self, viewport: ViewportSize, cursor: Option<ScreenPoint>) {
        let mut guard = self.0.lock().unwrap();
        if viewport.width.is_finite()
            && viewport.height.is_finite()
            && viewport.width > 0.0
            && viewport.height > 0.0
        {
            guard.viewport = viewport;
        }
        guard.cursor = cursor.filter(|p| p.x.is_finite() && p.y.is_finite());
    }

    /// Current viewport dimensions and cursor position (`None` when off canvas).
    pub fn context(&self) -> (ViewportSize, Option<ScreenPoint>) {
        let guard = self.0.lock().unwrap();
        (guard.viewport, guard.cursor)
    }

    /// Last board-space cursor position set by a go-to command, if any.
    pub fn board_cursor(&self) -> Option<ticad_model::units::Point> {
        self.0.lock().unwrap().board_cursor
    }

    /// Take and clear the pending board-space cursor notification set by a go-to command.
    pub fn take_board_cursor(&self) -> Option<ticad_model::units::Point> {
        let mut guard = self.0.lock().unwrap();
        if guard.board_cursor_pending {
            guard.board_cursor_pending = false;
            guard.board_cursor
        } else {
            None
        }
    }

    /// Set the board-space cursor position and corresponding screen cursor position.
    pub fn set_board_cursor(&self, cursor: Option<ticad_model::units::Point>) {
        let mut guard = self.0.lock().unwrap();
        guard.board_cursor = cursor;
        guard.board_cursor_pending = cursor.is_some();
        guard.kbd_cursor = cursor;
        guard.cursor = cursor.map(|pt| guard.state.board_to_screen(pt, guard.viewport));
    }

    /// Current keyboard cursor position in board space, if any.
    pub fn kbd_cursor(&self) -> Option<ticad_model::units::Point> {
        self.0.lock().unwrap().kbd_cursor
    }

    /// Update the persistent keyboard cursor position in board space without marking a pending
    /// one-shot `take_board_cursor` notification.
    pub fn set_kbd_cursor(&self, cursor: Option<ticad_model::units::Point>) {
        let mut guard = self.0.lock().unwrap();
        guard.kbd_cursor = cursor;
        if let Some(pt) = cursor {
            guard.board_cursor = Some(pt);
            guard.cursor = Some(guard.state.board_to_screen(pt, guard.viewport));
        }
    }

    /// Apply a pure transform to the stored [`ViewState`] using the current viewport and cursor,
    /// recording a settled history entry and returning the updated [`ViewState`].
    pub fn update<F>(&self, f: F) -> ViewState
    where
        F: FnOnce(&ViewState, ViewportSize, Option<ScreenPoint>) -> ViewState,
    {
        let mut guard = self.0.lock().unwrap();
        let next = f(&guard.state, guard.viewport, guard.cursor);
        if next != guard.state {
            let prev = guard.state.clone();
            guard.history.ensure_current(prev);
            guard.history.push_settled(next.clone());
            guard.state = next.clone();
            guard.rev = guard.rev.saturating_add(1);
        }
        next
    }

    /// Whether the optional canvas scrollbars are shown.
    pub fn scrollbars(&self) -> bool {
        self.0.lock().unwrap().scrollbars
    }

    /// Show or hide the optional canvas scrollbars, bumping the view revision on change.
    pub fn set_scrollbars(&self, visible: bool) -> bool {
        let mut guard = self.0.lock().unwrap();
        if guard.scrollbars != visible {
            guard.scrollbars = visible;
            guard.rev = guard.rev.saturating_add(1);
        }
        guard.scrollbars
    }

    /// Toggle the optional canvas scrollbars and return the new visibility state.
    pub fn toggle_scrollbars(&self) -> bool {
        let mut guard = self.0.lock().unwrap();
        guard.scrollbars = !guard.scrollbars;
        guard.rev = guard.rev.saturating_add(1);
        guard.scrollbars
    }

    /// Whether the canvas edge rulers are shown.
    pub fn rulers(&self) -> bool {
        self.0.lock().unwrap().rulers
    }

    /// Show or hide the canvas edge rulers, bumping the view revision on change.
    pub fn set_rulers(&self, visible: bool) -> bool {
        let mut guard = self.0.lock().unwrap();
        if guard.rulers != visible {
            guard.rulers = visible;
            guard.rev = guard.rev.saturating_add(1);
        }
        guard.rulers
    }

    /// Toggle the canvas edge rulers and return the new visibility state.
    pub fn toggle_rulers(&self) -> bool {
        let mut guard = self.0.lock().unwrap();
        guard.rulers = !guard.rulers;
        guard.rev = guard.rev.saturating_add(1);
        guard.rulers
    }

    /// Whether the drawing-sheet border overlay is shown.
    pub fn sheet(&self) -> bool {
        self.0.lock().unwrap().sheet
    }

    /// Show or hide the drawing-sheet border overlay, bumping the view revision on change.
    pub fn set_sheet(&self, visible: bool) -> bool {
        let mut guard = self.0.lock().unwrap();
        if guard.sheet != visible {
            guard.sheet = visible;
            guard.rev = guard.rev.saturating_add(1);
        }
        guard.sheet
    }

    /// Toggle the drawing-sheet border overlay and return the new visibility state.
    pub fn toggle_sheet(&self) -> bool {
        let mut guard = self.0.lock().unwrap();
        guard.sheet = !guard.sheet;
        guard.rev = guard.rev.saturating_add(1);
        guard.sheet
    }

    /// Whether the canvas grid overlay is shown.
    pub fn grid(&self) -> bool {
        self.0.lock().unwrap().grid
    }

    /// Show or hide the canvas grid overlay, bumping the view revision on change.
    pub fn set_grid(&self, visible: bool) -> bool {
        let mut guard = self.0.lock().unwrap();
        if guard.grid != visible {
            guard.grid = visible;
            guard.rev = guard.rev.saturating_add(1);
        }
        guard.grid
    }

    /// Toggle the canvas grid overlay and return the new visibility state.
    pub fn toggle_grid(&self) -> bool {
        let mut guard = self.0.lock().unwrap();
        guard.grid = !guard.grid;
        guard.rev = guard.rev.saturating_add(1);
        guard.grid
    }

    /// Current placement density / congestion overlay mode.
    pub fn density_map(&self) -> ticad_engine::place_auto::density::DensityMode {
        self.0.lock().unwrap().density_map
    }

    /// Set the placement density / congestion overlay mode, bumping the view revision on change.
    pub fn set_density_map(
        &self,
        mode: ticad_engine::place_auto::density::DensityMode,
    ) -> ticad_engine::place_auto::density::DensityMode {
        let mut guard = self.0.lock().unwrap();
        if guard.density_map != mode {
            guard.density_map = mode;
            guard.rev = guard.rev.saturating_add(1);
        }
        guard.density_map
    }

    /// Cycle the density map mode (`Off -> Placement -> Congestion -> Off`).
    pub fn cycle_density_map(&self) -> ticad_engine::place_auto::density::DensityMode {
        use ticad_engine::place_auto::density::DensityMode;
        let mut guard = self.0.lock().unwrap();
        guard.density_map = match guard.density_map {
            DensityMode::Off => DensityMode::Placement,
            DensityMode::Placement => DensityMode::Congestion,
            DensityMode::Congestion => DensityMode::Off,
        };
        guard.rev = guard.rev.saturating_add(1);
        guard.density_map
    }
}

/// Register the zoom preference settings (`view.zoom_speed`, `view.zoom_acceleration`,
/// `view.zoom_reverse_scroll`) into a [`PrefSchema`].
pub fn register_zoom_prefs(schema: &mut PrefSchema) {
    if schema.get(PREF_ZOOM_SPEED).is_none() {
        let _ = schema.register(SettingDef::new(
            PREF_ZOOM_SPEED,
            "View",
            "Zoom speed",
            "Mouse wheel zoom speed multiplier (0.1 to 10.0).",
            PrefValue::Float(1.0),
        ));
    }
    if schema.get(PREF_ZOOM_ACCELERATION).is_none() {
        let _ = schema.register(SettingDef::new(
            PREF_ZOOM_ACCELERATION,
            "View",
            "Zoom acceleration",
            "Accelerate mouse wheel zoom on fast or multi-line scrolls.",
            PrefValue::Bool(false),
        ));
    }
    if schema.get(PREF_ZOOM_REVERSE_SCROLL).is_none() {
        let _ = schema.register(SettingDef::new(
            PREF_ZOOM_REVERSE_SCROLL,
            "View",
            "Reverse zoom scroll direction",
            "Reverse the mouse wheel direction for zooming in and out.",
            PrefValue::Bool(false),
        ));
    }
}

/// Convert a zoom percentage (e.g. `100.0` for 1:1) to nanometres per pixel, clamped to safe bounds.
pub fn level_to_nm_per_px(level_pct: f64) -> f64 {
    if !level_pct.is_finite() || level_pct <= 0.0 {
        return BASE_NM_PER_PX;
    }
    let clamped_pct = level_pct.clamp(MIN_ZOOM_LEVEL_PCT, MAX_ZOOM_LEVEL_PCT);
    (BASE_NM_PER_PX / (clamped_pct / 100.0)).clamp(MIN_NM_PER_PX, MAX_NM_PER_PX)
}

/// Current zoom level of `view` expressed as a percentage relative to 1:1 (`BASE_NM_PER_PX`).
pub fn zoom_percent(view: &ViewState) -> f64 {
    if !view.nm_per_px.is_finite() || view.nm_per_px <= 0.0 {
        return 100.0;
    }
    100.0 * BASE_NM_PER_PX / view.nm_per_px
}

/// Parse a user-supplied zoom level string such as `"200%"`, `"200"`, or `"1:1"`.
pub fn parse_zoom_level(text: &str) -> Result<f64, String> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Err("zoom level must not be empty".into());
    }
    if trimmed == "1:1" {
        return Ok(100.0);
    }
    let num_str = trimmed.strip_suffix('%').unwrap_or(trimmed).trim();
    let val: f64 = num_str.parse().map_err(|_| {
        format!("invalid zoom level '{text}' (expected percentage like 100% or 1:1)")
    })?;
    if !val.is_finite() || val <= 0.0 {
        return Err(format!("zoom level must be positive, got '{text}'"));
    }
    Ok(val.clamp(MIN_ZOOM_LEVEL_PCT, MAX_ZOOM_LEVEL_PCT))
}

/// Compute the zoom factor for a wheel `scroll_y` delta using `settings`.
pub fn wheel_zoom_factor(scroll_y: f64, settings: ZoomSettings) -> f64 {
    if !scroll_y.is_finite() || scroll_y == 0.0 {
        return 1.0;
    }
    let speed = if settings.speed.is_finite() {
        settings.speed.clamp(MIN_ZOOM_SPEED, MAX_ZOOM_SPEED)
    } else {
        1.0
    };
    let dir = if settings.reverse_scroll { -1.0 } else { 1.0 };
    let d = scroll_y * dir;
    let mag = d.abs();
    let accel_scale = if settings.acceleration {
        1.0 + (mag / 24.0).min(8.0) * 0.5
    } else {
        1.0
    };
    let exponent = (d.signum() * mag * speed * accel_scale * BASE_WHEEL_SENSITIVITY)
        .clamp(-MAX_WHEEL_EXPONENT, MAX_WHEEL_EXPONENT);
    exponent.exp()
}

/// Apply mouse wheel zoom about `anchor` using `settings`.
pub fn wheel_zoom(
    view: &ViewState,
    scroll_y: f64,
    anchor: ScreenPoint,
    viewport: ViewportSize,
    settings: ZoomSettings,
) -> ViewState {
    let factor = wheel_zoom_factor(scroll_y, settings);
    if (factor - 1.0).abs() <= f64::EPSILON {
        return view.clone();
    }
    view.zoom_by(factor, anchor, viewport)
}

/// Zoom `view` in by one step about `cursor` when over the canvas, else about `viewport` centre.
pub fn zoom_in(view: &ViewState, viewport: ViewportSize, cursor: Option<ScreenPoint>) -> ViewState {
    let anchor = cursor.unwrap_or_else(|| viewport.center());
    view.zoom_by(ZOOM_STEP_FACTOR, anchor, viewport)
}

/// Zoom `view` out by one step about `cursor` when over the canvas, else about `viewport` centre.
pub fn zoom_out(
    view: &ViewState,
    viewport: ViewportSize,
    cursor: Option<ScreenPoint>,
) -> ViewState {
    let anchor = cursor.unwrap_or_else(|| viewport.center());
    view.zoom_by(1.0 / ZOOM_STEP_FACTOR, anchor, viewport)
}

/// Zoom `view` to `level_pct`% about `cursor` when over the canvas, else about `viewport` centre.
pub fn zoom_to_level(
    view: &ViewState,
    level_pct: f64,
    viewport: ViewportSize,
    cursor: Option<ScreenPoint>,
) -> ViewState {
    let anchor = cursor.unwrap_or_else(|| viewport.center());
    view.zoom_to_scale(level_to_nm_per_px(level_pct), anchor, viewport)
}

/// Zoom `view` to the next higher preset in [`PRESET_ZOOM_LEVELS`] (clamped to the highest preset),
/// about `cursor` when over the canvas, else about `viewport` centre.
pub fn zoom_preset_next(
    view: &ViewState,
    viewport: ViewportSize,
    cursor: Option<ScreenPoint>,
) -> ViewState {
    let current = zoom_percent(view);
    let target = PRESET_ZOOM_LEVELS
        .iter()
        .copied()
        .find(|&lvl| lvl > current + PRESET_EPSILON_PCT)
        .unwrap_or_else(|| *PRESET_ZOOM_LEVELS.last().unwrap_or(&100.0));
    zoom_to_level(view, target, viewport, cursor)
}

/// Zoom `view` to the next lower preset in [`PRESET_ZOOM_LEVELS`] (clamped to the lowest preset),
/// about `cursor` when over the canvas, else about `viewport` centre.
pub fn zoom_preset_prev(
    view: &ViewState,
    viewport: ViewportSize,
    cursor: Option<ScreenPoint>,
) -> ViewState {
    let current = zoom_percent(view);
    let target = PRESET_ZOOM_LEVELS
        .iter()
        .rev()
        .copied()
        .find(|&lvl| lvl < current - PRESET_EPSILON_PCT)
        .unwrap_or_else(|| *PRESET_ZOOM_LEVELS.first().unwrap_or(&100.0));
    zoom_to_level(view, target, viewport, cursor)
}

fn preset_levels_list() -> String {
    PRESET_ZOOM_LEVELS
        .iter()
        .map(|lvl| format!("{lvl:.0}%"))
        .collect::<Vec<_>>()
        .join(", ")
}

/// Register `view.zoom_in`, `view.zoom_out`, `view.zoom`, `view.zoom_preset_next`,
/// `view.zoom_preset_prev`, and zoom preference settings.
pub fn register(r: &mut Registry) -> Result<(), String> {
    let _ = r.prefs().register_schema(register_zoom_prefs);
    let view_in = r.view();
    let view_out = r.view();
    let view_level = r.view();
    let view_preset_next = r.view();
    let view_preset_prev = r.view();

    let mut zoom_in_cmd = CommandSpec::new("view.zoom_in", "Zoom In");
    zoom_in_cmd.description =
        "Zoom in by one step about the cursor when over the canvas, or the viewport centre.".into();
    zoom_in_cmd.keywords = vec!["zoom".into(), "in".into(), "magnify".into(), "view".into()];
    zoom_in_cmd.menu = Some("View/Zoom In".into());
    zoom_in_cmd.toolbar = Some("view".into());
    zoom_in_cmd.bindings = vec!["+".into(), "=".into()];
    zoom_in_cmd.example = Some("view.zoom_in".into());
    zoom_in_cmd.read_only = true;
    r.register(
        zoom_in_cmd,
        Box::new(move |_: &mut Engine, _| {
            let next = view_in.update(zoom_in);
            Reply::text(format!("zoom {:.0}%", zoom_percent(&next)))
        }),
    )?;

    let mut zoom_out_cmd = CommandSpec::new("view.zoom_out", "Zoom Out");
    zoom_out_cmd.description =
        "Zoom out by one step about the cursor when over the canvas, or the viewport centre."
            .into();
    zoom_out_cmd.keywords = vec!["zoom".into(), "out".into(), "shrink".into(), "view".into()];
    zoom_out_cmd.menu = Some("View/Zoom Out".into());
    zoom_out_cmd.toolbar = Some("view".into());
    zoom_out_cmd.bindings = vec!["-".into()];
    zoom_out_cmd.example = Some("view.zoom_out".into());
    zoom_out_cmd.read_only = true;
    r.register(
        zoom_out_cmd,
        Box::new(move |_: &mut Engine, _| {
            let next = view_out.update(zoom_out);
            Reply::text(format!("zoom {:.0}%", zoom_percent(&next)))
        }),
    )?;

    let mut zoom_cmd = CommandSpec::new("view.zoom", "Zoom to Level");
    zoom_cmd.description =
        "Zoom to a preset or explicit percentage level (e.g. 100%, 200%, 1:1).".into();
    zoom_cmd.keywords = vec![
        "zoom".into(),
        "level".into(),
        "preset".into(),
        "scale".into(),
        "1:1".into(),
        "view".into(),
    ];
    zoom_cmd.menu = Some("View/Zoom Level".into());
    zoom_cmd.example = Some("view.zoom 200%".into());
    zoom_cmd.read_only = true;
    let mut level_param = ParamSpec::required("level", ParamType::Text);
    level_param.doc = format!(
        "Target zoom level as a percentage (presets: {}) or 1:1.",
        preset_levels_list()
    );
    zoom_cmd.params = vec![level_param];
    r.register(
        zoom_cmd,
        Box::new(move |_: &mut Engine, p| {
            let raw = p.str("level").unwrap_or_default();
            match parse_zoom_level(raw) {
                Ok(pct) => {
                    let next = view_level.update(|st, vp, cur| zoom_to_level(st, pct, vp, cur));
                    Reply::text(format!("zoom {:.0}%", zoom_percent(&next)))
                }
                Err(err) => Reply::error(format!("view.zoom: {err}")),
            }
        }),
    )?;

    let mut preset_next_cmd = CommandSpec::new("view.zoom_preset_next", "Zoom to Next Preset");
    preset_next_cmd.description =
        "Zoom in to the next preset magnification level about the cursor or viewport centre."
            .into();
    preset_next_cmd.keywords = vec!["zoom".into(), "preset".into(), "next".into(), "view".into()];
    preset_next_cmd.menu = Some("View/Zoom/Next Preset".into());
    preset_next_cmd.bindings = vec!["Ctrl+PageUp".into()];
    preset_next_cmd.example = Some("view.zoom_preset_next".into());
    preset_next_cmd.read_only = true;
    r.register(
        preset_next_cmd,
        Box::new(move |_: &mut Engine, _| {
            let next = view_preset_next.update(zoom_preset_next);
            Reply::text(format!("zoom {:.0}%", zoom_percent(&next)))
        }),
    )?;

    let mut preset_prev_cmd = CommandSpec::new("view.zoom_preset_prev", "Zoom to Previous Preset");
    preset_prev_cmd.description =
        "Zoom out to the previous preset magnification level about the cursor or viewport centre."
            .into();
    preset_prev_cmd.keywords = vec![
        "zoom".into(),
        "preset".into(),
        "previous".into(),
        "view".into(),
    ];
    preset_prev_cmd.menu = Some("View/Zoom/Previous Preset".into());
    preset_prev_cmd.bindings = vec!["Ctrl+PageDown".into()];
    preset_prev_cmd.example = Some("view.zoom_preset_prev".into());
    preset_prev_cmd.read_only = true;
    r.register(
        preset_prev_cmd,
        Box::new(move |_: &mut Engine, _| {
            let next = view_preset_prev.update(zoom_preset_prev);
            Reply::text(format!("zoom {:.0}%", zoom_percent(&next)))
        }),
    )?;

    Ok(())
}
