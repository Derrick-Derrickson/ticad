//! Route optimiser kernel (T2.483, REQ_RTE_085, ARCH_ROUTE_002).
//!
//! Shortens lines, removes redundant corners, merges collinear segment joints, smooths round
//! obstacles, and removes vias that are no longer needed, without changing connectivity and
//! without introducing DRC violations. Locked items and generated objects (such as tuning
//! patterns) are never modified.

use ticad_core::mech_owner::is_owned;
use std::collections::{HashMap, HashSet};
use rayon::prelude::*;
use ticad_conn::Connectivity;
use ticad_core::{new_uuid, ops, Op, Snapshot};
use ticad_geom::{CopperIndex, ItemRef, Prim};
use ticad_model::*;
use ticad_rules::{Resolver, Subject};

use crate::line::{self, cross, f, pt, Line};
use crate::OptimiserEffort;

/// A unit of line work to optimise after via/merge preprocessing.
struct LineWork {
    orig_uuids: Vec<String>,
    orig_geoms: Vec<TrackGeom>,
    net: NetId,
    layer: LayerId,
    width: Nm,
    /// `true` if `orig_geoms` are all straight segments.
    all_segments: bool,
    pts: Vec<Point>,
}

/// Optimise `lines` on `snapshot` at the given `effort`, returning `Op`s for one commit.
///
/// Never changes connectivity, never modifies locked or mechanically owned tracks/vias, and produces identical
/// output at any thread count.
pub fn optimise(snapshot: &Snapshot, lines: &[Line], effort: OptimiserEffort) -> Vec<Op> {
    optimise_excluding(snapshot, lines, effort, &HashSet::new())
}

/// Optimise `lines` on `snapshot` at the given `effort`, leaving any item whose UUID is in
/// `excluded_uuids` (e.g. `(generated ...)` members from the session tree) untouched.
pub fn optimise_excluding(
    snapshot: &Snapshot,
    lines: &[Line],
    effort: OptimiserEffort,
    excluded_uuids: &HashSet<String>,
) -> Vec<Op> {
    if effort == OptimiserEffort::Off || lines.is_empty() {
        return Vec::new();
    }

    let orig_board = &*snapshot.board;
    let generated_uuids: HashSet<&str> = excluded_uuids.iter().map(String::as_str).collect();

    // Collect valid, deduplicated lines (excluding locked and generated tracks).
    let mut seen_tracks: HashSet<usize> = HashSet::new();
    let mut selected_indices: HashSet<usize> = HashSet::new();
    let mut valid_lines: Vec<Line> = Vec::new();

    for l in lines {
        if l.tracks.is_empty() || l.pts.len() < 2 {
            continue;
        }
        if l.tracks.iter().any(|&idx| {
            idx >= orig_board.tracks.len()
                || orig_board.tracks[idx].locked
                || is_owned(orig_board, &orig_board.tracks[idx].uuid)
                || generated_uuids.contains(orig_board.tracks[idx].uuid.as_str())
                || seen_tracks.contains(&idx)
        }) {
            continue;
        }
        for &idx in &l.tracks {
            seen_tracks.insert(idx);
            selected_indices.insert(idx);
        }
        valid_lines.push(l.clone());
    }

    if valid_lines.is_empty() {
        return Vec::new();
    }

    // Sequential pre-pass: remove redundant vias (same-layer pass-through vias, and at High effort
    // unnecessary layer-hop via pairs) on a working board, verifying connectivity is unchanged.
    let mut pre_board = orig_board.clone();
    let mut pre_idx = CopperIndex::build(&pre_board);
    let mut pre_conn = ticad_conn::compute(&pre_board, &pre_idx);
    let res = Resolver::new(&pre_board);
    let edge_prims = ticad_drc::edge_prims(&pre_board);
    let mut pre_ops: Vec<Op> = Vec::new();

    let mut active_track_uuids: HashSet<String> = selected_indices
        .iter()
        .map(|&i| orig_board.tracks[i].uuid.clone())
        .collect();

    remove_same_layer_vias(
        &mut pre_board,
        &mut pre_idx,
        &mut pre_conn,
        &mut active_track_uuids,
        &generated_uuids,
        &mut pre_ops,
    );

    if effort == OptimiserEffort::High {
        remove_layer_hop_via_pairs(
            &mut pre_board,
            &mut pre_idx,
            &mut pre_conn,
            &res,
            &edge_prims,
            &mut active_track_uuids,
            &generated_uuids,
            &mut pre_ops,
        );
    }

    // Re-assemble lines from `pre_board` for all `active_track_uuids`.
    let works = build_line_works(&pre_board, &active_track_uuids, &generated_uuids);

    // Parallel phase: optimise each LineWork using only immutable `pre_board` and `pre_idx`.
    let candidates: Vec<Option<Vec<TrackGeom>>> = works
        .par_iter()
        .map(|w| optimise_line_work(&pre_board, &pre_idx, &res, &edge_prims, w, effort))
        .collect();

    // Sequential acceptance phase: verify each changed line incrementally against the evolving
    // board, index, and connectivity, and assign UUIDs deterministically on the main thread.
    let mut out_ops = pre_ops;
    let mut cur_board = pre_board;
    let mut cur_idx = pre_idx;
    let mut cur_conn = pre_conn;

    for (w, cand) in works.into_iter().zip(candidates) {
        let Some(new_geoms) = cand else {
            continue;
        };
        if new_geoms == w.orig_geoms {
            continue;
        }

        // Fast clearance + edge pre-check against the current evolving index before cloning.
        let ignore: HashSet<&str> = w.orig_uuids.iter().map(String::as_str).collect();
        let req_bound = net_clearance_bound(&cur_board, &res, w.net);
        let probe_ctx = ProbeCtx {
            board: &cur_board,
            idx: &cur_idx,
            res: &res,
            edge_prims: &edge_prims,
            net: w.net,
            layer: w.layer,
            width: w.width,
            req_bound,
            ignore: &ignore,
        };
        let all_clean = new_geoms.iter().all(|g| match *g {
            TrackGeom::Segment { a, b } => is_segment_clean(&probe_ctx, a, b),
            TrackGeom::Arc { .. } => false,
        });
        if !all_clean {
            continue;
        }

        let mut trial = cur_board.clone();
        let mut trial_ops = Vec::with_capacity(w.orig_uuids.len() + new_geoms.len());
        for u in &w.orig_uuids {
            let op = Op::RemoveTrack { uuid: u.clone() };
            if ops::apply(&mut trial, op.clone()).is_err() {
                trial_ops.clear();
                break;
            }
            trial_ops.push(op);
        }
        if trial_ops.is_empty() && !w.orig_uuids.is_empty() {
            continue;
        }

        let mut added_ok = true;
        for g in &new_geoms {
            let t = Track {
                geom: g.clone(),
                width: w.width,
                layer: w.layer,
                net: w.net,
                locked: false,
                uuid: new_uuid(),
            };
            let op = Op::AddTrack(t);
            if ops::apply(&mut trial, op.clone()).is_err() {
                added_ok = false;
                break;
            }
            trial_ops.push(op);
        }
        if !added_ok {
            continue;
        }

        let trial_idx = cur_idx.rebuild(&trial);
        let trial_conn = cur_conn.update(&trial, &trial_idx, &[w.net]);
        let no_vias: HashSet<&str> = HashSet::new();
        if !net_connectivity_unchanged(
            &cur_board,
            &cur_idx,
            &cur_conn,
            &trial,
            &trial_idx,
            &trial_conn,
            w.net,
            &ignore,
            &no_vias,
        ) {
            continue;
        }

        cur_board = trial;
        cur_idx = trial_idx;
        cur_conn = trial_conn;
        out_ops.extend(trial_ops);
    }

    out_ops
}

pub(crate) fn net_clearance_bound(board: &Board, res: &Resolver, net: NetId) -> Nm {
    let subj = Subject { item: ItemRef::Track(0), net, prims: &[] };
    res.clearance_bound(board, subj).max(board.rules.clearance).max(150_000)
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum KeptKey<'a> {
    Pad(u32, u32),
    Zone(u32, u32),
    Uuid(&'a str),
}

/// Verify that `net`'s connectivity (ratsnest count and cluster partitioning of all kept
/// pads, zone fills, tracks, and vias) is identical between `(board_a, idx_a, conn_a)` and
/// `(board_b, idx_b, conn_b)`.
#[allow(clippy::too_many_arguments)]
fn net_connectivity_unchanged(
    board_a: &Board,
    idx_a: &CopperIndex,
    conn_a: &Connectivity,
    board_b: &Board,
    idx_b: &CopperIndex,
    conn_b: &Connectivity,
    net: NetId,
    removed_tracks: &HashSet<&str>,
    removed_vias: &HashSet<&str>,
) -> bool {
    let rats_a = conn_a.ratsnest.iter().filter(|e| e.net == net).count();
    let rats_b = conn_b.ratsnest.iter().filter(|e| e.net == net).count();
    if rats_a != rats_b {
        return false;
    }

    let mut a_clusters: HashMap<KeptKey<'_>, u32> = HashMap::new();
    for (i, it) in idx_a.items.iter().enumerate() {
        if it.net != net || it.hole_only {
            continue;
        }
        let key = match it.item {
            ItemRef::Pad { fp, pad } => KeptKey::Pad(fp, pad),
            ItemRef::ZoneFill { zone, fill } => KeptKey::Zone(zone, fill),
            ItemRef::Track(ti) => {
                let u = board_a.tracks[ti as usize].uuid.as_str();
                if removed_tracks.contains(u) {
                    continue;
                }
                KeptKey::Uuid(u)
            }
            ItemRef::Via(vi) => {
                let u = board_a.vias[vi as usize].uuid.as_str();
                if removed_vias.contains(u) {
                    continue;
                }
                KeptKey::Uuid(u)
            }
            _ => continue,
        };
        a_clusters.insert(key, conn_a.cluster[i]);
    }

    let mut a_to_b: HashMap<u32, u32> = HashMap::new();
    let mut b_to_a: HashMap<u32, u32> = HashMap::new();
    let mut matched = 0usize;

    for (j, it) in idx_b.items.iter().enumerate() {
        if it.net != net || it.hole_only {
            continue;
        }
        let key = match it.item {
            ItemRef::Pad { fp, pad } => KeptKey::Pad(fp, pad),
            ItemRef::ZoneFill { zone, fill } => KeptKey::Zone(zone, fill),
            ItemRef::Track(ti) => KeptKey::Uuid(board_b.tracks[ti as usize].uuid.as_str()),
            ItemRef::Via(vi) => KeptKey::Uuid(board_b.vias[vi as usize].uuid.as_str()),
            _ => continue,
        };
        let Some(&ca) = a_clusters.get(&key) else {
            continue;
        };
        let cb = conn_b.cluster[j];
        if let Some(&prev_cb) = a_to_b.get(&ca) {
            if prev_cb != cb {
                return false;
            }
        } else {
            a_to_b.insert(ca, cb);
        }
        if let Some(&prev_ca) = b_to_a.get(&cb) {
            if prev_ca != ca {
                return false;
            }
        } else {
            b_to_a.insert(cb, ca);
        }
        matched += 1;
    }

    matched == a_clusters.len()
}

fn has_pad_at(b: &Board, net: NetId, pos: Point) -> bool {
    b.footprints.iter().any(|fp| {
        fp.pads
            .iter()
            .any(|pd| pd.net == net && ticad_model::geom::pad_bbox(pd).contains(pos))
    })
}

/// Remove vias where all connected tracks of that net at `via.pos` are on a single copper layer
/// (and no pad/zone/off-center-annulus connection is broken), verifying connectivity via `conn`.
fn remove_same_layer_vias(
    board: &mut Board,
    idx: &mut CopperIndex,
    conn: &mut Connectivity,
    active_uuids: &mut HashSet<String>,
    generated_uuids: &HashSet<&str>,
    out_ops: &mut Vec<Op>,
) {
    let vias_snapshot: Vec<Via> = board.vias.iter().cloned().collect();
    let no_tracks: HashSet<&str> = HashSet::new();

    for v in vias_snapshot {
        if v.locked || is_owned(board, &v.uuid) || generated_uuids.contains(v.uuid.as_str()) {
            continue;
        }
        if has_pad_at(board, v.net, v.pos) || board.zones.iter().any(|z| z.net == v.net) {
            continue;
        }
        let connected: Vec<(usize, LayerId)> = board
            .tracks
            .iter()
            .enumerate()
            .filter(|(_, t)| {
                if t.net != v.net {
                    return false;
                }
                let (a, e) = t.endpoints();
                a == v.pos || e == v.pos
            })
            .map(|(i, t)| (i, t.layer))
            .collect();

        if connected.len() != 2 {
            continue;
        }
        let (i0, l0) = connected[0];
        let (i1, l1) = connected[1];
        if l0 != l1 {
            continue;
        }
        let t0 = &board.tracks[i0];
        let t1 = &board.tracks[i1];
        if t0.locked
            || t1.locked
            || is_owned(board, &t0.uuid)
            || is_owned(board, &t1.uuid)
            || generated_uuids.contains(t0.uuid.as_str())
            || generated_uuids.contains(t1.uuid.as_str())
        {
            continue;
        }
        if !active_uuids.contains(&t0.uuid) && !active_uuids.contains(&t1.uuid) {
            continue;
        }

        // Fast pre-check: if any other-layer item of `v.net` touches the via annulus, skip.
        let via_bb = Rect::from_points(v.pos, v.pos).inflate(v.size / 2 + 10_000);
        let other_layer_touch = board.copper_layers().iter().any(|layer| {
            layer != l0
                && idx.query_items(layer, &via_bb).into_iter().any(|j| {
                    let it = &idx.items[j as usize];
                    if it.net != v.net || it.hole_only {
                        return false;
                    }
                    !matches!(it.item, ItemRef::Via(vi) if board.vias[vi as usize].uuid == v.uuid)
                })
        });
        if other_layer_touch {
            continue;
        }

        let mut trial = board.clone();
        let op = Op::RemoveVia { uuid: v.uuid.clone() };
        if ops::apply(&mut trial, op.clone()).is_err() {
            continue;
        }
        let trial_idx = idx.rebuild(&trial);
        let trial_conn = conn.update(&trial, &trial_idx, &[v.net]);
        let mut removed_vias = HashSet::new();
        removed_vias.insert(v.uuid.as_str());
        if !net_connectivity_unchanged(
            board,
            idx,
            conn,
            &trial,
            &trial_idx,
            &trial_conn,
            v.net,
            &no_tracks,
            &removed_vias,
        ) {
            continue;
        }

        *board = trial;
        *idx = trial_idx;
        *conn = trial_conn;
        out_ops.push(op);
    }
}

/// Eliminate unnecessary layer-hop via pairs (`Via1 -> Line_on_B -> Via2`) when a legal
/// direct route exists on layer `A` without increasing DRC violations or changing connectivity.
#[allow(clippy::too_many_arguments)]
fn remove_layer_hop_via_pairs(
    board: &mut Board,
    idx: &mut CopperIndex,
    conn: &mut Connectivity,
    res: &Resolver,
    edge_prims: &[Prim],
    active_uuids: &mut HashSet<String>,
    generated_uuids: &HashSet<&str>,
    out_ops: &mut Vec<Op>,
) {
    loop {
        let mut changed = false;
        let mut visited = vec![false; board.tracks.len()];
        let mut lines = Vec::new();
        for i in 0..board.tracks.len() {
            if visited[i] || !active_uuids.contains(&board.tracks[i].uuid) {
                continue;
            }
            let l = Line::assemble(board, i);
            if l.tracks.is_empty() {
                continue;
            }
            for &ti in &l.tracks {
                visited[ti] = true;
            }
            lines.push(l);
        }

        for l in &lines {
            if l.pts.len() < 2 {
                continue;
            }
            let p1 = l.pts[0];
            let p2 = *l.pts.last().unwrap();
            if p1 == p2 {
                continue;
            }
            if has_pad_at(board, l.net, p1)
                || has_pad_at(board, l.net, p2)
                || board.zones.iter().any(|z| z.net == l.net)
            {
                continue;
            }

            let Some(v1) = board
                .vias
                .iter()
                .find(|v| v.net == l.net && v.pos == p1 && !v.locked && !is_owned(board, &v.uuid) && !generated_uuids.contains(v.uuid.as_str()))
                .cloned()
            else {
                continue;
            };
            let Some(v2) = board
                .vias
                .iter()
                .find(|v| v.net == l.net && v.pos == p2 && !v.locked && !is_owned(board, &v.uuid) && !generated_uuids.contains(v.uuid.as_str()))
                .cloned()
            else {
                continue;
            };
            if v1.uuid == v2.uuid {
                continue;
            }

            let other_at = |pos: Point| -> Option<LayerId> {
                let mut others = board.tracks.iter().filter(|t| {
                    t.net == l.net && {
                        let (a, e) = t.endpoints();
                        (a == pos || e == pos) && !l.tracks.iter().any(|&ti| board.tracks[ti].uuid == t.uuid)
                    }
                });
                let first = others.next()?;
                if others.next().is_some() {
                    return None;
                }
                if first.layer == l.layer || first.locked || is_owned(board, &first.uuid) || generated_uuids.contains(first.uuid.as_str()) {
                    return None;
                }
                if !active_uuids.contains(&first.uuid) {
                    return None;
                }
                Some(first.layer)
            };

            let Some(layer_a1) = other_at(p1) else { continue };
            let Some(layer_a2) = other_at(p2) else { continue };
            if layer_a1 != layer_a2 {
                continue;
            }
            let target_layer = layer_a1;

            let line_uuids: Vec<String> = l.tracks.iter().map(|&ti| board.tracks[ti].uuid.clone()).collect();
            let ignore: HashSet<&str> = line_uuids.iter().map(String::as_str).collect();
            let req_bound = net_clearance_bound(board, res, l.net);
            let probe_ctx = ProbeCtx {
                board,
                idx,
                res,
                edge_prims,
                net: l.net,
                layer: target_layer,
                width: l.width,
                req_bound,
                ignore: &ignore,
            };
            if !is_segment_clean(&probe_ctx, p1, p2) {
                continue;
            }

            let mut trial = board.clone();
            let mut trial_ops = Vec::new();
            for u in &line_uuids {
                let op = Op::RemoveTrack { uuid: u.clone() };
                ops::apply(&mut trial, op.clone()).unwrap();
                trial_ops.push(op);
            }
            for vu in [&v1.uuid, &v2.uuid] {
                let op = Op::RemoveVia { uuid: vu.clone() };
                ops::apply(&mut trial, op.clone()).unwrap();
                trial_ops.push(op);
            }
            let new_t = Track {
                geom: TrackGeom::Segment { a: p1, b: p2 },
                width: l.width,
                layer: target_layer,
                net: l.net,
                locked: false,
                uuid: new_uuid(),
            };
            let new_uuid_str = new_t.uuid.clone();
            let add_op = Op::AddTrack(new_t);
            ops::apply(&mut trial, add_op.clone()).unwrap();
            trial_ops.push(add_op);

            let trial_idx = idx.rebuild(&trial);
            let trial_conn = conn.update(&trial, &trial_idx, &[l.net]);
            let removed_vias: HashSet<&str> = [v1.uuid.as_str(), v2.uuid.as_str()].into_iter().collect();
            if !net_connectivity_unchanged(
                board,
                idx,
                conn,
                &trial,
                &trial_idx,
                &trial_conn,
                l.net,
                &ignore,
                &removed_vias,
            ) {
                continue;
            }

            for u in &line_uuids {
                active_uuids.remove(u);
            }
            active_uuids.insert(new_uuid_str);
            *board = trial;
            *idx = trial_idx;
            *conn = trial_conn;
            out_ops.extend(trial_ops);
            changed = true;
            break;
        }
        if !changed {
            break;
        }
    }
}

fn build_line_works(
    board: &Board,
    active_uuids: &HashSet<String>,
    generated_uuids: &HashSet<&str>,
) -> Vec<LineWork> {
    let mut visited = vec![false; board.tracks.len()];
    let mut works = Vec::new();

    for i in 0..board.tracks.len() {
        let t = &board.tracks[i];
        if visited[i] || t.locked || generated_uuids.contains(t.uuid.as_str()) || !active_uuids.contains(&t.uuid) {
            continue;
        }
        let l = Line::assemble(board, i);
        if l.tracks.is_empty() || l.pts.len() < 2 {
            continue;
        }
        if l.tracks
            .iter()
            .any(|&idx| board.tracks[idx].locked || generated_uuids.contains(board.tracks[idx].uuid.as_str()))
        {
            continue;
        }
        for &idx in &l.tracks {
            visited[idx] = true;
        }
        let orig_uuids = l.tracks.iter().map(|&idx| board.tracks[idx].uuid.clone()).collect();
        let all_segments = l.geoms.iter().all(|g| matches!(g, TrackGeom::Segment { .. }));
        works.push(LineWork {
            orig_uuids,
            orig_geoms: l.geoms,
            net: l.net,
            layer: l.layer,
            width: l.width,
            all_segments,
            pts: l.pts,
        });
    }
    works
}

fn optimise_line_work(
    board: &Board,
    idx: &CopperIndex,
    res: &Resolver,
    edge_prims: &[Prim],
    work: &LineWork,
    effort: OptimiserEffort,
) -> Option<Vec<TrackGeom>> {
    if !work.all_segments {
        return None;
    }

    let ignore: HashSet<&str> = work.orig_uuids.iter().map(String::as_str).collect();
    let req_bound = net_clearance_bound(board, res, work.net);
    let ctx = ProbeCtx {
        board,
        idx,
        res,
        edge_prims,
        net: work.net,
        layer: work.layer,
        width: work.width,
        req_bound,
        ignore: &ignore,
    };
    let pts = optimise_pts(&ctx, work.pts.clone(), effort, |_, _| true, true, None);

    if pts.len() < 2 {
        return None;
    }

    let new_geoms: Vec<TrackGeom> = pts
        .windows(2)
        .filter(|w| w[0] != w[1])
        .map(|w| TrackGeom::Segment { a: w[0], b: w[1] })
        .collect();

    if new_geoms.is_empty() || new_geoms == work.orig_geoms {
        None
    } else {
        Some(new_geoms)
    }
}

/// Run the polyline optimisation pipeline on `pts` at `effort`.
pub(crate) fn optimise_pts(
    ctx: &ProbeCtx<'_>,
    mut pts: Vec<Point>,
    effort: OptimiserEffort,
    allow_shortcut: impl Fn(Point, Point) -> bool,
    allow_chamfer: bool,
    max_span: Option<usize>,
) -> Vec<Point> {
    if effort == OptimiserEffort::Off || pts.len() < 3 {
        return pts;
    }

    // 1. Collinear & foldback cleanup
    pts = clean_collinear(pts);

    // 2. Shortcut / redundant corner removal
    if effort == OptimiserEffort::Low {
        pts = shortcut_local(ctx, pts, &allow_shortcut);
    } else {
        pts = shortcut_greedy(ctx, pts, effort == OptimiserEffort::High, &allow_shortcut, max_span);
    }

    // 3. 45-degree chamfering on sharp corners (Medium / High)
    if effort != OptimiserEffort::Low && allow_chamfer {
        pts = chamfer_corners(ctx, pts);
    }

    // 4. Final collinear cleanup
    clean_collinear(pts)
}

/// Remove repeated points, collinear midpoints, and 180-degree foldbacks.
fn clean_collinear(mut pts: Vec<Point>) -> Vec<Point> {
    pts.dedup();
    let mut changed = true;
    while changed && pts.len() >= 3 {
        changed = false;
        let mut k = 1;
        while k + 1 < pts.len() {
            let (a, m, c) = (f(pts[k - 1]), f(pts[k]), f(pts[k + 1]));
            let ac_len = ((c.0 - a.0).powi(2) + (c.1 - a.1).powi(2)).sqrt();
            if ac_len < 1.0 {
                pts.remove(k);
                changed = true;
                continue;
            }
            let perp = (cross(a, m, c) / ac_len).abs();
            if perp < 5.0 {
                let dot = (m.0 - a.0) * (c.0 - m.0) + (m.1 - a.1) * (c.1 - m.1);
                if dot >= 0.0 {
                    pts.remove(k);
                    changed = true;
                    continue;
                }
            }
            k += 1;
        }
    }
    pts
}

fn poly_len(pts: &[Point]) -> f64 {
    pts.windows(2).map(|w| w[0].dist(w[1])).sum()
}

pub(crate) struct ProbeCtx<'a> {
    pub(crate) board: &'a Board,
    pub(crate) idx: &'a CopperIndex,
    pub(crate) res: &'a Resolver,
    pub(crate) edge_prims: &'a [Prim],
    pub(crate) net: NetId,
    pub(crate) layer: LayerId,
    pub(crate) width: Nm,
    pub(crate) req_bound: Nm,
    pub(crate) ignore: &'a HashSet<&'a str>,
}

fn item_clearance(ctx: &ProbeCtx<'_>, it_ref: ItemRef, it_net: NetId, prim: &Prim) -> Nm {
    let subj_a = Subject { item: ItemRef::Track(0), net: ctx.net, prims: std::slice::from_ref(prim) };
    let subj_c = Subject { item: it_ref, net: it_net, prims: &[] };
    ctx.res.clearance(ctx.board, subj_a, subj_c, Some(ctx.layer)).max(150_000)
}

/// Fast check if a single segment `a -> b` on `(net, layer)` with `width` is clear of
/// other-net copper (including zone fills) and board edges using the prebuilt `CopperIndex`.
fn is_segment_clean(ctx: &ProbeCtx<'_>, a: Point, b: Point) -> bool {
    if a == b {
        return true;
    }
    let prim = Prim::cap(a, b, ctx.width / 2);
    let margin = ctx.req_bound * 2 + ctx.width;
    let bb = Rect::from_points(a, b).inflate(margin);

    let edge_req = ctx.res.edge_clearance(ctx.board, ItemRef::Track(0), false);
    if edge_req > 0 && !ctx.edge_prims.is_empty() {
        let edge_bb = Rect::from_points(a, b).inflate(edge_req + ctx.width);
        for ep in ctx.edge_prims {
            if edge_bb.intersects(&ep.bbox())
                && ticad_geom::gap(&prim, ep) < edge_req as f64 - ticad_drc::DRC_EPSILON
            {
                return false;
            }
        }
    }

    for j in ctx.idx.query_items(ctx.layer, &bb) {
        let it = &ctx.idx.items[j as usize];
        if crate::net_tie::copper_item_connectable_from(ctx.board, it, ctx.net) {
            continue;
        }
        if let ItemRef::Track(ti) = it.item
            && ctx.ignore.contains(ctx.board.tracks[ti as usize].uuid.as_str())
        {
            continue;
        }
        let req = item_clearance(ctx, it.item, it.net, &prim);
        let g = ctx.idx.gap_prims_item(std::slice::from_ref(&prim), ctx.layer, j, req as f64);
        if g < req as f64 - ticad_drc::DRC_EPSILON {
            return false;
        }
    }
    true
}

fn shortcut_local(
    ctx: &ProbeCtx<'_>,
    mut pts: Vec<Point>,
    allow_shortcut: &impl Fn(Point, Point) -> bool,
) -> Vec<Point> {
    let mut i = 0;
    while i + 2 < pts.len() {
        if allow_shortcut(pts[i], pts[i + 2]) && is_segment_clean(ctx, pts[i], pts[i + 2]) {
            pts.remove(i + 1);
        } else {
            i += 1;
        }
    }
    pts
}

fn shortcut_greedy(
    ctx: &ProbeCtx<'_>,
    mut pts: Vec<Point>,
    smooth_obstacles: bool,
    allow_shortcut: &impl Fn(Point, Point) -> bool,
    max_span: Option<usize>,
) -> Vec<Point> {
    let mut i = 0;
    while i + 2 < pts.len() {
        let mut jumped = false;
        let mut j = match max_span {
            Some(span) => (i + span).min(pts.len() - 1),
            None => pts.len() - 1,
        };
        while j >= i + 2 {
            if allow_shortcut(pts[i], pts[j]) && is_segment_clean(ctx, pts[i], pts[j]) {
                pts.drain(i + 1..j);
                jumped = true;
                break;
            }
            if smooth_obstacles
                && let Some(smoothed) = try_smooth_around(ctx, pts[i], pts[j])
            {
                let old_len = poly_len(&pts[i..=j]);
                let new_len = poly_len(&smoothed);
                if new_len + 1_000.0 < old_len {
                    let tail = pts.split_off(j + 1);
                    pts.truncate(i);
                    pts.extend(smoothed);
                    pts.extend(tail);
                    jumped = true;
                    break;
                }
            }
            j -= 1;
        }
        if !jumped {
            i += 1;
        }
    }
    pts
}

/// Try wrapping a straight line `a -> b` around a single blocking obstacle using `line::reshape`,
/// reusing the prebuilt `CopperIndex` without cloning the board or rebuilding indices.
fn try_smooth_around(ctx: &ProbeCtx<'_>, a: Point, b: Point) -> Option<Vec<Point>> {
    if a == b {
        return None;
    }
    let prim = Prim::cap(a, b, ctx.width / 2);
    let margin = ctx.req_bound * 2 + ctx.width;
    let bb = Rect::from_points(a, b).inflate(margin);

    let mut blocker: Option<(Track, Nm)> = None;
    for j in ctx.idx.query_items(ctx.layer, &bb) {
        let it = &ctx.idx.items[j as usize];
        if crate::net_tie::copper_item_connectable_from(ctx.board, it, ctx.net) {
            continue;
        }
        if let ItemRef::Track(ti) = it.item
            && ctx.ignore.contains(ctx.board.tracks[ti as usize].uuid.as_str())
        {
            continue;
        }
        let req = item_clearance(ctx, it.item, it.net, &prim);
        let g = ctx.idx.gap_prims_item(std::slice::from_ref(&prim), ctx.layer, j, req as f64);
        if g < req as f64 - ticad_drc::DRC_EPSILON {
            let obs = match it.item {
                ItemRef::Track(ti) => ctx.board.tracks[ti as usize].clone(),
                ItemRef::Via(vi) => {
                    let via = &ctx.board.vias[vi as usize];
                    Track {
                        geom: TrackGeom::Segment { a: via.pos, b: via.pos },
                        width: via.size,
                        layer: ctx.layer,
                        net: via.net,
                        locked: true,
                        uuid: String::new(),
                    }
                }
                ItemRef::Pad { fp: fp_i, pad: pad_i } => {
                    let pd = &ctx.board.footprints[fp_i as usize].pads[pad_i as usize];
                    let obs_w = pd.size.0.max(pd.size.1);
                    Track {
                        geom: TrackGeom::Segment { a: pd.pos, b: pd.pos },
                        width: obs_w,
                        layer: ctx.layer,
                        net: pd.net,
                        locked: true,
                        uuid: String::new(),
                    }
                }
                _ => continue,
            };
            blocker = Some((obs, req));
            break;
        }
    }

    let (obs, obs_req) = blocker?;
    let dummy_line = Line {
        tracks: vec![0],
        pts: vec![a, b],
        geoms: vec![TrackGeom::Segment { a, b }],
        net: ctx.net,
        layer: ctx.layer,
        width: ctx.width,
    };
    let reshaped = line::reshape(&dummy_line, &obs, obs_req).ok()?;
    if reshaped.len() < 2 {
        return None;
    }

    for seg_pts in reshaped.windows(2) {
        if !is_segment_clean(ctx, seg_pts[0], seg_pts[1]) {
            return None;
        }
    }
    Some(reshaped)
}

/// Chamfer sharp corners (e.g. ~90°) into 45° bevels when doing so strictly shortens the path
/// and introduces no DRC violations. 135° corners are left untouched for idempotence.
fn chamfer_corners(ctx: &ProbeCtx<'_>, mut pts: Vec<Point>) -> Vec<Point> {
    let mut i = 1;
    while i + 1 < pts.len() {
        let (a, b, c) = (f(pts[i - 1]), f(pts[i]), f(pts[i + 1]));
        let u = (b.0 - a.0, b.1 - a.1);
        let v = (c.0 - b.0, c.1 - b.1);
        let lu = (u.0 * u.0 + u.1 * u.1).sqrt();
        let lv = (v.0 * v.0 + v.1 * v.1).sqrt();
        if lu < ctx.width as f64 || lv < ctx.width as f64 {
            i += 1;
            continue;
        }
        let cos_turn = (u.0 * v.0 + u.1 * v.1) / (lu * lv);
        if cos_turn > 0.2 {
            i += 1;
            continue;
        }
        let d = (lu.min(lv) * 0.25).min((ctx.width * 2) as f64).max(ctx.width as f64 * 0.5);
        let p1 = pt((b.0 - u.0 / lu * d, b.1 - u.1 / lu * d));
        let p2 = pt((b.0 + v.0 / lv * d, b.1 + v.1 / lv * d));
        if p1 == p2 || p1 == pts[i - 1] || p2 == pts[i + 1] {
            i += 1;
            continue;
        }
        let old_len = pts[i - 1].dist(pts[i]) + pts[i].dist(pts[i + 1]);
        let new_len = pts[i - 1].dist(p1) + p1.dist(p2) + p2.dist(pts[i + 1]);
        if new_len + 1_000.0 < old_len && is_segment_clean(ctx, p1, p2) {
            pts[i] = p1;
            pts.insert(i + 1, p2);
            i += 2;
        } else {
            i += 1;
        }
    }
    pts
}
