//! Segment and corner drag with push-and-shove, walkaround, and free-angle modes
//! (ARCH_ROUTE_002, REQ_RTE_078, REQ_RTE_079).

use crate::locked::{is_protected, protection, Protection};
use std::collections::HashSet;
use ticad_core::{new_uuid, Op, Snapshot};
use ticad_geom::{CopperIndex, ItemRef};
use ticad_model::*;

use crate::line::{self, cross, f, pt, F};
use crate::session::plan_waypoints;
use crate::settings::{ConflictMode, CornerStyle, Posture, RouteOptions, RouteSettings};
use crate::shove;
use crate::walk::{self, Pending};

/// A track segment, corner, or via to drag.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DragItem {
    /// A straight track segment identified by its UUID.
    Segment(String),
    /// A track corner (junction or endpoint) at `pos`, optionally filtered by layer/net.
    Corner {
        pos: Point,
        layer: Option<LayerId>,
        net: Option<NetId>,
    },
    /// A via identified by its UUID.
    Via(String),
}

impl DragItem {
    /// Construct a segment drag target from a track UUID.
    pub fn segment(uuid: impl Into<String>) -> Self {
        Self::Segment(uuid.into())
    }

    /// Construct a corner drag target at `pos`.
    pub fn corner(pos: Point) -> Self {
        Self::Corner {
            pos,
            layer: None,
            net: None,
        }
    }

    /// Construct a via drag target from a via UUID.
    pub fn via(uuid: impl Into<String>) -> Self {
        Self::Via(uuid.into())
    }
}

/// Drag behaviour: conflict resolution mode and whether 45/90-degree geometry is enforced.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DragMode {
    pub conflict: ConflictMode,
    pub free_angle: bool,
}

impl DragMode {
    pub fn new(conflict: ConflictMode, free_angle: bool) -> Self {
        Self { conflict, free_angle }
    }

    pub fn shove() -> Self {
        Self::new(ConflictMode::Shove, false)
    }

    pub fn walkaround() -> Self {
        Self::new(ConflictMode::Walkaround, false)
    }

    pub fn free(conflict: ConflictMode) -> Self {
        Self::new(conflict, true)
    }
}

impl Default for DragMode {
    fn default() -> Self {
        Self::shove()
    }
}

impl From<ConflictMode> for DragMode {
    fn from(conflict: ConflictMode) -> Self {
        Self::new(conflict, false)
    }
}

/// Drag one track segment, corner, or via by `delta`, returning the operations for one commit.
///
/// In 45/90-degree mode (`!mode.free_angle`), attached neighbours stay connected and keep
/// 45- or 90-degree geometry. In `free_angle` mode, the corner or via moves freely to `pos + delta`.
/// Other copper is shoved or walked around according to `mode.conflict`; dragging into a
/// locked obstacle stops at the last legal position (unless `mode.conflict == ConflictMode::Reject`).
pub fn drag(
    snapshot: &Snapshot,
    items: &[DragItem],
    delta: Point,
    mode: DragMode,
) -> Result<Vec<Op>, String> {
    drag_with_cancel(snapshot, items, delta, mode, &|| false)
}

/// Drag a track corner (or pad-attached endpoint) to `pos + delta` without binary-search
/// clamping. Used by component dragging so tracks always reach the moved pad or fail cleanly.
pub(crate) fn drag_corner_exact(
    snapshot: &Snapshot,
    pos: Point,
    layer: LayerId,
    net: NetId,
    delta: Point,
    mode: DragMode,
) -> Result<Vec<Op>, String> {
    if delta == Point::ZERO {
        return Ok(Vec::new());
    }
    let target = resolve_corner(&snapshot.board, pos, Some(layer), Some(net), true)?;
    try_drag_at(snapshot, &target, delta, mode)
}

/// Like [`drag`], but checks `is_cancelled` before and between binary-search attempts so
/// superseded interactive preview jobs stop promptly.
pub fn drag_with_cancel(
    snapshot: &Snapshot,
    items: &[DragItem],
    delta: Point,
    mode: DragMode,
    is_cancelled: &dyn Fn() -> bool,
) -> Result<Vec<Op>, String> {
    let mut unique: Vec<DragItem> = Vec::with_capacity(items.len());
    for item in items {
        if !unique.contains(item) {
            unique.push(item.clone());
        }
    }
    if unique.is_empty() {
        return Err("drag expects at least one segment, corner, or via, got 0".into());
    }
    if unique.len() >= 2 {
        return crate::drag_multi::drag_multi_with_cancel(
            snapshot,
            &unique,
            delta,
            mode,
            is_cancelled,
        );
    }
    if delta == Point::ZERO {
        return Ok(Vec::new());
    }
    if is_cancelled() {
        return Err("drag cancelled".into());
    }

    let b = &*snapshot.board;
    let target = resolve_target(b, &unique[0])?;

    clamp_drag(
        delta,
        mode.conflict == ConflictMode::Reject,
        is_cancelled,
        |d| try_drag_at(snapshot, &target, d, mode),
    )
}

pub(crate) fn clamp_drag(
    delta: Point,
    reject_on_err: bool,
    is_cancelled: &dyn Fn() -> bool,
    mut attempt: impl FnMut(Point) -> Result<Vec<Op>, String>,
) -> Result<Vec<Op>, String> {
    match attempt(delta) {
        Ok(ops) => Ok(ops),
        Err(err) => {
            if reject_on_err {
                return Err(err);
            }
            // Binary-search for the last legal position along `delta`.
            let mut lo = 0.0_f64;
            let mut hi = 1.0_f64;
            let mut best: Option<Vec<Op>> = None;
            for _ in 0..24 {
                if is_cancelled() {
                    return Err("drag cancelled".into());
                }
                let mid = 0.5 * (lo + hi);
                let d = Point::new(
                    (delta.x as f64 * mid).round() as i64,
                    (delta.y as f64 * mid).round() as i64,
                );
                if d == Point::ZERO {
                    lo = mid;
                    continue;
                }
                if let Ok(ops) = attempt(d) {
                    best = Some(ops);
                    lo = mid;
                } else {
                    hi = mid;
                }
            }
            match best {
                Some(ops) => Ok(ops),
                None => Err(err),
            }
        }
    }
}

enum ResolvedTarget {
    Segment {
        seg_idx: usize,
        prev_idx: Option<usize>,
        next_idx: Option<usize>,
        a_fixed: bool,
        b_fixed: bool,
    },
    Corner {
        pos: Point,
        track_indices: Vec<usize>,
    },
    Via {
        via_idx: usize,
        track_indices: Vec<usize>,
    },
}

pub(crate) fn is_pad_or_via(b: &Board, net: NetId, layer: LayerId, p: Point) -> bool {
    b.vias
        .iter()
        .any(|v| v.net == net && v.pos.dist(p) <= (v.size / 2) as f64)
        || b.footprints.iter().flat_map(|fp| fp.pads.iter()).any(|pd| {
            pd.net == net
                && pd.layers.contains(layer)
                && ticad_model::geom::pad_bbox(pd).contains(p)
        })
}

pub(crate) fn tracks_at_point(b: &Board, net: NetId, layer: LayerId, p: Point) -> Vec<usize> {
    b.tracks
        .iter()
        .enumerate()
        .filter(|(_, t)| {
            t.net == net
                && t.layer == layer
                && (t.endpoints().0 == p || t.endpoints().1 == p)
        })
        .map(|(i, _)| i)
        .collect()
}

fn resolve_target(b: &Board, item: &DragItem) -> Result<ResolvedTarget, String> {
    match item {
        DragItem::Segment(uuid) => {
            let Some(seg_idx) = b.tracks.iter().position(|t| &t.uuid == uuid) else {
                return Err(format!("track '{uuid}' not found"));
            };
            let t = &b.tracks[seg_idx];
            match protection(b, t) {
                Some(Protection::Locked) => return Err(format!("cannot drag locked track '{uuid}': unlock it first")),
                Some(Protection::Owned) => return Err(format!("cannot drag mechanically owned track '{uuid}'")),
                None => {}
            }
            if !matches!(t.geom, TrackGeom::Segment { .. }) {
                return Err(format!(
                    "cannot drag arc track '{uuid}' directly; drag a straight segment or corner"
                ));
            }
            let (a, end_b) = t.endpoints();
            let (net, layer) = (t.net, t.layer);

            let find_neighbour = |p: Point| -> (Option<usize>, bool) {
                if is_pad_or_via(b, net, layer, p) {
                    return (None, true);
                }
                let at = tracks_at_point(b, net, layer, p);
                if at.len() != 2
                    || at.iter().any(|&i| {
                        is_protected(b, &b.tracks[i])
                            || !matches!(b.tracks[i].geom, TrackGeom::Segment { .. })
                    })
                {
                    return (None, at.len() > 1);
                }
                let other = at.into_iter().find(|&i| i != seg_idx);
                (other, false)
            };

            let (prev_idx, a_fixed) = find_neighbour(a);
            let (next_idx, b_fixed) = find_neighbour(end_b);
            Ok(ResolvedTarget::Segment {
                seg_idx,
                prev_idx,
                next_idx,
                a_fixed,
                b_fixed,
            })
        }
        DragItem::Corner { pos, layer, net } => {
            resolve_corner(b, *pos, *layer, *net, false)
        }
        DragItem::Via(uuid) => {
            let Some(via_idx) = b.vias.iter().position(|v| &v.uuid == uuid) else {
                return Err(format!("via '{uuid}' not found"));
            };
            let via = &b.vias[via_idx];
            match protection(b, via) {
                Some(Protection::Locked) => return Err(format!("cannot drag locked via '{uuid}': unlock it first")),
                Some(Protection::Owned) => return Err(format!("cannot drag mechanically owned via '{uuid}'")),
                None => {}
            }
            let stack = b.copper_stack();
            let span = ticad_geom::index::via_layers(&stack, via);
            let track_indices: Vec<usize> = b
                .tracks
                .iter()
                .enumerate()
                .filter(|(_, t)| {
                    t.net == via.net
                        && span.contains(t.layer)
                        && (t.endpoints().0 == via.pos || t.endpoints().1 == via.pos)
                })
                .map(|(i, _)| i)
                .collect();
            for &i in &track_indices {
                if let Some(held) = protection(b, &b.tracks[i]) {
                    let why = match held {
                        Protection::Locked => "locked",
                        Protection::Owned => "mechanically owned",
                    };
                    return Err(format!(
                        "cannot drag via '{uuid}': attached track '{}' is {why}",
                        b.tracks[i].uuid
                    ));
                }
                if !matches!(b.tracks[i].geom, TrackGeom::Segment { .. }) {
                    return Err(format!(
                        "cannot drag via '{uuid}' attached to arc track '{}'",
                        b.tracks[i].uuid
                    ));
                }
            }
            Ok(ResolvedTarget::Via {
                via_idx,
                track_indices,
            })
        }
    }
}

fn resolve_corner(
    b: &Board,
    pos: Point,
    layer: Option<LayerId>,
    net: Option<NetId>,
    allow_pad_or_via: bool,
) -> Result<ResolvedTarget, String> {
    let matching: Vec<usize> = b
        .tracks
        .iter()
        .enumerate()
        .filter(|(_, t)| {
            layer.is_none_or(|l| t.layer == l)
                && net.is_none_or(|n| t.net == n)
                && (t.endpoints().0 == pos || t.endpoints().1 == pos)
        })
        .map(|(i, _)| i)
        .collect();
    if matching.is_empty() {
        return Err(format!("no track corner at ({}, {})", pos.x, pos.y));
    }
    let t0 = &b.tracks[matching[0]];
    let (t_net, t_layer) = (t0.net, t0.layer);
    let same_nl: Vec<usize> = matching
        .into_iter()
        .filter(|&i| b.tracks[i].net == t_net && b.tracks[i].layer == t_layer)
        .collect();
    for &i in &same_nl {
        if let Some(held) = protection(b, &b.tracks[i]) {
            let why = match held {
                Protection::Locked => "locked",
                Protection::Owned => "mechanically owned",
            };
            return Err(format!(
                "cannot drag corner: attached track '{}' is {why}",
                b.tracks[i].uuid
            ));
        }
        if !matches!(b.tracks[i].geom, TrackGeom::Segment { .. }) {
            return Err(format!(
                "cannot drag corner attached to arc track '{}'",
                b.tracks[i].uuid
            ));
        }
    }
    if !allow_pad_or_via && is_pad_or_via(b, t_net, t_layer, pos) {
        return Err("cannot drag corner anchored on a pad or via".into());
    }
    if same_nl.len() > 2 {
        return Err("cannot drag a branch point where more than two tracks meet".into());
    }
    Ok(ResolvedTarget::Corner {
        pos,
        track_indices: same_nl,
    })
}

pub(crate) fn line_intersect(p0: F, d0: F, p1: F, d1: F) -> Option<(F, f64)> {
    let den = d0.0 * d1.1 - d0.1 * d1.0;
    if den.abs() < 1e-6 {
        return None;
    }
    let qp = (p1.0 - p0.0, p1.1 - p0.1);
    let t0 = (qp.0 * d1.1 - qp.1 * d1.0) / den;
    let hit = (p0.0 + t0 * d0.0, p0.1 + t0 * d0.1);
    Some((hit, t0))
}

pub(crate) fn simplify_polyline(pts: Vec<Point>, keep_collinear: bool) -> Vec<Point> {
    let mut dedup: Vec<Point> = Vec::with_capacity(pts.len());
    for p in pts {
        if dedup.last() != Some(&p) {
            dedup.push(p);
        }
    }
    if keep_collinear || dedup.len() < 3 {
        return dedup;
    }
    let mut k = 1;
    while k + 1 < dedup.len() {
        let (a, m, c) = (f(dedup[k - 1]), f(dedup[k]), f(dedup[k + 1]));
        let l = ((c.0 - a.0).powi(2) + (c.1 - a.1).powi(2)).sqrt().max(1.0);
        if (cross(a, m, c) / l).abs() < 5.0 {
            dedup.remove(k);
        } else {
            k += 1;
        }
    }
    dedup
}

fn build_drag_polyline(
    b: &Board,
    target: &ResolvedTarget,
    delta: Point,
    free_angle: bool,
) -> (Vec<String>, Track, Vec<Point>) {
    match target {
        ResolvedTarget::Segment {
            seg_idx,
            prev_idx,
            next_idx,
            a_fixed,
            b_fixed,
        } => {
            let s = &b.tracks[*seg_idx];
            let (a, end_b) = s.endpoints();
            let mut removed = Vec::new();
            if let Some(pi) = prev_idx {
                removed.push(b.tracks[*pi].uuid.clone());
            }
            removed.push(s.uuid.clone());
            if let Some(ni) = next_idx {
                removed.push(b.tracks[*ni].uuid.clone());
            }

            let a_target = Point::new(a.x + delta.x, a.y + delta.y);
            let b_target = Point::new(end_b.x + delta.x, end_b.y + delta.y);

            let other_end = |idx: usize, shared: Point| {
                let (u, v) = b.tracks[idx].endpoints();
                if u == shared { v } else { u }
            };

            if free_angle {
                let mut pts = Vec::new();
                if let Some(pi) = prev_idx {
                    pts.push(other_end(*pi, a));
                } else if *a_fixed {
                    pts.push(a);
                }
                pts.push(a_target);
                pts.push(b_target);
                if let Some(ni) = next_idx {
                    pts.push(other_end(*ni, end_b));
                } else if *b_fixed {
                    pts.push(end_b);
                }
                return (removed, s.clone(), simplify_polyline(pts, true));
            }

            let dir_s = (end_b.x as f64 - a.x as f64, end_b.y as f64 - a.y as f64);
            let mut pts = Vec::new();

            let a_new = if let Some(pi) = prev_idx {
                let p_far = other_end(*pi, a);
                let dir_p = (a.x as f64 - p_far.x as f64, a.y as f64 - p_far.y as f64);
                if let Some((hit, t_p)) = line_intersect(f(p_far), dir_p, f(a_target), dir_s)
                    && t_p >= 0.0
                {
                    pts.push(p_far);
                    pt(hit)
                } else {
                    pts.push(p_far);
                    pts.extend(plan_waypoints(p_far, a_target, CornerStyle::Deg45, Posture::Auto));
                    a_target
                }
            } else if *a_fixed {
                pts.push(a);
                pts.extend(plan_waypoints(a, a_target, CornerStyle::Deg45, Posture::DiagonalFirst));
                a_target
            } else {
                a_target
            };

            pts.push(a_new);

            let b_new = if let Some(ni) = next_idx {
                let q_far = other_end(*ni, end_b);
                let dir_q = (end_b.x as f64 - q_far.x as f64, end_b.y as f64 - q_far.y as f64);
                if let Some((hit, t_q)) = line_intersect(f(q_far), dir_q, f(b_target), dir_s)
                    && t_q >= 0.0
                {
                    let j = pt(hit);
                    pts.push(j);
                    pts.push(q_far);
                    j
                } else {
                    pts.push(b_target);
                    pts.extend(plan_waypoints(b_target, q_far, CornerStyle::Deg45, Posture::Auto));
                    b_target
                }
            } else if *b_fixed {
                pts.push(b_target);
                pts.extend(plan_waypoints(b_target, end_b, CornerStyle::Deg45, Posture::StraightFirst));
                b_target
            } else {
                pts.push(b_target);
                b_target
            };

            // If the dragged segment collapsed/inverted between its neighbours, route directly
            // between the outer anchors via the midpoint in 45/90-degree geometry.
            let ab_dot = (b_new.x as f64 - a_new.x as f64) * dir_s.0
                + (b_new.y as f64 - a_new.y as f64) * dir_s.1;
            if ab_dot < 0.0 {
                let start = *pts.first().unwrap();
                let end = *pts.last().unwrap();
                let mid = Point::new((a_target.x + b_target.x) / 2, (a_target.y + b_target.y) / 2);
                let mut fallback = vec![start];
                fallback.extend(plan_waypoints(start, mid, CornerStyle::Deg45, Posture::Auto));
                fallback.extend(plan_waypoints(mid, end, CornerStyle::Deg45, Posture::Auto));
                pts = fallback;
            }

            (removed, s.clone(), simplify_polyline(pts, false))
        }
        ResolvedTarget::Corner { pos, track_indices } => {
            let proto = b.tracks[track_indices[0]].clone();
            let removed: Vec<String> = track_indices.iter().map(|&i| b.tracks[i].uuid.clone()).collect();
            let c_new = Point::new(pos.x + delta.x, pos.y + delta.y);
            let other_end = |idx: usize| {
                let (u, v) = b.tracks[idx].endpoints();
                if u == *pos { v } else { u }
            };

            let pts = if track_indices.len() == 1 {
                let far = other_end(track_indices[0]);
                if free_angle {
                    vec![far, c_new]
                } else {
                    let mut v = vec![far];
                    v.extend(plan_waypoints(far, c_new, CornerStyle::Deg45, Posture::Auto));
                    v
                }
            } else {
                let p_far = other_end(track_indices[0]);
                let q_far = other_end(track_indices[1]);
                if free_angle {
                    vec![p_far, c_new, q_far]
                } else {
                    let mut v = vec![p_far];
                    v.extend(plan_waypoints(p_far, c_new, CornerStyle::Deg45, Posture::Auto));
                    v.extend(plan_waypoints(c_new, q_far, CornerStyle::Deg45, Posture::Auto));
                    v
                }
            };

            (removed, proto, simplify_polyline(pts, free_angle))
        }
        ResolvedTarget::Via { .. } => unreachable!("via drag uses try_drag_via_at"),
    }
}

fn try_drag_at(
    snapshot: &Snapshot,
    target: &ResolvedTarget,
    delta: Point,
    mode: DragMode,
) -> Result<Vec<Op>, String> {
    if let ResolvedTarget::Via {
        via_idx,
        track_indices,
    } = target
    {
        return try_drag_via_at(snapshot, *via_idx, track_indices, delta, mode);
    }
    let b = &*snapshot.board;
    let (removed_orig, proto, pts) = build_drag_polyline(b, target, delta, mode.free_angle);
    if pts.len() < 2 {
        return Ok(Vec::new());
    }
    let new_tracks = line::reassemble(&proto, &pts);
    if new_tracks.is_empty() {
        return Ok(Vec::new());
    }

    let mut region = Rect::EMPTY;
    for u in &removed_orig {
        if let Some(t) = b.tracks.iter().find(|t| &t.uuid == u) {
            region = region.union(&ticad_model::geom::track_bbox(t));
        }
    }
    for t in &new_tracks {
        region = region.union(&ticad_model::geom::track_bbox(t));
    }
    region = region.inflate(2_000_000);

    match mode.conflict {
        ConflictMode::Ignore => {
            let mut ops_list: Vec<Op> = removed_orig
                .into_iter()
                .map(|uuid| Op::RemoveTrack { uuid })
                .collect();
            ops_list.extend(new_tracks.into_iter().map(Op::AddTrack));
            Ok(ops_list)
        }
        ConflictMode::Reject | ConflictMode::Stop => {
            let mut ops_list: Vec<Op> = removed_orig
                .into_iter()
                .map(|uuid| Op::RemoveTrack { uuid })
                .collect();
            let added_uuids: HashSet<String> = new_tracks.iter().map(|t| t.uuid.clone()).collect();
            ops_list.extend(new_tracks.into_iter().map(Op::AddTrack));
            verify_ops(snapshot, &ops_list, region, &added_uuids)?;
            Ok(ops_list)
        }
        ConflictMode::Shove => {
            let orig_track_uuids: HashSet<String> = b.tracks.iter().map(|t| t.uuid.clone()).collect();
            let orig_via_uuids: HashSet<String> = b.vias.iter().map(|v| v.uuid.clone()).collect();
            let removed_set: HashSet<String> = removed_orig.iter().cloned().collect();

            let mut work = b.clone();
            work.tracks.retain(|t| !removed_set.contains(&t.uuid));

            let mut placed: Vec<Track> = Vec::new();
            let mut all_removed_tracks: Vec<String> = removed_orig;
            let mut all_removed_vias: Vec<String> = Vec::new();
            let mut extra_tracks: Vec<Track> = Vec::new();
            let mut extra_vias: Vec<Via> = Vec::new();

            for seg in &new_tracks {
                let p = shove::push(&work, &placed, &[], seg, 8)?;
                for u in &p.removed {
                    work.tracks.retain(|t| &t.uuid != u);
                    extra_tracks.retain(|t| &t.uuid != u);
                    if orig_track_uuids.contains(u) && !all_removed_tracks.contains(u) {
                        all_removed_tracks.push(u.clone());
                    }
                }
                for u in &p.removed_vias {
                    work.vias.retain(|v| &v.uuid != u);
                    extra_vias.retain(|v| &v.uuid != u);
                    if orig_via_uuids.contains(u) && !all_removed_vias.contains(u) {
                        all_removed_vias.push(u.clone());
                    }
                }
                for t in p.added {
                    region = region.union(&ticad_model::geom::track_bbox(&t));
                    work.tracks.push(t.clone());
                    if let Some(pos) = extra_tracks.iter().position(|x| x.uuid == t.uuid) {
                        extra_tracks[pos] = t;
                    } else {
                        extra_tracks.push(t);
                    }
                }
                for v in p.added_vias {
                    work.vias.push(v.clone());
                    if let Some(pos) = extra_vias.iter().position(|x| x.uuid == v.uuid) {
                        extra_vias[pos] = v;
                    } else {
                        extra_vias.push(v);
                    }
                }
                placed.push(seg.clone());
            }

            let mut ops_list: Vec<Op> = Vec::new();
            for uuid in all_removed_tracks {
                ops_list.push(Op::RemoveTrack { uuid });
            }
            for uuid in all_removed_vias {
                ops_list.push(Op::RemoveVia { uuid });
            }
            let mut watch: HashSet<String> = HashSet::new();
            for t in new_tracks {
                watch.insert(t.uuid.clone());
                ops_list.push(Op::AddTrack(t));
            }
            for t in extra_tracks {
                watch.insert(t.uuid.clone());
                ops_list.push(Op::AddTrack(t));
            }
            for v in extra_vias {
                watch.insert(v.uuid.clone());
                ops_list.push(Op::AddVia(v));
            }
            verify_ops(snapshot, &ops_list, region.inflate(1_000_000), &watch)?;
            Ok(ops_list)
        }
        ConflictMode::Walkaround | ConflictMode::HugAndPush => {
            // Try direct geometry first; if blocked, walk around obstacles between endpoints.
            let mut direct_ops: Vec<Op> = removed_orig
                .iter()
                .cloned()
                .map(|uuid| Op::RemoveTrack { uuid })
                .collect();
            let direct_uuids: HashSet<String> = new_tracks.iter().map(|t| t.uuid.clone()).collect();
            direct_ops.extend(new_tracks.into_iter().map(Op::AddTrack));
            if verify_ops(snapshot, &direct_ops, region, &direct_uuids).is_ok() {
                return Ok(direct_ops);
            }

            let removed_set: HashSet<String> = removed_orig.iter().cloned().collect();
            let mut work = b.clone();
            work.tracks.retain(|t| !removed_set.contains(&t.uuid));
            let idx = CopperIndex::build(&work);
            let opts = RouteOptions::default();
            let settings = RouteSettings {
                conflict_mode: ConflictMode::Walkaround,
                corner_style: if mode.free_angle {
                    CornerStyle::AnyAngle
                } else {
                    CornerStyle::Deg45
                },
                ..RouteSettings::default()
            };

            let mut walked_tracks: Vec<Track> = Vec::new();
            let mut head = pts[0];
            for &wp in &pts[1..] {
                if head == wp {
                    continue;
                }
                let pending = Pending {
                    net: proto.net,
                    layer: proto.layer,
                    width: proto.width,
                    tracks: &walked_tracks,
                    vias: &[],
                    opts: &opts,
                };
                let res = walk::around_board(&work, &idx, &pending, head, wp, &settings);
                if !res.reached {
                    return Err(res
                        .blocker
                        .map(|bl| bl.what)
                        .unwrap_or_else(|| "walkaround blocked".into()));
                }
                for mut t in res.tracks {
                    if t.uuid.is_empty() {
                        t.uuid = new_uuid();
                    }
                    region = region.union(&ticad_model::geom::track_bbox(&t));
                    walked_tracks.push(t);
                }
                head = res.head;
            }

            let mut ops_list: Vec<Op> = removed_orig
                .into_iter()
                .map(|uuid| Op::RemoveTrack { uuid })
                .collect();
            let watch: HashSet<String> = walked_tracks.iter().map(|t| t.uuid.clone()).collect();
            ops_list.extend(walked_tracks.into_iter().map(Op::AddTrack));
            verify_ops(snapshot, &ops_list, region.inflate(1_000_000), &watch)?;
            Ok(ops_list)
        }
    }
}

pub(crate) fn verify_ops(
    snapshot: &Snapshot,
    ops_list: &[Op],
    region: Rect,
    watch_uuids: &HashSet<String>,
) -> Result<(), String> {
    verify_ops_with_nets(snapshot, ops_list, region, watch_uuids, &[])
}

pub(crate) fn verify_ops_with_nets(
    snapshot: &Snapshot,
    ops_list: &[Op],
    region: Rect,
    watch_uuids: &HashSet<String>,
    preserve_nets: &[NetId],
) -> Result<(), String> {
    let viols = line::verify(snapshot, ops_list, region)?;
    if let Some(v) = viols
        .iter()
        .filter(|v| !v.items.iter().any(|i| matches!(i, ItemRef::ZoneFill { .. })))
        .find(|v| v.item_uuids.iter().any(|u| watch_uuids.contains(u)))
    {
        return Err(v.describe());
    }
    if !preserve_nets.is_empty() {
        let mut after = (*snapshot.board).clone();
        for op in ops_list {
            ticad_core::ops::apply(&mut after, op.clone())
                .map_err(|e| format!("could not apply the change to the board: {e}"))?;
        }
        let before_rn = ticad_conn::ratsnest(&snapshot.board);
        let after_rn = ticad_conn::ratsnest(&after);
        for &net in preserve_nets {
            let b_cnt = before_rn.iter().filter(|e| e.net == net).count();
            let a_cnt = after_rn.iter().filter(|e| e.net == net).count();
            if a_cnt > b_cnt {
                return Err(format!(
                    "Drag would break a required connection or layer transition on [{}]. Try a smaller offset, or reroute the affected segment.",
                    snapshot.board.net_name(net)
                ));
            }
        }
    }
    Ok(())
}

pub(crate) fn via_bbox(v: &Via) -> Rect {
    let r = v.size / 2;
    Rect::from_points(
        Point::new(v.pos.x - r, v.pos.y - r),
        Point::new(v.pos.x + r, v.pos.y + r),
    )
}

fn try_drag_via_at(
    snapshot: &Snapshot,
    via_idx: usize,
    track_indices: &[usize],
    delta: Point,
    mode: DragMode,
) -> Result<Vec<Op>, String> {
    let b = &*snapshot.board;
    let orig_via = &b.vias[via_idx];
    let mut moved_via = orig_via.clone();
    moved_via.pos = Point::new(orig_via.pos.x + delta.x, orig_via.pos.y + delta.y);

    let removed_tracks: Vec<String> = track_indices
        .iter()
        .map(|&i| b.tracks[i].uuid.clone())
        .collect();
    let removed_vias: Vec<String> = vec![orig_via.uuid.clone()];

    let mut per_track_pts: Vec<(Track, Vec<Point>)> = Vec::with_capacity(track_indices.len());
    let mut new_tracks: Vec<Track> = Vec::new();
    for &ti in track_indices {
        let orig_t = &b.tracks[ti];
        let (u, v) = orig_t.endpoints();
        let far = if u == orig_via.pos { v } else { u };
        let raw_pts = if mode.free_angle {
            vec![far, moved_via.pos]
        } else {
            let mut p = vec![far];
            p.extend(plan_waypoints(
                far,
                moved_via.pos,
                CornerStyle::Deg45,
                Posture::Auto,
            ));
            p
        };
        let pts = simplify_polyline(raw_pts, mode.free_angle);
        if pts.len() >= 2 {
            new_tracks.extend(line::reassemble(orig_t, &pts));
            per_track_pts.push((orig_t.clone(), pts));
        }
    }

    let mut region = via_bbox(orig_via).union(&via_bbox(&moved_via));
    for u in &removed_tracks {
        if let Some(t) = b.tracks.iter().find(|t| &t.uuid == u) {
            region = region.union(&ticad_model::geom::track_bbox(t));
        }
    }
    for t in &new_tracks {
        region = region.union(&ticad_model::geom::track_bbox(t));
    }
    region = region.inflate(2_000_000);

    match mode.conflict {
        ConflictMode::Ignore => {
            let mut ops_list: Vec<Op> = removed_tracks
                .into_iter()
                .map(|uuid| Op::RemoveTrack { uuid })
                .collect();
            ops_list.extend(removed_vias.into_iter().map(|uuid| Op::RemoveVia { uuid }));
            ops_list.push(Op::AddVia(moved_via));
            ops_list.extend(new_tracks.into_iter().map(Op::AddTrack));
            Ok(ops_list)
        }
        ConflictMode::Reject | ConflictMode::Stop => {
            let mut ops_list: Vec<Op> = removed_tracks
                .into_iter()
                .map(|uuid| Op::RemoveTrack { uuid })
                .collect();
            ops_list.extend(removed_vias.into_iter().map(|uuid| Op::RemoveVia { uuid }));
            let mut watch: HashSet<String> = HashSet::new();
            watch.insert(moved_via.uuid.clone());
            for t in &new_tracks {
                watch.insert(t.uuid.clone());
            }
            ops_list.push(Op::AddVia(moved_via));
            ops_list.extend(new_tracks.into_iter().map(Op::AddTrack));
            verify_ops_with_nets(snapshot, &ops_list, region, &watch, &[orig_via.net])?;
            Ok(ops_list)
        }
        ConflictMode::Shove => {
            let removed_track_set: HashSet<String> = removed_tracks.iter().cloned().collect();
            let removed_via_set: HashSet<String> = removed_vias.iter().cloned().collect();

            let mut work = b.clone();
            work.tracks.retain(|t| !removed_track_set.contains(&t.uuid));
            work.vias.retain(|v| !removed_via_set.contains(&v.uuid));

            let p = shove::push_movers(
                &work,
                &[],
                &[],
                &new_tracks,
                std::slice::from_ref(&moved_via),
                shove::ShoveOptions {
                    max_lines: 8,
                    shove_vias: true,
                },
            )?;

            let mut all_removed_tracks = removed_tracks;
            for u in p.removed {
                if !all_removed_tracks.contains(&u) {
                    all_removed_tracks.push(u);
                }
            }
            let mut all_removed_vias = removed_vias;
            for u in p.removed_vias {
                if !all_removed_vias.contains(&u) {
                    all_removed_vias.push(u);
                }
            }
            for t in &p.added {
                region = region.union(&ticad_model::geom::track_bbox(t));
            }
            for v in &p.added_vias {
                region = region.union(&via_bbox(v));
            }

            let mut ops_list: Vec<Op> = Vec::new();
            for uuid in all_removed_tracks {
                ops_list.push(Op::RemoveTrack { uuid });
            }
            for uuid in all_removed_vias {
                ops_list.push(Op::RemoveVia { uuid });
            }
            let mut watch: HashSet<String> = HashSet::new();
            watch.insert(moved_via.uuid.clone());
            ops_list.push(Op::AddVia(moved_via));
            for t in new_tracks {
                watch.insert(t.uuid.clone());
                ops_list.push(Op::AddTrack(t));
            }
            for t in p.added {
                watch.insert(t.uuid.clone());
                ops_list.push(Op::AddTrack(t));
            }
            for v in p.added_vias {
                watch.insert(v.uuid.clone());
                ops_list.push(Op::AddVia(v));
            }
            verify_ops_with_nets(
                snapshot,
                &ops_list,
                region.inflate(1_000_000),
                &watch,
                &[orig_via.net],
            )?;
            Ok(ops_list)
        }
        ConflictMode::Walkaround | ConflictMode::HugAndPush => {
            let mut direct_ops: Vec<Op> = removed_tracks
                .iter()
                .cloned()
                .map(|uuid| Op::RemoveTrack { uuid })
                .collect();
            direct_ops.extend(
                removed_vias
                    .iter()
                    .cloned()
                    .map(|uuid| Op::RemoveVia { uuid }),
            );
            let mut direct_watch: HashSet<String> = HashSet::new();
            direct_watch.insert(moved_via.uuid.clone());
            for t in &new_tracks {
                direct_watch.insert(t.uuid.clone());
            }
            direct_ops.push(Op::AddVia(moved_via.clone()));
            direct_ops.extend(new_tracks.into_iter().map(Op::AddTrack));
            if verify_ops(snapshot, &direct_ops, region, &direct_watch).is_ok() {
                return Ok(direct_ops);
            }

            let removed_track_set: HashSet<String> = removed_tracks.iter().cloned().collect();
            let removed_via_set: HashSet<String> = removed_vias.iter().cloned().collect();
            let mut work = b.clone();
            work.tracks.retain(|t| !removed_track_set.contains(&t.uuid));
            work.vias.retain(|v| !removed_via_set.contains(&v.uuid));
            let idx = CopperIndex::build(&work);
            let opts = RouteOptions::default();
            let settings = RouteSettings {
                conflict_mode: ConflictMode::Walkaround,
                corner_style: if mode.free_angle {
                    CornerStyle::AnyAngle
                } else {
                    CornerStyle::Deg45
                },
                ..RouteSettings::default()
            };

            let mut walked_tracks: Vec<Track> = Vec::new();
            let pending_vias = [moved_via.clone()];
            for (proto, pts) in &per_track_pts {
                let mut head = pts[0];
                for &wp in &pts[1..] {
                    if head == wp {
                        continue;
                    }
                    let pending = Pending {
                        net: proto.net,
                        layer: proto.layer,
                        width: proto.width,
                        tracks: &walked_tracks,
                        vias: &pending_vias,
                        opts: &opts,
                    };
                    let res = walk::around_board(&work, &idx, &pending, head, wp, &settings);
                    if !res.reached {
                        return Err(res
                            .blocker
                            .map(|bl| bl.what)
                            .unwrap_or_else(|| "walkaround blocked".into()));
                    }
                    for mut t in res.tracks {
                        if t.uuid.is_empty() {
                            t.uuid = new_uuid();
                        }
                        region = region.union(&ticad_model::geom::track_bbox(&t));
                        walked_tracks.push(t);
                    }
                    head = res.head;
                }
            }

            let mut ops_list: Vec<Op> = removed_tracks
                .into_iter()
                .map(|uuid| Op::RemoveTrack { uuid })
                .collect();
            ops_list.extend(removed_vias.into_iter().map(|uuid| Op::RemoveVia { uuid }));
            let mut watch: HashSet<String> = walked_tracks.iter().map(|t| t.uuid.clone()).collect();
            watch.insert(moved_via.uuid.clone());
            ops_list.push(Op::AddVia(moved_via));
            ops_list.extend(walked_tracks.into_iter().map(Op::AddTrack));
            verify_ops_with_nets(
                snapshot,
                &ops_list,
                region.inflate(1_000_000),
                &watch,
                &[orig_via.net],
            )?;
            Ok(ops_list)
        }
    }
}
