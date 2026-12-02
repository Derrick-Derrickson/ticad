//! Route optimiser kernel (T2.483, REQ_RTE_085, ARCH_ROUTE_002).
//!
//! Shortens lines, removes redundant corners, merges collinear segment joints, smooths round
//! obstacles, and removes vias that are no longer needed, without changing connectivity and
//! without introducing DRC violations. Locked items and generated objects (such as tuning
//! patterns) are never modified.

use std::collections::HashSet;
use rayon::prelude::*;
use ticad_core::{new_uuid, ops, Op, Snapshot};
use ticad_drc::DrcOptions;
use ticad_geom::{CopperIndex, ItemRef};
use ticad_model::*;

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
/// Never changes connectivity, never modifies locked tracks/vias or generated objects
/// (e.g. tuning patterns), and produces identical output at any thread count.
pub fn optimise(snapshot: &Snapshot, lines: &[Line], effort: OptimiserEffort) -> Vec<Op> {
    if effort == OptimiserEffort::Off || lines.is_empty() {
        return Vec::new();
    }

    let orig_board = &*snapshot.board;
    let generated_uuids: HashSet<&str> = orig_board
        .groups
        .iter()
        .filter(|g| g.name.contains("tuning") || g.name.starts_with("generated"))
        .flat_map(|g| g.members.iter().map(String::as_str))
        .collect();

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
    // unnecessary layer-hop via pairs) on a working board, then assemble the resulting lines.
    let mut pre_board = orig_board.clone();
    let mut pre_ops: Vec<Op> = Vec::new();
    let mut touched_nets: HashSet<NetId> = HashSet::new();
    for l in &valid_lines {
        touched_nets.insert(l.net);
    }

    let mut active_track_uuids: HashSet<String> = selected_indices
        .iter()
        .map(|&i| orig_board.tracks[i].uuid.clone())
        .collect();

    remove_same_layer_vias(&mut pre_board, &mut active_track_uuids, &generated_uuids, &mut pre_ops);

    if effort == OptimiserEffort::High {
        remove_layer_hop_via_pairs(&mut pre_board, &mut active_track_uuids, &generated_uuids, &mut pre_ops);
    }

    // Re-assemble lines from `pre_board` for all `active_track_uuids`.
    let works = build_line_works(&pre_board, &active_track_uuids, &generated_uuids);

    // Parallel phase: optimise each LineWork using only immutable `pre_board` and `pre_idx`.
    let pre_idx = CopperIndex::build(&pre_board);
    let candidates: Vec<Option<Vec<TrackGeom>>> = works
        .par_iter()
        .map(|w| optimise_line_work(&pre_board, &pre_idx, w, effort))
        .collect();

    // Sequential acceptance phase: verify each changed line against the evolving board
    // and assign UUIDs deterministically on the main thread.
    let mut out_ops = pre_ops;
    let mut cur_board = pre_board;

    for (w, cand) in works.into_iter().zip(candidates) {
        let Some(new_geoms) = cand else {
            continue;
        };
        if new_geoms == w.orig_geoms {
            continue;
        }

        let region = geoms_bbox(&w.orig_geoms, w.width)
            .union(&geoms_bbox(&new_geoms, w.width))
            .inflate(1_000_000);

        let base_idx = pre_idx.rebuild(&cur_board);
        let base_viols = ticad_drc::run(
            &cur_board,
            &base_idx,
            &DrcOptions { region: Some(region), skip_unconnected: true },
        );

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
        let mut new_tracks = Vec::with_capacity(new_geoms.len());
        for g in &new_geoms {
            let t = Track {
                geom: g.clone(),
                width: w.width,
                layer: w.layer,
                net: w.net,
                locked: false,
                uuid: new_uuid(),
            };
            let op = Op::AddTrack(t.clone());
            if ops::apply(&mut trial, op.clone()).is_err() {
                added_ok = false;
                break;
            }
            trial_ops.push(op);
            new_tracks.push(t);
        }
        if !added_ok {
            continue;
        }

        let trial_idx = base_idx.rebuild(&trial);
        let trial_viols = ticad_drc::run(
            &trial,
            &trial_idx,
            &DrcOptions { region: Some(region), skip_unconnected: true },
        );

        if trial_viols.len() <= base_viols.len() {
            cur_board = trial;
            out_ops.extend(trial_ops);
        }
    }

    out_ops
}

fn geoms_bbox(geoms: &[TrackGeom], width: Nm) -> Rect {
    let mut r = Rect::EMPTY;
    let half = width / 2;
    for g in geoms {
        let b = match *g {
            TrackGeom::Segment { a, b } => Rect::from_points(a, b).inflate(half),
            TrackGeom::Arc { start, mid, end } => Rect::from_points(start, mid)
                .union(&Rect::from_points(mid, end))
                .inflate(half),
        };
        r = r.union(&b);
    }
    r
}

fn has_pad_at(b: &Board, net: NetId, pos: Point) -> bool {
    b.footprints.iter().any(|fp| {
        fp.pads
            .iter()
            .any(|pd| pd.net == net && ticad_model::geom::pad_bbox(pd).contains(pos))
    })
}

/// Remove vias where all connected tracks of that net at `via.pos` are on a single copper layer
/// (and no pad is at `via.pos`), merging the two tracks' endpoints if needed.
fn remove_same_layer_vias(
    board: &mut Board,
    active_uuids: &mut HashSet<String>,
    generated_uuids: &HashSet<&str>,
    out_ops: &mut Vec<Op>,
) {
    loop {
        let mut removed_any = false;
        let vias_snapshot: Vec<Via> = board.vias.iter().cloned().collect();
        for v in vias_snapshot {
            if v.locked || generated_uuids.contains(v.uuid.as_str()) {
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
                || generated_uuids.contains(t0.uuid.as_str())
                || generated_uuids.contains(t1.uuid.as_str())
            {
                continue;
            }
            if !active_uuids.contains(&t0.uuid) && !active_uuids.contains(&t1.uuid) {
                continue;
            }

            let op = Op::RemoveVia { uuid: v.uuid.clone() };
            if ops::apply(board, op.clone()).is_ok() {
                out_ops.push(op);
                removed_any = true;
                break;
            }
        }
        if !removed_any {
            break;
        }
    }
}

/// Eliminate unnecessary layer-hop via pairs (`Via1 -> Line_on_B -> Via2`) when a legal
/// direct/walkaround route exists on layer `A` without increasing DRC violations.
fn remove_layer_hop_via_pairs(
    board: &mut Board,
    active_uuids: &mut HashSet<String>,
    generated_uuids: &HashSet<&str>,
    out_ops: &mut Vec<Op>,
) {
    loop {
        let mut changed = false;
        // Assemble all active lines on the current board.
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
            for &idx in &l.tracks {
                visited[idx] = true;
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
            if has_pad_at(board, l.net, p1) || has_pad_at(board, l.net, p2) {
                continue;
            }

            let Some(v1) = board
                .vias
                .iter()
                .find(|v| v.net == l.net && v.pos == p1 && !v.locked && !generated_uuids.contains(v.uuid.as_str()))
                .cloned()
            else {
                continue;
            };
            let Some(v2) = board
                .vias
                .iter()
                .find(|v| v.net == l.net && v.pos == p2 && !v.locked && !generated_uuids.contains(v.uuid.as_str()))
                .cloned()
            else {
                continue;
            };
            if v1.uuid == v2.uuid {
                continue;
            }

            // Find the single other track at p1 and p2 (must be on the same target layer A != l.layer).
            let other_at = |pos: Point| -> Option<LayerId> {
                let mut others = board.tracks.iter().filter(|t| {
                    t.net == l.net && {
                        let (a, e) = t.endpoints();
                        (a == pos || e == pos) && !l.tracks.iter().any(|&idx| board.tracks[idx].uuid == t.uuid)
                    }
                });
                let first = others.next()?;
                if others.next().is_some() {
                    return None;
                }
                if first.layer == l.layer || first.locked || generated_uuids.contains(first.uuid.as_str()) {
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

            // Try straight segment p1 -> p2 on target_layer; verify 0 new DRC violations.
            let region = Rect::from_points(p1, p2).inflate(1_000_000);
            let base_idx = CopperIndex::build(board);
            let base_viols = ticad_drc::run(
                board,
                &base_idx,
                &DrcOptions { region: Some(region), skip_unconnected: true },
            );

            let mut trial = board.clone();
            let mut trial_ops = Vec::new();
            let line_uuids: Vec<String> = l.tracks.iter().map(|&idx| board.tracks[idx].uuid.clone()).collect();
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

            let trial_idx = CopperIndex::build(&trial);
            let trial_viols = ticad_drc::run(
                &trial,
                &trial_idx,
                &DrcOptions { region: Some(region), skip_unconnected: true },
            );

            if trial_viols.len() <= base_viols.len() {
                for u in &line_uuids {
                    active_uuids.remove(u);
                }
                active_uuids.insert(new_uuid_str);
                *board = trial;
                out_ops.extend(trial_ops);
                changed = true;
                break;
            }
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
    work: &LineWork,
    effort: OptimiserEffort,
) -> Option<Vec<TrackGeom>> {
    if !work.all_segments {
        // Preserve arcs: only optimise straight-segment runs between arcs?
        // For now, keep lines containing arcs intact unless trivial.
        return None;
    }

    let ignore: HashSet<&str> = work.orig_uuids.iter().map(String::as_str).collect();
    let ctx = ProbeCtx {
        board,
        idx,
        net: work.net,
        layer: work.layer,
        width: work.width,
        ignore: &ignore,
    };
    let mut pts = work.pts.clone();

    // 1. Collinear & foldback cleanup
    pts = clean_collinear(pts);

    // 2. Shortcut / redundant corner removal
    if effort == OptimiserEffort::Low {
        pts = shortcut_local(&ctx, pts);
    } else {
        pts = shortcut_greedy(&ctx, pts, effort == OptimiserEffort::High);
    }

    // 3. 45-degree chamfering on sharp corners (Medium / High)
    if effort != OptimiserEffort::Low {
        pts = chamfer_corners(&ctx, pts);
    }

    // 4. Final collinear cleanup
    pts = clean_collinear(pts);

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
                // a == c: 180-degree foldback back to the same point
                pts.remove(k);
                changed = true;
                continue;
            }
            let perp = (cross(a, m, c) / ac_len).abs();
            if perp < 5.0 {
                // Check if m lies between a and c (or is a foldback along the same line)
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

struct ProbeCtx<'a> {
    board: &'a Board,
    idx: &'a CopperIndex,
    net: NetId,
    layer: LayerId,
    width: Nm,
    ignore: &'a HashSet<&'a str>,
}

/// Fast check if a single segment `a -> b` on `(net, layer)` with `width` is clear of
/// other-net copper on `layer` using the prebuilt `CopperIndex` (no board clone).
fn is_segment_clean(ctx: &ProbeCtx<'_>, a: Point, b: Point) -> bool {
    if a == b {
        return true;
    }
    let prim = ticad_geom::Prim::cap(a, b, ctx.width / 2);
    let req = ctx.board.rules.clearance.max(150_000);
    let margin = req * 2 + ctx.width;
    let bb = Rect::from_points(a, b).inflate(margin);
    for j in ctx.idx.query_items(ctx.layer, &bb) {
        let it = &ctx.idx.items[j as usize];
        if it.has_net(ctx.net) && !it.hole_only {
            continue;
        }
        if it.fill.is_some() {
            continue;
        }
        if let ItemRef::Track(ti) = it.item
            && ctx.ignore.contains(ctx.board.tracks[ti as usize].uuid.as_str())
        {
            continue;
        }
        let g = ctx.idx.gap_prims_item(std::slice::from_ref(&prim), ctx.layer, j, req as f64);
        if g < req as f64 - ticad_drc::DRC_EPSILON {
            return false;
        }
    }
    true
}

fn shortcut_local(ctx: &ProbeCtx<'_>, mut pts: Vec<Point>) -> Vec<Point> {
    let mut i = 0;
    while i + 2 < pts.len() {
        if is_segment_clean(ctx, pts[i], pts[i + 2]) {
            pts.remove(i + 1);
        } else {
            i += 1;
        }
    }
    pts
}

fn shortcut_greedy(ctx: &ProbeCtx<'_>, mut pts: Vec<Point>, smooth_obstacles: bool) -> Vec<Point> {
    let mut i = 0;
    while i + 2 < pts.len() {
        let mut jumped = false;
        let mut j = pts.len() - 1;
        while j >= i + 2 {
            if is_segment_clean(ctx, pts[i], pts[j]) {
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

/// Try wrapping a straight line `a -> b` around a single blocking obstacle using `line::reshape`.
fn try_smooth_around(ctx: &ProbeCtx<'_>, a: Point, b: Point) -> Option<Vec<Point>> {
    let mut work = ctx.board.clone();
    work.tracks.retain(|t| !ctx.ignore.contains(t.uuid.as_str()));
    let probe = Track {
        geom: TrackGeom::Segment { a, b },
        width: ctx.width,
        layer: ctx.layer,
        net: ctx.net,
        locked: false,
        uuid: "__opt_smooth__".into(),
    };
    let region = Rect::from_points(a, b).inflate(ctx.width + 1_000_000);
    let base_idx = CopperIndex::build(&work);
    let base_viols = ticad_drc::run(
        &work,
        &base_idx,
        &DrcOptions { region: Some(region), skip_unconnected: true },
    );

    work.tracks.push(probe.clone());
    let probe_idx = CopperIndex::build(&work);
    let probe_viols = ticad_drc::run(
        &work,
        &probe_idx,
        &DrcOptions { region: Some(region), skip_unconnected: true },
    );

    // Find a clearance violation involving our probe track
    let blocker = probe_viols.iter().find_map(|v| {
        let req = v.required?;
        for &it in &v.items {
            match it {
                ItemRef::Track(ti) if work.tracks[ti as usize].uuid != probe.uuid => {
                    return Some((work.tracks[ti as usize].clone(), req));
                }
                ItemRef::Via(vi) => {
                    let via = &work.vias[vi as usize];
                    let obs = Track {
                        geom: TrackGeom::Segment { a: via.pos, b: via.pos },
                        width: via.size,
                        layer: ctx.layer,
                        net: via.net,
                        locked: true,
                        uuid: String::new(),
                    };
                    return Some((obs, req));
                }
                ItemRef::Pad { fp: fp_i, pad: pad_i } => {
                    let pd = &work.footprints[fp_i as usize].pads[pad_i as usize];
                    let obs_w = pd.size.0.max(pd.size.1);
                    let obs = Track {
                        geom: TrackGeom::Segment { a: pd.pos, b: pd.pos },
                        width: obs_w,
                        layer: ctx.layer,
                        net: pd.net,
                        locked: true,
                        uuid: String::new(),
                    };
                    return Some((obs, req));
                }
                _ => {}
            }
        }
        None
    })?;

    let dummy_line = Line {
        tracks: vec![0],
        pts: vec![a, b],
        geoms: vec![TrackGeom::Segment { a, b }],
        net: ctx.net,
        layer: ctx.layer,
        width: ctx.width,
    };
    let reshaped = line::reshape(&dummy_line, &blocker.0, blocker.1).ok()?;
    if reshaped.len() < 2 {
        return None;
    }

    // Verify the reshaped path is DRC-clean
    work.tracks.retain(|t| t.uuid != probe.uuid);
    for seg_pts in reshaped.windows(2) {
        if seg_pts[0] == seg_pts[1] {
            continue;
        }
        work.tracks.push(Track {
            geom: TrackGeom::Segment { a: seg_pts[0], b: seg_pts[1] },
            width: ctx.width,
            layer: ctx.layer,
            net: ctx.net,
            locked: false,
            uuid: "__opt_smooth_seg__".into(),
        });
    }
    let final_idx = CopperIndex::build(&work);
    let final_viols = ticad_drc::run(
        &work,
        &final_idx,
        &DrcOptions { region: Some(region), skip_unconnected: true },
    );
    if final_viols.len() <= base_viols.len() {
        Some(reshaped)
    } else {
        None
    }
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
        // Only chamfer sharp turns (>= ~78°, i.e. cos_turn <= 0.2). 45° turns have cos ≈ 0.707.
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
