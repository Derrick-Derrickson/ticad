//! Regional and rotated local grids with priority (REQ_BRD_070, REQ_UI_049, REQ_UI_050,
//! ARCH_UI_007).
//!
//! # Coordinate & Rounding Rules
//!
//! A [`LocalCartesianGrid`] has an integer-nanometre `origin`, positive `spacing_x` and
//! `spacing_y` in nanometres (`Nm`), and a `rotation_udeg` in millionths of a degree (`Udeg`),
//! normalized to `[0°, 360°)` and measured from `+X` toward `+Y` (matching [`PolarGrid`]).
//!
//! - **Cardinal rotations (`0°`, `90°`, `180°`, `270°`):** Computed with exact `i128` integer
//!   arithmetic with zero floating-point drift; exact half-spacing ties round away from `origin`.
//! - **General rotations:** The offset `(px - origin.x, py - origin.y)` is projected onto the
//!   rotated local axes `(u_x, u_y)` using IEEE-754 `sin_cos`, rounded deterministically to the
//!   nearest integer grid indices `(ix, iy)` via `f64::round` (half-way away from zero), and
//!   mapped back to board nanometres via `round(dx_board)` and `round(dy_board)`.
//!
//! # Priority & Bounded Lookup
//!
//! [`RegionalGridList`] holds at most [`MAX_REGIONAL_GRIDS`] regions, kept stably sorted by
//! descending `priority` (higher numeric value wins, e.g. `10` beats `1`; equal priorities break
//! in insertion order). Lookup scans at most `MAX_REGIONAL_GRIDS` entries and returns the first
//! region containing the point, or falls back to the board grid when outside every region.

use crate::grid::GridList;
use crate::grid_polar::{FULL_CIRCLE_UDEG, PolarGrid};
use crate::grid_types::{SnapContext, snap_point};
use ticad_model::numeric::{UDEG_PER_DEG, Udeg};
use ticad_model::units::{Nm, Point, Rect};

/// Maximum number of regional grids so region lookup is strictly bounded.
pub const MAX_REGIONAL_GRIDS: usize = 256;

/// A local Cartesian grid with its own origin, X/Y spacing (`Nm`), and rotation (`Udeg`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LocalCartesianGrid {
    pub origin: Point,
    pub spacing_x: Nm,
    pub spacing_y: Nm,
    pub rotation_udeg: Udeg,
}

impl LocalCartesianGrid {
    /// Construct a local Cartesian grid with positive X/Y spacings (`Nm`) and rotation (`Udeg`).
    pub fn new(
        origin: Point,
        spacing_x: Nm,
        spacing_y: Nm,
        rotation_udeg: Udeg,
    ) -> Result<Self, String> {
        if spacing_x <= 0 || spacing_y <= 0 {
            return Err("local grid spacing must be positive".into());
        }
        Ok(Self {
            origin,
            spacing_x,
            spacing_y,
            rotation_udeg: rotation_udeg.rem_euclid(FULL_CIRCLE_UDEG),
        })
    }

    /// Construct a local Cartesian grid with `rotation_deg` given in degrees.
    pub fn from_degrees(
        origin: Point,
        spacing_x: Nm,
        spacing_y: Nm,
        rotation_deg: f64,
    ) -> Result<Self, String> {
        if !rotation_deg.is_finite() {
            return Err("local grid rotation must be finite".into());
        }
        let udeg = (rotation_deg * UDEG_PER_DEG as f64).round() as Udeg;
        Self::new(origin, spacing_x, spacing_y, udeg)
    }

    /// Rotation in degrees in `[0.0, 360.0)`.
    pub fn rotation_deg(&self) -> f64 {
        self.rotation_udeg as f64 / UDEG_PER_DEG as f64
    }

    /// Board coordinates of local grid index `(ix, iy)`, rounded deterministically to `Nm`.
    pub fn grid_point(&self, ix: i64, iy: i64) -> Point {
        let lx = (ix as i128).saturating_mul(self.spacing_x as i128);
        let ly = (iy as i128).saturating_mul(self.spacing_y as i128);
        let (dx, dy) = match self.rotation_udeg {
            0 => (lx, ly),
            x if x == 90 * UDEG_PER_DEG => (-ly, lx),
            x if x == 180 * UDEG_PER_DEG => (-lx, -ly),
            x if x == 270 * UDEG_PER_DEG => (ly, -lx),
            a => {
                let rad = (a as f64 / UDEG_PER_DEG as f64).to_radians();
                let (s, c) = rad.sin_cos();
                let lx_f = lx as f64;
                let ly_f = ly as f64;
                let gx = (lx_f * c - ly_f * s).round() as i128;
                let gy = (lx_f * s + ly_f * c).round() as i128;
                (gx, gy)
            }
        };
        Point::new(
            (self.origin.x as i128).saturating_add(dx) as Nm,
            (self.origin.y as i128).saturating_add(dy) as Nm,
        )
    }

    /// Snap `point` to the nearest point on this local Cartesian grid.
    pub fn nearest(&self, point: Point) -> Point {
        let dx = point.x as i128 - self.origin.x as i128;
        let dy = point.y as i128 - self.origin.y as i128;
        let (ix, iy) = match self.rotation_udeg {
            0 => (
                nearest_index_i128(dx, self.spacing_x),
                nearest_index_i128(dy, self.spacing_y),
            ),
            x if x == 90 * UDEG_PER_DEG => (
                nearest_index_i128(dy, self.spacing_x),
                nearest_index_i128(-dx, self.spacing_y),
            ),
            x if x == 180 * UDEG_PER_DEG => (
                nearest_index_i128(-dx, self.spacing_x),
                nearest_index_i128(-dy, self.spacing_y),
            ),
            x if x == 270 * UDEG_PER_DEG => (
                nearest_index_i128(-dy, self.spacing_x),
                nearest_index_i128(dx, self.spacing_y),
            ),
            a => {
                let rad = (a as f64 / UDEG_PER_DEG as f64).to_radians();
                let (s, c) = rad.sin_cos();
                let dx_f = dx as f64;
                let dy_f = dy as f64;
                let lx = dx_f * c + dy_f * s;
                let ly = -dx_f * s + dy_f * c;
                (
                    (lx / self.spacing_x as f64).round() as i64,
                    (ly / self.spacing_y as f64).round() as i64,
                )
            }
        };
        self.grid_point(ix, iy)
    }
}

fn nearest_index_i128(offset: i128, spacing: Nm) -> i64 {
    let s = spacing as i128;
    let half = s / 2;
    let k = if offset >= 0 {
        (offset + half) / s
    } else {
        (offset - half) / s
    };
    k as i64
}

/// Geometry of a regional grid.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RegionalGridKind {
    Cartesian(LocalCartesianGrid),
    Polar(PolarGrid),
}

impl RegionalGridKind {
    /// Snap `point` to this grid's geometry.
    pub fn nearest(&self, point: Point) -> Point {
        match self {
            RegionalGridKind::Cartesian(g) => g.nearest(point),
            RegionalGridKind::Polar(g) => g.nearest(point),
        }
    }
}

/// A named grid confined to a rectangular `region` with a `priority` (higher wins).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RegionalGrid {
    pub name: String,
    pub region: Rect,
    pub priority: u32,
    pub kind: RegionalGridKind,
}

impl RegionalGrid {
    fn validate(name: String, region: Rect) -> Result<String, String> {
        let trimmed = name.trim();
        if trimmed.is_empty() {
            return Err("regional grid name must not be empty".into());
        }
        if region.is_empty() {
            return Err(format!("regional grid '{trimmed}' region must not be empty"));
        }
        Ok(trimmed.to_string())
    }

    /// Create a regional local Cartesian grid.
    pub fn new_cartesian(
        name: impl Into<String>,
        region: Rect,
        priority: u32,
        grid: LocalCartesianGrid,
    ) -> Result<Self, String> {
        let name = Self::validate(name.into(), region)?;
        Ok(Self {
            name,
            region,
            priority,
            kind: RegionalGridKind::Cartesian(grid),
        })
    }

    /// Create a regional polar grid.
    pub fn new_polar(
        name: impl Into<String>,
        region: Rect,
        priority: u32,
        grid: PolarGrid,
    ) -> Result<Self, String> {
        let name = Self::validate(name.into(), region)?;
        Ok(Self {
            name,
            region,
            priority,
            kind: RegionalGridKind::Polar(grid),
        })
    }

    /// Returns `true` when `point` lies inside this grid's region (inclusive of boundary).
    pub fn contains(&self, point: Point) -> bool {
        self.region.contains(point)
    }

    /// Snap `point` when it lies inside `self.region`, or return `None` when outside.
    pub fn nearest_in_region(&self, point: Point) -> Option<Point> {
        self.contains(point).then(|| self.kind.nearest(point))
    }
}

/// Bounded collection of regional grids ordered by descending `priority`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RegionalGridList {
    regions: Vec<RegionalGrid>,
}

impl RegionalGridList {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn len(&self) -> usize {
        self.regions.len()
    }

    pub fn is_empty(&self) -> bool {
        self.regions.is_empty()
    }

    pub fn iter(&self) -> impl Iterator<Item = &RegionalGrid> {
        self.regions.iter()
    }

    /// Add a regional grid, maintaining descending priority order and enforcing [`MAX_REGIONAL_GRIDS`].
    pub fn add(&mut self, grid: RegionalGrid) -> Result<(), String> {
        if self.regions.len() >= MAX_REGIONAL_GRIDS {
            return Err(format!(
                "regional grid limit ({MAX_REGIONAL_GRIDS}) reached"
            ));
        }
        if self.regions.iter().any(|r| r.name == grid.name) {
            return Err(format!("regional grid '{}' already exists", grid.name));
        }
        self.regions.push(grid);
        self.regions.sort_by_key(|a| std::cmp::Reverse(a.priority));
        Ok(())
    }

    /// Remove a regional grid by `name`.
    pub fn remove(&mut self, name: &str) -> Result<RegionalGrid, String> {
        let idx = self
            .regions
            .iter()
            .position(|r| r.name == name)
            .ok_or_else(|| format!("unknown regional grid '{name}'"))?;
        Ok(self.regions.remove(idx))
    }

    /// Look up a regional grid by `name`.
    pub fn get(&self, name: &str) -> Option<&RegionalGrid> {
        self.regions.iter().find(|r| r.name == name)
    }

    /// Return the highest-priority regional grid containing `point`, using a bounded scan.
    pub fn grid_at(&self, point: Point) -> Option<&RegionalGrid> {
        self.regions
            .iter()
            .take(MAX_REGIONAL_GRIDS)
            .find(|r| r.contains(point))
    }

    /// Snap `point` using the highest-priority regional grid containing `point`, or fall back to
    /// the board grid (`board_grids` + `context`) when `point` is outside every region.
    pub fn snap(&self, board_grids: &GridList, point: Point, context: SnapContext) -> Point {
        match self.grid_at(point) {
            Some(rg) => rg.kind.nearest(point),
            None => snap_point(board_grids, point, context),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cardinal_rotations_are_exact() {
        let origin = Point::mm(5.0, -2.0);
        for deg in [0.0, 90.0, 180.0, 270.0, 360.0, -90.0] {
            let g = LocalCartesianGrid::from_degrees(origin, 1_000_000, 500_000, deg).unwrap();
            let gp = g.grid_point(2, 3);
            assert_eq!(g.nearest(gp), gp);
        }
    }

    #[test]
    fn equal_priority_preserves_insertion_order() {
        let g1 = LocalCartesianGrid::from_degrees(Point::ZERO, 1_000_000, 1_000_000, 0.0).unwrap();
        let g2 = LocalCartesianGrid::from_degrees(Point::ZERO, 2_000_000, 2_000_000, 0.0).unwrap();
        let rect = Rect::from_points(Point::ZERO, Point::mm(10.0, 10.0));
        let mut list = RegionalGridList::new();
        list.add(RegionalGrid::new_cartesian("first", rect, 5, g1).unwrap())
            .unwrap();
        list.add(RegionalGrid::new_cartesian("second", rect, 5, g2).unwrap())
            .unwrap();
        assert_eq!(list.grid_at(Point::mm(5.0, 5.0)).unwrap().name, "first");
    }
}
