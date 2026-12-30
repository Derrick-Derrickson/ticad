//! Output coordinate origin and top-view coordinate conventions (REQ_OUT_025, REQ_UI_012,
//! ARCH_OUT_001).
//!
//! All fabrication generators read only an immutable [`crate::framework::Snapshot`] (which holds
//! `Arc<Board>` and no view or editor state) and always emit coordinates in the **top-view**
//! convention regardless of whether the editor canvas view is flipped.
//!
//! # Y-axis direction by output format
//!
//! - **Board model (`ticad_model::Point`)**: top-view, integer nanometres (`Nm`), X increases
//!   rightward, **Y increases downward**.
//! - **Gerber X2 (`gerber_layer`)**: top-view, millimetres (4.6), X increases rightward,
//!   **Y increases upward** (`-rel.y`).
//! - **Excellon (`excellon_with_origin`)**: top-view, millimetres, X increases rightward,
//!   **Y increases upward** (`-rel.y`).
//! - **KiCad Position CSV (`position_csv_with_origin`)**: top-view, millimetres, X increases
//!   rightward, **Y increases upward** (`-rel.y`).
//! - **Template Placement CSV (`outputs::render_output`)**: top-view, millimetres, X increases
//!   rightward; `{y}` has **Y increasing downward** (`+rel.y`), while `{y_up}` has **Y increasing
//!   upward** (`-rel.y`).

use crate::framework::Settings;
use ticad_model::layerdefs::Origins;
use ticad_model::units::Point;
use ticad_model::Board;

/// Coordinate origin selection for drill and placement outputs (REQ_OUT_025).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum OutputOrigin {
    /// Absolute page origin `(0, 0)` (`Origins::ABSOLUTE`).
    #[default]
    Absolute,
    /// Board's user-placed drill or placement origin (`origins.drill` / `origins.aux`).
    User,
    /// Board's auxiliary / placement origin (`board.origins.aux`).
    Aux,
    /// Board's dedicated drill origin (`board.origins.drill`).
    Drill,
}

impl OutputOrigin {
    /// Parse an `origin` setting value (`"absolute"`, `"user"`, `"aux"`, `"placement"`, `"drill"`).
    pub fn parse(s: &str) -> Result<Self, String> {
        match s.trim().to_ascii_lowercase().as_str() {
            "" | "absolute" => Ok(Self::Absolute),
            "user" => Ok(Self::User),
            "aux" | "auxiliary" | "placement" => Ok(Self::Aux),
            "drill" => Ok(Self::Drill),
            other => Err(format!(
                "setting `origin`: unknown origin '{other}' (expected absolute, user, aux, placement, or drill)"
            )),
        }
    }

    /// Read the `"origin"` setting from `settings`, defaulting to [`OutputOrigin::Absolute`].
    pub fn from_settings(settings: &Settings) -> Result<Self, String> {
        match settings.get_str("origin") {
            Some(s) => Self::parse(s),
            None => Ok(Self::Absolute),
        }
    }
}

/// Resolve the board origin point (in model coordinates, Y down) for a drill generator.
///
/// When [`OutputOrigin::User`] is selected, uses `board.origins.drill` if non-zero, otherwise
/// falls back to `board.origins.aux` (KiCad's Drill/Place File Origin).
pub fn resolve_drill_origin(board: &Board, origin: OutputOrigin) -> Point {
    match origin {
        OutputOrigin::Absolute => Origins::ABSOLUTE,
        OutputOrigin::Drill => board.origins.drill,
        OutputOrigin::Aux => board.origins.aux,
        OutputOrigin::User => {
            if board.origins.drill != Point::ZERO {
                board.origins.drill
            } else {
                board.origins.aux
            }
        }
    }
}

/// Resolve the board origin point (in model coordinates, Y down) for a placement generator.
///
/// When [`OutputOrigin::User`] is selected, uses `board.origins.aux` (the board's placement /
/// auxiliary origin).
pub fn resolve_placement_origin(board: &Board, origin: OutputOrigin) -> Point {
    match origin {
        OutputOrigin::Absolute => Origins::ABSOLUTE,
        OutputOrigin::Aux | OutputOrigin::User => board.origins.aux,
        OutputOrigin::Drill => board.origins.drill,
    }
}

/// Express model point `p` relative to `origin` in model coordinates (top-view, Y down).
#[inline]
pub fn relative_point(p: Point, origin: Point) -> Point {
    Point::new(p.x - origin.x, p.y - origin.y)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_origin_variants() {
        assert_eq!(OutputOrigin::parse("absolute").unwrap(), OutputOrigin::Absolute);
        assert_eq!(OutputOrigin::parse("").unwrap(), OutputOrigin::Absolute);
        assert_eq!(OutputOrigin::parse("user").unwrap(), OutputOrigin::User);
        assert_eq!(OutputOrigin::parse("aux").unwrap(), OutputOrigin::Aux);
        assert_eq!(OutputOrigin::parse("placement").unwrap(), OutputOrigin::Aux);
        assert_eq!(OutputOrigin::parse("drill").unwrap(), OutputOrigin::Drill);
        assert!(OutputOrigin::parse("grid").is_err());
    }

    #[test]
    fn relative_point_subtracts_origin() {
        let p = Point::mm(20.0, 30.0);
        let o = Point::mm(5.0, 10.0);
        assert_eq!(relative_point(p, o), Point::mm(15.0, 20.0));
        assert_eq!(relative_point(p, Origins::ABSOLUTE), p);
    }
}
