//! Touchpad two-finger scroll pan and pinch-to-zoom handling
//! (T2.128, REQ_UI_030, REQ_UI_031, UIG-085, UIG-086, ARCH_UI_005).
//!
//! Two-finger scroll events (`MouseWheelSource::Trackpad` / `MouseWheelSource::Momentum`, or
//! `MouseWheelSource::Unknown` with `MouseWheelUnit::Point` on Linux/Wayland/X11 and Windows)
//! pan pixel-by-pixel when no modifier is held, while mouse wheels (`Wheel` / `Unknown` with
//! `Line`/`Page`) and modified scrolls keep their wheel-zoom and modifier-pan behaviour. Pinch
//! gestures (`egui::Event::Zoom`) zoom about the gesture centre.
//! No gesture of three or more fingers is used (UIG-086).

use crate::app::ShellState;
use ticad_edit::state::ViewState;
use ticad_edit::touchpad::TouchpadSettings;
use ticad_edit::view::{ScreenPoint, ViewportSize};

/// True when a `MouseWheel` event originates from a touchpad two-finger scroll (or its
/// momentum tail).
///
/// On macOS, `egui-winit` reports `Trackpad` / `Momentum`. On Linux and Windows, `egui-winit`
/// leaves `source` as `Unknown`, while winit reports finger scrolling as pixel deltas that egui
/// converts into `MouseWheelUnit::Point`.
pub const fn is_touchpad_source(
    source: egui::MouseWheelSource,
    unit: egui::MouseWheelUnit,
) -> bool {
    matches!(
        (source, unit),
        (
            egui::MouseWheelSource::Trackpad | egui::MouseWheelSource::Momentum,
            _
        ) | (
            egui::MouseWheelSource::Unknown,
            egui::MouseWheelUnit::Point
        )
    )
}

/// Read the active [`TouchpadSettings`] from `state`'s preferences handle.
pub fn touchpad_settings(state: &ShellState) -> TouchpadSettings {
    state
        .prefs_handle
        .as_ref()
        .map(TouchpadSettings::from_prefs)
        .unwrap_or_default()
}

/// Convert a touchpad `MouseWheel` delta into a pixel-by-pixel pan offset, or `None` if disabled
/// or zero.
pub fn touchpad_pan_delta(
    delta: egui::Vec2,
    unit_scale: f32,
    settings: TouchpadSettings,
) -> Option<ScreenPoint> {
    if !settings.pan_enabled || !unit_scale.is_finite() {
        return None;
    }
    let sign = if settings.reverse_pan { -1.0 } else { 1.0 };
    let scale = unit_scale as f64 * settings.pan_speed * sign;
    let dx = delta.x as f64 * scale;
    let dy = delta.y as f64 * scale;
    if !dx.is_finite() || !dy.is_finite() || (dx == 0.0 && dy == 0.0) {
        return None;
    }
    Some(ScreenPoint::new(dx, dy))
}

/// Apply a touchpad pinch-zoom `factor` about `anchor` in `viewport`.
pub fn apply_pinch_zoom(
    view: &ViewState,
    factor: f32,
    anchor: ScreenPoint,
    viewport: ViewportSize,
    settings: TouchpadSettings,
) -> Option<ViewState> {
    if !settings.pinch_zoom_enabled
        || !factor.is_finite()
        || factor <= 0.0
        || (factor - 1.0).abs() <= f32::EPSILON
    {
        return None;
    }
    let effective_factor = (factor as f64).powf(settings.pinch_speed);
    if !effective_factor.is_finite() || effective_factor <= 0.0 {
        return None;
    }
    Some(view.zoom_by(effective_factor, anchor, viewport))
}
