//! Automatic pan at the window edge during active tool operations (REQ_UI_034, ARCH_UI_005).
//!
//! While a tool reports an operation in progress (move, route, draw), moving the cursor within
//! a margin of the canvas edge pans the view at a frame-rate-independent, user-configured speed
//! scaled by how close the cursor is to the edge.

use crate::prefs::{PrefValue, PrefsHandle, Schema as PrefSchema, SettingDef};
use crate::state::EditorState;
use crate::view::{ScreenPoint, ViewState, ViewportSize};
use std::time::Duration;

/// Preference path: enable/disable automatic pan at the canvas edge.
pub const PREF_AUTOPAN_ENABLED: &str = "view.autopan_enabled";
/// Preference path: maximum auto-pan speed in pixels per second at the canvas edge.
pub const PREF_AUTOPAN_SPEED: &str = "view.autopan_speed";

/// Default maximum auto-pan speed in pixels per second.
pub const DEFAULT_AUTOPAN_SPEED_PX_PER_SEC: f64 = 500.0;
/// Minimum allowed auto-pan speed in pixels per second.
pub const MIN_AUTOPAN_SPEED_PX_PER_SEC: f64 = 0.0;
/// Maximum allowed auto-pan speed in pixels per second.
pub const MAX_AUTOPAN_SPEED_PX_PER_SEC: f64 = 5000.0;
/// Default edge margin in pixels within which auto-pan activates.
pub const DEFAULT_AUTOPAN_MARGIN_PX: f64 = 32.0;

/// Register the auto-pan preference settings (`view.autopan_enabled`, `view.autopan_speed`)
/// into a [`PrefSchema`].
pub fn register_autopan_prefs(schema: &mut PrefSchema) {
    if schema.get(PREF_AUTOPAN_ENABLED).is_none() {
        let _ = schema.register(SettingDef::new(
            PREF_AUTOPAN_ENABLED,
            "View",
            "Auto-pan at window edge",
            "Automatically pan the canvas when the cursor reaches the window edge during a move, route, or draw operation.",
            PrefValue::Bool(true),
        ));
    }
    if schema.get(PREF_AUTOPAN_SPEED).is_none() {
        let _ = schema.register(SettingDef::new(
            PREF_AUTOPAN_SPEED,
            "View",
            "Auto-pan speed",
            "Maximum auto-pan speed in pixels per second when the cursor is at the canvas edge.",
            PrefValue::Float(DEFAULT_AUTOPAN_SPEED_PX_PER_SEC),
        ));
    }
}

/// Resolved auto-pan configuration.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AutoPanConfig {
    pub enabled: bool,
    pub speed_px_per_sec: f64,
    pub margin_px: f64,
}

impl Default for AutoPanConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            speed_px_per_sec: DEFAULT_AUTOPAN_SPEED_PX_PER_SEC,
            margin_px: DEFAULT_AUTOPAN_MARGIN_PX,
        }
    }
}

impl AutoPanConfig {
    /// Read auto-pan configuration from preferences, falling back to defaults.
    pub fn from_prefs(prefs: &PrefsHandle) -> Self {
        let enabled = prefs
            .get(PREF_AUTOPAN_ENABLED)
            .and_then(|v| v.as_bool())
            .unwrap_or(true);
        let raw_speed = prefs
            .get(PREF_AUTOPAN_SPEED)
            .and_then(|v| v.as_float())
            .unwrap_or(DEFAULT_AUTOPAN_SPEED_PX_PER_SEC);
        let speed_px_per_sec = if raw_speed.is_finite() {
            raw_speed.clamp(MIN_AUTOPAN_SPEED_PX_PER_SEC, MAX_AUTOPAN_SPEED_PX_PER_SEC)
        } else {
            DEFAULT_AUTOPAN_SPEED_PX_PER_SEC
        };
        Self {
            enabled,
            speed_px_per_sec,
            margin_px: DEFAULT_AUTOPAN_MARGIN_PX,
        }
    }

    /// Return a copy with a custom edge margin in pixels.
    pub fn with_margin_px(mut self, margin_px: f64) -> Self {
        self.margin_px = margin_px;
        self
    }
}

/// Compute the screen-space pan delta (to pass to [`ViewState::pan_screen`]) for the given
/// cursor position, viewport, config, and frame duration `dt`.
///
/// Returns `None` if auto-pan is disabled, `dt` is zero, speed/margin/viewport are non-positive,
/// or the cursor is outside the edge margin.
pub fn autopan_delta_px(
    cursor: ScreenPoint,
    viewport: ViewportSize,
    config: AutoPanConfig,
    dt: Duration,
) -> Option<ScreenPoint> {
    if !config.enabled {
        return None;
    }
    let dt_secs = dt.as_secs_f64();
    if !dt_secs.is_finite() || dt_secs <= 0.0 {
        return None;
    }
    if !config.speed_px_per_sec.is_finite() || config.speed_px_per_sec <= 0.0 {
        return None;
    }
    if !config.margin_px.is_finite() || config.margin_px <= 0.0 {
        return None;
    }
    if !viewport.width.is_finite()
        || !viewport.height.is_finite()
        || viewport.width <= 0.0
        || viewport.height <= 0.0
    {
        return None;
    }
    if !cursor.x.is_finite() || !cursor.y.is_finite() {
        return None;
    }

    let factor_x = axis_edge_factor(cursor.x, viewport.width, config.margin_px);
    let factor_y = axis_edge_factor(cursor.y, viewport.height, config.margin_px);
    if factor_x == 0.0 && factor_y == 0.0 {
        return None;
    }

    let step = config.speed_px_per_sec * dt_secs;
    Some(ScreenPoint::new(factor_x * step, factor_y * step))
}

/// Compute the updated [`ViewState`] for one auto-pan tick, or `None` if no pan should occur.
pub fn autopan_step(
    view: &ViewState,
    cursor: ScreenPoint,
    viewport: ViewportSize,
    operation_in_progress: bool,
    config: AutoPanConfig,
    dt: Duration,
) -> Option<ViewState> {
    if !operation_in_progress {
        return None;
    }
    let delta_px = autopan_delta_px(cursor, viewport, config, dt)?;
    Some(view.pan_screen(delta_px))
}

/// Apply one auto-pan tick to `editor.view` if the active tool has an operation in progress,
/// using settings from `prefs`. Returns `true` if the view was panned.
pub fn autopan_editor(
    editor: &mut EditorState,
    cursor: ScreenPoint,
    viewport: ViewportSize,
    prefs: &PrefsHandle,
    dt: Duration,
) -> bool {
    let config = AutoPanConfig::from_prefs(prefs);
    if let Some(next_view) = autopan_step(
        &editor.view,
        cursor,
        viewport,
        editor.operation_in_progress(),
        config,
        dt,
    ) {
        editor.view = next_view;
        true
    } else {
        false
    }
}

/// Signed screen-space pan factor in `[-1.0, 1.0]` along one axis.
///
/// Positive moves the board toward +axis (panning the viewport toward the near/0 edge);
/// negative moves the board toward -axis (panning the viewport toward the far/`extent` edge).
fn axis_edge_factor(coord: f64, extent: f64, margin: f64) -> f64 {
    let eff_margin = margin.min(extent * 0.5);
    if eff_margin <= 0.0 {
        return 0.0;
    }
    let near = if coord < eff_margin {
        ((eff_margin - coord) / eff_margin).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let far = if coord > extent - eff_margin {
        ((coord - (extent - eff_margin)) / eff_margin).clamp(0.0, 1.0)
    } else {
        0.0
    };
    near - far
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn delta_is_none_outside_margin() {
        let vp = ViewportSize::new(800.0, 600.0);
        let cfg = AutoPanConfig::default();
        let dt = Duration::from_millis(16);
        assert!(autopan_delta_px(ScreenPoint::new(400.0, 300.0), vp, cfg, dt).is_none());
        assert!(autopan_delta_px(ScreenPoint::new(32.0, 32.0), vp, cfg, dt).is_none());
        assert!(autopan_delta_px(ScreenPoint::new(768.0, 568.0), vp, cfg, dt).is_none());
    }

    #[test]
    fn delta_scales_linearly_inside_margin() {
        let vp = ViewportSize::new(800.0, 600.0);
        let cfg = AutoPanConfig {
            enabled: true,
            speed_px_per_sec: 400.0,
            margin_px: 40.0,
        };
        let dt = Duration::from_millis(250); // 100 px max step
        let at_edge = autopan_delta_px(ScreenPoint::new(0.0, 300.0), vp, cfg, dt).unwrap();
        assert!((at_edge.x - 100.0).abs() < 1e-9);
        assert_eq!(at_edge.y, 0.0);

        let quarter = autopan_delta_px(ScreenPoint::new(30.0, 300.0), vp, cfg, dt).unwrap();
        assert!((quarter.x - 25.0).abs() < 1e-9);
        assert_eq!(quarter.y, 0.0);
    }

    #[test]
    fn invalid_inputs_return_none() {
        let vp = ViewportSize::new(800.0, 600.0);
        let cfg = AutoPanConfig::default();
        assert!(autopan_delta_px(ScreenPoint::ZERO, vp, cfg, Duration::ZERO).is_none());
        assert!(
            autopan_delta_px(
                ScreenPoint::new(f64::NAN, 10.0),
                vp,
                cfg,
                Duration::from_millis(16)
            )
            .is_none()
        );
        assert!(
            autopan_delta_px(
                ScreenPoint::ZERO,
                ViewportSize::new(0.0, 600.0),
                cfg,
                Duration::from_millis(16)
            )
            .is_none()
        );
    }
}
