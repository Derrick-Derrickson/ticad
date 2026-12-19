//! Status bar field synchronization and Cartesian/polar relative coordinate formatting
//! (T2.117, REQ_UI_073, REQ_UI_074, ARCH_UI_013, UIG-015, UIG-034, UIG-124, UIG-126).

use ticad_edit::origin::{
    readout_origin, y_axis_direction, CoordDisplay, ReadoutOrigin, YAxisDirection,
};
use ticad_edit::prefs::{PrefValue, PrefsHandle, Schema, SettingDef};
use ticad_edit::snap::{SnapContext, SnapKind};
use ticad_edit::state::CursorState;
use ticad_edit::tool::Modifiers as ToolModifiers;
use ticad_edit::view::{ScreenPoint, ViewportSize};
use ticad_edit::view_zoom::zoom_percent;
use ticad_model::layerdefs::Origins;
use ticad_model::numeric::{LengthUnit, Udeg, UDEG_PER_DEG};
use ticad_model::units::{Nm, Point};

use crate::app::ShellState;
use crate::widgets::fields::{format_angle_readout, format_length_readout};

/// Preference key controlling whether the relative status readout is polar (`R`, `A:`) or
/// Cartesian (`dX`, `dY`, `D`).
pub const PREF_POLAR_COORDS: &str = "display.polar_coords";

/// Register status-bar readout preferences into `schema`.
pub fn register_status_prefs(schema: &mut Schema) {
    if schema.get(PREF_POLAR_COORDS).is_none() {
        let _ = schema.register(SettingDef::new(
            PREF_POLAR_COORDS,
            "Display",
            "Polar coordinate readout",
            "Show the relative cursor readout in the status bar as radius and angle instead of dx, dy, and distance.",
            PrefValue::Bool(false),
        ));
    }
}

/// Return whether polar relative coordinate readout is enabled in `prefs`.
pub fn polar_coords_enabled(prefs: &PrefsHandle) -> bool {
    prefs
        .get(PREF_POLAR_COORDS)
        .and_then(|v| v.as_bool())
        .unwrap_or(false)
}

/// Enable or disable polar relative coordinate readout in `prefs`.
pub fn set_polar_coords_enabled(prefs: &PrefsHandle, enabled: bool) -> Result<(), String> {
    prefs
        .set(PREF_POLAR_COORDS, PrefValue::Bool(enabled))
        .map(|_| ())
        .map_err(|e| e.to_string())
}

/// Convert a relative `(dx, dy)` vector in nanometres into polar `(radius_nm, angle_udeg)` with
/// `angle_udeg` normalized to `[0°, 360°)`.
pub fn polar_radius_and_angle(dx: Nm, dy: Nm) -> (Nm, Udeg) {
    let radius = ((dx as f64).hypot(dy as f64)).round() as Nm;
    if dx == 0 && dy == 0 {
        return (0, 0);
    }
    let deg = (dy as f64).atan2(dx as f64).to_degrees().rem_euclid(360.0);
    let mut udeg = (deg * UDEG_PER_DEG as f64).round() as i64;
    let full = 360 * UDEG_PER_DEG;
    if udeg >= full {
        udeg %= full;
    }
    (radius, udeg as Udeg)
}

/// Format the absolute cursor position cell for the status bar.
pub fn format_cursor_readout(cursor: Option<Point>, unit: LengthUnit) -> String {
    match cursor {
        Some(p) => crate::tr!(
            "status-cursor",
            context: "Cursor coordinates in the status bar",
            x = format_length_readout(p.x, unit),
            y = format_length_readout(p.y, unit)
        ),
        None => crate::tr!(
            "status-cursor-empty",
            context: "Cursor coordinates placeholder in the status bar when cursor is outside the canvas"
        ),
    }
}

/// Representative longest cursor readout used to reserve a stable fixed width (UIG-015).
pub fn longest_cursor_readout(unit: LengthUnit) -> String {
    format_cursor_readout(Some(Point::new(-99_999_900, -99_999_900)), unit)
}

/// Format the relative cursor position cell in either Cartesian (`dX`, `dY`, `D`) or polar (`R`,
/// `A:`) form.
pub fn format_relative_readout(delta: Option<Point>, unit: LengthUnit, polar: bool) -> String {
    let Some(d) = delta else {
        return String::new();
    };
    if polar {
        let (radius, angle_udeg) = polar_radius_and_angle(d.x, d.y);
        crate::tr!(
            "status-delta-polar",
            context: "Relative cursor polar radius and angle in the status bar",
            r = format_length_readout(radius, unit),
            angle = format_angle_readout(angle_udeg)
        )
    } else {
        let dist = ((d.x as f64).hypot(d.y as f64)).round() as Nm;
        crate::tr!(
            "status-delta",
            context: "Relative cursor delta and distance in the status bar",
            dx = format_length_readout(d.x, unit),
            dy = format_length_readout(d.y, unit),
            dist = format_length_readout(dist, unit)
        )
    }
}

/// Representative longest relative readout used to reserve a stable fixed width (UIG-015).
pub fn longest_relative_readout(unit: LengthUnit, polar: bool) -> String {
    format_relative_readout(Some(Point::new(-99_999_900, -99_999_900)), unit, polar)
}

/// Representative longest grid readout used to reserve a stable fixed width (UIG-015).
pub fn longest_grid_readout(unit: LengthUnit, hidden: bool) -> String {
    if hidden {
        crate::tr!(
            "status-grid-hidden",
            context: "Active snap grid spacing in the status bar when grid is hidden",
            grid = format_length_readout(25_400_000, unit)
        )
    } else {
        crate::tr!(
            "status-grid",
            context: "Active snap grid spacing in the status bar",
            grid = format_length_readout(25_400_000, unit)
        )
    }
}

/// Split a tool status hint on `" · "` separators outside `[...]` pseudo-locale brackets.
pub fn split_hint_parts(hint: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut start = 0usize;
    let mut depth = 0usize;
    let sep = " · ";
    let mut i = 0usize;
    while i < hint.len() {
        let ch = hint[i..].chars().next().unwrap();
        if ch == '[' {
            depth += 1;
        } else if ch == ']' {
            depth = depth.saturating_sub(1);
        } else if depth == 0 && hint[i..].starts_with(sep) {
            let part = hint[start..i].trim();
            if !part.is_empty() {
                parts.push(part);
            }
            i += sep.len();
            start = i;
            continue;
        }
        i += ch.len_utf8();
    }
    let tail = hint[start..].trim();
    if !tail.is_empty() {
        parts.push(tail);
    }
    parts
}

pub(crate) fn coord_display_for_state(state: &ShellState) -> CoordDisplay {
    let origins = state
        .snapshot
        .as_ref()
        .map_or_else(Origins::default, |s| s.board.origins);
    let (ro, y_dir) = state.prefs_handle().map_or(
        (ReadoutOrigin::default(), YAxisDirection::default()),
        |ph| (readout_origin(ph), y_axis_direction(ph)),
    );
    CoordDisplay {
        origins,
        relative_origin: state.editor.relative_origin().get(),
        readout_origin: ro,
        y_axis: y_dir,
    }
}

/// Update `status.cursor` and `status.delta` in the frame of a pointer or keyboard-cursor event.
pub fn sync_cursor_fields(state: &mut ShellState, snapped_point: Point) {
    let dc = coord_display_for_state(state).display_coords(snapped_point);
    state.status.cursor = Some(dc.point());
    state.status.delta = Some(dc.relative_point());
}

/// Pre-update `status.cursor` and `status.delta` from any pointer event in `ctx` before the
/// bottom status bar renders, so readouts update in the same frame as the pointer event.
pub fn sync_cursor_from_egui_input(
    state: &mut ShellState,
    ctx: &egui::Context,
    canvas_rect: Option<egui::Rect>,
) {
    let Some(layer_id) = state.canvas_layer_id else {
        return;
    };
    let aimed = state.input.latest_stamped_pointer_aimed();
    let Some(rect) = aimed.and_then(|a| a.canvas_rect).or(canvas_rect) else {
        return;
    };
    if rect.width() <= 0.0 || rect.height() <= 0.0 {
        return;
    }
    let (latest_pos, mods) = ctx.input(|i| {
        let mut found = None;
        for ev in &i.events {
            match ev {
                egui::Event::PointerMoved(pos) => found = Some(*pos),
                egui::Event::PointerButton { pos, .. } => found = Some(*pos),
                _ => {}
            }
        }
        (found, i.modifiers)
    });
    let Some(pos) = latest_pos else {
        return;
    };
    if !rect.contains(pos) || ctx.layer_id_at(pos) != Some(layer_id) {
        return;
    }
    let view = aimed.map_or_else(|| state.editor.view.clone(), |a| a.view.clone());
    let snapshot = aimed
        .and_then(|a| a.snapshot.clone())
        .or_else(|| state.snapshot.clone());
    let vp = ViewportSize::new(rect.width() as f64, rect.height() as f64);
    let sp = ScreenPoint::new((pos.x - rect.left()) as f64, (pos.y - rect.top()) as f64);
    let point = view.screen_to_board(sp, vp);
    let tool_mods = ToolModifiers {
        shift: mods.shift,
        ctrl: mods.ctrl || mods.command,
        alt: mods.alt,
    };
    let snapped = if let Some(snap) = snapshot.as_ref() {
        state
            .editor
            .update_cursor(point, &SnapContext::cursor(tool_mods), snap)
            .snapped
    } else {
        state.editor.set_cursor(CursorState {
            raw: point,
            snapped: point,
            snap_kind: SnapKind::None,
            snap_target: None,
        });
        point
    };
    sync_cursor_fields(state, snapped);
}

fn active_layer_name(state: &ShellState) -> Option<String> {
    let snap = state.snapshot.as_ref()?;
    let layer_id = state
        .appearance_handle
        .as_ref()
        .map(|a| a.active_layer())
        .unwrap_or(ticad_model::layer::LayerId::F_CU);
    let display = crate::panels::layers::layer_display_name(&snap.board, layer_id);
    Some(display)
}

/// Synchronize status bar fields (`cursor`, `delta`, `grid`, `zoom_pct`, `layer`, `polar_coords`,
/// `mode`, `tool_hint`, `rule_mode`) from `ShellState` without clobbering manual overrides when
/// no board/handle state changed.
pub fn sync_status_fields(state: &mut ShellState) -> bool {
    let mut changed = false;

    if let Some(ph) = state.prefs_handle() {
        let polar = polar_coords_enabled(ph);
        if state.status.polar_coords != polar {
            state.status.polar_coords = polar;
            changed = true;
        }
    }

    if state.snapshot.is_some() {
        let next_layer = active_layer_name(state);
        if state.status.layer != next_layer {
            state.status.layer = next_layer;
            changed = true;
        }
        let next_board_layers: Vec<String> = state
            .snapshot
            .as_ref()
            .map(|s| {
                s.board
                    .layers
                    .iter()
                    .map(crate::panels::layers::layer_def_display_name)
                    .collect()
            })
            .unwrap_or_default();
        if state.status.board_layers != next_board_layers {
            state.status.board_layers = next_board_layers;
            changed = true;
        }
        let next_grid = state
            .snapshot
            .as_ref()
            .and_then(|s| s.board.grids.active_grid().map(|g| g.spacing_x));
        if state.status.grid != next_grid {
            state.status.grid = next_grid;
            changed = true;
        }
    }

    let zoom = state
        .snapshot
        .as_ref()
        .map(|_| zoom_percent(&state.editor.view));
    if state.status.zoom_pct != zoom {
        state.status.zoom_pct = zoom;
        changed = true;
    }

    if let Some(cursor) = state.editor.cursor() {
        let dc = coord_display_for_state(state).display_coords(cursor.snapped);
        let pt = Some(dc.point());
        let rel = Some(dc.relative_point());
        if state.status.cursor != pt {
            state.status.cursor = pt;
            changed = true;
        }
        if state.status.delta != rel {
            state.status.delta = rel;
            changed = true;
        }
    }

    let next_mode = state
        .editor
        .active_tool()
        .map(|t| crate::i18n::tool_title(t.title()));
    if state.status.mode != next_mode {
        state.status.mode = next_mode;
        changed = true;
    }
    let next_hint = state
        .editor
        .status_hint()
        .map(|h| crate::i18n::tool_hint(&h));
    if state.status.tool_hint != next_hint {
        state.status.tool_hint = next_hint;
        changed = true;
    }
    let next_rule_mode = state.editor.rule_mode();
    if state.status.rule_mode != next_rule_mode {
        state.status.rule_mode = next_rule_mode;
        changed = true;
    }

    changed
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn polar_radius_and_angle_handles_axes_and_zero() {
        assert_eq!(polar_radius_and_angle(0, 0), (0, 0));
        assert_eq!(polar_radius_and_angle(1_000_000, 0), (1_000_000, 0));
        assert_eq!(
            polar_radius_and_angle(0, 1_000_000),
            (1_000_000, 90 * UDEG_PER_DEG)
        );
        assert_eq!(
            polar_radius_and_angle(-1_000_000, 0),
            (1_000_000, 180 * UDEG_PER_DEG)
        );
        assert_eq!(
            polar_radius_and_angle(0, -1_000_000),
            (1_000_000, 270 * UDEG_PER_DEG)
        );
    }

    #[test]
    fn format_relative_readout_switches_between_cartesian_and_polar() {
        let delta = Some(Point::new(3_000_000, 4_000_000));
        let cart = format_relative_readout(delta, LengthUnit::Mm, false);
        assert!(cart.contains("dX: 3.0000 mm"));
        assert!(cart.contains("dY: 4.0000 mm"));
        assert!(cart.contains("D: 5.0000 mm"));

        let polar = format_relative_readout(delta, LengthUnit::Mm, true);
        assert!(polar.contains("R: 5.0000 mm"));
        assert!(polar.contains("53.1°"));
        assert!(!polar.contains("dX:"));

        assert_eq!(format_relative_readout(None, LengthUnit::Mm, true), "");
    }

    #[test]
    fn split_hint_parts_handles_qps_brackets_and_separators() {
        assert_eq!(
            split_hint_parts("Click to add a corner · V via · Esc cancel"),
            vec!["Click to add a corner", "V via", "Esc cancel"]
        );
        assert_eq!(
            split_hint_parts("[Čłīčķ ŧø åđđ å čøřňēř · V vīå ···] · [Ēšč čåňčēł ·]"),
            vec!["[Čłīčķ ŧø åđđ å čøřňēř · V vīå ···]", "[Ēšč čåňčēł ·]"]
        );
        assert_eq!(split_hint_parts(""), Vec::<&str>::new());
        assert_eq!(split_hint_parts(" ·  · "), Vec::<&str>::new());
        assert_eq!(
            split_hint_parts("Single long hint without separator"),
            vec!["Single long hint without separator"]
        );
    }
}
