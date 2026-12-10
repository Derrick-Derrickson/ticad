//! Typed coordinate entry for active tools and `tl` (REQ_UI_066, ARCH_UI_007).
//!
//! Parses absolute (`X,Y`), relative (`+DX,+DY`) and polar (`R<ANGLE`, relative to the previous
//! point) coordinates with unit suffixes (`mm`, `mil`, `in`, `um`, `deg`) and arithmetic
//! expressions (`ticad_model::expr`), in the displayed coordinate convention (`CoordDisplay`).

use crate::origin::CoordDisplay;
use ticad_model::expr::{eval, eval_angle};
use ticad_model::numeric::{LengthUnit, Udeg, UDEG_PER_DEG};
use ticad_model::units::{Nm, Point};

const FULL_CIRCLE_UDEG: Udeg = 360 * UDEG_PER_DEG;

/// A parsed typed coordinate in the displayed coordinate convention.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TypedCoord {
    /// Absolute coordinate `(x, y)` in nanometres, relative to the active readout origin with the
    /// active Y-axis direction.
    Absolute { x: Nm, y: Nm },
    /// Relative Cartesian offset `(dx, dy)` in nanometres, in the displayed Y-axis direction.
    Relative { dx: Nm, dy: Nm },
    /// Relative polar offset `(r, angle_udeg)` converted to `(dx, dy)` in nanometres in the
    /// displayed Y-axis direction.
    Polar {
        r: Nm,
        angle_udeg: Udeg,
        dx: Nm,
        dy: Nm,
    },
}

impl TypedCoord {
    /// Resolve this typed coordinate into a board-space [`Point`] (nanometres, page origin,
    /// Y-down) using `display` and `previous_point` (required for relative and polar forms).
    pub fn resolve(
        self,
        display: &CoordDisplay,
        previous_point: Option<Point>,
    ) -> Result<Point, String> {
        match self {
            TypedCoord::Absolute { x, y } => Ok(display.model_coords(x, y)),
            TypedCoord::Relative { dx, dy } => {
                let prev = previous_point
                    .ok_or_else(|| "relative coordinate requires a previous point".to_string())?;
                let (mdx, mdy) = display.model_delta(dx, dy);
                Ok(Point::new(
                    prev.x.saturating_add(mdx),
                    prev.y.saturating_add(mdy),
                ))
            }
            TypedCoord::Polar { dx, dy, .. } => {
                let prev = previous_point
                    .ok_or_else(|| "polar coordinate requires a previous point".to_string())?;
                let (mdx, mdy) = display.model_delta(dx, dy);
                Ok(Point::new(
                    prev.x.saturating_add(mdx),
                    prev.y.saturating_add(mdy),
                ))
            }
        }
    }
}

fn eval_length_expr(raw: &str, default_unit: LengthUnit) -> Result<Nm, String> {
    let s = raw.trim();
    if s.is_empty() {
        return Err("empty length expression".to_string());
    }
    if s.starts_with(['*', '/']) {
        return Err(format!("invalid length expression '{s}'"));
    }
    eval(s, 0, default_unit).map_err(|e| format!("invalid length '{s}': {e}"))
}

fn eval_angle_expr(raw: &str) -> Result<Udeg, String> {
    let s = raw.trim();
    if s.is_empty() {
        return Err("empty angle expression".to_string());
    }
    if s.starts_with(['*', '/']) {
        return Err(format!("invalid angle expression '{s}'"));
    }
    let normalized = if s.contains('°') {
        std::borrow::Cow::Owned(s.replace('°', "deg"))
    } else {
        std::borrow::Cow::Borrowed(s)
    };
    eval_angle(&normalized, 0).map_err(|e| format!("invalid angle '{s}': {e}"))
}

fn polar_to_cartesian(r: Nm, angle_udeg: Udeg) -> (Nm, Nm) {
    match angle_udeg.rem_euclid(FULL_CIRCLE_UDEG) {
        0 => (r, 0),
        90_000_000 => (0, r),
        180_000_000 => (-r, 0),
        270_000_000 => (0, -r),
        _ => {
            let rad = (angle_udeg as f64 / UDEG_PER_DEG as f64).to_radians();
            let (s, c) = rad.sin_cos();
            ((r as f64 * c).round() as Nm, (r as f64 * s).round() as Nm)
        }
    }
}

/// Parse a typed coordinate string (`X,Y`, `+DX,+DY`, or `R<ANGLE`) with optional unit suffixes
/// and arithmetic expressions. Bare length numbers use `default_unit`.
pub fn parse_coord(raw: &str, default_unit: LengthUnit) -> Result<TypedCoord, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("empty coordinate; expected X,Y, +DX,+DY, or R<ANGLE".to_string());
    }

    if let Some((r_raw, angle_raw)) = trimmed.split_once('<') {
        if trimmed.contains(',') {
            return Err(format!(
                "invalid coordinate '{trimmed}': cannot mix ',' and '<'"
            ));
        }
        if angle_raw.contains('<') {
            return Err(format!(
                "invalid polar coordinate '{trimmed}': multiple '<'"
            ));
        }
        let r = eval_length_expr(r_raw, default_unit)?;
        let angle_udeg = eval_angle_expr(angle_raw)?;
        let (dx, dy) = polar_to_cartesian(r, angle_udeg);
        return Ok(TypedCoord::Polar {
            r,
            angle_udeg,
            dx,
            dy,
        });
    }

    if let Some((x_raw, y_raw)) = trimmed.split_once(',') {
        if y_raw.contains(',') {
            return Err(format!(
                "invalid coordinate '{trimmed}': expected two values"
            ));
        }
        let x_str = x_raw.trim();
        let y_str = y_raw.trim();
        let is_rel = x_str.starts_with('+') || y_str.starts_with('+');
        let x = eval_length_expr(x_str, default_unit)?;
        let y = eval_length_expr(y_str, default_unit)?;
        return Ok(if is_rel {
            TypedCoord::Relative { dx: x, dy: y }
        } else {
            TypedCoord::Absolute { x, y }
        });
    }

    Err(format!(
        "invalid coordinate '{trimmed}': expected X,Y, +DX,+DY, or R<ANGLE"
    ))
}
