//! Corner fillets (REQ_RTE_086) and arc-to-segment conversion (REQ_RTE_087).

use ticad_core::mech_owner::is_owned;
use std::collections::{HashMap, HashSet};

use ticad_core::{new_uuid, Op, Snapshot};
use ticad_geom::prim::{gap, ArcC, P};
use ticad_geom::{CopperIndex, ItemRef, Prim};
use ticad_model::{Board, LayerId, NetId, Nm, Point, Track, TrackGeom};
use ticad_rules::{Resolver, Subject};

use crate::limits_region::check_permitted_layer;

/// A corner or arc that could not be converted, with the reason it was skipped.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FilletSkip {
    pub at: Point,
    pub reason: String,
}

/// Summary of a `fillet` or `arcs_to_segments` operation.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FilletReport {
    pub applied: usize,
    pub skipped: Vec<FilletSkip>,
}

/// Replace each selected corner between two straight segments by a tangent arc of `radius`,
/// shortening the segments, and skipping corners where `radius` does not fit, items are locked,
/// or the resulting arc fails the region/clearance check.
pub fn fillet(snapshot: &Snapshot, selection: &[String], radius: Nm) -> Vec<Op> {
    fillet_with_report(snapshot, selection, radius).0
}

/// Like [`fillet`], also returning a [`FilletReport`] with counts and skip reasons.
pub fn fillet_with_report(
    snapshot: &Snapshot,
    selection: &[String],
    radius: Nm,
) -> (Vec<Op>, FilletReport) {
    let mut report = FilletReport::default();
    if selection.is_empty() || radius <= 0 {
        return (Vec::new(), report);
    }

    let board = &snapshot.board;
    let selected: HashSet<&str> = selection.iter().map(String::as_str).collect();
    let idx = CopperIndex::build(board);
    let mut res = Resolver::new(board);

    let mut active: Vec<Option<WorkingTrack>> = board
        .tracks
        .iter()
        .enumerate()
        .map(|(i, t)| {
            Some(WorkingTrack {
                track: t.clone(),
                orig_idx: Some(i),
            })
        })
        .collect();

    // Collect candidate corners from the initial selected straight segments.
    // Sorting deterministically ensures reproducible results regardless of input order.
    let mut candidates = collect_corner_candidates(board, &selected);
    candidates.sort_by_key(|c| (c.corner.x, c.corner.y, c.idx_a, c.idx_b));

    // Map original track index -> current active slot index (updated when a segment is shortened).
    let mut slot_of_orig: Vec<Option<usize>> = (0..board.tracks.len()).map(Some).collect();
    let mut removed_orig: HashSet<usize> = HashSet::new();

    for cand in candidates {
        let (Some(slot_a), Some(slot_b)) = (slot_of_orig[cand.idx_a], slot_of_orig[cand.idx_b])
        else {
            report.skipped.push(FilletSkip {
                at: cand.corner,
                reason: "shared segment was consumed by an adjacent fillet".into(),
            });
            continue;
        };
        if slot_a == slot_b {
            continue;
        }
        let (Some(wt_a), Some(wt_b)) = (active[slot_a].as_ref(), active[slot_b].as_ref()) else {
            continue;
        };
        let t_a = &wt_a.track;
        let t_b = &wt_b.track;

        let owned = is_owned(board, &t_a.uuid) || is_owned(board, &t_b.uuid);
        if owned && !(t_a.locked || t_b.locked) {
            report.skipped.push(FilletSkip {
                at: cand.corner,
                reason: "track is mechanically owned".into(),
            });
            continue;
        }
        if t_a.locked || t_b.locked {
            report.skipped.push(FilletSkip {
                at: cand.corner,
                reason: "track is locked".into(),
            });
            continue;
        }
        if t_a.layer != t_b.layer || t_a.net != t_b.net || t_a.width != t_b.width {
            report.skipped.push(FilletSkip {
                at: cand.corner,
                reason: "segments differ in layer, net, or width".into(),
            });
            continue;
        }
        if has_junction_or_via_at(board, &active, slot_a, slot_b, t_a.layer, cand.corner) {
            report.skipped.push(FilletSkip {
                at: cand.corner,
                reason: "junction or via at corner".into(),
            });
            continue;
        }
        if has_pad_at(board, t_a.layer, t_a.net, cand.corner) {
            report.skipped.push(FilletSkip {
                at: cand.corner,
                reason: "pad at corner".into(),
            });
            continue;
        }

        let Some((a, b)) = orient_corner_endpoints(t_a, t_b, cand.corner) else {
            continue;
        };

        let geom = match compute_tangent_arc(a, cand.corner, b, radius) {
            Ok(g) => g,
            Err(reason) => {
                report.skipped.push(FilletSkip {
                    at: cand.corner,
                    reason,
                });
                continue;
            }
        };

        let arc_prim = Prim::arc(geom.p1, geom.mid, geom.p2, t_a.width / 2);
        if let Some(reason) = check_prims_region(
            board,
            &idx,
            &mut res,
            t_a.net,
            t_a.layer,
            geom.mid,
            std::slice::from_ref(&arc_prim),
            &[cand.idx_a, cand.idx_b],
        ) {
            report.skipped.push(FilletSkip {
                at: cand.corner,
                reason,
            });
            continue;
        }

        // Apply the fillet to the working set.
        let template = t_a.clone();
        if let Some(oi) = active[slot_a].take().and_then(|w| w.orig_idx) {
            removed_orig.insert(oi);
        }
        if let Some(oi) = active[slot_b].take().and_then(|w| w.orig_idx) {
            removed_orig.insert(oi);
        }
        slot_of_orig[cand.idx_a] = None;
        slot_of_orig[cand.idx_b] = None;

        if a != geom.p1 {
            let s1 = Track {
                geom: TrackGeom::Segment { a, b: geom.p1 },
                uuid: new_uuid(),
                ..template.clone()
            };
            let new_slot = active.len();
            active.push(Some(WorkingTrack { track: s1, orig_idx: None }));
            slot_of_orig[cand.idx_a] = Some(new_slot);
        }
        let arc_track = Track {
            geom: TrackGeom::Arc {
                start: geom.p1,
                mid: geom.mid,
                end: geom.p2,
            },
            uuid: new_uuid(),
            ..template.clone()
        };
        active.push(Some(WorkingTrack { track: arc_track, orig_idx: None }));
        if geom.p2 != b {
            let s2 = Track {
                geom: TrackGeom::Segment { a: geom.p2, b },
                uuid: new_uuid(),
                ..template
            };
            let new_slot = active.len();
            active.push(Some(WorkingTrack { track: s2, orig_idx: None }));
            slot_of_orig[cand.idx_b] = Some(new_slot);
        }

        report.applied += 1;
    }

    if report.applied == 0 {
        return (Vec::new(), report);
    }

    let mut ops = Vec::new();
    let mut removed_sorted: Vec<usize> = removed_orig.into_iter().collect();
    removed_sorted.sort_unstable();
    for oi in removed_sorted {
        ops.push(Op::RemoveTrack {
            uuid: board.tracks[oi].uuid.clone(),
        });
    }
    for wt in active.into_iter().flatten() {
        if wt.orig_idx.is_none() {
            ops.push(Op::AddTrack(wt.track));
        }
    }
    (ops, report)
}

/// Replace each selected arc track by two straight segments meeting at the tangent intersection.
pub fn arcs_to_segments(snapshot: &Snapshot, selection: &[String]) -> Vec<Op> {
    arcs_to_segments_with_report(snapshot, selection).0
}

/// Like [`arcs_to_segments`], also returning a [`FilletReport`] with counts and skip reasons.
pub fn arcs_to_segments_with_report(
    snapshot: &Snapshot,
    selection: &[String],
) -> (Vec<Op>, FilletReport) {
    let mut report = FilletReport::default();
    if selection.is_empty() {
        return (Vec::new(), report);
    }

    let board = &snapshot.board;
    let selected: HashSet<&str> = selection.iter().map(String::as_str).collect();
    let idx = CopperIndex::build(board);
    let mut res = Resolver::new(board);
    let mut ops = Vec::new();

    for (ti, t) in board.tracks.iter().enumerate() {
        if !selected.contains(t.uuid.as_str()) {
            continue;
        }
        let TrackGeom::Arc { start, mid, end } = t.geom else {
            continue;
        };
        if t.locked {
            report.skipped.push(FilletSkip {
                at: mid,
                reason: "track is locked".into(),
            });
            continue;
        }
        if is_owned(board, &t.uuid) {
            report.skipped.push(FilletSkip {
                at: mid,
                reason: "track is mechanically owned".into(),
            });
            continue;
        }
        let Some(arc) = ArcC::from_3pts(P::from(start), P::from(mid), P::from(end)) else {
            report.skipped.push(FilletSkip {
                at: mid,
                reason: "degenerate arc".into(),
            });
            continue;
        };
        let half_sweep = arc.sweep.abs() * 0.5;
        if half_sweep >= std::f64::consts::FRAC_PI_2 - 1e-6 {
            report.skipped.push(FilletSkip {
                at: mid,
                reason: "arc sweep is 180 degrees or more".into(),
            });
            continue;
        }

        let a_mid = arc.a0 + arc.sweep * 0.5;
        let dist = arc.r / half_sweep.cos();
        let corner = Point::new(
            (arc.c.x + dist * a_mid.cos()).round() as Nm,
            (arc.c.y + dist * a_mid.sin()).round() as Nm,
        );
        if corner == start || corner == end {
            report.skipped.push(FilletSkip {
                at: mid,
                reason: "tangent intersection collapses segment".into(),
            });
            continue;
        }

        let mut ignore = vec![ti];
        for (oi, other) in board.tracks.iter().enumerate() {
            if oi != ti && other.layer == t.layer && other.net == t.net {
                let (a, b) = other.endpoints();
                if a == start || b == start || a == end || b == end {
                    ignore.push(oi);
                }
            }
        }
        let seg_prims = [
            Prim::cap(start, corner, t.width / 2),
            Prim::cap(corner, end, t.width / 2),
        ];
        if let Some(reason) = check_prims_region(
            board,
            &idx,
            &mut res,
            t.net,
            t.layer,
            corner,
            &seg_prims,
            &ignore,
        ) {
            report.skipped.push(FilletSkip { at: corner, reason });
            continue;
        }

        ops.push(Op::RemoveTrack {
            uuid: t.uuid.clone(),
        });
        ops.push(Op::AddTrack(Track {
            geom: TrackGeom::Segment { a: start, b: corner },
            uuid: new_uuid(),
            ..t.clone()
        }));
        ops.push(Op::AddTrack(Track {
            geom: TrackGeom::Segment { a: corner, b: end },
            uuid: new_uuid(),
            ..t.clone()
        }));
        report.applied += 1;
    }

    (ops, report)
}

struct WorkingTrack {
    track: Track,
    orig_idx: Option<usize>,
}

struct CornerCandidate {
    corner: Point,
    idx_a: usize,
    idx_b: usize,
}

struct ArcPlacement {
    p1: Point,
    mid: Point,
    p2: Point,
}

fn collect_corner_candidates(board: &Board, selected: &HashSet<&str>) -> Vec<CornerCandidate> {
    let mut by_endpoint: HashMap<(LayerId, Point), Vec<usize>> = HashMap::new();
    for (i, t) in board.tracks.iter().enumerate() {
        if !selected.contains(t.uuid.as_str()) {
            continue;
        }
        if let TrackGeom::Segment { a, b } = t.geom {
            if a == b {
                continue;
            }
            by_endpoint.entry((t.layer, a)).or_default().push(i);
            by_endpoint.entry((t.layer, b)).or_default().push(i);
        }
    }

    let mut out = Vec::new();
    for ((_layer, corner), idxs) in by_endpoint {
        if idxs.len() == 2 {
            let (idx_a, idx_b) = if idxs[0] < idxs[1] {
                (idxs[0], idxs[1])
            } else {
                (idxs[1], idxs[0])
            };
            out.push(CornerCandidate { corner, idx_a, idx_b });
        }
    }
    out
}

fn has_junction_or_via_at(
    board: &Board,
    active: &[Option<WorkingTrack>],
    slot_a: usize,
    slot_b: usize,
    layer: LayerId,
    corner: Point,
) -> bool {
    let stack = board.copper_stack();
    for v in &board.vias {
        if v.pos == corner && crate::via::span_layers_of(&stack, v.layers).contains(&layer) {
            return true;
        }
    }
    for (idx, slot) in active.iter().enumerate() {
        if idx == slot_a || idx == slot_b {
            continue;
        }
        let Some(wt) = slot.as_ref() else { continue };
        if wt.track.layer != layer {
            continue;
        }
        let (p, q) = wt.track.endpoints();
        if p == corner || q == corner {
            return true;
        }
    }
    false
}

fn has_pad_at(board: &Board, layer: LayerId, net: NetId, corner: Point) -> bool {
    board.footprints.iter().any(|fp| {
        fp.pads.iter().any(|pd| {
            pd.net == net
                && pd.layers.contains(layer)
                && ticad_model::geom::pad_bbox(pd).contains(corner)
        })
    })
}

fn orient_corner_endpoints(t_a: &Track, t_b: &Track, corner: Point) -> Option<(Point, Point)> {
    let (a0, a1) = t_a.endpoints();
    let (b0, b1) = t_b.endpoints();
    let a = if a1 == corner {
        a0
    } else if a0 == corner {
        a1
    } else {
        return None;
    };
    let b = if b0 == corner {
        b1
    } else if b1 == corner {
        b0
    } else {
        return None;
    };
    Some((a, b))
}

fn compute_tangent_arc(a: Point, corner: Point, b: Point, radius: Nm) -> Result<ArcPlacement, String> {
    let fx = (corner.x - a.x) as f64;
    let fy = (corner.y - a.y) as f64;
    let gx = (b.x - corner.x) as f64;
    let gy = (b.y - corner.y) as f64;
    let len_in = fx.hypot(fy);
    let len_out = gx.hypot(gy);
    if len_in < 1.0 || len_out < 1.0 {
        return Err("segment is too short".into());
    }

    let (ux, uy) = (fx / len_in, fy / len_in);
    let (vx, vy) = (gx / len_out, gy / len_out);
    let cross = ux * vy - uy * vx;
    let dot = ux * vx + uy * vy;
    if cross.abs() < 1e-9 && dot > 0.0 {
        return Err("segments are collinear".into());
    }
    if cross.abs() < 1e-9 && dot < 0.0 {
        return Err("180-degree reversal cannot be filleted".into());
    }

    let theta = cross.atan2(dot).abs();
    let tan_half = (theta / 2.0).tan();
    if !tan_half.is_finite() || tan_half < 1e-9 {
        return Err("corner angle is too shallow".into());
    }

    let desired_d = (radius as f64) * tan_half;
    if desired_d > len_in + 0.5 || desired_d > len_out + 0.5 {
        return Err(format!(
            "radius {}mm does not fit segment lengths",
            radius as f64 / 1_000_000.0
        ));
    }
    let d = desired_d.min(len_in).min(len_out);
    if d < 1.0 {
        return Err("radius is too small for integer grid".into());
    }
    let r = d / tan_half;

    let p1f = (corner.x as f64 - ux * d, corner.y as f64 - uy * d);
    let p2f = (corner.x as f64 + vx * d, corner.y as f64 + vy * d);
    let (nx, ny) = if cross > 0.0 { (-uy, ux) } else { (uy, -ux) };
    let cf = (p1f.0 + nx * r, p1f.1 + ny * r);
    let dx = corner.x as f64 - cf.0;
    let dy = corner.y as f64 - cf.1;
    let dc = dx.hypot(dy);
    if dc < 1e-6 {
        return Err("degenerate arc geometry".into());
    }
    let mf = (cf.0 + dx / dc * r, cf.1 + dy / dc * r);

    let to_pt = |xy: (f64, f64)| Point::new(xy.0.round() as Nm, xy.1.round() as Nm);
    let (p1, mid, p2) = (to_pt(p1f), to_pt(mf), to_pt(p2f));
    if p1 == mid || mid == p2 || p1 == p2 || ArcC::from_3pts(p1.into(), mid.into(), p2.into()).is_none() {
        return Err("radius is too small for integer grid".into());
    }

    Ok(ArcPlacement { p1, mid, p2 })
}

#[allow(clippy::too_many_arguments)]
fn check_prims_region(
    board: &Board,
    idx: &CopperIndex,
    res: &mut Resolver,
    net: NetId,
    layer: LayerId,
    at: Point,
    prims: &[Prim],
    ignore_track_indices: &[usize],
) -> Option<String> {
    if prims.is_empty() {
        return None;
    }

    for prim in prims {
        if let Some(blocker) = check_permitted_layer(board, res, net, layer, at, prim) {
            return Some(blocker.what);
        }
    }

    for area in board.areas() {
        if !area.layers.contains(layer) || !area.forbids.track {
            continue;
        }
        let Some(outer) = area.outline.first().filter(|r| r.len() >= 3) else {
            continue;
        };
        let outer_poly = Prim::Poly {
            pts: outer.iter().map(|p| P::from(*p)).collect(),
        };
        if prims.iter().any(|prim| gap(prim, &outer_poly) <= 0.0) {
            return Some("keepout area forbids tracks".into());
        }
    }

    let mut bbox = prims[0].bbox();
    for prim in &prims[1..] {
        bbox = bbox.union(&prim.bbox());
    }
    let max_clear = res.max_clearance(board) + 1_000_000;
    let cands = idx.query_items(layer, &bbox.inflate(max_clear));
    res.prime_items(board, idx, &cands);

    let me = Subject {
        item: ItemRef::Track(u32::MAX),
        net,
        prims,
    };
    for j in cands {
        let it = &idx.items[j as usize];
        if it.fill.is_some() || crate::net_tie::copper_item_connectable_from(board, it, net) {
            continue;
        }
        if let ItemRef::Track(ti) = it.item
            && ignore_track_indices.contains(&(ti as usize))
        {
            continue;
        }
        let them = Subject {
            item: it.item,
            net: it.net,
            prims: &it.prims,
        };
        let req = if it.hole_only {
            res.hole_clearance(board, me, false, them, true, Some(layer))
        } else {
            res.clearance(board, me, them, Some(layer))
        };
        let g = idx.gap_prims_item(prims, layer, j, req as f64);
        if g < req as f64 - ticad_drc::DRC_EPSILON {
            let desc = ticad_drc::describe(board, it.item);
            return Some(format!("clearance violation with {desc} on {layer}"));
        }
    }

    None
}
