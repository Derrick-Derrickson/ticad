//! Angle constraint modes (free, 90°, 45°) for placement and graphics (REQ_UI_064,
//! REQ_UI_065, REQ_BRD_084, ARCH_UI_007).
//!
//! # Grid preservation rule
//!
//! When [`constrain_point`] is given an active Cartesian [`Grid`], the returned point always
//! satisfies the exact angle constraint from `prev` **and** stays on the grid wherever
//! geometrically possible:
//! - **90° (horizontal/vertical):** the constrained axis is fixed to `prev` (`y = prev.y` or
//!   `x = prev.x`), and the free coordinate is snapped to the grid via [`Grid::nearest`]. When
//!   `prev` is on the grid, the resulting point lies on both the 90° ray and the grid.
//! - **45° diagonal:** the orthogonal projection `m = (|dx| + |dy|) / 2` along the 45° ray is
//!   rounded to the nearest common grid step `lcm(spacing_x, spacing_y)` when `prev` is on the
//!   grid (and `lcm <= 16 * max(spacing_x, spacing_y)`), landing on both the exact 45° ray and a
//!   grid intersection. When `lcm` is too large or `prev` is off-grid, the X coordinate is
//!   snapped to the X grid while keeping `|dx'| == |dy'|` from `prev` so the 45° angle remains
//!   exact.

use crate::grid::{Grid, GridKind};
use crate::params::{ParamSpec, ParamType};
use crate::prefs::{PrefValue, PrefsHandle, Schema as PrefSchema, SettingDef};
use crate::registry::{CommandSpec, Registry};
use ticad_engine::command::Value;
use ticad_engine::Reply;
use ticad_model::units::Point;

/// Preference key for the placement angle constraint mode.
pub const PREF_ANGLE_MODE_PLACEMENT: &str = "editor.angle_mode_placement";

/// Preference key for the graphics angle constraint mode.
pub const PREF_ANGLE_MODE_GRAPHICS: &str = "editor.angle_mode_graphics";

/// Angle constraint mode applied to the segment from a tool's previous point to the cursor.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum AngleConstraint {
    /// Unconstrained angle.
    #[default]
    Free,
    /// Constrained to horizontal or vertical (multiples of 90°).
    Ortho90,
    /// Constrained to horizontal, vertical, or 45° diagonals (multiples of 45°).
    Diag45,
}

impl AngleConstraint {
    /// Parse an angle constraint mode name (`"free"`, `"90"`, `"45"`, and common aliases).
    pub fn parse(s: &str) -> Result<Self, String> {
        match s.trim().to_ascii_lowercase().as_str() {
            "free" | "any" => Ok(Self::Free),
            "90" | "90deg" | "ortho" | "orthogonal" => Ok(Self::Ortho90),
            "45" | "45deg" | "diag" | "diagonal" => Ok(Self::Diag45),
            other => Err(format!(
                "unknown angle constraint '{other}' (expected free, 90, or 45)"
            )),
        }
    }

    /// Canonical string identifier for this mode.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Free => "free",
            Self::Ortho90 => "90",
            Self::Diag45 => "45",
        }
    }

    /// Return the next mode in the cycle: `Free -> Ortho90 -> Diag45 -> Free`.
    pub fn next(self) -> Self {
        match self {
            Self::Free => Self::Ortho90,
            Self::Ortho90 => Self::Diag45,
            Self::Diag45 => Self::Free,
        }
    }
}

/// Which editing context an angle constraint applies to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AngleContext {
    /// Footprint and component placement.
    Placement,
    /// Graphic items, lines, tracks, and annotations.
    Graphics,
}

impl AngleContext {
    fn pref_key(self) -> &'static str {
        match self {
            Self::Placement => PREF_ANGLE_MODE_PLACEMENT,
            Self::Graphics => PREF_ANGLE_MODE_GRAPHICS,
        }
    }
}

/// Register the placement and graphics angle constraint preferences into `schema`.
pub fn register_angle_prefs(schema: &mut PrefSchema) {
    if schema.get(PREF_ANGLE_MODE_PLACEMENT).is_none() {
        let _ = schema.register(SettingDef::new(
            PREF_ANGLE_MODE_PLACEMENT,
            "Editor",
            "Placement angle constraint",
            "Angle constraint mode for placement (free, 90, or 45).",
            PrefValue::String(AngleConstraint::default().as_str().into()),
        ));
    }
    if schema.get(PREF_ANGLE_MODE_GRAPHICS).is_none() {
        let _ = schema.register(SettingDef::new(
            PREF_ANGLE_MODE_GRAPHICS,
            "Editor",
            "Graphics angle constraint",
            "Angle constraint mode for graphics (free, 90, or 45).",
            PrefValue::String(AngleConstraint::default().as_str().into()),
        ));
    }
}

/// Return the configured [`AngleConstraint`] for `context`, defaulting to [`AngleConstraint::Free`].
pub fn angle_mode(prefs: &PrefsHandle, context: AngleContext) -> AngleConstraint {
    prefs
        .get(context.pref_key())
        .and_then(|v| v.as_str().and_then(|s| AngleConstraint::parse(s).ok()))
        .unwrap_or_default()
}

/// Set the [`AngleConstraint`] for `context` in user preferences.
pub fn set_angle_mode(
    prefs: &PrefsHandle,
    context: AngleContext,
    mode: AngleConstraint,
) -> Result<(), String> {
    prefs
        .set(context.pref_key(), PrefValue::String(mode.as_str().into()))
        .map(|_| ())
        .map_err(|e| e.to_string())
}

/// Cycle the [`AngleConstraint`] for `context` (`Free -> 90 -> 45 -> Free`) and return the new mode.
pub fn cycle_angle_mode(
    prefs: &PrefsHandle,
    context: AngleContext,
) -> Result<AngleConstraint, String> {
    let next = angle_mode(prefs, context).next();
    set_angle_mode(prefs, context, next)?;
    Ok(next)
}

/// Constrain `cursor` relative to an optional `prev` point.
///
/// Returns `cursor` unchanged when `prev` is `None`.
pub fn constrain_segment(
    prev: Option<Point>,
    cursor: Point,
    mode: AngleConstraint,
    grid: Option<&Grid>,
) -> Point {
    match prev {
        Some(p) => constrain_point(p, cursor, mode, grid),
        None => cursor,
    }
}

/// Constrain `cursor` relative to `prev` according to `mode`, keeping the point on `grid`
/// where geometrically possible (see module documentation for the grid-preservation rule).
pub fn constrain_point(
    prev: Point,
    cursor: Point,
    mode: AngleConstraint,
    grid: Option<&Grid>,
) -> Point {
    match mode {
        AngleConstraint::Free => cursor,
        AngleConstraint::Ortho90 => constrain_ortho(prev, cursor, grid),
        AngleConstraint::Diag45 => constrain_diag45(prev, cursor, grid),
    }
}

fn snap_axis(val: i64, grid: Option<&Grid>, is_x: bool) -> i64 {
    let Some(g) = grid else { return val };
    if g.kind != GridKind::Cartesian {
        return val;
    }
    let snapped = g.nearest(Point::new(val, val));
    if is_x { snapped.x } else { snapped.y }
}

fn constrain_ortho(prev: Point, cursor: Point, grid: Option<&Grid>) -> Point {
    let dx = (cursor.x as i128 - prev.x as i128).abs();
    let dy = (cursor.y as i128 - prev.y as i128).abs();
    if dx >= dy {
        Point::new(snap_axis(cursor.x, grid, true), prev.y)
    } else {
        Point::new(prev.x, snap_axis(cursor.y, grid, false))
    }
}

fn constrain_diag45(prev: Point, cursor: Point, grid: Option<&Grid>) -> Point {
    let dx = cursor.x as i128 - prev.x as i128;
    let dy = cursor.y as i128 - prev.y as i128;
    if dx == 0 && dy == 0 {
        return prev;
    }

    let ax = dx.unsigned_abs();
    let ay = dy.unsigned_abs();
    // Boundary at 22.5°: tan(22.5°) = sqrt(2) - 1 ≈ 0.414213562.
    const TAN_22_5_NUM: u128 = 414_213_562;
    const TAN_22_5_DEN: u128 = 1_000_000_000;

    if ay.saturating_mul(TAN_22_5_DEN) <= ax.saturating_mul(TAN_22_5_NUM) {
        return Point::new(snap_axis(cursor.x, grid, true), prev.y);
    }
    if ax.saturating_mul(TAN_22_5_DEN) <= ay.saturating_mul(TAN_22_5_NUM) {
        return Point::new(prev.x, snap_axis(cursor.y, grid, false));
    }

    let sx: i128 = if dx >= 0 { 1 } else { -1 };
    let sy: i128 = if dy >= 0 { 1 } else { -1 };
    let mut m = (ax + ay).div_ceil(2) as i128;

    if let Some(g) = grid.filter(|g| g.kind == GridKind::Cartesian) {
        if g.nearest(prev) == prev {
            let sx_step = g.spacing_x as i128;
            let sy_step = g.spacing_y as i128;
            let lcm = lcm_i128(sx_step, sy_step);
            let step = if lcm <= 16 * sx_step.max(sy_step) {
                lcm
            } else {
                sx_step
            };
            m = ((m + step / 2) / step) * step;
        } else {
            let raw_x = (prev.x as i128 + sx * m).clamp(i64::MIN as i128, i64::MAX as i128) as i64;
            let snapped_x = snap_axis(raw_x, Some(g), true);
            m = (snapped_x as i128 - prev.x as i128).abs();
        }
    }

    let out_x = (prev.x as i128 + sx * m).clamp(i64::MIN as i128, i64::MAX as i128) as i64;
    let out_y = (prev.y as i128 + sy * m).clamp(i64::MIN as i128, i64::MAX as i128) as i64;
    Point::new(out_x, out_y)
}

fn gcd_i128(mut a: i128, mut b: i128) -> i128 {
    a = a.abs();
    b = b.abs();
    while b != 0 {
        let r = a % b;
        a = b;
        b = r;
    }
    a.max(1)
}

fn lcm_i128(a: i128, b: i128) -> i128 {
    (a / gcd_i128(a, b)).saturating_mul(b)
}

fn parse_contexts(ctx_str: &str) -> Result<&'static [AngleContext], String> {
    match ctx_str.trim().to_ascii_lowercase().as_str() {
        "both" | "" => Ok(&[AngleContext::Placement, AngleContext::Graphics]),
        "placement" => Ok(&[AngleContext::Placement]),
        "graphics" => Ok(&[AngleContext::Graphics]),
        other => Err(format!(
            "context must be placement, graphics, or both, got '{other}'"
        )),
    }
}

/// Register `snap.angle`, `snap.angle_cycle`, and the angle constraint preferences.
pub fn register(r: &mut Registry) -> Result<(), String> {
    let prefs = r.prefs();
    let _ = prefs.register_schema(register_angle_prefs);

    let prefs_set = prefs.clone();
    let mut set_cmd = CommandSpec::new("snap.angle", "Set angle constraint");
    set_cmd.description =
        "Set the angle constraint mode (free, 90, or 45) for placement and/or graphics.".into();
    set_cmd.keywords = vec![
        "snap".into(),
        "angle".into(),
        "constraint".into(),
        "ortho".into(),
        "45".into(),
        "90".into(),
    ];
    set_cmd.menu = Some("Edit/Angle Constraint".into());
    set_cmd.example = Some("snap.angle 45".into());
    set_cmd.read_only = true;
    set_cmd.params = vec![
        ParamSpec::required("mode", ParamType::Text)
            .doc("Angle constraint mode: \"free\", \"90\", or \"45\"."),
        ParamSpec::optional("context", ParamType::Text, Value::Text("both".into())).doc(
            "Which context to set: \"placement\", \"graphics\", or \"both\" (default \"both\").",
        ),
    ];

    r.register(
        set_cmd,
        Box::new(move |_, p| {
            let Some(mode_str) = p.str("mode") else {
                return Reply::error("snap.angle: missing required parameter 'mode'");
            };
            let mode = match AngleConstraint::parse(mode_str) {
                Ok(m) => m,
                Err(e) => return Reply::error(format!("snap.angle: {e}")),
            };
            let ctx_str = p.str("context").unwrap_or("both");
            let contexts = match parse_contexts(ctx_str) {
                Ok(c) => c,
                Err(e) => return Reply::error(format!("snap.angle: {e}")),
            };
            for &ctx in contexts {
                if let Err(e) = set_angle_mode(&prefs_set, ctx, mode) {
                    return Reply::error(format!("snap.angle: {e}"));
                }
            }
            match ctx_str.trim().to_ascii_lowercase().as_str() {
                "placement" => Reply::text(format!("placement angle constraint {}", mode.as_str())),
                "graphics" => Reply::text(format!("graphics angle constraint {}", mode.as_str())),
                _ => Reply::text(format!("angle constraint {}", mode.as_str())),
            }
        }),
    )?;

    let prefs_cycle = prefs;
    let mut cycle_cmd = CommandSpec::new("snap.angle_cycle", "Cycle angle constraint");
    cycle_cmd.description =
        "Cycle the angle constraint mode (free, 90, 45) for placement and/or graphics.".into();
    cycle_cmd.keywords = vec![
        "snap".into(),
        "angle".into(),
        "cycle".into(),
        "constraint".into(),
        "hotkey".into(),
    ];
    cycle_cmd.menu = Some("Edit/Cycle Angle Constraint".into());
    cycle_cmd.example = Some("snap.angle_cycle".into());
    cycle_cmd.bindings = vec!["Shift+Space".into()];
    cycle_cmd.read_only = true;
    cycle_cmd.params = vec![
        ParamSpec::optional("context", ParamType::Text, Value::Text("both".into())).doc(
            "Which context to cycle: \"placement\", \"graphics\", or \"both\" (default \"both\").",
        ),
    ];

    r.register(
        cycle_cmd,
        Box::new(move |_, p| {
            let ctx_str = p.str("context").unwrap_or("both");
            let contexts = match parse_contexts(ctx_str) {
                Ok(c) => c,
                Err(e) => return Reply::error(format!("snap.angle_cycle: {e}")),
            };
            if contexts.len() == 2 {
                let next = angle_mode(&prefs_cycle, AngleContext::Placement).next();
                for &ctx in contexts {
                    if let Err(e) = set_angle_mode(&prefs_cycle, ctx, next) {
                        return Reply::error(format!("snap.angle_cycle: {e}"));
                    }
                }
                Reply::text(format!("angle constraint {}", next.as_str()))
            } else {
                let ctx = contexts[0];
                match cycle_angle_mode(&prefs_cycle, ctx) {
                    Ok(next) => {
                        let label = match ctx {
                            AngleContext::Placement => "placement",
                            AngleContext::Graphics => "graphics",
                        };
                        Reply::text(format!("{label} angle constraint {}", next.as_str()))
                    }
                    Err(e) => Reply::error(format!("snap.angle_cycle: {e}")),
                }
            }
        }),
    )?;

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn constrain_segment_handles_none_prev() {
        let cursor = Point::new(123_456, 654_321);
        assert_eq!(
            constrain_segment(None, cursor, AngleConstraint::Ortho90, None),
            cursor
        );
    }

    #[test]
    fn angle_constraint_roundtrip_and_cycle() {
        assert_eq!(AngleConstraint::parse("free").unwrap(), AngleConstraint::Free);
        assert_eq!(AngleConstraint::parse("90").unwrap(), AngleConstraint::Ortho90);
        assert_eq!(AngleConstraint::parse("45").unwrap(), AngleConstraint::Diag45);
        assert_eq!(AngleConstraint::Free.next(), AngleConstraint::Ortho90);
        assert_eq!(AngleConstraint::Ortho90.next(), AngleConstraint::Diag45);
        assert_eq!(AngleConstraint::Diag45.next(), AngleConstraint::Free);
    }
}
