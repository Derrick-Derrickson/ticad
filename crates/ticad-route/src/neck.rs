//! Automatic neck-down through narrow gaps (REQ_RTE_033).

use ticad_geom::{CopperIndex, ItemRef, Prim};
use ticad_model::*;
use ticad_rules::{Resolver, RuleKind, Subject};

use crate::session::{Blocker, Route};

/// Minimum permitted width and optional maximum continuous neck-down length for a segment.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NeckLimits {
    pub min_width: Nm,
    pub max_length: Option<Nm>,
}

/// Resolve the minimum permitted track width and maximum neck-down length for a segment on
/// `layer` of `net`.
pub fn resolve_neck_limits(b: &Board, net: NetId, layer: LayerId, from: Point, to: Point) -> NeckLimits {
    let res = Resolver::new(b);
    let prim = Prim::cap(from, to, 1);
    let sub = Subject {
        item: ItemRef::Track(u32::MAX),
        net,
        prims: std::slice::from_ref(&prim),
    };

    let wv = res.value_extended(b, &RuleKind::TrackWidth, sub, Some(layer));
    let track_min = wv
        .min
        .map_or(b.rules.min_track_width, |m| m.max(b.rules.min_track_width));

    let (nw_min, _, _, _) = res.item_limits_rule(b, &RuleKind::NeckWidth, sub, Some(layer));
    let neck_min = nw_min.or_else(|| res.value(b, &RuleKind::NeckWidth, sub, Some(layer)).opt);

    let (_, nl_max, _, _) = res.item_limits_rule(b, &RuleKind::NeckLength, sub, Some(layer));
    let max_length = nl_max.or_else(|| res.value(b, &RuleKind::NeckLength, sub, Some(layer)).opt);

    // DRC only permits narrowing below `track_min` when both `neck_width` and `neck_length`
    // rules apply; otherwise `track_min` is the narrowest legal width.
    let min_width = match (neck_min, max_length) {
        (Some(nm), Some(_)) if nm > 0 && nm < track_min => nm,
        _ => track_min,
    };

    NeckLimits {
        min_width,
        max_length,
    }
}

/// One planned straight segment `(a, b)` at `width` (nm).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct NeckSegment {
    pub a: Point,
    pub b: Point,
    pub width: Nm,
}

/// Plan segments from `from` to `to`: splits at rule-area boundaries so each part uses its
/// side's width and clearance, and narrows to the rule minimum for a blocked stretch when
/// `route.settings.neck_down` is on.
pub(crate) fn plan_segment(
    route: &Route,
    b: &Board,
    idx: &CopperIndex,
    from: Point,
    to: Point,
) -> Result<Vec<NeckSegment>, (Blocker, Point)> {
    if from == to {
        return Ok(Vec::new());
    }
    let regions = crate::limits_region::resolve_region_segments(
        b,
        route.net,
        route.layer,
        route.settings.width_choice,
        from,
        to,
    );
    let use_route_width = regions.len() == 1
        && regions[0].width
            == crate::sizes::resolve_sizes(b, route.net, route.layer, route.head).track_width;
    let mut out = Vec::with_capacity(regions.len());
    for mut rseg in regions {
        if use_route_width {
            rseg.width = route.width;
        }
        let mut sub = plan_region_segment(route, b, idx, rseg)?;
        out.append(&mut sub);
    }
    Ok(out)
}

fn plan_region_segment(
    route: &Route,
    b: &Board,
    idx: &CopperIndex,
    rseg: crate::limits_region::RegionSegment,
) -> Result<Vec<NeckSegment>, (Blocker, Point)> {
    let seg = |a, b, width| NeckSegment { a, b, width };
    let (from, to, w_pref) = (rseg.a, rseg.b, rseg.width);
    let rule_prim = crate::limits_region::region_probe(rseg.mid);
    let err = match route.check_segment_with_rule_prim(b, idx, from, to, w_pref, &rule_prim) {
        Ok(()) => return Ok(vec![seg(from, to, w_pref)]),
        Err(e) => e,
    };
    if !route.settings.neck_down {
        return Err(err);
    }

    let limits = resolve_neck_limits(b, route.net, route.layer, from, to);
    if limits.min_width <= 0 || limits.min_width >= w_pref {
        return Err(err);
    }
    if route
        .check_segment_with_rule_prim(b, idx, from, to, limits.min_width, &rule_prim)
        .is_err()
    {
        return Err(err);
    }

    let (lo_enter, p_enter) = find_enter(route, b, idx, from, to, w_pref);
    let p_exit = find_exit(route, b, idx, from, to, lo_enter, w_pref);

    if p_enter == p_exit {
        let mut out = Vec::new();
        if p_enter != from {
            out.push(seg(from, p_enter, w_pref));
        }
        if p_exit != to {
            out.push(seg(p_exit, to, w_pref));
        }
        if !out.is_empty() {
            return Ok(out);
        }
    }

    route.check_segment_with_rule_prim(b, idx, p_enter, p_exit, limits.min_width, &rule_prim)?;

    if let Some(max_len) = limits.max_length {
        let new_len = seg_len_nm(p_enter, p_exit);
        let existing_len = if p_enter == from {
            connected_neck_length(&route.tracks, route.layer, route.net, from, w_pref)
        } else {
            0
        };
        let total_len = existing_len.saturating_add(new_len);
        if total_len > max_len {
            let (blocker, furthest) = err;
            return Err((
                Blocker {
                    item: blocker.item,
                    what: format!(
                        "neck-down length {:.3}mm exceeds maximum {:.3}mm",
                        total_len as f64 / 1_000_000.0,
                        max_len as f64 / 1_000_000.0
                    ),
                    required: max_len,
                    actual: total_len,
                    at: p_enter,
                },
                furthest,
            ));
        }
    }

    let mut out = Vec::with_capacity(3);
    if p_enter != from {
        out.push(seg(from, p_enter, w_pref));
    }
    out.push(seg(p_enter, p_exit, limits.min_width));
    if p_exit != to {
        out.push(seg(p_exit, to, w_pref));
    }
    Ok(out)
}

fn lerp_point(from: Point, to: Point, t: f64) -> Point {
    Point::new(
        from.x + ((to.x - from.x) as f64 * t).round() as i64,
        from.y + ((to.y - from.y) as f64 * t).round() as i64,
    )
}

fn find_enter(
    route: &Route,
    b: &Board,
    idx: &CopperIndex,
    from: Point,
    to: Point,
    w_pref: Nm,
) -> (f64, Point) {
    let (mut lo, mut hi) = (0.0_f64, 1.0_f64);
    for _ in 0..24 {
        let mid = (lo + hi) * 0.5;
        let p = lerp_point(from, to, mid);
        if route.check_segment_with_width(b, idx, from, p, w_pref).is_ok() {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    let p = lerp_point(from, to, lo);
    if p != from && route.check_segment_with_width(b, idx, from, p, w_pref).is_ok() {
        (lo, p)
    } else {
        (0.0, from)
    }
}

fn find_exit(
    route: &Route,
    b: &Board,
    idx: &CopperIndex,
    from: Point,
    to: Point,
    lo_enter: f64,
    w_pref: Nm,
) -> Point {
    let end_cap = Prim::cap(to, to, w_pref / 2);
    if route.check(b, idx, &end_cap, &[route.layer]).is_some() {
        return to;
    }
    let (mut lo, mut hi) = (lo_enter, 1.0_f64);
    for _ in 0..24 {
        let mid = (lo + hi) * 0.5;
        let p = lerp_point(from, to, mid);
        if route.check_segment_with_width(b, idx, p, to, w_pref).is_ok() {
            hi = mid;
        } else {
            lo = mid;
        }
    }
    let p = lerp_point(from, to, hi);
    if p != to && route.check_segment_with_width(b, idx, p, to, w_pref).is_ok() {
        p
    } else {
        to
    }
}

fn seg_len_nm(a: Point, b: Point) -> Nm {
    let dx = (b.x - a.x) as f64;
    let dy = (b.y - a.y) as f64;
    dx.hypot(dy).round() as Nm
}

fn connected_neck_length(
    tracks: &[Track],
    layer: LayerId,
    net: NetId,
    from: Point,
    w_pref: Nm,
) -> Nm {
    let mut cur = from;
    let mut total = 0_i64;
    for tr in tracks.iter().rev() {
        if tr.layer != layer || tr.net != net || tr.width >= w_pref {
            break;
        }
        let (a, b) = tr.endpoints();
        if b == cur {
            total = total.saturating_add(seg_len_nm(a, b));
            cur = a;
        } else if a == cur {
            total = total.saturating_add(seg_len_nm(a, b));
            cur = b;
        } else {
            break;
        }
    }
    total
}
