//! Region-dependent routing rules (REQ_RTE_037) and per-net/net-class layer
//! restrictions while routing (REQ_RTE_038).

use ticad_geom::prim::P;
use ticad_geom::{ItemRef, Prim};
use ticad_model::*;
use ticad_rules::{Resolver, RuleKind, Subject};

use crate::session::Blocker;
use crate::settings::WidthChoice;

/// A straight sub-segment resolved against rule areas on its side of any crossed boundary.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RegionSegment {
    pub a: Point,
    pub b: Point,
    pub width: Nm,
    pub clearance: Nm,
    pub mid: Point,
}

/// Zero-radius point probe at `mid` used for region queries in [`Resolver`], so endcap
/// overhang at a boundary split point does not bleed into the neighbouring region.
pub(crate) fn region_probe(mid: Point) -> Prim {
    Prim::Cap { a: P::from(mid), b: P::from(mid), r: 0.0 }
}

/// Check whether `net` is permitted on `layer` at `prim` according to `routing_layers`,
/// `permitted_layers`, and `disallow track` rules (REQ_RTE_038).
///
/// Returns `Some(Blocker)` naming all permitted copper layers when `layer` is forbidden.
pub fn check_permitted_layer(
    b: &Board,
    res: &Resolver,
    net: NetId,
    layer: LayerId,
    at: Point,
    prim: &Prim,
) -> Option<Blocker> {
    if !res.has_routing_layer_rules() {
        return None;
    }
    let subj = Subject {
        item: ItemRef::Track(u32::MAX),
        net,
        prims: std::slice::from_ref(prim),
    };
    let (rule_label, _sev) = res.permitted_layer_verdict(b, subj, layer)?;

    let permitted: Vec<String> = b
        .copper_stack()
        .into_iter()
        .filter(|&l| res.permitted_layer_verdict(b, subj, l).is_none())
        .map(|l| b.layer_name(l).to_string())
        .collect();
    let permitted_str = if permitted.is_empty() {
        "none".to_string()
    } else {
        permitted.join(", ")
    };

    Some(Blocker {
        item: None,
        what: format!(
            "layer {} is not permitted for net {} by rule '{rule_label}' (permitted layers: {permitted_str})",
            b.layer_name(layer),
            b.net_name(net),
        ),
        required: 0,
        actual: 0,
        at,
    })
}

/// Split segment `(from, to)` at every intersection with a rule-area boundary on `layer`.
pub fn split_segment_at_rule_areas(
    b: &Board,
    layer: LayerId,
    from: Point,
    to: Point,
) -> Vec<(Point, Point)> {
    if from == to {
        return Vec::new();
    }
    if b.zones.is_empty() || b.custom_rules.trim().is_empty() {
        return vec![(from, to)];
    }

    let mut hits: Vec<(f64, Point)> = Vec::new();
    for z in &b.zones {
        if !z.layers.contains(layer) || z.name.is_empty() {
            continue;
        }
        for ring in &z.outline {
            let n = ring.len();
            if n < 3 {
                continue;
            }
            for i in 0..n {
                let c = ring[i];
                let d = ring[(i + 1) % n];
                collect_edge_intersections(from, to, c, d, &mut hits);
            }
        }
    }

    if hits.is_empty() {
        return vec![(from, to)];
    }

    hits.sort_by(|x, y| x.0.total_cmp(&y.0));
    let mut pts = Vec::with_capacity(hits.len() + 2);
    pts.push(from);
    for (_, p) in hits {
        if p != *pts.last().unwrap() && p != to {
            pts.push(p);
        }
    }
    pts.push(to);

    pts.windows(2).map(|w| (w[0], w[1])).collect()
}

/// Split `(from, to)` at rule-area boundaries on `layer` and resolve each part's width and
/// clearance from `Resolver` at its midpoint (REQ_RTE_037).
pub fn resolve_region_segments(
    b: &Board,
    net: NetId,
    layer: LayerId,
    width_choice: WidthChoice,
    from: Point,
    to: Point,
) -> Vec<RegionSegment> {
    let parts = split_segment_at_rule_areas(b, layer, from, to);
    if parts.is_empty() {
        return Vec::new();
    }
    let res = Resolver::new(b);
    let mut out: Vec<RegionSegment> = Vec::with_capacity(parts.len());
    for (a, b_pt) in parts {
        let mid = Point::new(a.x + (b_pt.x - a.x) / 2, a.y + (b_pt.y - a.y) / 2);
        let probe = region_probe(mid);
        let sub = Subject {
            item: ItemRef::Track(u32::MAX),
            net,
            prims: std::slice::from_ref(&probe),
        };
        let width = match width_choice {
            WidthChoice::Rule => {
                let wv = res.value_extended(b, &RuleKind::TrackWidth, sub, Some(layer));
                let track_min = wv
                    .min
                    .map_or(b.rules.min_track_width, |m| m.max(b.rules.min_track_width));
                wv.preferred()
                    .unwrap_or(b.rules.min_track_width)
                    .max(track_min)
            }
            WidthChoice::Fixed(w) => w,
        };
        let cv = res.value_extended(b, &RuleKind::Clearance, sub, Some(layer));
        let clearance = cv
            .min
            .or(cv.opt)
            .unwrap_or_else(|| b.net_clearance(net).max(b.rules.min_clearance))
            .max(b.rules.min_clearance);
        if let Some(prev) = out.last_mut()
            && prev.width == width
            && prev.clearance == clearance
        {
            prev.b = b_pt;
            prev.mid = Point::new(
                prev.a.x + (prev.b.x - prev.a.x) / 2,
                prev.a.y + (prev.b.y - prev.a.y) / 2,
            );
        } else {
            out.push(RegionSegment { a, b: b_pt, width, clearance, mid });
        }
    }
    out
}

/// Exact integer-arithmetic intersection of open segment `(a, b)` with closed edge `(c, d)`.
fn collect_edge_intersections(
    a: Point,
    b: Point,
    c: Point,
    d: Point,
    out: &mut Vec<(f64, Point)>,
) {
    let dx1 = (b.x - a.x) as i128;
    let dy1 = (b.y - a.y) as i128;
    let dx2 = (d.x - c.x) as i128;
    let dy2 = (d.y - c.y) as i128;
    let denom = dx1 * dy2 - dy1 * dx2;

    if denom != 0 {
        let rx = (c.x - a.x) as i128;
        let ry = (c.y - a.y) as i128;
        let mut num_t = rx * dy2 - ry * dx2;
        let mut num_u = rx * dy1 - ry * dx1;
        let mut den = denom;
        if den < 0 {
            den = -den;
            num_t = -num_t;
            num_u = -num_u;
        }
        if num_t > 0 && num_t < den && num_u >= 0 && num_u <= den {
            let t = num_t as f64 / den as f64;
            let px = a.x + (dx1 as f64 * t).round() as i64;
            let py = a.y + (dy1 as f64 * t).round() as i64;
            out.push((t, Point::new(px, py)));
        }
        return;
    }

    // Collinear case: if edge endpoints lie strictly inside (a, b), split there.
    let len2 = dx1 * dx1 + dy1 * dy1;
    if len2 == 0 {
        return;
    }
    for p in [c, d] {
        let px = (p.x - a.x) as i128;
        let py = (p.y - a.y) as i128;
        if dx1 * py - dy1 * px == 0 {
            let dot = px * dx1 + py * dy1;
            if dot > 0 && dot < len2 {
                out.push((dot as f64 / len2 as f64, p));
            }
        }
    }
}
