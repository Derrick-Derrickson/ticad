//! Net-level routing limits: maximum via count (REQ_RTE_039) and parallel-length-dependent
//! spacing (REQ_RTE_040).

use ticad_geom::prim::{gap, P};
use ticad_geom::{CopperIndex, CopperItem, ItemRef, Prim};
use ticad_model::*;
use ticad_rules::{Resolver, RuleKind, Subject};

use crate::session::Blocker;

/// Maximum number of committed tracks of `net` inspected per parallel-length check so the
/// step check stays bounded even on huge power/ground nets.
const MAX_COMMITTED_TRACKS: usize = 512;

/// Minimum |cos(angle)| (~5 deg) for two segments to be considered parallel.
const PARALLEL_COS_MIN: f64 = 0.996;

/// Check whether placing one more via on `net` would exceed the `via_count` maximum rule
/// of the net or its net class (counting both committed and pending vias).
pub fn check_via_limit(
    b: &Board,
    res: &Resolver,
    net: NetId,
    pending_vias: &[Via],
    at: Point,
    prim: &Prim,
) -> Option<Blocker> {
    let sub = Subject { item: ItemRef::Via(u32::MAX), net, prims: std::slice::from_ref(prim) };
    let (_, max_opt, rule_name, _) = res.item_limits_rule(b, &RuleKind::ViaCount, sub, None);
    let limit = max_opt?;
    let committed = b.vias.iter().filter(|v| v.net == net).count();
    let pending = pending_vias.iter().filter(|v| v.net == net).count();
    let current = committed + pending;
    let proposed = current + 1;
    if limit < 0 || (proposed as i64) > limit {
        let rule = rule_name.unwrap_or("via_count");
        return Some(Blocker {
            item: None,
            what: format!(
                "via count {proposed} (currently {current}) exceeds maximum {limit} for net {} (rule '{rule}')",
                b.net_name(net)
            ),
            required: limit.max(0),
            actual: proposed as Nm,
            at,
        });
    }
    None
}

/// If a parallel-length spacing rule applies between `net` and `other.net` on `layer`,
/// `prim` is parallel to `other` within the rule's larger spacing, and the cumulative parallel
/// length (committed + pending + `prim`) exceeds the rule's threshold, return the larger
/// spacing and a short description.
#[allow(clippy::too_many_arguments)]
pub fn parallel_clearance_for(
    b: &Board,
    idx: &CopperIndex,
    res: &Resolver,
    net: NetId,
    pending_tracks: &[Track],
    prim: &Prim,
    other: &CopperItem,
    layer: LayerId,
    normal_req: Nm,
) -> Option<(Nm, String)> {
    if !res.has_parallel_rules() || other.fill.is_some() || other.hole_only || other.net == net {
        return None;
    }
    let Prim::Cap { a, b: bpt, r } = *prim else {
        return None;
    };
    if a == bpt {
        return None;
    }

    let me_sub = Subject { item: ItemRef::Track(u32::MAX), net, prims: std::slice::from_ref(prim) };
    let them_sub = Subject { item: other.item, net: other.net, prims: &other.prims };
    let (threshold, par_clear, rule_name) =
        res.parallel_clearance_rule(b, me_sub, them_sub, Some(layer))?;

    if par_clear <= normal_req {
        return None;
    }

    // Only trigger when the proposed segment itself runs parallel to `other` closer than `par_clear`.
    let overlaps_other = other.prims.iter().any(|op| {
        matches!(op, Prim::Cap { a: oa, b: ob, .. } if oa != ob && seg_parallel_overlap(a, bpt, *oa, *ob).is_some())
            && gap(prim, op) < par_clear as f64 - ticad_drc::DRC_EPSILON
    });
    if !overlaps_other {
        return None;
    }

    if parallel_length_exceeds(b, idx, net, other.net, layer, pending_tracks, (a, bpt, r), par_clear, threshold) {
        return Some((
            par_clear,
            format!("parallel-length rule '{rule_name}' (>{:.3} mm)", threshold as f64 / 1_000_000.0),
        ));
    }
    None
}

/// Project `s2 = (a2, b2)` onto `s1 = (a1, b1)` if they are parallel; returns the overlapping
/// interval `[lo, hi]` in `[0, |b1 - a1|]` when `hi > lo`.
fn seg_parallel_overlap(a1: P, b1: P, a2: P, b2: P) -> Option<(f64, f64)> {
    let dx1 = b1.x - a1.x;
    let dy1 = b1.y - a1.y;
    let len1 = (dx1 * dx1 + dy1 * dy1).sqrt();
    let dx2 = b2.x - a2.x;
    let dy2 = b2.y - a2.y;
    let len2 = (dx2 * dx2 + dy2 * dy2).sqrt();
    if len1 <= 1.0 || len2 <= 1.0 {
        return None;
    }
    let ux = dx1 / len1;
    let uy = dy1 / len1;
    let vx = dx2 / len2;
    let vy = dy2 / len2;
    if (ux * vx + uy * vy).abs() < PARALLEL_COS_MIN {
        return None;
    }
    let t0 = (a2.x - a1.x) * ux + (a2.y - a1.y) * uy;
    let t1 = (b2.x - a1.x) * ux + (b2.y - a1.y) * uy;
    let lo = t0.min(t1).max(0.0);
    let hi = t0.max(t1).min(len1);
    (hi > lo + 1.0).then_some((lo, hi))
}

/// Sum the length of merged `[lo, hi]` intervals.
fn merged_interval_len(intervals: &mut [(f64, f64)]) -> f64 {
    if intervals.is_empty() {
        return 0.0;
    }
    intervals.sort_by(|x, y| x.0.total_cmp(&y.0));
    let mut total = 0.0;
    let mut cur = intervals[0];
    for &(lo, hi) in &intervals[1..] {
        if lo <= cur.1 {
            cur.1 = cur.1.max(hi);
        } else {
            total += cur.1 - cur.0;
            cur = (lo, hi);
        }
    }
    total + (cur.1 - cur.0)
}

#[allow(clippy::too_many_arguments)]
fn parallel_length_exceeds(
    b: &Board,
    idx: &CopperIndex,
    net: NetId,
    other_net: NetId,
    layer: LayerId,
    pending_tracks: &[Track],
    current_seg: (P, P, f64),
    par_clear: Nm,
    threshold: Nm,
) -> bool {
    let mut total = 0.0_f64;
    let thresh_f = threshold as f64;
    let mut intervals = Vec::new();

    let mut add_seg = |a: P, bpt: P, half_w: f64| -> bool {
        let prim = Prim::Cap { a, b: bpt, r: half_w };
        let search_bb = prim.bbox().inflate(par_clear + 2_000_000);
        intervals.clear();
        for j in idx.query_items(layer, &search_bb) {
            let it = &idx.items[j as usize];
            if it.net != other_net || it.fill.is_some() || it.hole_only {
                continue;
            }
            for op in &it.prims {
                let Prim::Cap { a: oa, b: ob, .. } = *op else { continue };
                if oa == ob {
                    continue;
                }
                if let Some(iv) = seg_parallel_overlap(a, bpt, oa, ob)
                    && gap(&prim, op) < par_clear as f64 - ticad_drc::DRC_EPSILON
                {
                    intervals.push(iv);
                }
            }
        }
        total += merged_interval_len(&mut intervals);
        total > thresh_f + ticad_drc::DRC_EPSILON
    };

    if add_seg(current_seg.0, current_seg.1, current_seg.2) {
        return true;
    }

    for tr in pending_tracks.iter().filter(|t| t.net == net && t.layer == layer) {
        if let TrackGeom::Segment { a, b: tb } = tr.geom
            && a != tb
            && add_seg(P::from(a), P::from(tb), tr.width as f64 / 2.0)
        {
            return true;
        }
    }

    for tr in b.tracks.iter().filter(|t| t.net == net && t.layer == layer).take(MAX_COMMITTED_TRACKS) {
        if let TrackGeom::Segment { a, b: tb } = tr.geom
            && a != tb
            && add_seg(P::from(a), P::from(tb), tr.width as f64 / 2.0)
        {
            return true;
        }
    }

    false
}
