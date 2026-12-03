//! Contour routing (`route.follow`, T2.484, REQ_RTE_032): follow a board edge, flex outline,
//! or existing route at a set offset (never less than the resolved clearance), with arcs where
//! the guide has arcs.

use std::collections::{HashMap, HashSet};
use ticad_core::{new_uuid, Snapshot};
use ticad_geom::contour::{chain, pt_in_bodies};
use ticad_geom::poly::{offset_ring, stroke, End, Join};
use ticad_geom::prim::{pt_in_poly, seg_intersect, ArcC, P};
use ticad_geom::ItemRef;
use ticad_model::region::RegionKind;
use ticad_model::{Board, GraphicGeom, LayerId, NetId, Nm, Point, Shape, Track, TrackGeom};

use crate::session::{plan_waypoints, RouteError};
use crate::settings::RouteSettings;
use crate::walk::Pending;

/// Safety margin (2 µm) added when clamping to minimum clearance so integer-nm rounding never
/// dips below exact DRC clearance.
const VERIFY_MARGIN_NM: Nm = 2_000;

/// Number of chord steps used to discretize guide arcs before `ticad-geom::poly` offsetting.
const ARC_STEPS: usize = 32;

/// Tolerance (20 µm) for matching `ticad-geom::poly` offset vertices back to a concentric guide arc.
const ARC_MATCH_TOL: f64 = 20_000.0;

/// Result of [`follow`] / [`follow_board`].
#[derive(Clone, Debug, PartialEq)]
pub struct FollowResult {
    /// New track segments and arcs from `head` to `self.head` (the cursor's projection).
    pub tracks: Vec<Track>,
    /// Final route head (the cursor's projection onto the offset curve).
    pub head: Point,
    /// Actual centerline offset used (clamped to `>= min_clearance`).
    pub effective_offset: Nm,
}

enum Guide {
    BoardEdge { target_uuid: Option<String> },
    FlexOutline(usize),
    ExistingRoute { seed_track: usize },
}

/// Follow `item` (board edge, flex outline, or existing route) at `offset` from `head` to the
/// projection of `cursor` onto the offset curve, using `snap`'s board and copper index.
pub fn follow(
    snap: &Snapshot,
    pending: &Pending<'_>,
    head: Point,
    cursor: Point,
    item: &str,
    offset: Nm,
    settings: &RouteSettings,
) -> Result<FollowResult, RouteError> {
    if let Some(idx) = snap.index() {
        let _ = idx;
        follow_board(&snap.board, pending, head, cursor, item, offset, settings)
    } else {
        follow_board(&snap.board, pending, head, cursor, item, offset, settings)
    }
}

/// Follow `item` on `b` at `offset` from `head` to the projection of `cursor` onto the offset curve.
pub fn follow_board(
    b: &Board,
    pending: &Pending<'_>,
    head: Point,
    cursor: Point,
    item: &str,
    offset: Nm,
    settings: &RouteSettings,
) -> Result<FollowResult, RouteError> {
    let spec = item.trim();
    if spec.is_empty() {
        return Err(RouteError("route.follow: item must not be empty".into()));
    }

    let guide = resolve_guide(b, pending.layer, head, spec)?;
    let res = ticad_rules::Resolver::new(b);
    let me = ItemRef::Track(u32::MAX);

    let min_center = match &guide {
        Guide::BoardEdge { .. } => {
            let edge_clr = res.edge_clearance(b, me, false);
            pending.width / 2 + edge_clr
        }
        Guide::FlexOutline(_) => {
            let edge_clr = res.edge_clearance(b, me, false);
            let net_clr = b.net_clearance(pending.net);
            pending.width / 2 + edge_clr.max(net_clr)
        }
        Guide::ExistingRoute { seed_track } => {
            let gt = &b.tracks[*seed_track];
            if gt.net == pending.net {
                0
            } else {
                let clr = b.net_clearance(pending.net).max(b.net_clearance(gt.net));
                (pending.width + gt.width) / 2 + clr
            }
        }
    };

    let effective_offset = if min_center > 0 && offset < min_center + VERIFY_MARGIN_NM {
        min_center + VERIFY_MARGIN_NM
    } else {
        offset.max(1)
    };

    let OffsetRing { ring, arcs: guide_arcs, open_guide: open_guide_pts } =
        build_offset_ring(b, head, &guide, effective_offset)?;

    if ring.len() < 2 {
        return Err(RouteError("route.follow: offset curve is degenerate".into()));
    }

    let (seg_in, t_in, entry_p) = project_onto_ring(&ring, P::from(head));
    let (seg_out, t_out, exit_p) = project_onto_ring(&ring, P::from(cursor));

    let fwd = extract_ring_path(&ring, seg_in, t_in, entry_p, seg_out, t_out, exit_p, true);
    let bwd = extract_ring_path(&ring, seg_in, t_in, entry_p, seg_out, t_out, exit_p, false);

    let chosen = pick_best_path(fwd, bwd, open_guide_pts.as_deref());
    let offset_geoms = reconstruct_geoms(&chosen, &guide_arcs, effective_offset as f64);

    let entry_pt = p_to_point(entry_p);
    let exit_pt = p_to_point(exit_p);

    let mut geoms = Vec::new();
    if head.dist(entry_pt) > 1_000.0 {
        let wps = plan_waypoints(head, entry_pt, settings.corner_style, settings.posture);
        let mut prev = head;
        for wp in wps {
            if wp != prev {
                geoms.push(TrackGeom::Segment { a: prev, b: wp });
                prev = wp;
            }
        }
    }
    geoms.extend(offset_geoms);

    // Ensure contiguous endpoints across lead-in + offset curve.
    let tracks: Vec<Track> = geoms
        .into_iter()
        .filter(|g| match g {
            TrackGeom::Segment { a, b } => a != b,
            TrackGeom::Arc { start, mid, end } => start != end && start != mid && mid != end,
        })
        .map(|geom| Track {
            geom,
            width: pending.width,
            layer: pending.layer,
            net: pending.net,
            locked: false,
            uuid: new_uuid(),
        })
        .collect();

    let final_head = tracks
        .last()
        .map(|t| t.endpoints().1)
        .unwrap_or(exit_pt);

    Ok(FollowResult {
        tracks,
        head: final_head,
        effective_offset,
    })
}

fn resolve_guide(b: &Board, layer: LayerId, head: Point, spec: &str) -> Result<Guide, RouteError> {
    let low = spec.to_ascii_lowercase();
    if matches!(low.as_str(), "edge" | "board" | "edge.cuts") {
        return Ok(Guide::BoardEdge { target_uuid: None });
    }
    if b.graphics.iter().any(|g| g.layer == LayerId::EDGE_CUTS && g.uuid == spec) {
        return Ok(Guide::BoardEdge { target_uuid: Some(spec.to_string()) });
    }
    if low == "flex" {
        let idx = b
            .regions
            .iter()
            .enumerate()
            .filter(|(_, r)| r.kind == RegionKind::Flex && r.outline.len() >= 3)
            .min_by_key(|(_, r)| {
                let inside = pt_in_poly(P::from(head), &r.outline.iter().map(|&p| P::from(p)).collect::<Vec<_>>());
                let d = r
                    .outline
                    .iter()
                    .map(|p| p.dist(head) as i64)
                    .min()
                    .unwrap_or(i64::MAX);
                (if inside { 0 } else { 1 }, d)
            })
            .map(|(i, _)| i)
            .ok_or_else(|| RouteError("route.follow: board has no flex region".into()))?;
        return Ok(Guide::FlexOutline(idx));
    }
    if let Some(idx) = b
        .regions
        .iter()
        .position(|r| r.kind == RegionKind::Flex && (r.uuid == spec || r.name.eq_ignore_ascii_case(spec)))
    {
        return Ok(Guide::FlexOutline(idx));
    }
    if let Some(idx) = b.tracks.iter().position(|t| t.uuid == spec) {
        return Ok(Guide::ExistingRoute { seed_track: idx });
    }
    if let Some(net_idx) = b.nets.iter().position(|n| !n.is_empty() && n.eq_ignore_ascii_case(spec)) {
        let net = NetId(net_idx as u32);
        let best = b
            .tracks
            .iter()
            .enumerate()
            .filter(|(_, t)| t.net == net)
            .min_by_key(|(_, t)| {
                let (a, e) = t.endpoints();
                let d = a.dist(head).min(e.dist(head)) as i64;
                (if t.layer == layer { 0 } else { 1 }, d)
            })
            .map(|(i, _)| i)
            .ok_or_else(|| RouteError(format!("route.follow: net '{spec}' has no tracks")))?;
        return Ok(Guide::ExistingRoute { seed_track: best });
    }
    Err(RouteError(format!(
        "route.follow: '{spec}' is not a board edge, flex outline, track UUID, or routed net"
    )))
}

fn collect_edge_arcs(b: &Board) -> Vec<ArcC> {
    let mut arcs = Vec::new();
    let mut push_shape = |s: &Shape| match *s {
        Shape::Arc { start, mid, end } => {
            if let Some(a) = ArcC::from_3pts(P::from(start), P::from(mid), P::from(end)) {
                arcs.push(a);
            }
        }
        Shape::Circle { center, radius } if radius > 0 => {
            arcs.push(ArcC {
                c: P::from(center),
                r: radius as f64,
                a0: 0.0,
                sweep: std::f64::consts::TAU,
            });
        }
        _ => {}
    };
    for g in b.graphics.iter().filter(|g| g.layer == LayerId::EDGE_CUTS) {
        if let GraphicGeom::Simple(s) = &g.geom {
            push_shape(s);
        }
    }
    for f in &b.footprints {
        for (_, g) in f.board_graphics().filter(|(_, g)| g.layer == LayerId::EDGE_CUTS) {
            if let GraphicGeom::Simple(s) = &g.geom {
                push_shape(s);
            }
        }
    }
    arcs
}

struct OffsetRing {
    ring: Vec<P>,
    arcs: Vec<ArcC>,
    open_guide: Option<Vec<P>>,
}

fn build_offset_ring(
    b: &Board,
    head: Point,
    guide: &Guide,
    effective_offset: Nm,
) -> Result<OffsetRing, RouteError> {
    let hp = P::from(head);
    match guide {
        Guide::BoardEdge { target_uuid } => {
            let guide_arcs = collect_edge_arcs(b);
            let outline = chain(b);
            if !outline.bodies.is_empty() {
                let mut candidates: Vec<Vec<P>> = Vec::new();
                for body in &outline.bodies {
                    candidates.push(body.outer.clone());
                    for h in &body.holes {
                        candidates.push(h.clone());
                    }
                }
                let anchor = target_uuid
                    .as_deref()
                    .and_then(|u| b.graphics.iter().find(|g| g.uuid == u))
                    .and_then(|g| match g.geom {
                        GraphicGeom::Simple(Shape::Segment { a, b }) => {
                            Some(P::new((a.x + b.x) as f64 * 0.5, (a.y + b.y) as f64 * 0.5))
                        }
                        GraphicGeom::Simple(Shape::Arc { mid, .. }) => Some(P::from(mid)),
                        _ => None,
                    })
                    .unwrap_or(hp);

                let ring = candidates
                    .into_iter()
                    .min_by(|r1, r2| {
                        let (_, _, p1) = project_onto_ring(r1, anchor);
                        let (_, _, p2) = project_onto_ring(r2, anchor);
                        p_dist(p1, anchor).partial_cmp(&p_dist(p2, anchor)).unwrap()
                    })
                    .ok_or_else(|| RouteError("route.follow: board has no Edge.Cuts outline".into()))?;

                let inside = pt_in_bodies(hp, &outline.bodies);
                let delta = if inside {
                    -(effective_offset as f64)
                } else {
                    effective_offset as f64
                };
                let polys = offset_ring(&ring, delta);
                let offset_ring_pts = pick_nearest_ring(polys.rings(), hp)
                    .ok_or_else(|| RouteError("route.follow: offset collapsed board edge".into()))?;
                return Ok(OffsetRing {
                    ring: offset_ring_pts,
                    arcs: guide_arcs,
                    open_guide: None,
                });
            }

            // Fallback: open Edge.Cuts graphic(s).
            let mut open_pts = Vec::new();
            for g in b.graphics.iter().filter(|g| g.layer == LayerId::EDGE_CUTS) {
                if let GraphicGeom::Simple(Shape::Segment { a, b }) = g.geom {
                    if open_pts.last().copied() != Some(P::from(a)) {
                        open_pts.push(P::from(a));
                    }
                    open_pts.push(P::from(b));
                }
            }
            if open_pts.len() < 2 {
                return Err(RouteError("route.follow: board has no Edge.Cuts outline".into()));
            }
            let polys = stroke(&open_pts, effective_offset as f64, Join::Round, End::Round);
            let offset_ring_pts = pick_nearest_ring(polys.rings(), hp)
                .ok_or_else(|| RouteError("route.follow: failed to offset edge".into()))?;
            Ok(OffsetRing {
                ring: offset_ring_pts,
                arcs: guide_arcs,
                open_guide: Some(open_pts),
            })
        }
        Guide::FlexOutline(idx) => {
            let region = &b.regions[*idx];
            if region.outline.len() < 3 {
                return Err(RouteError("route.follow: flex outline has fewer than 3 vertices".into()));
            }
            let ring: Vec<P> = region.outline.iter().map(|&p| P::from(p)).collect();
            let inside = pt_in_poly(hp, &ring);
            let delta = if inside {
                -(effective_offset as f64)
            } else {
                effective_offset as f64
            };
            let polys = offset_ring(&ring, delta);
            let offset_ring_pts = pick_nearest_ring(polys.rings(), hp)
                .ok_or_else(|| RouteError("route.follow: offset collapsed flex outline".into()))?;
            Ok(OffsetRing {
                ring: offset_ring_pts,
                arcs: Vec::new(),
                open_guide: None,
            })
        }
        Guide::ExistingRoute { seed_track } => {
            let (guide_pts, guide_arcs) = assemble_guide_polyline(b, *seed_track);
            if guide_pts.len() < 2 {
                return Err(RouteError("route.follow: guide route is empty".into()));
            }
            let polys = stroke(&guide_pts, effective_offset as f64, Join::Round, End::Round);
            let offset_ring_pts = pick_nearest_ring(polys.rings(), hp)
                .ok_or_else(|| RouteError("route.follow: failed to stroke guide route".into()))?;
            Ok(OffsetRing {
                ring: offset_ring_pts,
                arcs: guide_arcs,
                open_guide: Some(guide_pts),
            })
        }
    }
}

fn assemble_guide_polyline(b: &Board, start: usize) -> (Vec<P>, Vec<ArcC>) {
    let t0 = &b.tracks[start];
    let (net, layer) = (t0.net, t0.layer);

    let mut at: HashMap<Point, Vec<usize>> = HashMap::new();
    for (i, t) in b.tracks.iter().enumerate() {
        if t.net == net && t.layer == layer {
            let (a, e) = t.endpoints();
            at.entry(a).or_default().push(i);
            at.entry(e).or_default().push(i);
        }
    }

    let joint = |p: Point| {
        at.get(&p).is_none_or(|v| v.len() != 2)
            || b.vias.iter().any(|v| v.net == net && v.pos.dist(p) <= (v.size / 2) as f64)
            || b.footprints
                .iter()
                .flat_map(|fp| fp.pads.iter())
                .any(|pd| pd.net == net && pd.layers.contains(layer) && ticad_model::geom::pad_bbox(pd).contains(p))
    };

    let reverse_geom = |g: &TrackGeom| match *g {
        TrackGeom::Segment { a, b } => TrackGeom::Segment { a: b, b: a },
        TrackGeom::Arc { start, mid, end } => TrackGeom::Arc { start: end, mid, end: start },
    };

    let walk = |from: Point, via: usize, blocked: &HashSet<usize>| {
        let mut geoms = Vec::new();
        let mut seen = blocked.clone();
        let (mut p, mut cur) = (from, via);
        loop {
            seen.insert(cur);
            let tr = &b.tracks[cur];
            let (a, e) = tr.endpoints();
            let (next, geom) = if a == p {
                (e, tr.geom.clone())
            } else {
                (a, reverse_geom(&tr.geom))
            };
            geoms.push(geom);
            if joint(next) {
                break;
            }
            let Some(other) = at[&next].iter().copied().find(|&i| i != cur && !seen.contains(&i)) else {
                break;
            };
            p = next;
            cur = other;
        }
        geoms
    };

    let (a0, _b0) = t0.endpoints();
    let empty = HashSet::new();
    let forward = walk(a0, start, &empty);
    let mut visited = HashSet::new();
    visited.insert(start);
    let mut ordered = Vec::new();
    if !joint(a0)
        && let Some(&prev) = at.get(&a0).and_then(|v| v.iter().find(|&&i| i != start))
    {
        let back = walk(a0, prev, &visited);
        for g in back.into_iter().rev() {
            ordered.push(reverse_geom(&g));
        }
    }
    ordered.extend(forward);
    if ordered.is_empty() {
        ordered.push(t0.geom.clone());
    }

    let mut pts = Vec::new();
    let mut arcs = Vec::new();
    for g in &ordered {
        match *g {
            TrackGeom::Segment { a, b } => {
                if pts.last().copied() != Some(P::from(a)) {
                    pts.push(P::from(a));
                }
                pts.push(P::from(b));
            }
            TrackGeom::Arc { start, mid, end } => {
                if let Some(arc) = ArcC::from_3pts(P::from(start), P::from(mid), P::from(end)) {
                    arcs.push(arc);
                    for i in 0..=ARC_STEPS {
                        let q = arc.point(i as f64 / ARC_STEPS as f64);
                        if pts.last().copied() != Some(q) {
                            pts.push(q);
                        }
                    }
                } else {
                    if pts.last().copied() != Some(P::from(start)) {
                        pts.push(P::from(start));
                    }
                    pts.push(P::from(end));
                }
            }
        }
    }
    (pts, arcs)
}

fn pick_nearest_ring(rings: Vec<Vec<P>>, target: P) -> Option<Vec<P>> {
    rings.into_iter().filter(|r| r.len() >= 3).min_by(|r1, r2| {
        let (_, _, p1) = project_onto_ring(r1, target);
        let (_, _, p2) = project_onto_ring(r2, target);
        p_dist(p1, target).partial_cmp(&p_dist(p2, target)).unwrap()
    })
}

fn project_onto_ring(ring: &[P], p: P) -> (usize, f64, P) {
    let n = ring.len();
    let mut best = (0usize, 0.0_f64, ring[0], f64::INFINITY);
    for i in 0..n {
        let a = ring[i];
        let b = ring[(i + 1) % n];
        let vx = b.x - a.x;
        let vy = b.y - a.y;
        let len2 = vx * vx + vy * vy;
        let t = if len2 < 1e-12 {
            0.0
        } else {
            (((p.x - a.x) * vx + (p.y - a.y) * vy) / len2).clamp(0.0, 1.0)
        };
        let q = P::new(a.x + t * vx, a.y + t * vy);
        let d = p_dist(p, q);
        if d < best.3 {
            best = (i, t, q, d);
        }
    }
    (best.0, best.1, best.2)
}

#[allow(clippy::too_many_arguments)]
fn extract_ring_path(
    ring: &[P],
    seg_in: usize,
    t_in: f64,
    entry_p: P,
    seg_out: usize,
    t_out: f64,
    exit_p: P,
    forward: bool,
) -> Vec<P> {
    let n = ring.len();
    let mut out = vec![entry_p];
    if seg_in == seg_out && ((forward && t_in <= t_out) || (!forward && t_in >= t_out)) {
        out.push(exit_p);
        return out;
    }
    if forward {
        let mut idx = (seg_in + 1) % n;
        loop {
            out.push(ring[idx]);
            if idx == seg_out {
                break;
            }
            idx = (idx + 1) % n;
        }
    } else {
        let mut idx = seg_in;
        loop {
            out.push(ring[idx]);
            if idx == (seg_out + 1) % n {
                break;
            }
            idx = (idx + n - 1) % n;
        }
    }
    out.push(exit_p);
    out.dedup_by(|a, b| p_dist(*a, *b) < 1.0);
    out
}

fn path_length(pts: &[P]) -> f64 {
    pts.windows(2).map(|w| p_dist(w[0], w[1])).sum()
}

fn path_crosses_polyline(path: &[P], guide: &[P]) -> bool {
    for pw in path.windows(2) {
        for gw in guide.windows(2) {
            if seg_intersect(pw[0], pw[1], gw[0], gw[1]) {
                return true;
            }
        }
    }
    false
}

fn pick_best_path(fwd: Vec<P>, bwd: Vec<P>, open_guide: Option<&[P]>) -> Vec<P> {
    if let Some(guide) = open_guide {
        let cf = path_crosses_polyline(&fwd, guide);
        let cb = path_crosses_polyline(&bwd, guide);
        if cf != cb {
            return if !cf { fwd } else { bwd };
        }
    }
    if path_length(&fwd) <= path_length(&bwd) {
        fwd
    } else {
        bwd
    }
}

fn angle_on_arc(p: P, arc: &ArcC) -> Option<f64> {
    let ang = (p.y - arc.c.y).atan2(p.x - arc.c.x);
    // Express offset from arc.a0 in the direction of arc.sweep.
    let mut d = ang - arc.a0;
    let tau = std::f64::consts::TAU;
    if arc.sweep >= 0.0 {
        while d < -0.05 {
            d += tau;
        }
        while d > tau {
            d -= tau;
        }
        (d >= -0.05 && d <= arc.sweep + 0.05).then_some(arc.a0 + d)
    } else {
        while d > 0.05 {
            d -= tau;
        }
        while d < -tau {
            d += tau;
        }
        (d <= 0.05 && d >= arc.sweep - 0.05).then_some(arc.a0 + d)
    }
}

fn match_arc_circle(p: P, guide_arcs: &[ArcC], offset: f64) -> Option<(usize, bool)> {
    let mut best: Option<(f64, usize, bool)> = None;
    for (i, arc) in guide_arcs.iter().enumerate() {
        if angle_on_arc(p, arc).is_none() {
            continue;
        }
        let d_center = p_dist(p, arc.c);
        for is_outer in [true, false] {
            let r_off = if is_outer { arc.r + offset } else { arc.r - offset };
            if r_off <= 10_000.0 {
                continue;
            }
            let err = (d_center - r_off).abs();
            if err <= ARC_MATCH_TOL && best.is_none_or(|b| err < b.0) {
                best = Some((err, i, is_outer));
            }
        }
    }
    best.map(|(_, i, o)| (i, o))
}

fn reconstruct_geoms(pts: &[P], guide_arcs: &[ArcC], offset: f64) -> Vec<TrackGeom> {
    if pts.len() < 2 {
        return Vec::new();
    }
    let tags: Vec<Option<(usize, bool)>> = pts
        .iter()
        .map(|&p| match_arc_circle(p, guide_arcs, offset))
        .collect();

    let mut exact_pts: Vec<Point> = pts.iter().map(|&p| p_to_point(p)).collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < pts.len() - 1 {
        if let Some(tag) = tags[i] {
            let mut j = i + 1;
            while j < pts.len() && tags[j] == Some(tag) {
                j += 1;
            }
            let run_end = j - 1;
            if run_end >= i + 2 {
                let arc = &guide_arcs[tag.0];
                let r_off = if tag.1 { arc.r + offset } else { arc.r - offset };
                let mid_idx = (i + run_end) / 2;
                let s_on = project_on_circle(arc.c, r_off, pts[i]);
                let m_on = project_on_circle(arc.c, r_off, pts[mid_idx]);
                let e_on = project_on_circle(arc.c, r_off, pts[run_end]);
                // Keep exact endpoints aligned with adjacent segments.
                exact_pts[i] = s_on;
                exact_pts[run_end] = e_on;
                if let Some(TrackGeom::Segment { b, .. }) = out.last_mut() {
                    *b = s_on;
                }
                if s_on != e_on && s_on != m_on && m_on != e_on {
                    out.push(TrackGeom::Arc { start: s_on, mid: m_on, end: e_on });
                    i = run_end;
                    continue;
                }
            }
        }
        let a = exact_pts[i];
        let b = exact_pts[i + 1];
        if a != b {
            out.push(TrackGeom::Segment { a, b });
        }
        i += 1;
    }
    out
}

fn project_on_circle(c: P, r: f64, p: P) -> Point {
    let ang = (p.y - c.y).atan2(p.x - c.x);
    Point::new((c.x + r * ang.cos()).round() as i64, (c.y + r * ang.sin()).round() as i64)
}

fn p_dist(a: P, b: P) -> f64 {
    (a.x - b.x).hypot(a.y - b.y)
}

fn p_to_point(p: P) -> Point {
    Point::new(p.x.round() as i64, p.y.round() as i64)
}
