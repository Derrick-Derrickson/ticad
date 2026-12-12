//! Dangling tracks, dangling vias, and unconnected pins DRC checks
//! (REQ_RUL_107, REQ_RUL_108, REQ_RUL_109).

use std::collections::{HashMap, HashSet};

use ticad_conn::CONNECTIVITY_EPS_NM;
use ticad_geom::par::{Cancelled, TaskCtx};
use ticad_geom::{CopperIndex, ItemRef, Prim, P};
use ticad_model::{Board, LayerId, NetId, PadKind, Point, Rect};
use ticad_rules::model::{RuleKind, Severity};
use ticad_rules::{Ctx as RuleCtx, Resolver, Subject};

use crate::check::{Check, Ctx, Region, Registry, Unit};
use crate::{par_chunks, Violation};

/// Tracks with an unconnected end (`track_dangling`, REQ_RUL_107).
pub struct TrackDanglingCheck;

impl Check for TrackDanglingCheck {
    fn id(&self) -> &'static str {
        "track_dangling"
    }

    fn unit(&self) -> Unit {
        Unit::Net
    }

    fn enabled(&self, ctx: &Ctx<'_>) -> bool {
        !ctx.options.skip_unconnected
    }

    fn run(&self, ctx: &Ctx<'_>, scope: Region) -> Vec<Violation> {
        self.run_in(ctx, scope).expect("no cancellation")
    }

    fn run_in(&self, ctx: &Ctx<'_>, _scope: Region) -> Result<Vec<Violation>, Cancelled> {
        track_dangling_in(ctx.board, ctx.index, ctx.nets, ctx.task)
    }
}

/// Vias connected on fewer than two layers (`via_dangling`, REQ_RUL_108).
pub struct ViaDanglingCheck;

impl Check for ViaDanglingCheck {
    fn id(&self) -> &'static str {
        "via_dangling"
    }

    fn unit(&self) -> Unit {
        Unit::Net
    }

    fn enabled(&self, ctx: &Ctx<'_>) -> bool {
        !ctx.options.skip_unconnected
    }

    fn run(&self, ctx: &Ctx<'_>, scope: Region) -> Vec<Violation> {
        self.run_in(ctx, scope).expect("no cancellation")
    }

    fn run_in(&self, ctx: &Ctx<'_>, _scope: Region) -> Result<Vec<Violation>, Cancelled> {
        via_dangling_in(ctx.board, ctx.index, ctx.nets, ctx.task)
    }
}

/// Netted pads with no copper connection (`unconnected_pin`, REQ_RUL_109).
pub struct UnconnectedPinCheck;

impl Check for UnconnectedPinCheck {
    fn id(&self) -> &'static str {
        "unconnected_pin"
    }

    fn unit(&self) -> Unit {
        Unit::Net
    }

    fn enabled(&self, ctx: &Ctx<'_>) -> bool {
        !ctx.options.skip_unconnected
    }

    fn run(&self, ctx: &Ctx<'_>, scope: Region) -> Vec<Violation> {
        self.run_in(ctx, scope).expect("no cancellation")
    }

    fn run_in(&self, ctx: &Ctx<'_>, _scope: Region) -> Result<Vec<Violation>, Cancelled> {
        unconnected_pin_with_conn_in(ctx.board, ctx.index, ctx.conn, ctx.nets, ctx.task)
    }
}

/// Registers dangling track, dangling via, and unconnected pin checks.
pub fn register(reg: &mut Registry) {
    reg.register(TrackDanglingCheck);
    reg.register(ViaDanglingCheck);
    reg.register(UnconnectedPinCheck);
}

fn check_rule_severity<'a>(
    res: &'a Resolver,
    b: &Board,
    kind_name: &str,
    subj: Subject<'_>,
    layer: Option<LayerId>,
    default_sev: Severity,
) -> (Option<&'a str>, Severity) {
    let kind = RuleKind::Other(kind_name.to_owned());
    let ctx = RuleCtx {
        b,
        a: subj,
        bb: None,
        layer,
        cache: None,
        maybe: None,
    };
    let mut win: Option<(&str, Severity)> = None;
    for r in res.custom.iter() {
        if r.kind != kind || !r.enabled {
            continue;
        }
        if r.value_on(&kind, layer, b).is_none() {
            continue;
        }
        if !r.condition.as_ref().is_none_or(|e| ctx.matches(e)) {
            continue;
        }
        win = Some((r.name.as_str(), r.severity));
    }
    match win {
        Some((name, sev)) => (Some(name), sev),
        None => (None, default_sev),
    }
}

fn point_connected_on_layer(
    idx: &CopperIndex,
    self_item: ItemRef,
    layer: LayerId,
    net: NetId,
    p: Point,
    radius: i64,
    cand: &mut Vec<(u32, u32)>,
) -> bool {
    let bbox = Rect::from_points(
        Point::new(p.x - radius - 1, p.y - radius - 1),
        Point::new(p.x + radius + 1, p.y + radius + 1),
    );
    let prim = [Prim::cap(p, p, radius)];
    cand.clear();
    idx.query_nonfill(layer, &bbox, cand);
    for &(j, _) in cand.iter() {
        let jt = &idx.items[j as usize];
        let same_net = if net == NetId::NONE {
            jt.net == NetId::NONE
        } else {
            jt.has_net(net)
        };
        if jt.hole_only || jt.item == self_item || !same_net {
            continue;
        }
        if idx.gap_prims_item(&prim, layer, j, 1.0) <= CONNECTIVITY_EPS_NM {
            return true;
        }
    }

    if net == NetId::NONE {
        return false;
    }
    let pt = P::new(p.x as f64, p.y as f64);
    if idx.net_fills_containing(layer, net, pt).next().is_some() {
        return true;
    }
    for j in idx.fills_on(layer) {
        let jt = &idx.items[j as usize];
        if jt.net == net
            && jt.bbox.intersects(&bbox)
            && idx.gap_prims_item(&prim, layer, j, 1.0) <= CONNECTIVITY_EPS_NM
        {
            return true;
        }
    }
    false
}

fn thieving_member_uuids(b: &Board) -> std::collections::HashSet<&str> {
    let mut set = std::collections::HashSet::new();
    for g in &b.generated {
        if g.kind == "thieving" {
            for m in &g.members {
                set.insert(m.as_str());
            }
        }
    }
    set
}

pub(crate) fn track_dangling_in(
    b: &Board,
    idx: &CopperIndex,
    nets: Option<&[NetId]>,
    ctx: &dyn TaskCtx,
) -> Result<Vec<Violation>, Cancelled> {
    if b.tracks.is_empty() || nets.is_some_and(<[NetId]>::is_empty) {
        return Ok(Vec::new());
    }
    let thieving = thieving_member_uuids(b);
    let res = Resolver::new(b);
    par_chunks(b.tracks.len(), 2000, ctx, |r| {
        let mut out = Vec::new();
        let mut cand = Vec::new();
        for i in r {
            let t = &b.tracks[i];
            if nets.is_some_and(|n| !n.contains(&t.net)) {
                continue;
            }
            if thieving.contains(t.uuid.as_str()) {
                continue;
            }
            let it = ItemRef::Track(i as u32);
            let (a, c) = t.endpoints();
            let r = t.width / 2;
            let a_ok = point_connected_on_layer(idx, it, t.layer, t.net, a, r, &mut cand);
            let c_ok = if c == a {
                a_ok
            } else {
                point_connected_on_layer(idx, it, t.layer, t.net, c, r, &mut cand)
            };
            if a_ok && c_ok {
                continue;
            }
            let prims = ticad_geom::index::track_prims(t);
            let subj = Subject {
                item: it,
                net: t.net,
                prims: &prims,
            };
            let (rule, sev) =
                check_rule_severity(&res, b, "track_dangling", subj, Some(t.layer), Severity::Warning);
            if sev != Severity::Ignore {
                let pos = if !a_ok { a } else { c };
                out.push(
                    Violation::new(
                        b,
                        "track_dangling",
                        rule.unwrap_or("track has unconnected end"),
                        vec![it],
                        pos,
                        Some(t.layer),
                        None,
                        None,
                    )
                    .with_severity(sev),
                );
            }
        }
        out
    })
}

pub(crate) fn via_dangling_in(
    b: &Board,
    idx: &CopperIndex,
    nets: Option<&[NetId]>,
    ctx: &dyn TaskCtx,
) -> Result<Vec<Violation>, Cancelled> {
    if b.vias.is_empty() || nets.is_some_and(<[NetId]>::is_empty) {
        return Ok(Vec::new());
    }
    let stack = b.copper_stack();
    if stack.is_empty() {
        return Ok(Vec::new());
    }
    let thieving = thieving_member_uuids(b);
    let res = Resolver::new(b);
    par_chunks(b.vias.len(), 2000, ctx, |r| {
        let mut out = Vec::new();
        let mut cand = Vec::new();
        for i in r {
            let v = &b.vias[i];
            if nets.is_some_and(|n| !n.contains(&v.net)) {
                continue;
            }
            if thieving.contains(v.uuid.as_str()) {
                continue;
            }
            let it = ItemRef::Via(i as u32);
            let span = ticad_geom::index::via_layers(&stack, v);
            let mut connected_layers = 0u32;
            for l in span.iter() {
                let radius = v.size_on(l) / 2;
                if point_connected_on_layer(idx, it, l, v.net, v.pos, radius, &mut cand) {
                    connected_layers += 1;
                    if connected_layers >= 2 {
                        break;
                    }
                }
            }
            if connected_layers >= 2 || (v.net == NetId::NONE && connected_layers == 0) {
                continue;
            }
            let prims = [Prim::cap(v.pos, v.pos, v.size / 2)];
            let subj = Subject {
                item: it,
                net: v.net,
                prims: &prims,
            };
            let (rule, sev) =
                check_rule_severity(&res, b, "via_dangling", subj, None, Severity::Warning);
            if sev != Severity::Ignore {
                out.push(
                    Violation::new(
                        b,
                        "via_dangling",
                        rule.unwrap_or("via is not connected or connected on only one layer"),
                        vec![it],
                        v.pos,
                        None,
                        None,
                        None,
                    )
                    .with_severity(sev),
                );
            }
        }
        out
    })
}

fn unconnected_pin_with_conn_in(
    b: &Board,
    idx: &CopperIndex,
    precomputed: Option<&ticad_conn::Connectivity>,
    nets: Option<&[NetId]>,
    ctx: &dyn TaskCtx,
) -> Result<Vec<Violation>, Cancelled> {
    if b.footprints.is_empty() || nets.is_some_and(<[NetId]>::is_empty) {
        return Ok(Vec::new());
    }
    let mut pad_counts: HashMap<NetId, usize> = HashMap::new();
    for fp in &b.footprints {
        for pad in &fp.pads {
            if pad.net != NetId::NONE
                && pad.kind != PadKind::NpThruHole
                && !pad.kind.is_aperture_only()
            {
                *pad_counts.entry(pad.net).or_default() += 1;
            }
        }
    }
    let any_multi_pad = match nets {
        Some(filter) => filter.iter().any(|n| pad_counts.get(n).copied().unwrap_or(0) >= 2),
        None => pad_counts.values().any(|&c| c >= 2),
    };
    if !any_multi_pad {
        return Ok(Vec::new());
    }

    let owned_conn;
    let conn = match precomputed {
        Some(c) => c,
        None => {
            owned_conn = if ctx.scheduled() {
                ticad_conn::compute_in(b, idx, ctx)?
            } else {
                ticad_conn::compute(b, idx)
            };
            &owned_conn
        }
    };

    let mut cluster_item: HashMap<u32, Option<ItemRef>> = HashMap::new();
    for (idx_i, it) in idx.items.iter().enumerate() {
        if it.hole_only {
            continue;
        }
        let c = conn.cluster[idx_i];
        cluster_item
            .entry(c)
            .and_modify(|prev| {
                if *prev != Some(it.item) {
                    *prev = None;
                }
            })
            .or_insert(Some(it.item));
    }

    let mut connected_pads: HashSet<(u32, u32)> = HashSet::new();
    for (idx_i, it) in idx.items.iter().enumerate() {
        if !it.hole_only
            && let ItemRef::Pad { fp, pad } = it.item
            && cluster_item.get(&conn.cluster[idx_i]) == Some(&None)
        {
            connected_pads.insert((fp, pad));
        }
    }

    let copper = b.copper_layers();
    par_chunks(b.footprints.len(), 500, ctx, |r| {
        let mut out = Vec::new();
        for fi in r {
            let fp = &b.footprints[fi];
            for (pi, pad) in fp.pads.iter().enumerate() {
                if pad.net == NetId::NONE
                    || nets.is_some_and(|n| !n.contains(&pad.net))
                    || pad.kind == PadKind::NpThruHole
                    || pad.kind.is_aperture_only()
                {
                    continue;
                }
                if pad_counts.get(&pad.net).copied().unwrap_or(0) < 2 {
                    continue;
                }
                if connected_pads.contains(&(fi as u32, pi as u32)) {
                    continue;
                }
                let copper_layers = pad.layers.intersect(copper);
                let layer = if copper_layers.iter().count() == 1 {
                    copper_layers.iter().next()
                } else {
                    None
                };
                out.push(
                    Violation::new(
                        b,
                        "unconnected_pin",
                        "unconnected pin",
                        vec![ItemRef::Pad {
                            fp: fi as u32,
                            pad: pi as u32,
                        }],
                        pad.pos,
                        layer,
                        None,
                        None,
                    )
                    .with_severity(Severity::Warning),
                );
            }
        }
        out
    })
}
