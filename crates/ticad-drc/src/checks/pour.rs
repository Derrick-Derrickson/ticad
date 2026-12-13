//! Zone pour DRC checks: starved thermals (`starved_thermal`, REQ_RUL_098) and
//! isolated copper islands (`isolated_copper`, REQ_RUL_099).

use std::collections::HashSet;

use ticad_geom::par::{one_task, Cancelled, TaskCtx};
use ticad_geom::prim::P;
use ticad_geom::ItemRef;
use ticad_model::{Board, LayerId, Nm, PadKind, Point, Rect, ZoneConnection};

use crate::check::{Check, Ctx, Region, Registry, Unit};
use crate::{Severity, Violation};

/// Starved thermal reliefs on zone-connected pads.
pub struct StarvedThermalsCheck;

impl Check for StarvedThermalsCheck {
    fn id(&self) -> &'static str {
        "starved_thermal"
    }

    fn unit(&self) -> Unit {
        Unit::Board
    }

    fn run(&self, ctx: &Ctx<'_>, _scope: Region) -> Vec<Violation> {
        starved_thermals(ctx.board)
    }

    fn run_in(&self, ctx: &Ctx<'_>, _scope: Region) -> Result<Vec<Violation>, Cancelled> {
        one_task(ctx.task, || starved_thermals(ctx.board))
    }
}

/// Isolated copper fill islands with no electrical connection.
///
/// Uses [`ticad_conn::compute`] cluster connectivity: a fill region is flagged when its connected
/// cluster contains no non-fill, non-hole-only item. Unlike `ticad_zone::cleanup::is_island`
/// (which tests direct contact with non-fill items of the same net), cluster connectivity treats a
/// fill touching another same-net fill in a connected cluster as connected, matching KiCad (for
/// example on `One-Air-Max`, where 4 fills touch only other same-net fills and KiCad reports 0
/// `isolated_copper`).
pub struct IsolatedCopperCheck;

impl Check for IsolatedCopperCheck {
    fn id(&self) -> &'static str {
        "isolated_copper"
    }

    fn unit(&self) -> Unit {
        Unit::Board
    }

    fn run(&self, ctx: &Ctx<'_>, scope: Region) -> Vec<Violation> {
        self.run_in(ctx, scope).expect("no cancellation")
    }

    fn run_in(&self, ctx: &Ctx<'_>, scope: Region) -> Result<Vec<Violation>, Cancelled> {
        isolated_copper_in(ctx.board, ctx.index, ctx.conn, scope, ctx.task)
    }
}

/// Registers zone pour DRC checks.
pub fn register(reg: &mut Registry) {
    reg.register(StarvedThermalsCheck);
    reg.register(IsolatedCopperCheck);
}

fn isolated_copper_in(
    b: &Board,
    idx: &ticad_geom::CopperIndex,
    precomputed: Option<&ticad_conn::Connectivity>,
    scope: Region,
    task: &dyn TaskCtx,
) -> Result<Vec<Violation>, Cancelled> {
    if !b.zones.iter().any(|z| !z.fills.is_empty()) {
        return Ok(Vec::new());
    }
    let owned_conn;
    let conn = match precomputed {
        Some(c) => c,
        None => {
            owned_conn = if task.scheduled() {
                ticad_conn::compute_in(b, idx, task)?
            } else {
                ticad_conn::compute(b, idx)
            };
            &owned_conn
        }
    };
    let mut connected_clusters = HashSet::new();
    for (i, it) in idx.items.iter().enumerate() {
        if it.fill.is_none() && !it.hole_only {
            connected_clusters.insert(conn.cluster[i]);
        }
    }

    let thieving: HashSet<&str> = b
        .generated
        .iter()
        .filter(|g| g.kind == "thieving")
        .flat_map(|g| g.members.iter().map(String::as_str))
        .collect();

    let mut out = Vec::new();
    for (i, it) in idx.items.iter().enumerate() {
        let ItemRef::ZoneFill { zone, fill } = it.item else {
            continue;
        };
        if it.net.is_none() || connected_clusters.contains(&conn.cluster[i]) {
            continue;
        }
        let Some(z) = b.zones.nth(zone as usize) else {
            continue;
        };
        if thieving.contains(z.uuid.as_str()) {
            continue;
        }
        let Some((l, pts)) = z.fills.get(fill as usize) else {
            continue;
        };
        if pts.is_empty() {
            continue;
        }
        if let Some(region) = scope
            && !region.contains(pts[0])
        {
            continue;
        }
        out.push(
            Violation::new(
                b,
                "isolated_copper",
                "isolated copper",
                vec![it.item],
                pts[0],
                Some(*l),
                None,
                None,
            )
            .with_severity(Severity::Warning),
        );
    }
    Ok(out)
}

/// Thermal reliefs with too few spokes ("starved"), as KiCad checks them: for a pad joined
/// to a zone by thermal relief, count the places where the zone fill crosses the pad outline
/// grown by half the thermal gap (only spokes cross there; 2 crossings per spoke), plus
/// same-net tracks with one end in that outline and the other in the fill. Fewer than 2 is
/// starved; pads the fill does not reach at all are left to the unconnected check.
pub fn starved_thermals(b: &Board) -> Vec<Violation> {
    let min_spokes = b.rules.min_resolved_spokes as usize;
    if min_spokes == 0 {
        return Vec::new();
    }
    let mut out = Vec::new();
    for (zi, z) in b.zones.iter().enumerate() {
        if z.keepout.is_some() || z.net.is_none() {
            continue;
        }
        type ZoneFillGeom<'a> = (usize, LayerId, &'a Vec<Point>, Rect, Vec<P>);
        let fills: Vec<ZoneFillGeom<'_>> = z
            .fills
            .iter()
            .enumerate()
            .filter(|(_, (_, pts))| pts.len() >= 3)
            .map(|(k, (l, pts))| {
                (
                    k,
                    *l,
                    pts,
                    pts.iter().fold(Rect::EMPTY, |r, p| r.union(&Rect::from_points(*p, *p))),
                    pts.iter().map(|q| P::from(*q)).collect(),
                )
            })
            .collect();
        for &l in fills
            .iter()
            .map(|f| &f.1)
            .collect::<std::collections::BTreeSet<_>>()
        {
            let layer_fills: Vec<&ZoneFillGeom<'_>> = fills.iter().filter(|f| f.1 == l).collect();
            let zb = layer_fills.iter().fold(Rect::EMPTY, |r, f| r.union(&f.3));
            for (fi, f) in b.footprints.iter().enumerate() {
                for (pi, p) in f.pads.iter().enumerate() {
                    if p.net != z.net
                        || p.kind == PadKind::NpThruHole
                        || p.kind.is_aperture_only()
                        || !p.layers.contains(l)
                        || !ticad_model::geom::pad_bbox(p).intersects(&zb)
                    {
                        continue;
                    }
                    let conn = match p.effective(f).zone_connect.unwrap_or(z.pad_connection) {
                        ZoneConnection::ThtThermal if p.kind == PadKind::ThruHole => {
                            ZoneConnection::Thermal
                        }
                        ZoneConnection::ThtThermal => ZoneConnection::Full,
                        c => c,
                    };
                    if conn != ZoneConnection::Thermal {
                        continue;
                    }
                    let mid_gap = p.thermal_gap.unwrap_or(z.thermal_gap) as f64 / 2.0;
                    let outline =
                        offset_convex(&ticad_model::geom::pad_polygon(p, 2_000.0), mid_gap, 2_000.0);
                    let ob = outline
                        .iter()
                        .fold(Rect::EMPTY, |r, q| r.union(&Rect::from_points(*q, *q)));
                    let op: Vec<P> = outline.iter().map(|q| P::from(*q)).collect();
                    let mut spokes = 0usize;
                    let mut fill_k = layer_fills[0].0;
                    for (k, _, pts, fbb, _) in &layer_fills {
                        if !fbb.intersects(&ob) {
                            continue;
                        }
                        let mut uniq: Vec<(i64, i64)> = Vec::new();
                        for i in 0..pts.len() {
                            let (a, c) = (pts[i], pts[(i + 1) % pts.len()]);
                            if !Rect::from_points(a, c).intersects(&ob) {
                                continue;
                            }
                            for j in 0..outline.len() {
                                if let Some(x) = seg_intersection(
                                    a,
                                    c,
                                    outline[j],
                                    outline[(j + 1) % outline.len()],
                                ) && !uniq.contains(&x)
                                {
                                    uniq.push(x);
                                }
                            }
                        }
                        if uniq.len() >= 2 {
                            spokes += uniq.len() / 2;
                            fill_k = *k;
                        }
                    }
                    if spokes == 0 || spokes >= min_spokes {
                        continue;
                    }
                    // Tracks acting as spokes: one end in the outline, the other in the fill.
                    let in_fill = |q: Point| {
                        layer_fills
                            .iter()
                            .any(|f| f.3.contains(q) && ticad_geom::prim::pt_in_poly(P::from(q), &f.4))
                    };
                    for t in b.tracks.iter().filter(|t| t.net == p.net && t.layer == l) {
                        let (a, c) = t.endpoints();
                        let ia = ticad_geom::prim::pt_in_poly(P::from(a), &op);
                        let ic = ticad_geom::prim::pt_in_poly(P::from(c), &op);
                        if (ia && in_fill(c)) || (!ia && ic && in_fill(a)) {
                            spokes += 1;
                        }
                    }
                    if spokes < min_spokes {
                        out.push(Violation::new(
                            b,
                            "starved_thermal",
                            "starved thermal",
                            vec![
                                ItemRef::ZoneFill {
                                    zone: zi as u32,
                                    fill: fill_k as u32,
                                },
                                ItemRef::Pad {
                                    fp: fi as u32,
                                    pad: pi as u32,
                                },
                            ],
                            p.pos,
                            Some(l),
                            Some(min_spokes as Nm),
                            Some(spokes as Nm),
                        ));
                    }
                }
            }
        }
    }
    out
}

/// Grow a convex polygon by `d` (edges pushed out, round corners within `err`).
fn offset_convex(poly: &[Point], d: f64, err: f64) -> Vec<Point> {
    let n = poly.len();
    if n < 3 || d <= 0.0 {
        return poly.to_vec();
    }
    let area: f64 = (0..n)
        .map(|i| {
            poly[i].x as f64 * poly[(i + 1) % n].y as f64
                - poly[(i + 1) % n].x as f64 * poly[i].y as f64
        })
        .sum();
    let pts: Vec<(f64, f64)> = if area > 0.0 {
        poly.iter().map(|p| (p.x as f64, p.y as f64)).collect()
    } else {
        poly.iter().rev().map(|p| (p.x as f64, p.y as f64)).collect()
    };
    let step = (2.0 * (1.0 - err / (d + err)).acos()).max(0.05);
    let mut out = Vec::new();
    for i in 0..n {
        let (prev, cur, next) = (pts[(i + n - 1) % n], pts[i], pts[(i + 1) % n]);
        let a0 = (cur.1 - prev.1).atan2(cur.0 - prev.0) - std::f64::consts::FRAC_PI_2;
        let mut a1 = (next.1 - cur.1).atan2(next.0 - cur.0) - std::f64::consts::FRAC_PI_2;
        while a1 < a0 {
            a1 += std::f64::consts::TAU;
        }
        // ERROR_OUTSIDE: corner arc points on a radius slightly larger than d.
        let r = d / (step / 2.0).cos().max(0.5);
        let k = ((a1 - a0) / step).ceil().max(1.0) as usize;
        for j in 0..=k {
            let a = a0 + (a1 - a0) * j as f64 / k as f64;
            let rr = if j == 0 || j == k { d } else { r };
            out.push(Point::new(
                (cur.0 + rr * a.cos()).round() as i64,
                (cur.1 + rr * a.sin()).round() as i64,
            ));
        }
    }
    out.dedup();
    out
}

/// Intersection point of segments a-b and c-d (rounded to nm), if they meet.
fn seg_intersection(a: Point, b: Point, c: Point, d: Point) -> Option<(i64, i64)> {
    let (r, s) = ((b.x - a.x) as f64, (b.y - a.y) as f64);
    let (u, v) = ((d.x - c.x) as f64, (d.y - c.y) as f64);
    let den = r * v - s * u;
    if den.abs() < 1e-9 {
        return None;
    }
    let (qx, qy) = ((c.x - a.x) as f64, (c.y - a.y) as f64);
    let t = (qx * v - qy * u) / den;
    let w = (qx * s - qy * r) / den;
    ((0.0..=1.0).contains(&t) && (0.0..=1.0).contains(&w)).then(|| {
        (
            (a.x as f64 + t * r).round() as i64,
            (a.y as f64 + t * s).round() as i64,
        )
    })
}
