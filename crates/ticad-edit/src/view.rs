//! Canvas view controller core (ARCH_UI_005).
//!
//! Pure-function view transform between integer-nanometre board coordinates (`Point`) and
//! floating-point viewport pixel coordinates (`ScreenPoint`), plus pan, zoom, rotation,
//! mirror, and fit operations with no floating-point drift in stored board coordinates.

use ticad_model::units::{Nm, Point, Rect};

/// Minimum allowed scale (1 nm per pixel).
pub const MIN_NM_PER_PX: f64 = 1.0;
/// Maximum allowed scale (100 mm per pixel).
pub const MAX_NM_PER_PX: f64 = 100_000_000.0;

/// A point in screen/viewport pixel coordinates (origin at top-left, +X right, +Y down).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ScreenPoint {
    pub x: f64,
    pub y: f64,
}

impl ScreenPoint {
    pub const ZERO: Self = Self { x: 0.0, y: 0.0 };

    pub const fn new(x: f64, y: f64) -> Self {
        Self { x, y }
    }
}

impl From<(f64, f64)> for ScreenPoint {
    fn from((x, y): (f64, f64)) -> Self {
        Self { x, y }
    }
}

impl From<ScreenPoint> for (f64, f64) {
    fn from(p: ScreenPoint) -> Self {
        (p.x, p.y)
    }
}

/// Viewport dimensions in pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ViewportSize {
    pub width: f64,
    pub height: f64,
}

impl ViewportSize {
    pub const fn new(width: f64, height: f64) -> Self {
        Self { width, height }
    }

    /// Centre of the viewport in screen pixel coordinates.
    pub fn center(self) -> ScreenPoint {
        ScreenPoint::new(self.width * 0.5, self.height * 0.5)
    }
}

impl From<(f64, f64)> for ViewportSize {
    fn from((width, height): (f64, f64)) -> Self {
        Self { width, height }
    }
}

/// Viewport state in integer-nanometre board coordinates.
#[derive(Clone, Debug, PartialEq)]
pub struct ViewState {
    /// View centre in board nanometres.
    pub center: Point,
    /// Scale in nanometres per pixel.
    pub nm_per_px: f64,
    /// View rotation in degrees (CCW on screen in Y-down board coordinates).
    pub rotation_deg: f64,
    /// True when viewed from the bottom (horizontally mirrored).
    pub mirrored: bool,
}

impl Default for ViewState {
    fn default() -> Self {
        Self {
            center: Point::ZERO,
            nm_per_px: 100_000.0,
            rotation_deg: 0.0,
            mirrored: false,
        }
    }
}

impl ViewState {
    /// Transform a board point (integer nanometres) to screen pixel coordinates.
    pub fn board_to_screen(&self, point: Point, viewport: ViewportSize) -> ScreenPoint {
        let dx = (point.x as i128 - self.center.x as i128) as f64;
        let dy = (point.y as i128 - self.center.y as i128) as f64;
        let mx = if self.mirrored { -dx } else { dx };
        let (s, c) = sin_cos_exact(self.rotation_deg);
        let rx = mx * c + dy * s;
        let ry = -mx * s + dy * c;
        let vc = viewport.center();
        ScreenPoint::new(vc.x + rx / self.nm_per_px, vc.y + ry / self.nm_per_px)
    }

    /// Transform a screen pixel coordinate to the nearest integer-nanometre board point.
    pub fn screen_to_board(&self, screen: ScreenPoint, viewport: ViewportSize) -> Point {
        let vc = viewport.center();
        let (dx, dy) = self.screen_offset_to_board_delta(screen.x - vc.x, screen.y - vc.y);
        add_rounded_offset(self.center, dx, dy)
    }

    /// Pan by an exact integer-nanometre delta in board space.
    pub fn pan_board(&self, delta: Point) -> Self {
        Self {
            center: Point::new(
                self.center.x.saturating_add(delta.x),
                self.center.y.saturating_add(delta.y),
            ),
            ..self.clone()
        }
    }

    /// Pan by a screen-space pixel drag delta (board moves with the cursor by `delta_px`).
    pub fn pan_screen(&self, delta_px: ScreenPoint) -> Self {
        let (dx, dy) = self.screen_offset_to_board_delta(-delta_px.x, -delta_px.y);
        Self {
            center: add_rounded_offset(self.center, dx, dy),
            ..self.clone()
        }
    }

    /// Return a new view centred on `point`.
    pub fn center_on(&self, point: Point) -> Self {
        Self {
            center: point,
            ..self.clone()
        }
    }

    /// Zoom by `factor` (> 1.0 zooms in, < 1.0 zooms out) keeping the board point under
    /// `anchor` fixed on screen.
    pub fn zoom_by(&self, factor: f64, anchor: ScreenPoint, viewport: ViewportSize) -> Self {
        if !factor.is_finite() || factor <= 0.0 {
            return self.clone();
        }
        self.zoom_to_scale(self.nm_per_px / factor, anchor, viewport)
    }

    /// Zoom to an explicit `new_nm_per_px` scale keeping the board point under `anchor` fixed.
    pub fn zoom_to_scale(
        &self,
        new_nm_per_px: f64,
        anchor: ScreenPoint,
        viewport: ViewportSize,
    ) -> Self {
        if !new_nm_per_px.is_finite() || new_nm_per_px <= 0.0 {
            return self.clone();
        }
        let clamped = new_nm_per_px.clamp(MIN_NM_PER_PX, MAX_NM_PER_PX);
        let anchor_board = self.screen_to_board(anchor, viewport);
        let mut next = Self {
            nm_per_px: clamped,
            ..self.clone()
        };
        let vc = viewport.center();
        let (dx, dy) = next.screen_offset_to_board_delta(anchor.x - vc.x, anchor.y - vc.y);
        next.center = add_rounded_offset(anchor_board, -dx, -dy);
        next
    }

    /// Zoom by `factor` (> 1.0 zooms in) about the viewport centre.
    pub fn zoom_center(&self, factor: f64) -> Self {
        if !factor.is_finite() || factor <= 0.0 {
            return self.clone();
        }
        Self {
            nm_per_px: (self.nm_per_px / factor).clamp(MIN_NM_PER_PX, MAX_NM_PER_PX),
            ..self.clone()
        }
    }

    /// Set the view rotation in degrees, normalized to `[0.0, 360.0)`.
    pub fn with_rotation(&self, deg: f64) -> Self {
        if !deg.is_finite() {
            return self.clone();
        }
        Self {
            rotation_deg: deg.rem_euclid(360.0),
            ..self.clone()
        }
    }

    /// Rotate the view by `delta_deg` degrees.
    pub fn rotated_by(&self, delta_deg: f64) -> Self {
        if !delta_deg.is_finite() {
            return self.clone();
        }
        self.with_rotation(self.rotation_deg + delta_deg)
    }

    /// Set whether the view is mirrored (viewed from the bottom).
    pub fn with_mirrored(&self, mirrored: bool) -> Self {
        Self {
            mirrored,
            ..self.clone()
        }
    }

    /// Toggle bottom-side mirroring.
    pub fn toggled_mirror(&self) -> Self {
        self.with_mirrored(!self.mirrored)
    }

    /// Fit `rect` inside `viewport` with `margin_fraction` padding on each side, preserving
    /// current rotation and mirror state.
    pub fn fit_rect(&self, rect: Rect, viewport: ViewportSize, margin_fraction: f64) -> Self {
        let cx = ((rect.min.x as i128 + rect.max.x as i128) / 2) as Nm;
        let cy = ((rect.min.y as i128 + rect.max.y as i128) / 2) as Nm;
        let center = Point::new(cx, cy);

        let w_nm = (rect.max.x as i128 - rect.min.x as i128).abs() as f64;
        let h_nm = (rect.max.y as i128 - rect.min.y as i128).abs() as f64;
        let (s, c) = sin_cos_exact(self.rotation_deg);
        let rot_w = w_nm * c.abs() + h_nm * s.abs();
        let rot_h = w_nm * s.abs() + h_nm * c.abs();

        let margin = margin_fraction.clamp(0.0, 0.45);
        let usable_w = (viewport.width * (1.0 - 2.0 * margin)).max(1.0);
        let usable_h = (viewport.height * (1.0 - 2.0 * margin)).max(1.0);

        let scale = if rot_w <= 0.0 && rot_h <= 0.0 {
            self.nm_per_px
        } else {
            (rot_w / usable_w)
                .max(rot_h / usable_h)
                .clamp(MIN_NM_PER_PX, MAX_NM_PER_PX)
        };

        Self {
            center,
            nm_per_px: scale,
            ..self.clone()
        }
    }

    /// Axis-aligned bounding box in board nanometres covering the visible viewport.
    pub fn visible_board_bounds(&self, viewport: ViewportSize) -> Rect {
        let corners = [
            self.screen_to_board(ScreenPoint::new(0.0, 0.0), viewport),
            self.screen_to_board(ScreenPoint::new(viewport.width, 0.0), viewport),
            self.screen_to_board(ScreenPoint::new(viewport.width, viewport.height), viewport),
            self.screen_to_board(ScreenPoint::new(0.0, viewport.height), viewport),
        ];
        let mut min_x = corners[0].x;
        let mut max_x = corners[0].x;
        let mut min_y = corners[0].y;
        let mut max_y = corners[0].y;
        for c in &corners[1..] {
            min_x = min_x.min(c.x);
            max_x = max_x.max(c.x);
            min_y = min_y.min(c.y);
            max_y = max_y.max(c.y);
        }
        Rect {
            min: Point::new(min_x, min_y),
            max: Point::new(max_x, max_y),
        }
    }

    fn screen_offset_to_board_delta(&self, dx_px: f64, dy_px: f64) -> (f64, f64) {
        let rx = dx_px * self.nm_per_px;
        let ry = dy_px * self.nm_per_px;
        let (s, c) = sin_cos_exact(self.rotation_deg);
        let mx = rx * c - ry * s;
        let my = rx * s + ry * c;
        let dx = if self.mirrored { -mx } else { mx };
        (dx, my)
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

fn add_rounded_offset(base: Point, dx: f64, dy: f64) -> Point {
    let x = (base.x as i128 + dx.round() as i128).clamp(Nm::MIN as i128, Nm::MAX as i128) as Nm;
    let y = (base.y as i128 + dy.round() as i128).clamp(Nm::MIN as i128, Nm::MAX as i128) as Nm;
    Point::new(x, y)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rotation_90_matches_board_convention() {
        let vp = ViewportSize::new(200.0, 200.0);
        let view = ViewState {
            center: Point::ZERO,
            nm_per_px: 1_000_000.0, // 1 mm/px
            rotation_deg: 90.0,
            mirrored: false,
        };
        // +X (10 mm, 0) rotated 90 deg CCW on screen goes up (-Y on screen).
        let s = view.board_to_screen(Point::mm(10.0, 0.0), vp);
        assert_eq!(s, ScreenPoint::new(100.0, 90.0));
        assert_eq!(view.screen_to_board(s, vp), Point::mm(10.0, 0.0));
    }

    #[test]
    fn invalid_zoom_factors_are_noops() {
        let vp = ViewportSize::new(800.0, 600.0);
        let view = ViewState::default();
        assert_eq!(view.zoom_by(0.0, vp.center(), vp), view);
        assert_eq!(view.zoom_by(-2.0, vp.center(), vp), view);
        assert_eq!(view.zoom_by(f64::NAN, vp.center(), vp), view);
        assert_eq!(view.zoom_center(f64::INFINITY), view);
    }

    #[test]
    fn visible_bounds_cover_viewport_under_rotation() {
        let vp = ViewportSize::new(400.0, 200.0);
        let view = ViewState {
            center: Point::mm(50.0, 50.0),
            nm_per_px: 100_000.0,
            rotation_deg: 45.0,
            mirrored: false,
        };
        let bounds = view.visible_board_bounds(vp);
        assert!(bounds.min.x < view.center.x && bounds.max.x > view.center.x);
        assert!(bounds.min.y < view.center.y && bounds.max.y > view.center.y);
    }
}
