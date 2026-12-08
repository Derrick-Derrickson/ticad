//! Conflict modes for interactive routing: ignore-obstacles (`REQ_RTE_002`),
//! stop-at-obstacle (`REQ_RTE_007`), and fixed-order mode cycling (`REQ_RTE_008`).

use ticad_geom::contour::pt_in_bodies;
use ticad_geom::prim::{gap, ArcC, P};
use ticad_geom::{CopperIndex, ItemRef, Prim};
use ticad_model::{Board, LayerId, Nm, Point};

use crate::session::{Blocker, Route};
use crate::settings::ConflictMode;

/// Fixed cycle order for [`ConflictMode`].
pub const CONFLICT_MODE_CYCLE: [ConflictMode; 5] = ConflictMode::CYCLE;

/// Return the next conflict mode in the fixed cycle order.
pub fn next_conflict_mode(mode: ConflictMode) -> ConflictMode {
    mode.next()
}

/// Collect every clearance, keepout, and edge violation created by placing `prim` on `layers`
/// during `route` (used in [`ConflictMode::Ignore`] so every created violation can be marked).
pub fn check_all_violations(
    route: &Route,
    b: &Board,
    idx: &CopperIndex,
    prim: &Prim,
    layers: &[LayerId],
    is_via: bool,
) -> Vec<Blocker> {
    let mut res = ticad_rules::Resolver::new(b);
    let max_clear = res.max_clearance(b) + 1_000_000;
    let bb = prim.bbox();
    let cands: Vec<u32> = layers
        .iter()
        .flat_map(|&l| idx.query_items(l, &bb.inflate(max_clear)))
        .collect();
    res.prime_items(b, idx, &cands);

    let me_item = if is_via {
        ItemRef::Via(u32::MAX)
    } else {
        ItemRef::Track(u32::MAX)
    };
    let areas = b.areas();
    let mut out = Vec::new();

    for &l in layers {
        for j in idx.query_items(l, &bb.inflate(max_clear)) {
            let it = &idx.items[j as usize];
            if it.has_net(route.net) && !it.hole_only {
                continue;
            }
            if it.fill.is_some() && !route.opts.zones_are_obstacles {
                continue;
            }
            let mut req = route.clearance_for(b, &res, me_item, prim, it, l);
            let mut note = None;
            if !is_via
                && let Some((par_req, par_note)) = crate::limits_net::parallel_clearance_for(
                    b,
                    idx,
                    &res,
                    route.net,
                    &route.tracks,
                    prim,
                    it,
                    l,
                    req,
                )
            {
                req = par_req;
                note = Some(par_note);
            }
            let g = idx.gap_prims_item(std::slice::from_ref(prim), l, j, req as f64);
            if g < req as f64 - ticad_drc::DRC_EPSILON {
                let desc = ticad_drc::describe(b, it.item);
                let what = match note {
                    Some(n) => format!("{desc} on {l} ({n})"),
                    None => format!("{desc} on {l}"),
                };
                out.push(Blocker {
                    item: Some(it.item),
                    what,
                    required: req,
                    actual: g.max(0.0) as Nm,
                    at: it.bbox.center(),
                });
            }
        }

        for a in &areas {
            if !a.layers.contains(l) || !(if is_via { a.forbids.via } else { a.forbids.track }) {
                continue;
            }
            let Some(outer) = a.outline.first().filter(|r| r.len() >= 3) else {
                continue;
            };
            let outer_poly = Prim::Poly {
                pts: outer.iter().map(|p| P::from(*p)).collect(),
            };
            if gap(prim, &outer_poly) <= 0.0 {
                let (pa, pb) = prim.ends();
                let in_hole = a.outline[1..].iter().any(|hole| {
                    if hole.len() < 3 {
                        return false;
                    }
                    let hp: Vec<P> = hole.iter().map(|p| P::from(*p)).collect();
                    if !ticad_geom::prim::pt_in_poly(pa, &hp)
                        || !ticad_geom::prim::pt_in_poly(pb, &hp)
                    {
                        return false;
                    }
                    let crosses_edge = match prim {
                        Prim::Cap { a, b, .. } => (0..hp.len()).any(|i| {
                            ticad_geom::prim::seg_intersect(*a, *b, hp[i], hp[(i + 1) % hp.len()])
                        }),
                        Prim::Arc { .. } => {
                            let arc = prim.arc_c().unwrap();
                            (0..hp.len()).any(|i| {
                                ticad_geom::prim::seg_arc(hp[i], hp[(i + 1) % hp.len()], &arc) <= 0.0
                            })
                        }
                        Prim::Poly { .. } => false,
                    };
                    !crosses_edge && gap(prim, &Prim::Poly { pts: hp }) < 0.0
                });
                if !in_hole {
                    let what = if is_via { "vias" } else { "tracks" };
                    out.push(Blocker {
                        item: None,
                        what: format!("rule area '{}' on {} (no {what} allowed)", a.name, l),
                        required: 0,
                        actual: 0,
                        at: outer[0],
                    });
                }
            }
        }
    }

    if route.opts.check_edges {
        let req = res.edge_clearance(b, me_item, false);
        let mut worst_edge: Option<(f64, Blocker)> = None;
        for e in &route.edges {
            let g = gap(prim, e);
            if g < req as f64 - ticad_drc::DRC_EPSILON {
                let deficit = req as f64 - g;
                if worst_edge.as_ref().is_none_or(|w| deficit > w.0) {
                    let a = e.anchor();
                    let at = Point::new(a.x as i64, a.y as i64);
                    worst_edge = Some((
                        deficit,
                        Blocker {
                            item: None,
                            what: "board edge (Edge.Cuts)".into(),
                            required: req,
                            actual: g.max(0.0) as Nm,
                            at,
                        },
                    ));
                }
            }
        }
        if let Some((_, b_edge)) = worst_edge {
            out.push(b_edge);
        }
        if !route.bodies.is_empty() {
            let (a, bpt) = prim.ends();
            if !pt_in_bodies(a, &route.bodies) || !pt_in_bodies(bpt, &route.bodies) {
                out.push(Blocker {
                    item: None,
                    what: "outside the board outline".into(),
                    required: 0,
                    actual: 0,
                    at: Point::new(bpt.x as i64, bpt.y as i64),
                });
            }
        }
    }

    out
}

/// Check a straight segment `(from, to)` for [`ConflictMode::Stop`].
/// Returns `Ok(to)` if the full segment is legal, or `Err((blocker, furthest))` with the last
/// legal point before the first obstacle.
pub fn stop_segment(
    route: &Route,
    b: &Board,
    idx: &CopperIndex,
    from: Point,
    to: Point,
) -> Result<Point, (Blocker, Point)> {
    match route.check_segment(b, idx, from, to) {
        Ok(()) => Ok(to),
        Err((blocker, furthest)) => {
            if furthest != from
                && route
                    .check(b, idx, &Prim::cap(from, furthest, route.width / 2), &[route.layer])
                    .is_none()
            {
                Err((blocker, furthest))
            } else {
                // Rounding toward zero could step into the obstacle when `from` is negative;
                // truncate relative to `from` to guarantee we stay on the legal side.
                let dx = furthest.x - from.x;
                let dy = furthest.y - from.y;
                let safe = Point::new(from.x + (dx / 1000) * 1000, from.y + (dy / 1000) * 1000);
                if safe != from
                    && route
                        .check(b, idx, &Prim::cap(from, safe, route.width / 2), &[route.layer])
                        .is_none()
                {
                    Err((blocker, safe))
                } else {
                    Err((blocker, from))
                }
            }
        }
    }
}

/// Check an arc `(start, mid, end)` for [`ConflictMode::Stop`].
/// Returns `Ok((start, mid, end))` if legal, or `Err((blocker, sub_mid, furthest))` if truncated.
pub fn stop_arc(
    route: &Route,
    b: &Board,
    idx: &CopperIndex,
    start: Point,
    mid: Point,
    end: Point,
) -> Result<(Point, Point, Point), (Blocker, Point, Point)> {
    match route.check_arc(b, idx, start, mid, end) {
        Ok(()) => Ok((start, mid, end)),
        Err((blocker, furthest)) => {
            if furthest == start {
                return Err((blocker, start, start));
            }
            if let Some(arc) = ArcC::from_3pts(start.into(), mid.into(), end.into()) {
                let end_angle = (furthest.y as f64 - arc.c.y).atan2(furthest.x as f64 - arc.c.x);
                let mut sweep = end_angle - arc.a0;
                if arc.sweep >= 0.0 && sweep < 0.0 {
                    sweep += std::f64::consts::TAU;
                } else if arc.sweep < 0.0 && sweep > 0.0 {
                    sweep -= std::f64::consts::TAU;
                }
                let mid_a = arc.a0 + sweep * 0.5;
                let sub_mid = Point::new(
                    (arc.c.x + arc.r * mid_a.cos()).round() as i64,
                    (arc.c.y + arc.r * mid_a.sin()).round() as i64,
                );
                if route
                    .check(
                        b,
                        idx,
                        &Prim::arc(start, sub_mid, furthest, route.width / 2),
                        &[route.layer],
                    )
                    .is_none()
                {
                    return Err((blocker, sub_mid, furthest));
                }
            }
            Err((blocker, start, start))
        }
    }
}
