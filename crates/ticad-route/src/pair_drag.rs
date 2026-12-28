//! Coupled drag of differential pairs (T3.130, REQ_RTE_051, ARCH_ROUTE_004, ARCH_ROUTE_002).
//!
//! [`drag_pair`] is the drag of `route.drag` and of the drag tool. When a dragged segment or via
//! belongs to a coupled run, its partner is found from the pair geometry and both are dragged as
//! one set ([`crate::drag_set`]): the same offset moves both lines, so the gap is kept, and the
//! corners slide along their neighbours, so the mitres of pair routing are kept. A via pair moves
//! with the short pieces that spread out to it and the coupled runs they lead to. Everything else
//! (an uncoupled stretch such as a breakout, a corner, copper of no pair) is the single drag of
//! stage 2, which holds the partner of a pair leg where it is. So does `coupled = false`.

use std::cmp::Reverse;
use std::sync::Arc;

use ticad_core::mech_owner::is_owned;
use ticad_core::{Op, Snapshot};
use ticad_geom::index::track_prims;
use ticad_geom::ItemRef;
use ticad_model::*;
use ticad_rules::{Resolver, RuleKind, Subject};
use ticad_signal::pair::DEFAULT_GAP;

use crate::drag::{drag_with_cancel, is_pad_or_via, tracks_at_point, DragItem, DragMode};
use crate::drag_multi::drag_multi_with_push_set;
use crate::pair::pair_dims;
use crate::pair_leg::{dragged_leg, hold_partner};
use crate::settings::ConflictMode;

/// Rounding allowance on the gap limits, as in the pair profile.
const GAP_TOL: Nm = 10;
/// The least overlap of two segments that run side by side.
const MIN_OVERLAP: f64 = 1_000.0;
/// Segments are parallel when the tangent of the angle between them is at most 1 / this.
const PARALLEL: f64 = 1_000.0;

/// Drag `items` by `delta`, taking the partner of a coupled differential pair along when
/// `coupled` is set.
pub fn drag_pair(snapshot: &Snapshot, items: &[DragItem], delta: Point, mode: DragMode, coupled: bool) -> Result<Vec<Op>, String> {
    drag_pair_with_cancel(snapshot, items, delta, mode, coupled, &|| false)
}

/// [`drag_pair`], stopping early when `is_cancelled` (a superseded preview).
pub fn drag_pair_with_cancel(
    snapshot: &Snapshot,
    items: &[DragItem],
    delta: Point,
    mode: DragMode,
    coupled: bool,
    is_cancelled: &dyn Fn() -> bool,
) -> Result<Vec<Op>, String> {
    if coupled
        && let Some(set) = couple(snapshot, items)
    {
        // Walking round an obstacle would take each leg its own way, so the set stops short of it.
        let conflict = match mode.conflict {
            ConflictMode::Walkaround | ConflictMode::HugAndPush => ConflictMode::Stop,
            other => other,
        };
        let mode = DragMode::new(conflict, mode.free_angle);
        let ops = drag_multi_with_push_set(&set.snapshot, &set.items, delta, mode, is_cancelled, true)?;
        if ops.is_empty() {
            return Ok(ops);
        }
        // The pieces joined into the dragged runs leave the board with them.
        return Ok(set.joined.into_iter().map(|uuid| Op::RemoveTrack { uuid }).chain(ops).collect());
    }
    let held = dragged_leg(&snapshot.board, items).map(|(net, ..)| hold_partner(snapshot, net));
    drag_with_cancel(held.as_ref().unwrap_or(snapshot), items, delta, mode, is_cancelled)
}

/// The partner of a segment or via of a coupled run: the segment of the other leg that runs
/// beside it at a gap within the pair's range, or the other via of a via pair. `None` for an
/// uncoupled stretch, a corner and copper that is in no pair.
pub fn partner_of(b: &Board, item: &DragItem) -> Option<DragItem> {
    match item {
        DragItem::Segment(uuid) => partner_segment(b, uuid).map(DragItem::segment),
        DragItem::Via(uuid) => partner_via(b, uuid).map(DragItem::via),
        DragItem::Corner { .. } => None,
    }
}

/// The other net of the pair `net` is in.
fn other_net(b: &Board, net: NetId) -> Option<NetId> {
    if net.is_none() {
        return None;
    }
    let name = b.net_name(net);
    b.net(ticad_rules::diffpair::pair_of(b, name)?.other(name)?)
}

/// The uuid of the partner of the segment `uuid`: the one that runs beside it for longest.
fn partner_segment(b: &Board, uuid: &str) -> Option<String> {
    let (k, t) = b.tracks.iter().enumerate().find(|(_, t)| t.uuid == uuid)?;
    let TrackGeom::Segment { a, b: end } = t.geom else { return None };
    let other = other_net(b, t.net)?;
    let length = a.dist(end);
    if length < MIN_OVERLAP {
        return None;
    }
    let dir = ((end.x - a.x) as f64 / length, (end.y - a.y) as f64 / length);
    // Position of a point along the segment and its distance to the side of it.
    let local = |p: Point| {
        let (x, y) = ((p.x - a.x) as f64, (p.y - a.y) as f64);
        (x * dir.0 + y * dir.1, y * dir.0 - x * dir.1)
    };
    let resolver = Resolver::new(b);
    let prims = track_prims(t);
    let beside = |(j, u): (usize, &Track)| {
        let TrackGeom::Segment { a: c, b: d } = u.geom else { return None };
        let ((s0, h0), (s1, h1)) = (local(c), local(d));
        if (h1 - h0).abs() * PARALLEL > (s1 - s0).abs() {
            return None;
        }
        let (from, to) = (s0.min(s1).max(0.0), s0.max(s1).min(length));
        if to - from < MIN_OVERLAP {
            return None;
        }
        let side = h0 + (h1 - h0) * ((from + to) / 2.0 - s0) / (s1 - s0);
        let gap = side.abs().round() as Nm - (t.width + u.width) / 2;
        let other_prims = track_prims(u);
        let subject = Subject { item: ItemRef::Track(k as u32), net: t.net, prims: &prims };
        let partner = Subject { item: ItemRef::Track(j as u32), net: u.net, prims: &other_prims };
        let kind = RuleKind::DiffPairGap;
        // The range of the pair profile.
        let v = resolver
            .pair_value(b, &kind, subject, partner, Some(t.layer))
            .unwrap_or_else(|| resolver.value(b, &kind, subject, Some(t.layer)));
        let min = v.min.unwrap_or(0);
        let max = v.max.unwrap_or_else(|| 2 * v.opt.unwrap_or(DEFAULT_GAP).max(min));
        (gap >= min - GAP_TOL && gap <= max.saturating_add(GAP_TOL)).then(|| (((to - from).round() as Nm, Reverse(gap), u.endpoints()), j))
    };
    b.tracks
        .iter()
        .enumerate()
        .filter(|(_, u)| u.net == other && u.layer == t.layer)
        .filter_map(beside)
        .max_by_key(|(key, _)| *key)
        .map(|(_, j)| b.tracks[j].uuid.clone())
}

/// The uuid of the other via of the via pair of `uuid`: the nearest via of the other leg with
/// the same span, no further off than twice the pair's gap.
fn partner_via(b: &Board, uuid: &str) -> Option<String> {
    let via = b.vias.iter().find(|v| v.uuid == uuid)?;
    let other = other_net(b, via.net)?;
    let dims = pair_dims(b, [via.net, other], via.layers.0, via.pos).ok()?;
    let reach = 2 * dims.via_gap.max(dims.gap) + GAP_TOL;
    b.vias
        .iter()
        .filter(|u| u.net == other && u.layers == via.layers)
        .map(|u| (u.pos.dist(via.pos).round() as Nm - (via.size + u.size) / 2, u))
        .filter(|&(gap, _)| gap <= reach)
        .min_by_key(|&(gap, u)| (gap, u.pos))
        .map(|(_, u)| u.uuid.clone())
}

/// What a coupled drag works on: the items with their partners, on a board where each dragged
/// run is one segment.
struct Coupled {
    snapshot: Snapshot,
    items: Vec<DragItem>,
    /// The tracks that were joined into a dragged one.
    joined: Vec<String>,
}

/// `items` with their partners; `None` when no item has one.
fn couple(snapshot: &Snapshot, items: &[DragItem]) -> Option<Coupled> {
    if !items.iter().any(|i| partner_of(&snapshot.board, i).is_some()) {
        return None;
    }
    let mut board = (*snapshot.board).clone();
    let mut set: Vec<DragItem> = Vec::new();
    let mut joined: Vec<String> = Vec::new();
    for item in items {
        if matches!(item, DragItem::Segment(uuid) if joined.contains(uuid)) {
            continue;
        }
        let mut partner = partner_of(&board, item);
        if let DragItem::Segment(uuid) = item
            && partner.is_some()
        {
            join_run(&mut board, uuid, &mut joined);
            // The partner of the whole run, which may be a longer piece than before.
            partner = partner_of(&board, item);
            if let Some(DragItem::Segment(uuid)) = &partner {
                join_run(&mut board, uuid, &mut joined);
            }
        }
        let mut add = vec![item.clone()];
        add.extend(partner.clone());
        if let (DragItem::Via(uuid), Some(DragItem::Via(other))) = (item, &partner) {
            for via in [uuid, other] {
                add.extend(via_runs(&mut board, via, &mut joined).into_iter().map(DragItem::Segment));
            }
        }
        for item in add {
            if !set.contains(&item) {
                set.push(item);
            }
        }
    }
    set.retain(|i| !matches!(i, DragItem::Segment(uuid) if joined.contains(uuid)));
    let mut work = snapshot.clone();
    work.board = Arc::new(board);
    Some(Coupled { snapshot: work, items: set, joined })
}

/// The segments that move with a via of a via pair: from the via on each layer, the short
/// uncoupled pieces that spread the legs out to it and the coupled run they lead to. Moving them
/// with the via keeps the spread and the gap. A branch that reaches no coupled run is left to
/// follow the via as in the drag of a single via.
fn via_runs(b: &mut Board, uuid: &str, joined: &mut Vec<String>) -> Vec<String> {
    let Some(via) = b.vias.iter().find(|v| v.uuid == uuid).cloned() else { return Vec::new() };
    // How far the pieces of the spread may lead from the via.
    let reach = 4.0 * via.size as f64;
    let at_via = |t: &&Track| {
        let (a, z) = t.endpoints();
        t.net == via.net && (a == via.pos || z == via.pos)
    };
    let branches: Vec<String> = b.tracks.iter().filter(at_via).map(|t| t.uuid.clone()).collect();
    let mut out = Vec::new();
    for mut next in branches {
        let (mut from, mut length, mut path) = (via.pos, 0.0, Vec::new());
        while let Some(t) = b.tracks.iter().find(|t| t.uuid == next) {
            if t.locked || is_owned(b, &next) || !matches!(t.geom, TrackGeom::Segment { .. }) {
                break;
            }
            let (net, layer) = (t.net, t.layer);
            let (a, z) = t.endpoints();
            let far = if a == from { z } else { a };
            path.push(next.clone());
            if partner_segment(b, &next).is_some() {
                join_run(b, &next, joined);
                out.append(&mut path);
                break;
            }
            length += from.dist(far);
            let at = tracks_at_point(b, net, layer, far);
            if length > reach || at.len() != 2 || b.vias.iter().any(|v| v.pos == far) {
                break;
            }
            let Some(&j) = at.iter().find(|&&j| b.tracks[j].uuid != next) else { break };
            (next, from) = (b.tracks[j].uuid.clone(), far);
        }
    }
    out
}

/// Join into the segment `uuid` the pieces that carry it straight on, as the steps of a route
/// leave them, so that the run drags as one segment and its neighbours are its real corners. A
/// last piece that ends on a pad or via stays: it is what the run stretches from.
fn join_run(b: &mut Board, uuid: &str, joined: &mut Vec<String>) {
    let Some(i) = b.tracks.iter().position(|t| t.uuid == uuid) else { return };
    let t = &b.tracks[i];
    if t.locked || is_owned(b, uuid) || !matches!(t.geom, TrackGeom::Segment { .. }) {
        return;
    }
    let (net, layer, width) = (t.net, t.layer, t.width);
    let (a, z) = t.endpoints();
    let mut ends = [a, z];
    let mut gone: Vec<usize> = Vec::new();
    for side in 0..2 {
        loop {
            let (end, back) = (ends[side], ends[1 - side]);
            if is_pad_or_via(b, net, layer, end) {
                break;
            }
            let at = tracks_at_point(b, net, layer, end);
            let Some(&j) = at.iter().find(|&&j| j != i && !gone.contains(&j)) else { break };
            let next = &b.tracks[j];
            if at.len() != 2 || next.locked || next.width != width || is_owned(b, &next.uuid) || !matches!(next.geom, TrackGeom::Segment { .. }) {
                break;
            }
            let (c, d) = next.endpoints();
            let far = if c == end { d } else { c };
            if is_pad_or_via(b, net, layer, far) || !straight_on(back, end, far) {
                break;
            }
            gone.push(j);
            ends[side] = far;
        }
    }
    if gone.is_empty() {
        return;
    }
    b.tracks[i].geom = TrackGeom::Segment { a: ends[0], b: ends[1] };
    let gone: Vec<String> = gone.into_iter().map(|j| b.tracks[j].uuid.clone()).collect();
    b.tracks.retain(|t| !gone.contains(&t.uuid));
    joined.extend(gone);
}

/// Whether `a`, `b`, `c` lie on one line, in that order.
fn straight_on(a: Point, b: Point, c: Point) -> bool {
    let v = |p: Point, q: Point| ((q.x - p.x) as f64, (q.y - p.y) as f64);
    let (u, w, all) = (v(a, b), v(b, c), a.dist(c).max(1.0));
    (u.0 * w.1 - u.1 * w.0).abs() / all < 5.0 && u.0 * w.0 + u.1 * w.1 > 0.0
}
