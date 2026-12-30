//! Multi-track (and multi-item) drag with spacing preservation and push-and-shove
//! (ARCH_ROUTE_002, REQ_RTE_081).

use crate::locked::{is_protected, protection, Protection};
use std::collections::HashSet;
use ticad_core::{new_uuid, Op, Snapshot};
use ticad_geom::CopperIndex;
use ticad_model::*;

use crate::drag::{
    clamp_drag, is_pad_or_via, line_intersect, simplify_polyline, tracks_at_point,
    verify_ops_with_nets, via_bbox, DragItem, DragMode,
};
use crate::line::{self, f, pt};
use crate::session::plan_waypoints;
use crate::settings::{ConflictMode, CornerStyle, Posture, RouteOptions, RouteSettings};
use crate::shove;
use crate::walk::{self, Pending};

/// Drag two or more selected tracks (or vias) together by `delta`, keeping their relative
/// spacing and shoving or walking around other copper as one undoable commit.
pub fn drag_multi(
    snapshot: &Snapshot,
    items: &[DragItem],
    delta: Point,
    mode: DragMode,
) -> Result<Vec<Op>, String> {
    drag_multi_with_cancel(snapshot, items, delta, mode, &|| false)
}

/// Like [`drag_multi`], but checks `is_cancelled` between binary-search attempts.
pub fn drag_multi_with_cancel(
    snapshot: &Snapshot,
    items: &[DragItem],
    delta: Point,
    mode: DragMode,
    is_cancelled: &dyn Fn() -> bool,
) -> Result<Vec<Op>, String> {
    drag_multi_with_push_set(snapshot, items, delta, mode, is_cancelled, false)
}

pub(crate) fn drag_multi_with_push_set(
    snapshot: &Snapshot,
    items: &[DragItem],
    delta: Point,
    mode: DragMode,
    is_cancelled: &dyn Fn() -> bool,
    couple_set: bool,
) -> Result<Vec<Op>, String> {
    let mut unique: Vec<DragItem> = Vec::with_capacity(items.len());
    for item in items {
        if !unique.contains(item) {
            unique.push(item.clone());
        }
    }
    if unique.len() < 2 {
        return crate::drag::drag_with_cancel(snapshot, &unique, delta, mode, is_cancelled);
    }
    if delta == Point::ZERO {
        return Ok(Vec::new());
    }
    if is_cancelled() {
        return Err("drag cancelled".into());
    }

    let resolved = resolve_multi_targets(&snapshot.board, &unique)?;
    clamp_drag(
        delta,
        mode.conflict == ConflictMode::Reject,
        is_cancelled,
        |d| try_drag_multi_at(snapshot, &resolved, d, mode, couple_set),
    )
}

struct MultiSegTarget {
    seg_idx: usize,
    prev_idx: Option<usize>,
    next_idx: Option<usize>,
    a_fixed: bool,
    b_fixed: bool,
    a_translates: bool,
    b_translates: bool,
}

struct MultiViaTarget {
    via_idx: usize,
    attached_tracks: Vec<usize>,
}

struct ResolvedMulti {
    segments: Vec<MultiSegTarget>,
    vias: Vec<MultiViaTarget>,
    preserve_nets: Vec<NetId>,
}

fn resolve_multi_targets(b: &Board, items: &[DragItem]) -> Result<ResolvedMulti, String> {
    let mut seg_indices: Vec<usize> = Vec::new();
    let mut via_indices: Vec<usize> = Vec::new();
    let mut selected_seg_uuids: HashSet<String> = HashSet::new();
    let mut selected_via_uuids: HashSet<String> = HashSet::new();
    let mut preserve_nets: Vec<NetId> = Vec::new();

    for item in items {
        match item {
            DragItem::Segment(uuid) => {
                let Some(idx) = b.tracks.iter().position(|t| &t.uuid == uuid) else {
                    return Err(format!("track '{uuid}' not found"));
                };
                let t = &b.tracks[idx];
                match protection(b, t) {
                    Some(Protection::Locked) => return Err(format!("cannot drag locked track '{uuid}': unlock it first")),
                    Some(Protection::Owned) => return Err(format!("cannot drag mechanically owned track '{uuid}'")),
                    None => {}
                }
                if !matches!(t.geom, TrackGeom::Segment { .. }) {
                    return Err(format!(
                        "cannot drag arc track '{uuid}' directly; drag a straight segment"
                    ));
                }
                if selected_seg_uuids.insert(t.uuid.clone()) {
                    seg_indices.push(idx);
                    if !preserve_nets.contains(&t.net) {
                        preserve_nets.push(t.net);
                    }
                }
            }
            DragItem::Via(uuid) => {
                let Some(idx) = b.vias.iter().position(|v| &v.uuid == uuid) else {
                    return Err(format!("via '{uuid}' not found"));
                };
                let v = &b.vias[idx];
                match protection(b, v) {
                    Some(Protection::Locked) => return Err(format!("cannot drag locked via '{uuid}': unlock it first")),
                    Some(Protection::Owned) => return Err(format!("cannot drag mechanically owned via '{uuid}'")),
                    None => {}
                }
                if selected_via_uuids.insert(v.uuid.clone()) {
                    via_indices.push(idx);
                    if !preserve_nets.contains(&v.net) {
                        preserve_nets.push(v.net);
                    }
                }
            }
            DragItem::Corner { .. } => {
                return Err("multi-item drag supports track segments and vias, not corners".into());
            }
        }
    }

    let stack = b.copper_stack();
    let mut segments = Vec::with_capacity(seg_indices.len());
    for &seg_idx in &seg_indices {
        let t = &b.tracks[seg_idx];
        let (a, end_b) = t.endpoints();
        let (net, layer) = (t.net, t.layer);

        let resolve_end = |p: Point| -> (Option<usize>, bool, bool) {
            let at = tracks_at_point(b, net, layer, p);
            let adj_selected_track = at
                .iter()
                .any(|&i| i != seg_idx && selected_seg_uuids.contains(&b.tracks[i].uuid));
            let adj_selected_via = via_indices.iter().any(|&vi| {
                let v = &b.vias[vi];
                v.net == net
                    && v.pos == p
                    && ticad_geom::index::via_layers(&stack, v).contains(layer)
            });
            if adj_selected_track || adj_selected_via {
                return (None, false, true);
            }
            if is_pad_or_via(b, net, layer, p) {
                return (None, true, false);
            }
            if at.len() != 2
                || at.iter().any(|&i| {
                    is_protected(b, &b.tracks[i])
                        || !matches!(b.tracks[i].geom, TrackGeom::Segment { .. })
                })
            {
                return (None, at.len() > 1, false);
            }
            let other = at.into_iter().find(|&i| i != seg_idx);
            (other, false, false)
        };

        let (prev_idx, a_fixed, a_translates) = resolve_end(a);
        let (next_idx, b_fixed, b_translates) = resolve_end(end_b);
        segments.push(MultiSegTarget {
            seg_idx,
            prev_idx,
            next_idx,
            a_fixed,
            b_fixed,
            a_translates,
            b_translates,
        });
    }

    let mut vias = Vec::with_capacity(via_indices.len());
    for &via_idx in &via_indices {
        let via = &b.vias[via_idx];
        let span = ticad_geom::index::via_layers(&stack, via);
        let attached_tracks: Vec<usize> = b
            .tracks
            .iter()
            .enumerate()
            .filter(|(_, t)| {
                t.net == via.net
                    && span.contains(t.layer)
                    && !selected_seg_uuids.contains(&t.uuid)
                    && (t.endpoints().0 == via.pos || t.endpoints().1 == via.pos)
            })
            .map(|(i, _)| i)
            .collect();
        for &i in &attached_tracks {
            if let Some(held) = protection(b, &b.tracks[i]) {
                let why = match held {
                    Protection::Locked => "locked",
                    Protection::Owned => "mechanically owned",
                };
                return Err(format!(
                    "cannot drag via '{}': attached track '{}' is {why}",
                    via.uuid, b.tracks[i].uuid
                ));
            }
            if !matches!(b.tracks[i].geom, TrackGeom::Segment { .. }) {
                return Err(format!(
                    "cannot drag via '{}' attached to arc track '{}'",
                    via.uuid, b.tracks[i].uuid
                ));
            }
        }
        vias.push(MultiViaTarget {
            via_idx,
            attached_tracks,
        });
    }

    Ok(ResolvedMulti {
        segments,
        vias,
        preserve_nets,
    })
}

fn build_multi_seg_polyline(
    b: &Board,
    seg: &MultiSegTarget,
    delta: Point,
    free_angle: bool,
    claimed_neighbours: &mut HashSet<String>,
) -> (Vec<String>, Track, Vec<Point>) {
    let s = &b.tracks[seg.seg_idx];
    let (a, end_b) = s.endpoints();
    let mut removed = Vec::new();

    let prev_idx = seg.prev_idx.filter(|&pi| claimed_neighbours.insert(b.tracks[pi].uuid.clone()));
    if let Some(pi) = prev_idx {
        removed.push(b.tracks[pi].uuid.clone());
    }
    removed.push(s.uuid.clone());
    let next_idx = seg.next_idx.filter(|&ni| claimed_neighbours.insert(b.tracks[ni].uuid.clone()));
    if let Some(ni) = next_idx {
        removed.push(b.tracks[ni].uuid.clone());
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
            pts.push(other_end(pi, a));
        } else if seg.a_fixed {
            pts.push(a);
        }
        pts.push(a_target);
        pts.push(b_target);
        if let Some(ni) = next_idx {
            pts.push(other_end(ni, end_b));
        } else if seg.b_fixed {
            pts.push(end_b);
        }
        return (removed, s.clone(), simplify_polyline(pts, true));
    }

    let dir_s = (end_b.x as f64 - a.x as f64, end_b.y as f64 - a.y as f64);
    let mut pts = Vec::new();

    let a_new = if seg.a_translates {
        a_target
    } else if let Some(pi) = prev_idx {
        let p_far = other_end(pi, a);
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
    } else if seg.a_fixed {
        pts.push(a);
        pts.extend(plan_waypoints(a, a_target, CornerStyle::Deg45, Posture::DiagonalFirst));
        a_target
    } else {
        a_target
    };

    pts.push(a_new);

    let b_new = if seg.b_translates {
        pts.push(b_target);
        b_target
    } else if let Some(ni) = next_idx {
        let q_far = other_end(ni, end_b);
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
    } else if seg.b_fixed {
        pts.push(b_target);
        pts.extend(plan_waypoints(b_target, end_b, CornerStyle::Deg45, Posture::StraightFirst));
        b_target
    } else {
        pts.push(b_target);
        b_target
    };

    let ab_dot =
        (b_new.x as f64 - a_new.x as f64) * dir_s.0 + (b_new.y as f64 - a_new.y as f64) * dir_s.1;
    if ab_dot < 0.0 && !seg.a_translates && !seg.b_translates {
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

fn try_drag_multi_at(
    snapshot: &Snapshot,
    resolved: &ResolvedMulti,
    delta: Point,
    mode: DragMode,
    couple_set: bool,
) -> Result<Vec<Op>, String> {
    let b = &*snapshot.board;
    let mut removed_tracks: Vec<String> = Vec::new();
    let mut removed_vias: Vec<String> = Vec::new();
    let mut new_tracks: Vec<Track> = Vec::new();
    let mut moved_vias: Vec<Via> = Vec::new();
    let mut per_track_pts: Vec<(Track, Vec<Point>)> = Vec::new();
    let mut claimed_neighbours: HashSet<String> = resolved
        .segments
        .iter()
        .map(|s| b.tracks[s.seg_idx].uuid.clone())
        .collect();

    for seg in &resolved.segments {
        let (rem, proto, pts) =
            build_multi_seg_polyline(b, seg, delta, mode.free_angle, &mut claimed_neighbours);
        for u in rem {
            if !removed_tracks.contains(&u) {
                removed_tracks.push(u);
            }
        }
        if pts.len() >= 2 {
            new_tracks.extend(line::reassemble(&proto, &pts));
            per_track_pts.push((proto, pts));
        }
    }

    for vt in &resolved.vias {
        let orig_via = &b.vias[vt.via_idx];
        let mut moved_via = orig_via.clone();
        moved_via.pos = Point::new(orig_via.pos.x + delta.x, orig_via.pos.y + delta.y);
        if !removed_vias.contains(&orig_via.uuid) {
            removed_vias.push(orig_via.uuid.clone());
        }
        for &ti in &vt.attached_tracks {
            let orig_t = &b.tracks[ti];
            if !removed_tracks.contains(&orig_t.uuid) {
                removed_tracks.push(orig_t.uuid.clone());
            }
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
        moved_vias.push(moved_via);
    }

    if new_tracks.is_empty() && moved_vias.is_empty() {
        return Ok(Vec::new());
    }

    let mut region = Rect::EMPTY;
    for u in &removed_tracks {
        if let Some(t) = b.tracks.iter().find(|t| &t.uuid == u) {
            region = region.union(&ticad_model::geom::track_bbox(t));
        }
    }
    for u in &removed_vias {
        if let Some(v) = b.vias.iter().find(|v| &v.uuid == u) {
            region = region.union(&via_bbox(v));
        }
    }
    for t in &new_tracks {
        region = region.union(&ticad_model::geom::track_bbox(t));
    }
    for v in &moved_vias {
        region = region.union(&via_bbox(v));
    }
    region = region.inflate(2_000_000);

    match mode.conflict {
        ConflictMode::Ignore => {
            let mut ops_list: Vec<Op> = removed_tracks
                .into_iter()
                .map(|uuid| Op::RemoveTrack { uuid })
                .collect();
            ops_list.extend(removed_vias.into_iter().map(|uuid| Op::RemoveVia { uuid }));
            ops_list.extend(moved_vias.into_iter().map(Op::AddVia));
            ops_list.extend(new_tracks.into_iter().map(Op::AddTrack));
            Ok(ops_list)
        }
        ConflictMode::Reject | ConflictMode::Stop => {
            let mut ops_list: Vec<Op> = removed_tracks
                .into_iter()
                .map(|uuid| Op::RemoveTrack { uuid })
                .collect();
            ops_list.extend(removed_vias.into_iter().map(|uuid| Op::RemoveVia { uuid }));
            let mut watch: HashSet<String> =
                new_tracks.iter().map(|t| t.uuid.clone()).collect();
            for v in &moved_vias {
                watch.insert(v.uuid.clone());
            }
            ops_list.extend(moved_vias.into_iter().map(Op::AddVia));
            ops_list.extend(new_tracks.into_iter().map(Op::AddTrack));
            verify_ops_with_nets(
                snapshot,
                &ops_list,
                region,
                &watch,
                &resolved.preserve_nets,
            )?;
            Ok(ops_list)
        }
        ConflictMode::Shove => {
            let removed_track_set: HashSet<String> = removed_tracks.iter().cloned().collect();
            let removed_via_set: HashSet<String> = removed_vias.iter().cloned().collect();

            let mut work = b.clone();
            work.tracks.retain(|t| !removed_track_set.contains(&t.uuid));
            work.vias.retain(|v| !removed_via_set.contains(&v.uuid));

            let shove_opts = shove::ShoveOptions {
                max_lines: 12,
                shove_vias: true,
            };
            let p = if couple_set {
                shove::push_set(&work, &[], &[], &new_tracks, &moved_vias, shove_opts)?
            } else {
                shove::push_movers(&work, &[], &[], &new_tracks, &moved_vias, shove_opts)?
            };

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
            for v in moved_vias {
                watch.insert(v.uuid.clone());
                ops_list.push(Op::AddVia(v));
            }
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
                &resolved.preserve_nets,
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
            let mut direct_watch: HashSet<String> =
                new_tracks.iter().map(|t| t.uuid.clone()).collect();
            for v in &moved_vias {
                direct_watch.insert(v.uuid.clone());
            }
            direct_ops.extend(moved_vias.iter().cloned().map(Op::AddVia));
            direct_ops.extend(new_tracks.into_iter().map(Op::AddTrack));
            if verify_ops_with_nets(
                snapshot,
                &direct_ops,
                region,
                &direct_watch,
                &resolved.preserve_nets,
            )
            .is_ok()
            {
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
                        vias: &moved_vias,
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
            let mut watch: HashSet<String> =
                walked_tracks.iter().map(|t| t.uuid.clone()).collect();
            for v in &moved_vias {
                watch.insert(v.uuid.clone());
            }
            ops_list.extend(moved_vias.into_iter().map(Op::AddVia));
            ops_list.extend(walked_tracks.into_iter().map(Op::AddTrack));
            verify_ops_with_nets(
                snapshot,
                &ops_list,
                region.inflate(1_000_000),
                &watch,
                &resolved.preserve_nets,
            )?;
            Ok(ops_list)
        }
    }
}
