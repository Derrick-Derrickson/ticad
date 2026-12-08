//! Layer change with automatic via, via type choice and layer pair toggling
//! (T2.475, REQ_RTE_019, REQ_RTE_020, REQ_RTE_021).

use ticad_geom::{CopperIndex, ItemRef, Prim, P};
use ticad_model::stack::ViaKind;
use ticad_model::{Board, LayerId, Point};

use crate::session::{Outcome, Route};
use crate::via::Padstack;

const ALL_VIA_KINDS: [ViaKind; 6] = [
    ViaKind::Through,
    ViaKind::Blind,
    ViaKind::Buried,
    ViaKind::Micro,
    ViaKind::StackedMicro,
    ViaKind::StaggeredMicro,
];

/// Via types permitted by `b`'s layer stack and design rules, in canonical order.
pub fn permitted_via_types(b: &Board) -> Vec<ViaKind> {
    if b.stack.spans.is_empty() {
        return vec![ViaKind::Through];
    }
    ALL_VIA_KINDS
        .into_iter()
        .filter(|&kind| {
            b.stack
                .spans
                .iter()
                .any(|s| s.kind == kind && !b.stack.spans_between(s.from, s.to).is_empty())
        })
        .collect()
}

/// Choose or step the active via type from `b`'s permitted types.
pub fn select_via_type(
    b: &Board,
    current: Option<ViaKind>,
    arg: &str,
) -> Result<Option<ViaKind>, String> {
    let raw = arg.trim().to_ascii_lowercase();
    if raw == "auto" || raw == "rule" {
        return Ok(None);
    }
    let permitted = permitted_via_types(b);
    let perm_str = if permitted.is_empty() {
        "none".to_owned()
    } else {
        permitted.iter().map(|k| k.as_str()).collect::<Vec<_>>().join(", ")
    };
    if raw == "next" || raw == "previous" || raw == "prev" {
        if permitted.is_empty() {
            return Err("no via types are permitted by the layer stack".into());
        }
        let forward = raw == "next";
        let next = match current.and_then(|c| permitted.iter().position(|&k| k == c)) {
            None => {
                if forward {
                    permitted[0]
                } else {
                    permitted[permitted.len() - 1]
                }
            }
            Some(i) => {
                if forward {
                    permitted[(i + 1) % permitted.len()]
                } else {
                    permitted[(i + permitted.len() - 1) % permitted.len()]
                }
            }
        };
        return Ok(Some(next));
    }
    let kind = ViaKind::parse(&raw).ok_or_else(|| {
        format!("unknown via type '{arg}' (permitted: {perm_str}; or auto/next)")
    })?;
    if !permitted.contains(&kind) {
        return Err(format!(
            "via type '{}' is not permitted by the design rules (permitted: {perm_str})",
            kind.as_str()
        ));
    }
    Ok(Some(kind))
}

/// Insert a rule-compliant via of the active/permitted type at `route.head` and continue on `target`.
pub fn change_layer(
    route: &mut Route,
    b: &Board,
    idx: &CopperIndex,
    target: LayerId,
) -> Outcome {
    route.via(b, idx, target)
}

/// Toggle between the two layers of `pair` by inserting a rule-compliant via at `route.head`.
pub fn toggle_layer_pair(
    route: &mut Route,
    b: &Board,
    idx: &CopperIndex,
    pair: (LayerId, LayerId),
) -> Outcome {
    let target = if route.layer == pair.0 { pair.1 } else { pair.0 };
    route.via(b, idx, target)
}

pub(crate) fn via_legal_at(
    route: &Route,
    b: &Board,
    idx: &CopperIndex,
    res: &ticad_rules::Resolver,
    holes: &[(ItemRef, P, P, f64)],
    via: &ticad_model::Via,
    via_layers: &[LayerId],
) -> bool {
    let prim = Prim::cap(via.pos, via.pos, via.size / 2);
    if route.check_item(b, idx, &prim, via_layers, true).is_some() {
        return false;
    }
    if crate::via_in_pad::check_via_in_pad(b, idx, via, res).is_err() {
        return false;
    }
    let min_h2h = b.rules.min_hole_to_hole as f64;
    let hp = P::from(via.pos);
    for &(it, a, c, r) in holes {
        let d = ticad_geom::prim::pt_seg(hp, a, c) - r - via.drill as f64 / 2.0;
        if d < min_h2h - ticad_drc::DRC_EPSILON && d > -(r + via.drill as f64) {
            let same = match it {
                ItemRef::Via(i) => b.vias[i as usize].net == route.net,
                _ => false,
            };
            if !same || d < 0.0 {
                return false;
            }
        }
    }
    for pv in &route.vias {
        let vp = P::from(pv.pos);
        let r = pv.drill as f64 / 2.0;
        let d = ticad_geom::prim::pt_seg(hp, vp, vp) - r - via.drill as f64 / 2.0;
        if d < 0.0 {
            return false;
        }
    }
    true
}

/// Find the nearest legal point to `route.head` where `pad` does not violate clearance or hole rules.
pub(crate) fn nearest_legal_via_point(
    route: &Route,
    b: &Board,
    idx: &CopperIndex,
    pad: &Padstack,
    via_layers: &[LayerId],
) -> Point {
    let head = route.head;
    let res = ticad_rules::Resolver::new(b);
    let head_prim = Prim::cap(head, head, pad.size / 2);
    if crate::limits_net::check_via_limit(b, &res, route.net, &route.vias, head, &head_prim).is_some() {
        return head;
    }
    let holes = ticad_drc::holes(b);
    let mut best_reachable: Option<(i128, Point)> = None;
    let mut best_any: Option<(i128, Point)> = None;
    let update_best = |best: &mut Option<(i128, Point)>, d2: i128, p: Point| {
        if best.is_none_or(|(bd2, _)| d2 < bd2) {
            *best = Some((d2, p));
        }
    };
    let consider = |best_reachable: &mut Option<(i128, Point)>,
                    best_any: &mut Option<(i128, Point)>,
                    p: Point,
                    check_track: bool| {
        let candidate = pad.to_via(p, route.net, String::new());
        if via_legal_at(route, b, idx, &res, &holes, &candidate, via_layers) {
            let dx = (p.x - head.x) as i128;
            let dy = (p.y - head.y) as i128;
            let d2 = dx * dx + dy * dy;
            update_best(best_any, d2, p);
            if !check_track || route.check_segment(b, idx, head, p).is_ok() {
                update_best(best_reachable, d2, p);
            }
        }
    };

    // Sample back along the last pending track segment if present.
    if let Some(last) = route.tracks.last() {
        let st = last.endpoints().0;
        const STEPS: i64 = 16;
        for s in 1..=STEPS {
            let p = Point::new(
                head.x + (st.x - head.x) * s / STEPS,
                head.y + (st.y - head.y) * s / STEPS,
            );
            consider(&mut best_reachable, &mut best_any, p, false);
        }
    }

    // Radial search in 16 directions at increasing radii up to 5 mm.
    const RADII: [i64; 10] = [
        50_000, 100_000, 200_000, 350_000, 500_000, 800_000, 1_200_000, 2_000_000, 3_500_000,
        5_000_000,
    ];
    for &r in &RADII {
        if let Some((bd2, _)) = best_reachable
            && (r as i128) * (r as i128) >= bd2
        {
            break;
        }
        for k in 0..16 {
            let ang = (k as f64) * std::f64::consts::TAU / 16.0;
            let p = Point::new(
                head.x + (r as f64 * ang.cos()).round() as i64,
                head.y + (r as f64 * ang.sin()).round() as i64,
            );
            consider(&mut best_reachable, &mut best_any, p, true);
        }
    }

    best_reachable.or(best_any).map_or(head, |(_, p)| p)
}
