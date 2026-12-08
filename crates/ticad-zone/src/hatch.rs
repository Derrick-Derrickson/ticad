//! Hatched zone fill generation (T2.459, REQ_RTE_142, ARCH_ZONE_001).
//!
//! Intersects the solid fill with an orthogonal grid of lines of the configured width, gap,
//! orientation and offset, adds a solid copper border around the solid fill perimeter, and
//! preserves solid copper connections around `Full`-connected same-net pads and same-net vias.
//!
//! Note on KiCad rasterisation comparison (deferred):
//! - `hatch_style` currently reads only `Board::zone_fill_styles`; KiCad-native `(fill ...)`
//!   hatch fields (`(mode hatch)`, `(hatch_thickness ...)`, `(hatch_gap ...)`,
//!   `(hatch_orientation ...)`, `(hatch_min_hole_area ...)`) are not yet imported by
//!   `ticad-model`, so corpus boards with hatched zones still refill solid.
//! - KiCad also places hole squares starting at multiples of `pitch` (centring lines at
//!   `gap + width / 2 mod pitch`) and filters small holes via `hatch_min_hole_area`, whereas
//!   `hatch_grid` centres lines at `0 mod pitch`.

use ticad_geom::poly::{self, Join, Polys, Rule};
use ticad_geom::prim::P;
use ticad_model::board::{Board, Zone};
use ticad_model::defaults::{ZoneFillMode, ZoneFillStyle};
use ticad_model::numeric::UDEG_PER_DEG;

/// Returns the hatch fill style for `z` if its configured fill mode is [`ZoneFillMode::Hatch`].
pub fn hatch_style(b: &Board, z: &Zone) -> Option<ZoneFillStyle> {
    let style = b.zone_fill_styles.get(&z.uuid).copied()?;
    (style.fill_mode == ZoneFillMode::Hatch).then_some(style)
}

/// Apply hatched fill to `solid` using `style`, keeping a solid border of width
/// `style.hatch_width` and solid copper around `full_pads` (clipped to `solid`).
pub(crate) fn apply_hatch(solid: Polys, full_pads: &Polys, style: ZoneFillStyle) -> Polys {
    if solid.is_empty() || style.hatch_width <= 0 || style.hatch_gap <= 0 {
        return solid;
    }
    let Some((min_x, max_x, min_y, max_y)) = poly_bbox(&solid) else {
        return solid;
    };

    let width = style.hatch_width as f64;
    let gap = style.hatch_gap as f64;

    // 1. Solid border along the outer and inner boundaries (including thermal gap edges).
    let inner = poly::offset(solid.clone(), -width, Join::Round);
    let border = poly::difference(solid.clone(), inner, Rule::NonZero);

    // 2. Crosshatch grid intersected with the solid fill.
    let grid = hatch_grid(
        (min_x, max_x, min_y, max_y),
        width,
        gap,
        style.hatch_orientation,
        style.hatch_offset,
    );
    let hatched = poly::intersection(solid.clone(), grid, Rule::NonZero);

    // 3. Solid copper around Full-connected same-net pads, clipped to `solid`.
    let mut combined = border;
    combined.extend(hatched);
    if !full_pads.is_empty() {
        combined.extend(poly::intersection(solid, full_pads.clone(), Rule::NonZero));
    }
    poly::union_all(combined)
}

fn poly_bbox(p: &Polys) -> Option<(f64, f64, f64, f64)> {
    let (mut x0, mut x1, mut y0, mut y1) =
        (f64::INFINITY, f64::NEG_INFINITY, f64::INFINITY, f64::NEG_INFINITY);
    for ring in p.rings() {
        for pt in ring {
            x0 = x0.min(pt.x);
            x1 = x1.max(pt.x);
            y0 = y0.min(pt.y);
            y1 = y1.max(pt.y);
        }
    }
    x0.is_finite().then_some((x0, x1, y0, y1))
}

/// Build an orthogonal crosshatch grid covering `(min_x..=max_x, min_y..=max_y)` with the given
/// line `width`, `gap`, `orientation_udeg` (microdegrees, Y-down CCW), and `offset` (nm).
fn hatch_grid(
    (min_x, max_x, min_y, max_y): (f64, f64, f64, f64),
    width: f64,
    gap: f64,
    orientation_udeg: i64,
    offset: (i64, i64),
) -> Polys {
    let pitch = width + gap;
    let hw = width / 2.0;
    let (ox, oy) = (offset.0 as f64, offset.1 as f64);

    let rad = (orientation_udeg as f64 / UDEG_PER_DEG as f64).to_radians();
    let (sin_a, cos_a) = rad.sin_cos();
    // Matches `Point::rotated` convention (Y-down, positive = CCW).
    let (ux, uy) = (cos_a, -sin_a);
    let (vx, vy) = (sin_a, cos_a);

    let (mut s_min, mut s_max) = (f64::INFINITY, f64::NEG_INFINITY);
    let (mut t_min, mut t_max) = (f64::INFINITY, f64::NEG_INFINITY);
    for (x, y) in [(min_x, min_y), (max_x, min_y), (max_x, max_y), (min_x, max_y)] {
        let (dx, dy) = (x - ox, y - oy);
        let s = dx * ux + dy * uy;
        let t = dx * vx + dy * vy;
        s_min = s_min.min(s);
        s_max = s_max.max(s);
        t_min = t_min.min(t);
        t_max = t_max.max(t);
    }

    let pt = |s: f64, t: f64| P::new(ox + s * ux + t * vx, oy + s * uy + t * vy);

    let s_lo = s_min - pitch;
    let s_hi = s_max + pitch;
    let t_lo = t_min - pitch;
    let t_hi = t_max + pitch;

    let kt_min = ((t_min - hw) / pitch).floor() as i64;
    let kt_max = ((t_max + hw) / pitch).ceil() as i64;
    let ks_min = ((s_min - hw) / pitch).floor() as i64;
    let ks_max = ((s_max + hw) / pitch).ceil() as i64;

    let mut u_lines = Polys::new();
    for k in kt_min..=kt_max {
        let tc = k as f64 * pitch;
        u_lines.push_ring(&[
            pt(s_lo, tc - hw),
            pt(s_hi, tc - hw),
            pt(s_hi, tc + hw),
            pt(s_lo, tc + hw),
        ]);
    }

    let mut v_lines = Polys::new();
    for k in ks_min..=ks_max {
        let sc = k as f64 * pitch;
        v_lines.push_ring(&[
            pt(sc - hw, t_lo),
            pt(sc + hw, t_lo),
            pt(sc + hw, t_hi),
            pt(sc - hw, t_hi),
        ]);
    }

    poly::union(u_lines, v_lines, Rule::NonZero)
}
