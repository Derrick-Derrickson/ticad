//! Zone fill cleanup: island removal (REQ_RTE_140) and minimum-width opening (REQ_RTE_141).
//!
//! [`is_island`] tests direct contact with non-fill, non-hole-only copper of the zone's net (it
//! does not chain through other same-net fills; `ticad-drc`'s `isolated_copper` check uses
//! `ticad_conn::compute` cluster connectivity so touching same-net fills count as connected,
//! matching KiCad).

use ticad_geom::par::{Cancelled, TaskCtx};
use ticad_geom::poly::{self, Join, Polys, Rule};
use ticad_geom::prim::P;
use ticad_geom::{CopperIndex, Prim};
use ticad_model::{LayerId, Point, Rect, Zone};

use crate::{rect_ring, tree_merge};

/// Per-zone island removal mode (`Zone::island_removal` / `Zone::min_island_area`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum IslandRemovalMode {
    /// Remove every isolated fill region (`island_removal == 0`).
    Always,
    /// Keep all isolated fill regions (`island_removal == 1`).
    Never,
    /// Remove isolated fill regions whose area is below this threshold in mm² (`island_removal == 2`).
    BelowArea(f64),
}

/// Returns the [`IslandRemovalMode`] configured on `z`.
pub fn island_removal_mode(z: &Zone) -> IslandRemovalMode {
    match z.island_removal {
        1 => IslandRemovalMode::Never,
        2 => IslandRemovalMode::BelowArea(z.min_island_area),
        _ => IslandRemovalMode::Always,
    }
}

/// Returns `true` when the fill region `(outer, holes)` on layer `l` has no connection to the
/// zone `z`'s net. Zones with no net (`z.net.is_none()`) have no islands.
pub fn is_island(idx: &CopperIndex, z: &Zone, l: LayerId, region: (&[P], &[Vec<P>])) -> bool {
    if z.net.is_none() {
        return false;
    }
    let ob = outer_box(region.0);
    let ids = idx.query_items(l, &ob);
    is_island_among(idx, z, region, &ids)
}

/// The box of an island's outer ring, as `is_island` queries the index with it.
fn outer_box(outer: &[P]) -> Rect {
    let mut ob = Rect::EMPTY;
    for p in outer {
        ob.add_point(Point::new(p.x as i64, p.y as i64));
    }
    ob
}

/// [`is_island`] with the items that may touch the region already found (`ids`: the index's items
/// for the region's box). Only the same-net, non-fill ones among them are looked at.
fn is_island_among(idx: &CopperIndex, z: &Zone, region: (&[P], &[Vec<P>]), ids: &[u32]) -> bool {
    let (outer, holes) = region;
    let connected = ids.iter().any(|&j| {
        let it = &idx.items[j as usize];
        if it.fill.is_some() || !(it.net == z.net || it.has_net(z.net)) {
            return false;
        }
        it.prims.iter().any(|pr| {
            let a = pr.anchor();
            let inside = ticad_geom::prim::pt_in_poly(a, outer) && !holes.iter().any(|h| ticad_geom::prim::pt_in_poly(a, h));
            if it.hole_only {
                inside
            } else {
                inside || ticad_geom::prim::gap(pr, &Prim::Poly { pts: outer.to_vec() }) <= 0.0
            }
        })
    });
    !connected
}

/// Removes isolated fill islands from `fill` according to `z`'s [`island_removal_mode`].
pub fn remove_islands(idx: &CopperIndex, z: &Zone, l: LayerId, fill: Polys) -> Polys {
    remove_islands_with(idx, z, l, fill, None)
}

/// [`remove_islands`] with the items that may touch each island found by the
/// [`IslandProbe`](crate::gpu_stage::IslandProbe) stage through `gpu` (`None`: the CPU path).
/// The kept islands and their order are the same either way.
pub fn remove_islands_with(idx: &CopperIndex, z: &Zone, l: LayerId, fill: Polys, gpu: Option<&ticad_gpu::Dispatch>) -> Polys {
    let mode = island_removal_mode(z);
    if z.net.is_none() || mode == IslandRemovalMode::Never {
        return fill;
    }
    let islands = poly::islands(&fill);
    let probe = crate::gpu_stage::IslandProbe { idx, net: z.net, layer: l };
    let near = gpu.map(|_| probe.items(gpu, &islands.iter().map(|(outer, _)| outer_box(outer)).collect::<Vec<_>>()));
    let mut keep: Vec<Vec<P>> = Vec::new();
    for (k, (outer, holes)) in islands.into_iter().enumerate() {
        let island = |outer: &[P], holes: &[Vec<P>]| match &near {
            Some(n) => is_island_among(idx, z, (outer, holes), &n[k]),
            None => is_island(idx, z, l, (outer, holes)),
        };
        let keep_region = match mode {
            IslandRemovalMode::Never => true,
            IslandRemovalMode::Always => !island(&outer, &holes),
            IslandRemovalMode::BelowArea(min_area) => !island(&outer, &holes) || poly::ring_area(&outer).abs() / 1e12 >= min_area,
        };
        if keep_region {
            keep.push(outer);
            keep.extend(holes);
        }
    }
    Polys::from(keep)
}

/// Morphological opening of `fill` (deflate by `half`, then inflate by `half`): removes regions and
/// necks narrower than `2 * half` (the zone's `min_thickness`).
pub(crate) fn open_plain(fill: Polys, half: f64) -> Polys {
    let d = poly::offset(fill, -half, Join::Round);
    poly::offset(d, half, Join::Round)
}

/// Most vertices of the fill that one tile of [`open_plan`] is meant to take. The round joins of
/// the opening turn each corner into many arc points, so a tile's work grows much faster than its
/// vertex count: at 75 a reference-board tile took 20 to 35 ms, at 15 about 1 ms of CPU (T1.158
/// review: the scheduler's tasks must stay well under 50 ms).
const OPEN_STRIP_VERTICES: usize = 15;
/// Most tiles [`open_plan`] cuts a fill into (the reference board's layers take about 3000).
const OPEN_STRIPS_MAX: usize = 4096;

/// Fills with more vertices than this have their opened tiles simplified (see [`open_strip`]).
const SIMPLIFY_ABOVE: usize = 22_000;
/// Tolerance of that simplification, in nm. The fill only shrinks by it, never grows.
const SIMPLIFY_TOL: f64 = 2_000.0;

/// A fill's opening cut into 2D tiles: the data each tile task reads.
pub(crate) struct OpenStrips {
    half: f64,
    margin: i64,
    simplify_tol: f64,
    /// `(min_x, max_x, min_y, max_y, pts)` for every ring of the fill.
    rings: Vec<(f64, f64, f64, f64, Vec<P>)>,
    pub(crate) strips: Vec<Rect>,
    rows: usize,
    cols: usize,
}

/// The plan of the morphological opening of `fill` (deflate by `half`, then inflate by `half`: it
/// removes the necks thinner than twice `half`), computed in 2D tiles. The opening at a point
/// depends only on the fill within twice `half` of it, so each tile ([`open_strip`]) opens the
/// part of the fill within a margin of it and keeps its own box; the boxes share their edges and
/// are united in a pairwise tree. The cut lines are the quantiles of the vertex coordinates, so
/// that each tile holds about the same number of vertices. `Err` holds the plain opening, for a
/// fill too small to be worth cutting.
pub(crate) fn open_plan(fill: Polys, half: f64) -> Result<OpenStrips, Polys> {
    // The opening at a point depends on the fill within twice `half` of it (the deflate reaches
    // `half` and the inflate another `half`); 30 um more covers the arc approximation.
    let margin = (half * 2.0).ceil() as i64 + 30_000;
    let mut rings: Vec<(f64, f64, f64, f64, Vec<P>)> = Vec::new();
    let mut xs: Vec<f64> = Vec::new();
    let mut ys: Vec<f64> = Vec::new();
    for r in fill.rings() {
        let (mut x0, mut x1, mut y0, mut y1) =
            (f64::INFINITY, f64::NEG_INFINITY, f64::INFINITY, f64::NEG_INFINITY);
        for p in &r {
            x0 = x0.min(p.x);
            x1 = x1.max(p.x);
            y0 = y0.min(p.y);
            y1 = y1.max(p.y);
            xs.push(p.x);
            ys.push(p.y);
        }
        rings.push((x0, x1, y0, y1, r));
    }
    if ys.is_empty() {
        return Err(fill);
    }
    xs.sort_by(f64::total_cmp);
    ys.sort_by(f64::total_cmp);
    let k = (ys.len() / OPEN_STRIP_VERTICES).clamp(1, OPEN_STRIPS_MAX);
    let nx = (k as f64).sqrt().ceil() as usize;
    let ny = k.div_ceil(nx);
    let mut x_cuts: Vec<i64> = (1..nx).map(|i| xs[i * xs.len() / nx].floor() as i64).collect();
    x_cuts.dedup();
    let mut y_cuts: Vec<i64> = (1..ny).map(|i| ys[i * ys.len() / ny].floor() as i64).collect();
    y_cuts.dedup();
    let (x0, x1) = (xs[0].floor() as i64 - margin, xs[xs.len() - 1].ceil() as i64 + margin);
    let (y0, y1) = (ys[0].floor() as i64 - margin, ys[ys.len() - 1].ceil() as i64 + margin);
    let x_bounds: Vec<i64> = std::iter::once(x0)
        .chain(x_cuts.into_iter().filter(|&c| c > x0 && c < x1))
        .chain(std::iter::once(x1))
        .collect();
    let y_bounds: Vec<i64> = std::iter::once(y0)
        .chain(y_cuts.into_iter().filter(|&c| c > y0 && c < y1))
        .chain(std::iter::once(y1))
        .collect();
    let cols = x_bounds.len() - 1;
    let rows = y_bounds.len() - 1;
    let mut strips: Vec<Rect> = Vec::with_capacity(rows * cols);
    for yw in y_bounds.windows(2) {
        for xw in x_bounds.windows(2) {
            strips.push(Rect {
                min: ticad_model::Point::new(xw[0], yw[0]),
                max: ticad_model::Point::new(xw[1], yw[1]),
            });
        }
    }
    if strips.len() < 2 {
        // Too little fill to be worth cutting: the plain opening.
        return Err(open_plain(fill, half));
    }
    // A large fill's tiles are simplified (by at most 2 um, and only ever inward: see
    // `open_strip`) so the merges of their round-join arcs stay short tasks.
    let simplify_tol = if ys.len() > SIMPLIFY_ABOVE { SIMPLIFY_TOL } else { 0.0 };
    Ok(OpenStrips { half, margin, simplify_tol, rings, strips, rows, cols })
}

/// Ramer-Douglas-Peucker simplification of a closed ring with tolerance `tol` nm. The vertices
/// for which `pinned` is true are always kept (a tile keeps the vertices on its border, so the
/// pieces of neighbouring tiles still meet exactly on their shared edge). The result is NOT a
/// subset of the ring's region: a chord across a concave run (where the fill wraps around a
/// knockout) cuts up to `tol` into the knockout, so [`open_strip`] intersects the simplified
/// rings with the exact piece and keeps only the part inside both.
fn simplify_ring(pts: &[P], tol: f64, pinned: impl Fn(P) -> bool) -> Vec<P> {
    let n = pts.len();
    if n <= 4 {
        return pts.to_vec();
    }
    let tol2 = tol * tol;
    let norm2 = |v: P| v.dot(v);
    let mut anchors: Vec<usize> = (0..n).filter(|&i| pinned(pts[i])).collect();
    if anchors.len() < 2 {
        let a = anchors.first().copied().unwrap_or(0);
        let far = (0..n)
            .max_by(|&i, &j| norm2(pts[i].sub(pts[a])).total_cmp(&norm2(pts[j].sub(pts[a]))))
            .unwrap();
        anchors = if far == a { vec![a] } else { vec![a.min(far), a.max(far)] };
    }
    let mut keep = vec![false; n];
    for &a in &anchors {
        keep[a] = true;
    }
    // Indices run past `n` on the closing span and are taken modulo `n`.
    let mut stack: Vec<(usize, usize)> = anchors.windows(2).map(|w| (w[0], w[1])).collect();
    stack.push((anchors[anchors.len() - 1], anchors[0] + n));
    while let Some((lo, hi)) = stack.pop() {
        if hi <= lo + 1 {
            continue;
        }
        let a = pts[lo % n];
        let b = pts[hi % n];
        let ab = b.sub(a);
        let ab2 = norm2(ab);
        let mut best_i = None;
        let mut best_d2 = tol2;
        for i in lo + 1..hi {
            let p = pts[i % n];
            let d2 = if ab2 == 0.0 {
                norm2(p.sub(a))
            } else {
                let t = (p.sub(a).dot(ab) / ab2).clamp(0.0, 1.0);
                norm2(p.sub(a.add(ab.mul(t))))
            };
            if d2 > best_d2 {
                best_d2 = d2;
                best_i = Some(i);
            }
        }
        if let Some(i) = best_i {
            keep[i % n] = true;
            stack.push((lo, i));
            stack.push((i, hi));
        }
    }
    pts.iter().zip(keep).filter_map(|(&p, k)| k.then_some(p)).collect()
}

/// Tile `i` of an opening plan: the part of the opened fill inside the tile.
pub(crate) fn open_strip(plan: &OpenStrips, i: usize) -> Polys {
    let (s, margin, half) = (&plan.strips[i], plan.margin, plan.half);
    let window = Rect {
        min: ticad_model::Point::new(s.min.x - margin, s.min.y - margin),
        max: ticad_model::Point::new(s.max.x + margin, s.max.y + margin),
    };
    let (x0, x1, y0, y1) =
        (window.min.x as f64, window.max.x as f64, window.min.y as f64, window.max.y as f64);
    let near: Vec<Vec<P>> = plan
        .rings
        .iter()
        .filter(|(lx, hx, ly, hy, _)| *hx >= x0 && *lx <= x1 && *hy >= y0 && *ly <= y1)
        .map(|(_, _, _, _, r)| r.clone())
        .collect();
    if near.is_empty() {
        return Polys::new();
    }
    let part = poly::intersection(Polys::from(near), Polys::ring(&rect_ring(window)), Rule::NonZero);
    let opened = open_plain(part, half);
    let piece = poly::intersection(opened, Polys::ring(&rect_ring(*s)), Rule::NonZero);
    if plan.simplify_tol <= 0.0 {
        return piece;
    }
    // Fewer vertices for the merges, never more fill: the simplified rings are intersected with
    // the exact piece, so the result lies inside it and the fill only ever moves away from the
    // knockouts (T1.158 review). Where a chord is inside the piece (a convex run: the round
    // joins of the opening) it is kept; where it would cut into a knockout (a concave run) the
    // piece's own edges are kept.
    let (tx0, tx1, ty0, ty1) = (s.min.x as f64, s.max.x as f64, s.min.y as f64, s.max.y as f64);
    let on_border = |p: P| p.x == tx0 || p.x == tx1 || p.y == ty0 || p.y == ty1;
    let simple: Vec<Vec<P>> = piece
        .rings()
        .into_iter()
        .map(|r| simplify_ring(&r, plan.simplify_tol, on_border))
        .filter(|r| r.len() >= 3)
        .collect();
    poly::intersection(Polys::from(simple), piece, Rule::NonZero)
}

/// Pairwise tree union of each unit's open tiles (`pieces[u]` in tile order, for the units with a
/// plan): columns are merged within each row first, then rows, so pairs are always adjacent
/// rectangles and never wrap across row boundaries. One empty set per unit without a plan.
pub(crate) fn merge_open_tiles(
    plans: &[Option<&OpenStrips>],
    mut pieces: Vec<Vec<(Rect, Polys)>>,
    ctx: &dyn TaskCtx,
) -> Result<Vec<Polys>, Cancelled> {
    let total_rows: usize = plans.iter().map(|o| o.map_or(0, |o| o.rows)).sum();
    let mut row_buckets: Vec<Vec<(Rect, Polys)>> = vec![Vec::new(); total_rows];
    let mut unit_row_range: Vec<std::ops::Range<usize>> = Vec::with_capacity(plans.len());
    let mut r_off = 0;
    for (plan, unit_pieces) in plans.iter().zip(&mut pieces) {
        if let Some(plan) = plan {
            let r_end = r_off + plan.rows;
            for (idx, piece) in std::mem::take(unit_pieces).into_iter().enumerate() {
                let row = idx / plan.cols;
                row_buckets[r_off + row].push(piece);
            }
            unit_row_range.push(r_off..r_end);
            r_off = r_end;
        } else {
            unit_row_range.push(r_off..r_off);
        }
    }
    let mut merged_rows: Vec<Option<Polys>> = tree_merge(row_buckets, ctx)?.into_iter().map(Some).collect();
    let mut per_unit: Vec<Vec<(Rect, Polys)>> = vec![Vec::new(); plans.len()];
    for (ui, (plan, rr)) in plans.iter().zip(unit_row_range).enumerate() {
        if let Some(plan) = plan {
            for (ri, r_idx) in rr.enumerate() {
                let y0 = plan.strips[ri * plan.cols].min.y;
                let y1 = plan.strips[ri * plan.cols].max.y;
                let x0 = plan.strips[ri * plan.cols].min.x;
                let x1 = plan.strips[ri * plan.cols + plan.cols - 1].max.x;
                let rect = Rect { min: Point::new(x0, y0), max: Point::new(x1, y1) };
                per_unit[ui].push((rect, merged_rows[r_idx].take().expect("one row each")));
            }
        }
    }
    tree_merge(per_unit, ctx)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::{area, big_holed_fill, normal_rings, MM};
    use ticad_geom::par::NoCtx;

    // T1.158 review: the opened tiles of a large fill are simplified by up to 2 um. The merged
    // fill must lie inside the exact (unsimplified, untiled) opening, so it never comes closer to
    // the knockouts; the tiles must still meet (no gaps along the seams).
    #[test]
    fn simplified_opening_never_grows_the_fill() {
        let (fill, knock) = big_holed_fill();
        let n: usize = fill.rings().iter().map(|r| r.len()).sum();
        assert!(n > SIMPLIFY_ABOVE, "the fill must be simplified: {n} vertices");
        let half = 0.05 * MM;
        let exact = open_plain(fill.clone(), half);
        let plan = open_plan(fill, half).ok().expect("a tiled plan");
        assert!(plan.simplify_tol > 0.0);
        let pieces: Vec<(Rect, Polys)> =
            (0..plan.strips.len()).map(|i| (plan.strips[i], open_strip(&plan, i))).collect();
        let tiled = merge_open_tiles(&[Some(&plan)], vec![pieces], &NoCtx).unwrap().pop().unwrap();
        let tiled_n: usize = tiled.rings().iter().map(|r| r.len()).sum();
        let exact_n: usize = exact.rings().iter().map(|r| r.len()).sum();
        assert!(tiled_n < exact_n, "the simplification must remove vertices: {tiled_n} of {exact_n}");
        // Inside the exact opening: at most rounding (half a nm) along the edges.
        let grown: f64 = poly::difference(tiled.clone(), exact.clone(), Rule::NonZero)
            .rings()
            .iter()
            .map(|r| poly::ring_area(r).abs())
            .sum();
        let perimeter: f64 = exact
            .rings()
            .iter()
            .map(|r| {
                (0..r.len())
                    .map(|i| r[(i + 1) % r.len()].sub(r[i]).dot(r[(i + 1) % r.len()].sub(r[i])).sqrt())
                    .sum::<f64>()
            })
            .sum();
        assert!(
            grown <= perimeter * 1.0,
            "the tiled fill grows past the exact opening by {grown} nm2 (perimeter {perimeter} nm)"
        );
        // No deeper into the knockouts than the exact opening goes (its arc tolerance).
        let into = |p: &Polys| -> f64 {
            poly::intersection(p.clone(), knock.clone(), Rule::NonZero)
                .rings()
                .iter()
                .map(|r| poly::ring_area(r).abs())
                .sum()
        };
        let (into_t, into_e) = (into(&tiled), into(&exact));
        assert!(
            into_t <= into_e + perimeter * 1.0,
            "the tiled fill enters the knockouts by {into_t} nm2, the exact opening by {into_e}"
        );
        // It shrinks by at most the tolerance along the edges, and leaves no gap along a seam.
        let lost = area(&exact) - area(&tiled);
        assert!(
            lost >= 0.0 && lost <= perimeter * SIMPLIFY_TOL,
            "lost {lost} nm2 for perimeter {perimeter} nm"
        );
        assert_eq!(tiled.rings().len(), exact.rings().len(), "same islands and holes");
    }

    // T1.158 review: the merges of a tall fill's tiles stitch along their seams (`union_seam`)
    // above 2000 seam vertices instead of a Clipper union. On a fill well over that, the stitched
    // fill must be the same rings and area as a plain union of the same tiles.
    #[test]
    fn stitched_tile_merge_matches_plain_union() {
        let (fill, _) = big_holed_fill();
        let plan = open_plan(fill, 0.05 * MM).ok().expect("a tiled plan");
        let pieces: Vec<(Rect, Polys)> =
            (0..plan.strips.len()).map(|i| (plan.strips[i], open_strip(&plan, i))).collect();
        let mut all = Polys::new();
        for (_, p) in &pieces {
            all.extend(p.clone());
        }
        let plain = poly::union_all(all);
        let tiled = merge_open_tiles(&[Some(&plan)], vec![pieces], &NoCtx).unwrap().pop().unwrap();
        // The last merges see the whole outer ring of the fill: far above the 2000-vertex switch.
        let outer = plain.rings().iter().map(|r| r.len()).max().unwrap();
        assert!(outer > 2000, "the merge must reach the seam stitch: {outer}");
        assert!(
            (area(&tiled) - area(&plain)).abs() <= area(&plain) * 1e-12,
            "area {} vs {}",
            area(&tiled),
            area(&plain)
        );
        assert_eq!(normal_rings(&tiled), normal_rings(&plain));
    }
}
