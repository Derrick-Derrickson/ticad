//! Grid display overlay provider (REQ_UI_051, REQ_UI_052, ARCH_UI_007, ARCH_REND_004,
//! UIG-052).
//!
//! Draws the active board grid and any visible regional/rotated/polar grids as dots, lines, or
//! small crosses using a bounded primitive count (row/column strokes with `StrokePattern::Dotted`
//! or `StrokePattern::Dashed` for Cartesian grids, and capped ring/ray/marker counts for polar
//! grids). When on-screen spacing is below `min_spacing_px` (default 8 px), the grid is hidden.

use super::OverlayProvider;
use std::sync::{Arc, Mutex};
use ticad_core::Snapshot;
use ticad_edit::grid_polar::PolarGrid;
use ticad_edit::grid_region::{LocalCartesianGrid, RegionalGridKind};
use ticad_edit::prefs::{PrefType, PrefValue, PrefsHandle, Schema, SettingDef};
use ticad_edit::state::EditorState;
use ticad_model::grid::{Grid, GridKind};
use ticad_model::to_mm;
use ticad_render::View;
use ticad_render::overlay::{
    OverlayColor, OverlayList, OverlayPrimitive, OverlayToken, StrokePattern,
};

/// Preference path selecting the grid display style (`dots`, `lines`, or `crosses`).
pub const PREF_GRID_STYLE: &str = "display.grid.style";

/// Preference path selecting the grid line/dot thickness in logical pixels.
pub const PREF_GRID_THICKNESS: &str = "display.grid.thickness_px";

/// Preference path selecting the minimum on-screen grid spacing in pixels (UIG-052).
pub const PREF_GRID_MIN_SPACING: &str = "display.grid.min_spacing_px";

/// Default minimum on-screen grid spacing in pixels (UIG-052).
pub const DEFAULT_GRID_MIN_SPACING_PX: f64 = 8.0;

/// Default grid stroke/dot thickness in pixels.
pub const DEFAULT_GRID_THICKNESS_PX: f32 = 1.0;

const MAX_LINES_PER_AXIS: usize = 256;
const MAX_POLAR_RINGS: usize = 128;
const MAX_POLAR_RAYS: usize = 128;
const MAX_POLAR_MARKERS: usize = 512;

/// Visual style for the canvas grid (REQ_UI_051).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum GridStyle {
    #[default]
    Dots,
    Lines,
    Crosses,
}

impl GridStyle {
    /// Parse a grid style name (`"dots"`, `"lines"`, or `"crosses"`).
    pub fn parse(s: &str) -> Result<Self, String> {
        match s.trim().to_ascii_lowercase().as_str() {
            "dots" | "dot" => Ok(Self::Dots),
            "lines" | "line" => Ok(Self::Lines),
            "crosses" | "cross" | "small_crosses" | "small-crosses" => Ok(Self::Crosses),
            other => Err(format!(
                "unknown grid style '{other}' (expected dots, lines, or crosses)"
            )),
        }
    }

    /// Canonical lowercase identifier for preferences and UI.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Dots => "dots",
            Self::Lines => "lines",
            Self::Crosses => "crosses",
        }
    }
}

/// Register grid display preferences into `Schema`.
pub fn register_grid_prefs(schema: &mut Schema) {
    if schema.get(PREF_GRID_STYLE).is_none() {
        let _ = schema.register(
            SettingDef::new(
                PREF_GRID_STYLE,
                "Display",
                "Grid display style",
                "How the canvas grid is drawn: dots, lines, or small crosses.",
                PrefValue::String(GridStyle::default().as_str().into()),
            )
            .with_type(PrefType::Enum(vec![
                "dots".into(),
                "lines".into(),
                "crosses".into(),
            ])),
        );
    }
    if schema.get(PREF_GRID_THICKNESS).is_none() {
        let _ = schema.register(
            SettingDef::new(
                PREF_GRID_THICKNESS,
                "Display",
                "Grid thickness (px)",
                "Line or dot thickness of the canvas grid in pixels (0.5 to 4.0).",
                PrefValue::Float(f64::from(DEFAULT_GRID_THICKNESS_PX)),
            )
            .with_type(PrefType::Float),
        );
    }
    if schema.get(PREF_GRID_MIN_SPACING).is_none() {
        let _ = schema.register(
            SettingDef::new(
                PREF_GRID_MIN_SPACING,
                "Display",
                "Minimum grid spacing (px)",
                "Minimum on-screen spacing in pixels before the grid is hidden (default 8 px).",
                PrefValue::Float(DEFAULT_GRID_MIN_SPACING_PX),
            )
            .with_type(PrefType::Float),
        );
    }
}

/// Live grid display settings.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GridSettings {
    pub style: GridStyle,
    pub thickness_px: f32,
    pub min_spacing_px: f64,
}

impl Default for GridSettings {
    fn default() -> Self {
        Self {
            style: GridStyle::default(),
            thickness_px: DEFAULT_GRID_THICKNESS_PX,
            min_spacing_px: DEFAULT_GRID_MIN_SPACING_PX,
        }
    }
}

impl GridSettings {
    /// Read grid display settings from `prefs`, falling back to defaults for missing/invalid keys.
    pub fn from_prefs(prefs: &PrefsHandle) -> Self {
        let mut out = Self::default();
        if let Some(PrefValue::String(s)) = prefs.get(PREF_GRID_STYLE)
            && let Ok(style) = GridStyle::parse(&s)
        {
            out.style = style;
        }
        if let Some(PrefValue::Float(v)) = prefs.get(PREF_GRID_THICKNESS)
            && v.is_finite()
        {
            out.thickness_px = (v as f32).clamp(0.5, 4.0);
        }
        if let Some(PrefValue::Float(v)) = prefs.get(PREF_GRID_MIN_SPACING)
            && v.is_finite()
        {
            out.min_spacing_px = v.clamp(1.0, 64.0);
        }
        out
    }
}

/// Thread-safe handle to [`GridSettings`] shared between preferences sync and [`GridProvider`].
#[derive(Clone, Debug, Default)]
pub struct GridSettingsHandle(Arc<Mutex<GridSettings>>);

impl GridSettingsHandle {
    pub fn new(settings: GridSettings) -> Self {
        Self(Arc::new(Mutex::new(settings)))
    }

    pub fn get(&self) -> GridSettings {
        *self.0.lock().unwrap()
    }

    pub fn set(&self, settings: GridSettings) {
        *self.0.lock().unwrap() = settings;
    }

    /// Synchronize from `prefs`. Returns `true` if settings changed.
    pub fn sync_from_prefs(&self, prefs: &PrefsHandle) -> bool {
        let next = GridSettings::from_prefs(prefs);
        let mut guard = self.0.lock().unwrap();
        if *guard != next {
            *guard = next;
            true
        } else {
            false
        }
    }
}

/// Overlay provider that draws the active board grid and regional/rotated/polar grids.
pub struct GridProvider {
    settings: GridSettingsHandle,
}

impl Default for GridProvider {
    fn default() -> Self {
        Self::new()
    }
}

impl GridProvider {
    pub fn new() -> Self {
        Self {
            settings: GridSettingsHandle::default(),
        }
    }

    pub fn with_handle(settings: GridSettingsHandle) -> Self {
        Self { settings }
    }
}

/// Returns `true` if the active grid is currently hidden (toggled off or below minimum on-screen
/// spacing per UIG-052).
pub fn is_grid_suppressed(
    snapshot: &Snapshot,
    editor: &EditorState,
    view: &View,
    settings: &GridSettings,
) -> bool {
    if !editor.grid_visible() {
        return true;
    }
    let mm_per_px = view.mm_per_px().abs();
    if !mm_per_px.is_finite() || mm_per_px <= 0.0 {
        return true;
    }
    let Some(active) = snapshot.board.grids.active_grid() else {
        return true;
    };
    match active.kind {
        GridKind::Cartesian => {
            let sx_px = to_mm(active.spacing_x) / mm_per_px;
            let sy_px = to_mm(active.spacing_y) / mm_per_px;
            sx_px.min(sy_px) < settings.min_spacing_px
        }
        GridKind::Polar => {
            let Ok(pg) = PolarGrid::from_grid(active) else {
                return true;
            };
            let sr_px = to_mm(pg.radial_step) / mm_per_px;
            sr_px < settings.min_spacing_px
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct MmRect {
    min_x: f64,
    min_y: f64,
    max_x: f64,
    max_y: f64,
}

impl MmRect {
    fn from_view(view: &View) -> Option<Self> {
        let half_w = view.size_mm.0.abs() * 0.5;
        let half_h = view.size_mm.1.abs() * 0.5;
        if !half_w.is_finite() || !half_h.is_finite() || half_w <= 0.0 || half_h <= 0.0 {
            return None;
        }
        Some(Self {
            min_x: view.center_mm.0 - half_w,
            min_y: view.center_mm.1 - half_h,
            max_x: view.center_mm.0 + half_w,
            max_y: view.center_mm.1 + half_h,
        })
    }

    fn intersect(self, other: Self) -> Option<Self> {
        let min_x = self.min_x.max(other.min_x);
        let min_y = self.min_y.max(other.min_y);
        let max_x = self.max_x.min(other.max_x);
        let max_y = self.max_y.min(other.max_y);
        if min_x < max_x && min_y < max_y {
            Some(Self {
                min_x,
                min_y,
                max_x,
                max_y,
            })
        } else {
            None
        }
    }

    fn contains(self, x: f64, y: f64) -> bool {
        x >= self.min_x && x <= self.max_x && y >= self.min_y && y <= self.max_y
    }

    fn corners(self) -> [(f64, f64); 4] {
        [
            (self.min_x, self.min_y),
            (self.max_x, self.min_y),
            (self.min_x, self.max_y),
            (self.max_x, self.max_y),
        ]
    }
}

/// Clip infinite parametric line `p(t) = p0 + t * dir` against `rect`, returning `[t_min, t_max]`.
fn clip_line_to_rect(p0: (f64, f64), dir: (f64, f64), rect: MmRect) -> Option<(f64, f64)> {
    let mut t_min = f64::NEG_INFINITY;
    let mut t_max = f64::INFINITY;

    for (origin, d, r_min, r_max) in [
        (p0.0, dir.0, rect.min_x, rect.max_x),
        (p0.1, dir.1, rect.min_y, rect.max_y),
    ] {
        if d.abs() < 1e-12 {
            if origin < r_min || origin > r_max {
                return None;
            }
        } else {
            let t1 = (r_min - origin) / d;
            let t2 = (r_max - origin) / d;
            let (lo, hi) = if t1 <= t2 { (t1, t2) } else { (t2, t1) };
            t_min = t_min.max(lo);
            t_max = t_max.min(hi);
            if t_min > t_max {
                return None;
            }
        }
    }
    Some((t_min, t_max))
}

fn snap_start(min_idx: i64, step: i64) -> i64 {
    min_idx.div_euclid(step) * step
}

#[allow(clippy::too_many_arguments)]
fn emit_cartesian_grid(
    out: &mut OverlayList,
    clip: MmRect,
    mm_per_px: f64,
    origin_mm: (f64, f64),
    spacing_mm: (f64, f64),
    angle_rad: f64,
    settings: &GridSettings,
    color: OverlayColor,
) {
    let (sx, sy) = spacing_mm;
    if !sx.is_finite() || !sy.is_finite() || sx <= 0.0 || sy <= 0.0 {
        return;
    }
    let sx_px = sx / mm_per_px;
    let sy_px = sy / mm_per_px;
    if sx_px.min(sy_px) < settings.min_spacing_px {
        return;
    }

    let (sin_a, cos_a) = angle_rad.sin_cos();
    let u = (cos_a, sin_a);
    let v = (-sin_a, cos_a);

    let mut u_min = f64::INFINITY;
    let mut u_max = f64::NEG_INFINITY;
    let mut v_min = f64::INFINITY;
    let mut v_max = f64::NEG_INFINITY;
    for (cx, cy) in clip.corners() {
        let dx = cx - origin_mm.0;
        let dy = cy - origin_mm.1;
        let pu = dx * u.0 + dy * u.1;
        let pv = dx * v.0 + dy * v.1;
        u_min = u_min.min(pu);
        u_max = u_max.max(pu);
        v_min = v_min.min(pv);
        v_max = v_max.max(pv);
    }

    let ix_min = (u_min / sx).floor() as i64;
    let ix_max = (u_max / sx).ceil() as i64;
    let iy_min = (v_min / sy).floor() as i64;
    let iy_max = (v_max / sy).ceil() as i64;

    let count_x = (ix_max - ix_min + 1).max(0) as usize;
    let count_y = (iy_max - iy_min + 1).max(0) as usize;
    let step_x = count_x.div_ceil(MAX_LINES_PER_AXIS).max(1) as i64;
    let step_y = count_y.div_ceil(MAX_LINES_PER_AXIS).max(1) as i64;

    let eff_sx_mm = sx * step_x as f64;
    let eff_sy_mm = sy * step_y as f64;
    let eff_sx_px = (eff_sx_mm / mm_per_px) as f32;
    let eff_sy_px = (eff_sy_mm / mm_per_px) as f32;

    match settings.style {
        GridStyle::Lines => {
            let mut ix = snap_start(ix_min, step_x);
            while ix <= ix_max {
                let off_u = ix as f64 * sx;
                let p0 = (origin_mm.0 + off_u * u.0, origin_mm.1 + off_u * u.1);
                if let Some((t0, t1)) = clip_line_to_rect(p0, v, clip) {
                    out.line(
                        (p0.0 + t0 * v.0, p0.1 + t0 * v.1),
                        (p0.0 + t1 * v.0, p0.1 + t1 * v.1),
                        color,
                        settings.thickness_px,
                        StrokePattern::Solid,
                    );
                }
                ix += step_x;
            }
            let mut iy = snap_start(iy_min, step_y);
            while iy <= iy_max {
                let off_v = iy as f64 * sy;
                let p0 = (origin_mm.0 + off_v * v.0, origin_mm.1 + off_v * v.1);
                if let Some((t0, t1)) = clip_line_to_rect(p0, u, clip) {
                    out.line(
                        (p0.0 + t0 * u.0, p0.1 + t0 * u.1),
                        (p0.0 + t1 * u.0, p0.1 + t1 * u.1),
                        color,
                        settings.thickness_px,
                        StrokePattern::Solid,
                    );
                }
                iy += step_y;
            }
        }
        GridStyle::Dots => {
            let pattern = StrokePattern::Dotted {
                step_px: eff_sx_px.max(1.0),
            };
            let mut iy = snap_start(iy_min, step_y);
            while iy <= iy_max {
                let off_v = iy as f64 * sy;
                let p0 = (origin_mm.0 + off_v * v.0, origin_mm.1 + off_v * v.1);
                if let Some((t0, t1)) = clip_line_to_rect(p0, u, clip) {
                    let kx0 = (t0 / eff_sx_mm).ceil() as i64;
                    let kx1 = (t1 / eff_sx_mm).floor() as i64;
                    if kx0 <= kx1 {
                        let d0 = kx0 as f64 * eff_sx_mm;
                        let d1 = kx1 as f64 * eff_sx_mm;
                        out.line(
                            (p0.0 + d0 * u.0, p0.1 + d0 * u.1),
                            (p0.0 + d1 * u.0, p0.1 + d1 * u.1),
                            color,
                            settings.thickness_px,
                            pattern,
                        );
                    }
                }
                iy += step_y;
            }
        }
        GridStyle::Crosses => {
            let arm_px = 3.0_f32.min(eff_sx_px.min(eff_sy_px) * 0.35).max(1.0);
            let arm_mm = f64::from(arm_px) * mm_per_px;
            let pat_x = StrokePattern::Dashed {
                dash_px: 2.0 * arm_px,
                gap_px: (eff_sx_px - 2.0 * arm_px).max(0.5),
            };
            let pat_y = StrokePattern::Dashed {
                dash_px: 2.0 * arm_px,
                gap_px: (eff_sy_px - 2.0 * arm_px).max(0.5),
            };

            let mut iy = snap_start(iy_min, step_y);
            while iy <= iy_max {
                let off_v = iy as f64 * sy;
                let p0 = (origin_mm.0 + off_v * v.0, origin_mm.1 + off_v * v.1);
                if let Some((t0, t1)) = clip_line_to_rect(p0, u, clip) {
                    let kx0 = (t0 / eff_sx_mm).ceil() as i64;
                    let kx1 = (t1 / eff_sx_mm).floor() as i64;
                    if kx0 <= kx1 {
                        let d0 = kx0 as f64 * eff_sx_mm - arm_mm;
                        let d1 = kx1 as f64 * eff_sx_mm + arm_mm;
                        out.line(
                            (p0.0 + d0 * u.0, p0.1 + d0 * u.1),
                            (p0.0 + d1 * u.0, p0.1 + d1 * u.1),
                            color,
                            settings.thickness_px,
                            pat_x,
                        );
                    }
                }
                iy += step_y;
            }

            let mut ix = snap_start(ix_min, step_x);
            while ix <= ix_max {
                let off_u = ix as f64 * sx;
                let p0 = (origin_mm.0 + off_u * u.0, origin_mm.1 + off_u * u.1);
                if let Some((t0, t1)) = clip_line_to_rect(p0, v, clip) {
                    let ky0 = (t0 / eff_sy_mm).ceil() as i64;
                    let ky1 = (t1 / eff_sy_mm).floor() as i64;
                    if ky0 <= ky1 {
                        let d0 = ky0 as f64 * eff_sy_mm - arm_mm;
                        let d1 = ky1 as f64 * eff_sy_mm + arm_mm;
                        out.line(
                            (p0.0 + d0 * v.0, p0.1 + d0 * v.1),
                            (p0.0 + d1 * v.0, p0.1 + d1 * v.1),
                            color,
                            settings.thickness_px,
                            pat_y,
                        );
                    }
                }
                ix += step_x;
            }
        }
    }
}

fn emit_polar_grid(
    out: &mut OverlayList,
    clip: MmRect,
    mm_per_px: f64,
    polar: &PolarGrid,
    settings: &GridSettings,
    color: OverlayColor,
) {
    let origin = (to_mm(polar.origin.x), to_mm(polar.origin.y));
    let radial_mm = to_mm(polar.radial_step);
    let radial_px = radial_mm / mm_per_px;
    if !radial_mm.is_finite() || radial_mm <= 0.0 || radial_px < settings.min_spacing_px {
        return;
    }
    let ang_deg = polar.angular_step_deg();
    if !ang_deg.is_finite() || ang_deg <= 0.0 {
        return;
    }

    let r_min = if clip.contains(origin.0, origin.1) {
        0.0
    } else {
        let cx = origin.0.clamp(clip.min_x, clip.max_x);
        let cy = origin.1.clamp(clip.min_y, clip.max_y);
        ((origin.0 - cx).powi(2) + (origin.1 - cy).powi(2)).sqrt()
    };
    let r_max = clip
        .corners()
        .iter()
        .map(|&(cx, cy)| ((cx - origin.0).powi(2) + (cy - origin.1).powi(2)).sqrt())
        .fold(0.0_f64, f64::max);

    let k_min = (r_min / radial_mm).ceil().max(1.0) as usize;
    let k_max = (r_max / radial_mm).floor().max(0.0) as usize;
    let num_rings = k_max.saturating_sub(k_min) + usize::from(k_max >= k_min);
    let step_r = num_rings.div_ceil(MAX_POLAR_RINGS).max(1);

    let total_rays = (360.0 / ang_deg).ceil().max(1.0) as usize;
    let step_a = total_rays.div_ceil(MAX_POLAR_RAYS).max(1);

    match settings.style {
        GridStyle::Lines => {
            for k in (k_min..=k_max).step_by(step_r) {
                let r = k as f64 * radial_mm;
                out.push(OverlayPrimitive::Circle {
                    center_mm: origin,
                    radius_mm: r,
                    stroke: Some(color),
                    fill: None,
                    width_px: settings.thickness_px,
                    pattern: StrokePattern::Solid,
                });
            }
            for a_idx in (0..total_rays).step_by(step_a) {
                let theta = (a_idx as f64 * ang_deg).to_radians();
                let dir = (theta.cos(), theta.sin());
                if let Some((t0, t1)) = clip_line_to_rect(origin, dir, clip) {
                    let s0 = t0.max(0.0);
                    if s0 < t1 {
                        out.line(
                            (origin.0 + s0 * dir.0, origin.1 + s0 * dir.1),
                            (origin.0 + t1 * dir.0, origin.1 + t1 * dir.1),
                            color,
                            settings.thickness_px,
                            StrokePattern::Solid,
                        );
                    }
                }
            }
        }
        GridStyle::Dots | GridStyle::Crosses => {
            if k_max < k_min {
                return;
            }
            // Bound total markers strictly by decimating rings/rays before the loops,
            // so rings are never truncated partway through and prior overlays never starve polar.
            // Count only rays that intersect the visible clip rect so a small off-origin wedge
            // does not over-decimate rings.
            let ring_count = ((k_max - k_min) / step_r) + 1;
            let visible_ray_count = (0..total_rays)
                .step_by(step_a)
                .filter(|&a_idx| {
                    let theta = (a_idx as f64 * ang_deg).to_radians();
                    let dir = (theta.cos(), theta.sin());
                    clip_line_to_rect(origin, dir, clip)
                        .is_some_and(|(t0, t1)| t1 > t0.max(0.0))
                })
                .count();
            if visible_ray_count == 0 {
                return;
            }
            let total_pts = ring_count.saturating_mul(visible_ray_count);
            let mut extra_r = 1usize;
            let mut extra_a = 1usize;
            if total_pts > MAX_POLAR_MARKERS {
                let ratio = total_pts as f64 / MAX_POLAR_MARKERS as f64;
                let sqrt_f = (ratio.sqrt().ceil() as usize).max(1);
                extra_r = sqrt_f.min(ring_count.max(1));
                extra_a = sqrt_f.min(visible_ray_count.max(1));
                while ring_count
                    .div_ceil(extra_r)
                    .saturating_mul(visible_ray_count.div_ceil(extra_a))
                    > MAX_POLAR_MARKERS
                {
                    if ring_count.div_ceil(extra_r) >= visible_ray_count.div_ceil(extra_a) {
                        extra_r += 1;
                    } else {
                        extra_a += 1;
                    }
                }
            }
            let eff_step_r = step_r.saturating_mul(extra_r);
            let eff_step_a = step_a.saturating_mul(extra_a);

            let arm_mm = 3.0 * mm_per_px;
            let dot_r_mm = (f64::from(settings.thickness_px) * 0.5 * mm_per_px).max(0.01);
            let mut markers = 0usize;

            for k in (k_min..=k_max).step_by(eff_step_r) {
                let r = k as f64 * radial_mm;
                for a_idx in (0..total_rays).step_by(eff_step_a) {
                    if markers >= MAX_POLAR_MARKERS {
                        return;
                    }
                    let theta = (a_idx as f64 * ang_deg).to_radians();
                    let px = origin.0 + r * theta.cos();
                    let py = origin.1 + r * theta.sin();
                    if !clip.contains(px, py) {
                        continue;
                    }
                    markers += 1;
                    if settings.style == GridStyle::Dots {
                        out.push(OverlayPrimitive::Circle {
                            center_mm: (px, py),
                            radius_mm: dot_r_mm,
                            stroke: None,
                            fill: Some(color),
                            width_px: settings.thickness_px,
                            pattern: StrokePattern::Solid,
                        });
                    } else {
                        out.line(
                            (px - arm_mm, py),
                            (px + arm_mm, py),
                            color,
                            settings.thickness_px,
                            StrokePattern::Solid,
                        );
                        out.line(
                            (px, py - arm_mm),
                            (px, py + arm_mm),
                            color,
                            settings.thickness_px,
                            StrokePattern::Solid,
                        );
                    }
                }
            }
        }
    }
}

fn emit_board_grid(
    out: &mut OverlayList,
    clip: MmRect,
    mm_per_px: f64,
    grid: &Grid,
    settings: &GridSettings,
    color: OverlayColor,
) {
    match grid.kind {
        GridKind::Cartesian => emit_cartesian_grid(
            out,
            clip,
            mm_per_px,
            (to_mm(grid.origin.x), to_mm(grid.origin.y)),
            (to_mm(grid.spacing_x), to_mm(grid.spacing_y)),
            0.0,
            settings,
            color,
        ),
        GridKind::Polar => {
            if let Ok(pg) = PolarGrid::from_grid(grid) {
                emit_polar_grid(out, clip, mm_per_px, &pg, settings, color);
            }
        }
    }
}

fn emit_local_cartesian(
    out: &mut OverlayList,
    clip: MmRect,
    mm_per_px: f64,
    local: &LocalCartesianGrid,
    settings: &GridSettings,
    color: OverlayColor,
) {
    emit_cartesian_grid(
        out,
        clip,
        mm_per_px,
        (to_mm(local.origin.x), to_mm(local.origin.y)),
        (to_mm(local.spacing_x), to_mm(local.spacing_y)),
        local.rotation_deg().to_radians(),
        settings,
        color,
    );
}

impl OverlayProvider for GridProvider {
    fn build(&self, snapshot: &Snapshot, editor: &EditorState, view: &View, out: &mut OverlayList) {
        if !editor.grid_visible() {
            return;
        }
        let Some(view_rect) = MmRect::from_view(view) else {
            return;
        };
        let mm_per_px = view.mm_per_px().abs();
        if !mm_per_px.is_finite() || mm_per_px <= 0.0 {
            return;
        }

        let settings = self.settings.get();
        let color: OverlayColor = OverlayToken::Grid.into();

        if let Some(active) = snapshot.board.grids.active_grid() {
            emit_board_grid(out, view_rect, mm_per_px, active, &settings, color);
        }

        for regional in editor.regional_grids().iter() {
            let reg_rect = MmRect {
                min_x: to_mm(regional.region.min.x),
                min_y: to_mm(regional.region.min.y),
                max_x: to_mm(regional.region.max.x),
                max_y: to_mm(regional.region.max.y),
            };
            let Some(clip) = view_rect.intersect(reg_rect) else {
                continue;
            };
            match &regional.kind {
                RegionalGridKind::Cartesian(local) => {
                    emit_local_cartesian(out, clip, mm_per_px, local, &settings, color);
                }
                RegionalGridKind::Polar(polar) => {
                    emit_polar_grid(out, clip, mm_per_px, polar, &settings, color);
                }
            }
        }
    }
}
