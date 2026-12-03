//! Polar grids and nearest-point snapping (REQ_BRD_071, REQ_UI_048, ARCH_UI_007).
//!
//! # Coordinate & Rounding Rules
//!
//! A [`PolarGrid`] is defined by an integer-nanometre `origin`, a positive `radial_step` in
//! nanometres (`Nm`), and a positive `angular_step_udeg` in millionths of a degree (`Udeg`).
//! The centre `origin` (ring `0`) is always a grid point.
//!
//! Angles are measured from the `+X` axis increasing toward `+Y` (clockwise on screen in
//! KiCad's `+Y`-down coordinate convention, matching `atan2(dy, dx)` in `[0°, 360°)`).
//! Snapping a point `(px, py)` is deterministic and proceeds as follows:
//!
//! 1. **Radial rounding:** Let `r = hypot(px - origin.x, py - origin.y)`. `r` is rounded to the
//!    nearest ring `k * radial_step` (`k >= 0`) using exact `u128` squared-distance comparison
//!    where possible. Exact half-step ties (`r == (k + 0.5) * radial_step`) round **away from
//!    the origin** (`k + 1`). When `k == 0` (`r < 0.5 * radial_step`), the snapped point is the
//!    centre `origin`.
//! 2. **Angular rounding:** When `k >= 1`, `θ = atan2(dy, dx)` in `[0°, 360°)` is rounded to the
//!    nearest ray `m * angular_step_udeg` in `[0°, 360°)` (wrapping across `360° -> 0°` when
//!    `angular_step_udeg` does not evenly divide `360°`). Exact half-step ties round
//!    **clockwise on screen** (toward the larger angle / `+Y`, wrapping `360°` to `0°`).
//! 3. **Cartesian conversion:** Cardinal rays (`0°`, `90°`, `180°`, `270°`) use exact integer
//!    offsets from `origin` with zero floating-point drift; all other rays use
//!    `round(r_snapped * cos(θ))` and `round(r_snapped * sin(θ))`.

use crate::grid::{Grid, GridKind};
use ticad_model::numeric::{UDEG_PER_DEG, Udeg};
use ticad_model::units::{Nm, Point, Rect};

/// Full circle in millionths of a degree (`360°`).
pub const FULL_CIRCLE_UDEG: Udeg = 360 * UDEG_PER_DEG;

/// A polar grid with an origin, radial step (`Nm`), and angular step (`Udeg`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PolarGrid {
    pub origin: Point,
    pub radial_step: Nm,
    pub angular_step_udeg: Udeg,
}

impl PolarGrid {
    /// Construct a polar grid from an integer-nanometre origin, positive radial step (`Nm`), and
    /// positive angular step (`Udeg`, at most `360°`).
    pub fn new(origin: Point, radial_step: Nm, angular_step_udeg: Udeg) -> Result<Self, String> {
        if radial_step <= 0 {
            return Err("polar grid radial step must be positive".into());
        }
        if angular_step_udeg <= 0 || angular_step_udeg > FULL_CIRCLE_UDEG {
            return Err("polar grid angular step must be in (0°, 360°]".into());
        }
        Ok(Self {
            origin,
            radial_step,
            angular_step_udeg,
        })
    }

    /// Construct a polar grid with `angular_step_deg` given in degrees.
    pub fn from_degrees(
        origin: Point,
        radial_step: Nm,
        angular_step_deg: f64,
    ) -> Result<Self, String> {
        if !angular_step_deg.is_finite() || angular_step_deg <= 0.0 || angular_step_deg > 360.0 {
            return Err("polar grid angular step must be a finite angle in (0°, 360°]".into());
        }
        let udeg = (angular_step_deg * UDEG_PER_DEG as f64).round() as Udeg;
        Self::new(origin, radial_step, udeg)
    }

    /// Interpret a board [`Grid`] with [`GridKind::Polar`] as a [`PolarGrid`].
    ///
    /// By convention, `spacing_x` stores `radial_step` (`Nm`) and `spacing_y` stores
    /// `angular_step_udeg` (`Udeg`).
    pub fn from_grid(grid: &Grid) -> Result<Self, String> {
        if grid.kind != GridKind::Polar {
            return Err(format!("grid '{}' is not a polar grid", grid.name));
        }
        Self::new(grid.origin, grid.spacing_x, grid.spacing_y)
    }

    /// Convert this polar grid into a named board [`Grid`] (`GridKind::Polar`).
    pub fn to_grid(&self, name: impl Into<String>) -> Grid {
        Grid {
            name: name.into(),
            spacing_x: self.radial_step,
            spacing_y: self.angular_step_udeg,
            origin: self.origin,
            kind: GridKind::Polar,
        }
    }

    /// Angular step in degrees.
    pub fn angular_step_deg(&self) -> f64 {
        self.angular_step_udeg as f64 / UDEG_PER_DEG as f64
    }

    /// Cartesian coordinates of the grid point at `ring * radial_step` and `angle_udeg`.
    ///
    /// Ring `0` always returns `self.origin`.
    pub fn grid_point(&self, ring: u64, angle_udeg: Udeg) -> Point {
        if ring == 0 {
            return self.origin;
        }
        let r = (ring as i128).saturating_mul(self.radial_step as i128) as Nm;
        let a = angle_udeg.rem_euclid(FULL_CIRCLE_UDEG);
        match a {
            0 => Point::new(self.origin.x + r, self.origin.y),
            x if x == 90 * UDEG_PER_DEG => Point::new(self.origin.x, self.origin.y + r),
            x if x == 180 * UDEG_PER_DEG => Point::new(self.origin.x - r, self.origin.y),
            x if x == 270 * UDEG_PER_DEG => Point::new(self.origin.x, self.origin.y - r),
            _ => {
                let rad = (a as f64 / UDEG_PER_DEG as f64).to_radians();
                let (s, c) = rad.sin_cos();
                Point::new(
                    self.origin.x + (r as f64 * c).round() as Nm,
                    self.origin.y + (r as f64 * s).round() as Nm,
                )
            }
        }
    }

    /// Snap `point` to the nearest polar grid intersection (or `self.origin` when `ring == 0`).
    pub fn nearest(&self, point: Point) -> Point {
        let dx = point.x - self.origin.x;
        let dy = point.y - self.origin.y;
        let ring = nearest_ring(dx, dy, self.radial_step);
        if ring == 0 {
            return self.origin;
        }
        let angle_udeg = nearest_angle_udeg(dx, dy, self.angular_step_udeg);
        self.grid_point(ring, angle_udeg)
    }

    /// Snap `point` when it lies inside `region`, or return `None` when outside.
    pub fn nearest_in_region(&self, region: Rect, point: Point) -> Option<Point> {
        region.contains(point).then(|| self.nearest(point))
    }
}

/// Snap `point` to `grid` whether it is Cartesian or Polar.
pub fn snap_any_grid(grid: &Grid, point: Point) -> Point {
    match grid.kind {
        GridKind::Cartesian => grid.nearest(point),
        GridKind::Polar => PolarGrid::from_grid(grid).map_or(point, |pg| pg.nearest(point)),
    }
}

fn half_ring_threshold_sq(k: u64, dr_sq: u128) -> Option<u128> {
    let two_k_plus_1 = (k as u128).checked_mul(2)?.checked_add(1)?;
    let odd_sq = two_k_plus_1.checked_mul(two_k_plus_1)?;
    odd_sq.checked_mul(dr_sq)
}

fn nearest_ring(dx: Nm, dy: Nm, radial_step: Nm) -> u64 {
    if dx == 0 && dy == 0 {
        return 0;
    }
    let r = (dx as f64).hypot(dy as f64);
    let mut k = (r / radial_step as f64).floor().max(0.0) as u64;

    // Refine with exact u128 squared-distance comparison so half-step ties round away from origin.
    let ax = dx.unsigned_abs() as u128;
    let ay = dy.unsigned_abs() as u128;
    let dr = radial_step as u128;
    if let Some(r_sq) = ax
        .checked_mul(ax)
        .and_then(|x2| ay.checked_mul(ay).and_then(|y2| x2.checked_add(y2)))
        && let Some(four_r_sq) = r_sq.checked_mul(4)
        && let Some(dr_sq) = dr.checked_mul(dr)
    {
        while k > 0 {
            let Some(prev_thresh) = half_ring_threshold_sq(k - 1, dr_sq) else {
                break;
            };
            if four_r_sq < prev_thresh {
                k -= 1;
            } else {
                break;
            }
        }
        while let Some(next_thresh) = half_ring_threshold_sq(k, dr_sq) {
            if four_r_sq >= next_thresh {
                k += 1;
            } else {
                break;
            }
        }
        return k;
    }

    (r / radial_step as f64 + 0.5).floor().max(0.0) as u64
}

fn nearest_angle_udeg(dx: Nm, dy: Nm, step: Udeg) -> Udeg {
    if step >= FULL_CIRCLE_UDEG {
        return 0;
    }
    let theta_deg = (dy as f64).atan2(dx as f64).to_degrees().rem_euclid(360.0);
    let theta_udeg = (theta_deg * UDEG_PER_DEG as f64).clamp(0.0, (FULL_CIRCLE_UDEG - 1) as f64);
    let step_f = step as f64;
    let m = (theta_udeg / step_f).floor() as i64;
    let a0 = m * step;
    let a1_raw = (m + 1) * step;
    let d0 = theta_udeg - a0 as f64;
    if a1_raw >= FULL_CIRCLE_UDEG {
        let d1 = FULL_CIRCLE_UDEG as f64 - theta_udeg;
        if d1 <= d0 { 0 } else { a0 }
    } else {
        let d1 = a1_raw as f64 - theta_udeg;
        if d1 <= d0 { a1_raw } else { a0 }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nearest_ring_exact_ties() {
        // 0.5 * 100 = 50 -> rounds away from origin to ring 1.
        assert_eq!(nearest_ring(50, 0, 100), 1);
        assert_eq!(nearest_ring(49, 0, 100), 0);
        // (3, 4, 5) triangle on step 2 -> r = 5 = 2.5 * 2 -> rounds away from origin to ring 3.
        assert_eq!(nearest_ring(3, 4, 2), 3);
        assert_eq!(nearest_ring(0, 0, 100), 0);
    }

    #[test]
    fn nearest_angle_ties_and_wrap() {
        let step90 = 90 * UDEG_PER_DEG;
        // Exact tie at 45° (dx == dy) rounds clockwise on screen (toward +Y) to 90°.
        assert_eq!(nearest_angle_udeg(1_000_000, 1_000_000, step90), step90);

        // 359° on 15° grid wraps to 0°.
        let a359 = (-1.0_f64).to_radians();
        let dx2 = (1_000_000.0 * a359.cos()).round() as Nm;
        let dy2 = (1_000_000.0 * a359.sin()).round() as Nm;
        assert_eq!(nearest_angle_udeg(dx2, dy2, 15 * UDEG_PER_DEG), 0);
    }
}
