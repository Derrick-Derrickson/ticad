//! One camera for the 2D and the 3D view of a board (ARCH_3D_001, ARCH_UI_005).
//!
//! A [`Camera`] looks at a target point on the board plane from a distance, at an azimuth,
//! elevation and roll, with a projection that blends orthographic and perspective. The 2D view
//! transform is the pose looking straight down (from above, or from below for a mirrored view)
//! with the orthographic projection: [`Camera::from_view2d`] and [`Camera::to_view2d`].
//!
//! The world is that of the meshes: millimetres, `x` the board's `x`, `y` the board's `y`
//! negated, `z` from the back of the board to the front. Screen coordinates are pixels from the
//! top left corner, `y` down.

use ticad_model::Point;

/// Vertical field of view of the full perspective projection, degrees.
pub const FOV_DEG: f64 = 30.0;
/// The finest and coarsest scale a zoom reaches at the target, nm per pixel.
pub const SCALE_LIMITS: (f64, f64) = (1.0, 100_000_000.0);
/// Elevation of the isometric view, degrees: atan(1/sqrt(2)).
pub const ISOMETRIC_ELEVATION_DEG: f64 = 35.264_389_682_754_654;
/// Below this steepness (the sine of the elevation) a pan moves the target off the board plane,
/// which a view from near the side cannot show movement along.
const PLANE_PAN_SINE: f64 = 0.35;

/// The 2D view transform of a canvas: what a top-down orthographic camera shows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct View2d {
    pub center: Point,
    pub nm_per_px: f64,
    /// View rotation, degrees, counter-clockwise on screen.
    pub rotation_deg: f64,
    /// Seen from the bottom (mirrored left to right).
    pub mirrored: bool,
}

/// The preset views.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Preset {
    Top,
    Bottom,
    Front,
    Back,
    Left,
    Right,
    Isometric,
    /// Keeps the direction of view and frames the board.
    Fit,
}

impl Preset {
    pub const ALL: [Preset; 8] = [
        Preset::Top,
        Preset::Bottom,
        Preset::Front,
        Preset::Back,
        Preset::Left,
        Preset::Right,
        Preset::Isometric,
        Preset::Fit,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Preset::Top => "top",
            Preset::Bottom => "bottom",
            Preset::Front => "front",
            Preset::Back => "back",
            Preset::Left => "left",
            Preset::Right => "right",
            Preset::Isometric => "isometric",
            Preset::Fit => "fit",
        }
    }

    pub fn parse(name: &str) -> Option<Preset> {
        Preset::ALL.into_iter().find(|p| p.name() == name)
    }

    /// Azimuth and elevation, degrees; `None` keeps the camera's.
    fn angles(self) -> Option<(f64, f64)> {
        Some(match self {
            Preset::Top => (0.0, 90.0),
            Preset::Bottom => (180.0, -90.0),
            Preset::Front => (0.0, 0.0),
            Preset::Back => (180.0, 0.0),
            Preset::Left => (-90.0, 0.0),
            Preset::Right => (90.0, 0.0),
            Preset::Isometric => (45.0, ISOMETRIC_ELEVATION_DEG),
            Preset::Fit => return None,
        })
    }
}

/// A camera pose and projection.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Camera {
    /// The point looked at, on the board plane.
    pub target: Point,
    /// How far above the board plane the target is, nm: 0 except after a pan in a side view.
    pub height: f64,
    /// From the target to the eye, nm. It sets the scale at the target in both projections.
    pub distance: f64,
    /// Turn of the eye about the board's normal, degrees: 0 looks from the front edge.
    pub azimuth_deg: f64,
    /// Height of the eye above the board plane, degrees: 90 looks straight down, -90 up.
    pub elevation_deg: f64,
    /// Turn of the picture about the direction of view, degrees.
    pub roll_deg: f64,
    /// 0 is orthographic, 1 perspective; between them the two are blended. The plane through the
    /// target keeps its size.
    pub perspective: f64,
}

fn sin_cos(deg: f64) -> (f64, f64) {
    // Quarter turns are exact.
    let turn = deg.rem_euclid(360.0);
    if (turn / 90.0).fract() == 0.0 {
        [(0.0, 1.0), (1.0, 0.0), (0.0, -1.0), (-1.0, 0.0)][(turn / 90.0) as usize % 4]
    } else {
        turn.to_radians().sin_cos()
    }
}

fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// Height of the view at the target plane per unit of distance.
fn spread() -> f64 {
    2.0 * (FOV_DEG.to_radians() / 2.0).tan()
}

impl Camera {
    /// The top-down orthographic camera that shows what `view` shows in a `viewport` of
    /// `(width, height)` pixels. A mirrored view is the board seen from below.
    pub fn from_view2d(view: &View2d, viewport: (f64, f64)) -> Camera {
        let (azimuth, elevation) = if view.mirrored {
            (180.0 + view.rotation_deg, -90.0)
        } else {
            (-view.rotation_deg, 90.0)
        };
        Camera {
            target: view.center,
            height: 0.0,
            distance: view.nm_per_px * viewport.1.max(1.0) / spread(),
            // Adding 0.0 makes a negative zero positive, so that it reads as 0.
            azimuth_deg: azimuth.rem_euclid(360.0) + 0.0,
            elevation_deg: elevation,
            roll_deg: 0.0,
            perspective: 0.0,
        }
    }

    /// The 2D view this camera shows, if it looks straight down or up orthographically.
    pub fn to_view2d(&self, viewport: (f64, f64)) -> Option<View2d> {
        if self.perspective != 0.0 || self.elevation_deg.abs() != 90.0 {
            return None;
        }
        let mirrored = self.elevation_deg < 0.0;
        // With the roll, the turn of the picture's right-hand direction in the board plane.
        let turn = if mirrored {
            self.azimuth_deg - self.roll_deg - 180.0
        } else {
            -(self.azimuth_deg + self.roll_deg)
        };
        Some(View2d {
            center: self.target,
            nm_per_px: self.scale_nm_per_px(viewport.1),
            rotation_deg: turn.rem_euclid(360.0),
            mirrored,
        })
    }

    /// The scale at the target plane in a viewport `height` pixels high.
    pub fn scale_nm_per_px(&self, height: f64) -> f64 {
        self.distance * spread() / height.max(1.0)
    }

    /// The right, up and towards-the-eye directions of the picture, unit vectors of the world.
    pub fn basis(&self) -> [[f64; 3]; 3] {
        let (sa, ca) = sin_cos(self.azimuth_deg);
        let (se, ce) = sin_cos(self.elevation_deg);
        let (sr, cr) = sin_cos(self.roll_deg);
        let back = [ce * sa, -ce * ca, se];
        let right = [ca, sa, 0.0];
        let up = [-se * sa, se * ca, ce];
        [
            std::array::from_fn(|i| right[i] * cr + up[i] * sr),
            std::array::from_fn(|i| up[i] * cr - right[i] * sr),
            back,
        ]
    }

    /// The target in world millimetres.
    pub fn target_world(&self) -> [f64; 3] {
        [self.target.x as f64 / 1e6, -self.target.y as f64 / 1e6, self.height / 1e6]
    }

    /// The matrix (rows) from world millimetres to clip coordinates (`z` in `0..=w`) for a
    /// viewport of `size` pixels. Geometry within `radius` mm of the target is inside the depth
    /// range, except what is behind the eye of a perspective view.
    pub fn matrix(&self, size: (f64, f64), radius: f64) -> [[f64; 4]; 4] {
        let [right, up, back] = self.basis();
        let target = self.target_world();
        let distance = self.distance / 1e6;
        let mm_per_px = distance * spread() / size.1.max(1.0);
        let p = self.perspective.clamp(0.0, 1.0);
        let forward = back.map(|v| -v);
        let affine = |axis: [f64; 3], k: f64, offset: f64| {
            [axis[0] * k, axis[1] * k, axis[2] * k, offset - dot(axis, target) * k]
        };
        let radius = radius.max(1e-3);
        let mut near = distance - radius;
        if p > 0.0 {
            near = near.max(distance * 0.02);
        }
        let far = (distance + radius).max(near + radius);
        // w is 1 at the target's depth for every blend.
        let w_far = (1.0 - p) + p * far / distance;
        let a = w_far / (far - near);
        [
            affine(right, 2.0 / (mm_per_px * size.0.max(1.0)), 0.0),
            affine(up, 2.0 / (mm_per_px * size.1.max(1.0)), 0.0),
            affine(forward, a, a * (distance - near)),
            affine(forward, p / distance, 1.0),
        ]
    }

    /// Where the world point `at` (mm) is drawn; `None` behind the eye.
    pub fn project(&self, at: [f64; 3], size: (f64, f64)) -> Option<(f64, f64)> {
        let m = self.matrix(size, 1.0);
        let row = |r: [f64; 4]| r[0] * at[0] + r[1] * at[1] + r[2] * at[2] + r[3];
        let w = row(m[3]);
        (w > 0.0).then(|| {
            (
                (row(m[0]) / w + 1.0) * 0.5 * size.0,
                (1.0 - row(m[1]) / w) * 0.5 * size.1,
            )
        })
    }

    /// Turns the eye about the target. Elevation stops at straight down and straight up.
    pub fn orbit(&mut self, azimuth_deg: f64, elevation_deg: f64) {
        if azimuth_deg.is_finite() {
            self.azimuth_deg = (self.azimuth_deg + azimuth_deg).rem_euclid(360.0);
        }
        if elevation_deg.is_finite() {
            self.elevation_deg = (self.elevation_deg + elevation_deg).clamp(-90.0, 90.0);
        }
    }

    /// Moves the picture by `(dx, dy)` pixels, as a drag does.
    pub fn pan(&mut self, dx: f64, dy: f64, viewport: (f64, f64)) {
        if !dx.is_finite() || !dy.is_finite() {
            return;
        }
        let [right, up, back] = self.basis();
        let s = self.scale_nm_per_px(viewport.1);
        let mut by: [f64; 3] = std::array::from_fn(|i| (dy * up[i] - dx * right[i]) * s);
        // Moving along the direction of view does not move the picture: stay on the plane.
        if back[2].abs() >= PLANE_PAN_SINE {
            let along = by[2] / back[2];
            by = std::array::from_fn(|i| by[i] - back[i] * along);
            by[2] = 0.0;
        }
        self.target = Point::new(
            self.target.x.saturating_add(by[0].round() as i64),
            self.target.y.saturating_sub(by[1].round() as i64),
        );
        self.height += by[2];
    }

    /// Zooms by `factor` (over 1 zooms in), keeping the point of the target plane under `anchor`
    /// (pixels) where it is.
    pub fn zoom_at(&mut self, factor: f64, anchor: (f64, f64), viewport: (f64, f64)) {
        if !factor.is_finite() || factor <= 0.0 {
            return;
        }
        let height = viewport.1.max(1.0);
        let scale = self.scale_nm_per_px(height);
        let next = (scale / factor).clamp(SCALE_LIMITS.0, SCALE_LIMITS.1);
        let factor = scale / next;
        self.distance = next * height / spread();
        let (ax, ay) = (anchor.0 - viewport.0 / 2.0, anchor.1 - viewport.1 / 2.0);
        self.pan(ax * (1.0 - factor), ay * (1.0 - factor), viewport);
    }

    /// Zooms by `factor` about the centre of the viewport.
    pub fn zoom(&mut self, factor: f64, viewport: (f64, f64)) {
        self.zoom_at(factor, (viewport.0 / 2.0, viewport.1 / 2.0), viewport);
    }

    /// Looks from the preset's direction; [`Preset::Fit`] leaves the direction as it is (see
    /// [`Camera::fit`]).
    pub fn set_preset(&mut self, preset: Preset) {
        if let Some((azimuth, elevation)) = preset.angles() {
            self.azimuth_deg = azimuth.rem_euclid(360.0);
            self.elevation_deg = elevation;
            self.roll_deg = 0.0;
            self.height = 0.0;
        }
    }

    /// Frames the box `lo..hi` (world mm) with `margin` (a fraction of its size) on every side,
    /// keeping the direction of view.
    pub fn fit(&mut self, lo: [f64; 3], hi: [f64; 3], viewport: (f64, f64), margin: f64) {
        let centre: [f64; 3] = std::array::from_fn(|i| (lo[i] + hi[i]) / 2.0);
        let [right, up, back] = self.basis();
        let (width, height) = (viewport.0.max(1.0), viewport.1.max(1.0));
        let p = self.perspective.clamp(0.0, 1.0);
        let mut distance = 0.0f64;
        for corner in 0..8usize {
            let q: [f64; 3] = std::array::from_fn(|i| {
                (if corner & (1 << i) == 0 { lo[i] } else { hi[i] }) - centre[i]
            });
            let needed = (2.0 * dot(right, q).abs() * height / width).max(2.0 * dot(up, q).abs());
            // A corner nearer the eye looks larger in perspective.
            distance = distance.max(needed / spread() * (1.0 + 2.0 * margin) + p * dot(back, q));
        }
        self.target = Point::new((centre[0] * 1e6).round() as i64, (-centre[1] * 1e6).round() as i64);
        self.height = centre[2] * 1e6;
        let limit = |scale: f64| scale * height / spread();
        self.distance = (distance * 1e6).clamp(limit(SCALE_LIMITS.0), limit(SCALE_LIMITS.1));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn camera() -> Camera {
        let view = View2d { center: Point::mm(10.0, 5.0), nm_per_px: 50_000.0, rotation_deg: 0.0, mirrored: false };
        Camera::from_view2d(&view, (800.0, 600.0))
    }

    fn close(a: (f64, f64), b: (f64, f64)) -> bool {
        (a.0 - b.0).abs() < 1e-6 && (a.1 - b.1).abs() < 1e-6
    }

    #[test]
    fn basis_is_orthonormal_and_right_handed() {
        let mut c = camera();
        c.azimuth_deg = 33.0;
        c.elevation_deg = -41.0;
        c.roll_deg = 7.0;
        let [r, u, b] = c.basis();
        for (x, y, want) in [(r, r, 1.0), (u, u, 1.0), (b, b, 1.0), (r, u, 0.0), (r, b, 0.0), (u, b, 0.0)] {
            assert!((dot(x, y) - want).abs() < 1e-12);
        }
        let cross = [r[1] * u[2] - r[2] * u[1], r[2] * u[0] - r[0] * u[2], r[0] * u[1] - r[1] * u[0]];
        assert!((dot(cross, b) - 1.0).abs() < 1e-12);
    }

    #[test]
    fn blended_projection_keeps_the_target_plane_and_shrinks_what_is_far() {
        let mut c = camera();
        let size = (800.0, 600.0);
        let on_plane = [13.0, -2.0, 0.0];
        let flat = c.project(on_plane, size).unwrap();
        let below = c.project([13.0, -2.0, -5.0], size).unwrap();
        assert!(close(flat, below), "orthographic depth does not move a point");
        for p in [0.25, 0.5, 1.0] {
            c.perspective = p;
            assert!(close(c.project(on_plane, size).unwrap(), flat), "{p}");
            let far = c.project([13.0, -2.0, -5.0], size).unwrap();
            assert!((far.0 - 400.0).abs() < (flat.0 - 400.0).abs(), "{p}");
        }
    }

    #[test]
    fn depth_is_in_range_and_grows_away_from_the_eye() {
        let mut c = camera();
        for p in [0.0, 0.5, 1.0] {
            c.perspective = p;
            let m = c.matrix((800.0, 600.0), 20.0);
            let depth = |z: f64| {
                let at = [10.0, -5.0, z];
                let row = |r: [f64; 4]| r[0] * at[0] + r[1] * at[1] + r[2] * at[2] + r[3];
                row(m[2]) / row(m[3])
            };
            let (near, mid, far) = (depth(10.0), depth(0.0), depth(-10.0));
            assert!(0.0 <= near && near < mid && mid < far && far <= 1.0, "{p}: {near} {mid} {far}");
        }
    }

    #[test]
    fn zoom_keeps_the_anchor_and_pan_follows_the_drag() {
        let mut c = camera();
        c.elevation_deg = 50.0;
        c.azimuth_deg = 20.0;
        let size = (800.0, 600.0);
        let at = [12.0, -3.0, 0.0];
        let before = c.project(at, size).unwrap();
        c.pan(30.0, -12.0, size);
        assert!((c.project(at, size).unwrap().0 - before.0 - 30.0).abs() < 1e-3);
        assert!((c.project(at, size).unwrap().1 - before.1 + 12.0).abs() < 1e-3);
        let anchor = c.project(at, size).unwrap();
        c.zoom_at(3.0, anchor, size);
        let after = c.project(at, size).unwrap();
        assert!((after.0 - anchor.0).abs() < 1e-3 && (after.1 - anchor.1).abs() < 1e-3);
        assert_eq!(c.height, 0.0);
    }

    #[test]
    fn side_view_pan_leaves_the_board_plane() {
        let mut c = camera();
        c.set_preset(Preset::Front);
        c.pan(0.0, 10.0, (800.0, 600.0));
        assert!((c.height - 10.0 * c.scale_nm_per_px(600.0)).abs() < 1e-3);
        assert_eq!(c.target, Point::mm(10.0, 5.0));
    }

    #[test]
    fn fit_frames_the_box_from_every_preset() {
        let size = (800.0, 600.0);
        let (lo, hi) = ([0.0, -20.0, 0.0], [30.0, 0.0, 1.6]);
        for preset in Preset::ALL {
            for perspective in [0.0, 1.0] {
                let mut c = camera();
                c.perspective = perspective;
                c.set_preset(preset);
                c.fit(lo, hi, size, 0.05);
                let mut widest = 0.0f64;
                for corner in 0..8usize {
                    let at = std::array::from_fn(|i| if corner & (1 << i) == 0 { lo[i] } else { hi[i] });
                    let (x, y) = c.project(at, size).unwrap();
                    assert!((0.0..=size.0).contains(&x) && (0.0..=size.1).contains(&y), "{preset:?} {x} {y}");
                    widest = widest.max((x - 400.0).abs() / 400.0).max((y - 300.0).abs() / 300.0);
                }
                assert!(widest > 0.7, "{preset:?} {perspective}: {widest}");
            }
        }
    }
}
