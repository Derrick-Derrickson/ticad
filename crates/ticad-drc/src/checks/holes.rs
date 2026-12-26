//! Hole-to-copper (REQ_RUL_044) and hole-to-hole / co-located hole (REQ_RUL_045) checks.

use std::collections::HashMap;

use ticad_geom::index::via_layers;
use ticad_geom::par::{one_task, Cancelled, NoCtx, TaskCtx};
use ticad_geom::prim::{seg_seg, P};
use ticad_geom::{CopperIndex, ItemRef, Prim};
use ticad_model::stack::{StackKind, ViaKind};
use ticad_model::{Board, LayerId, LayerSet, NetId, Nm, PadKind, Point, Rect};
use ticad_rules::resolver::copper_subject;
use ticad_rules::{Resolver, Severity, Subject};

use crate::variant_filter::items_of_alternates;
use crate::check::{Check, Ctx, Region, Registry, Unit};
use crate::{par_chunks, Violation, DRC_EPSILON};

/// Hole-to-copper clearance check for plated and non-plated holes and slots on every layer.
pub struct HoleClearanceCheck;

impl Check for HoleClearanceCheck {
    fn id(&self) -> &'static str {
        "hole_clearance"
    }

    fn unit(&self) -> Unit {
        Unit::Board
    }

    fn run(&self, ctx: &Ctx<'_>, scope: Region) -> Vec<Violation> {
        self.run_in(ctx, scope).expect("no cancellation")
    }

    fn run_in(&self, ctx: &Ctx<'_>, scope: Region) -> Result<Vec<Violation>, Cancelled> {
        hole_clearance_in(ctx.board, ctx.index, scope, ctx.task)
    }
}

/// Hole-to-hole spacing and co-located hole check.
pub struct HoleToHoleCheck;

impl Check for HoleToHoleCheck {
    fn id(&self) -> &'static str {
        "hole_to_hole"
    }

    fn unit(&self) -> Unit {
        Unit::Board
    }

    fn run(&self, ctx: &Ctx<'_>, scope: Region) -> Vec<Violation> {
        self.run_in(ctx, scope).expect("no cancellation")
    }

    fn run_in(&self, ctx: &Ctx<'_>, _scope: Region) -> Result<Vec<Violation>, Cancelled> {
        hole_to_hole_in(ctx.board, ctx.task)
    }
}

/// Registers hole-to-copper and hole-to-hole checks.
pub fn register(reg: &mut Registry) {
    reg.register(HoleClearanceCheck);
    reg.register(HoleToHoleCheck);
}

/// All drilled holes (vias and pad drills/slots) as `(item, seg_a, seg_b, radius)`.
pub fn holes(b: &Board) -> Vec<(ItemRef, P, P, f64)> {
    let mut h = Vec::new();
    for (i, v) in b.vias.iter().enumerate() {
        h.push((ItemRef::Via(i as u32), P::from(v.pos), P::from(v.pos), v.drill as f64 / 2.0));
    }
    for (fi, f) in b.footprints.iter().enumerate() {
        for (pi, p) in f.pads.iter().enumerate() {
            if let Some(d) = &p.drill {
                let c = p.pos + d.offset.rotated(p.angle);
                let (w, hh) = d.size;
                let half = Point::new((w - w.min(hh)) / 2, (hh - hh.min(w)) / 2).rotated(p.angle);
                h.push((
                    ItemRef::Pad { fp: fi as u32, pad: pi as u32 },
                    P::from(c - half),
                    P::from(c + half),
                    w.min(hh) as f64 / 2.0,
                ));
            }
        }
    }
    h
}

/// Hole-to-hole spacing and co-located hole check over the whole board.
pub fn hole_to_hole(b: &Board) -> Vec<Violation> {
    hole_to_hole_in(b, &NoCtx).expect("no cancellation")
}

fn is_microvia_span(b: &Board, stack: &[LayerId], layers: (LayerId, LayerId)) -> bool {
    let pos = |l: LayerId| stack.iter().position(|&x| x == l);
    let uid_of = |id: LayerId| {
        let name = b.layer_name(id);
        b.stack
            .layers
            .iter()
            .find(|l| l.kind == StackKind::Copper && l.name == name)
            .map(|l| l.uid)
    };
    let (Some(u0), Some(u1)) = (uid_of(layers.0), uid_of(layers.1)) else {
        return false;
    };
    if b.stack
        .spans_between(u0, u1)
        .iter()
        .any(|s| matches!(s.kind, ViaKind::Micro | ViaKind::StackedMicro | ViaKind::StaggeredMicro))
    {
        return true;
    }
    let (Some(i0), Some(i1)) = (pos(layers.0), pos(layers.1)) else {
        return false;
    };
    let (lo, hi) = (i0.min(i1), i0.max(i1));
    if hi - lo != 1 {
        return false;
    }
    b.stack.spans.iter().any(|s| {
        if !matches!(s.kind, ViaKind::StackedMicro | ViaKind::StaggeredMicro) {
            return false;
        }
        if b.stack.spans_between(s.from, s.to).iter().all(|v| v.name != s.name) {
            return false;
        }
        let pos_uid = |uid| {
            b.stack
                .layer_by_uid(uid)
                .and_then(|l| b.layer_by_name(&l.name))
                .and_then(pos)
        };
        let (Some(a), Some(c)) = (pos_uid(s.from), pos_uid(s.to)) else {
            return false;
        };
        let (s_lo, s_hi) = (a.min(c), a.max(c));
        s_lo <= lo && hi <= s_hi
    })
}

fn via_dielectric_disjoint(b: &Board, stack: &[LayerId], a: ItemRef, c: ItemRef) -> bool {
    let (ItemRef::Via(ia), ItemRef::Via(ic)) = (a, c) else {
        return false;
    };
    let (va, vc) = (&b.vias[ia as usize], &b.vias[ic as usize]);
    let pos = |l: LayerId| stack.iter().position(|&x| x == l);
    let (Some(a0), Some(a1), Some(c0), Some(c1)) = (pos(va.layers.0), pos(va.layers.1), pos(vc.layers.0), pos(vc.layers.1)) else {
        return false;
    };
    let (alo, ahi) = (a0.min(a1), a0.max(a1));
    let (clo, chi) = (c0.min(c1), c0.max(c1));
    if ahi < clo || chi < alo {
        return true;
    }
    // Stacked microvias on the same net share one boundary copper layer without overlapping dielectric.
    (ahi == clo || chi == alo)
        && va.net == vc.net
        && is_microvia_span(b, stack, va.layers)
        && is_microvia_span(b, stack, vc.layers)
}

pub fn hole_to_hole_in(b: &Board, ctx: &dyn TaskCtx) -> Result<Vec<Violation>, Cancelled> {
    let req = b.rules.min_hole_to_hole as f64;
    let stack = b.copper_stack();
    let (hs, maxr) = one_task(ctx, || {
        let mut hs = holes(b);
        hs.sort_by(|x, y| x.1.x.total_cmp(&y.1.x));
        let maxr = hs.iter().map(|h| h.3 + (h.2.sub(h.1)).len()).fold(0.0, f64::max);
        (hs, maxr)
    })?;
    // Each hole owns the pairs with the holes after it, so every pair is produced once.
    par_chunks(hs.len(), 500, ctx, |r| {
        let mut v = Vec::new();
        for i in r {
            let ci = P::new((hs[i].1.x + hs[i].2.x) * 0.5, (hs[i].1.y + hs[i].2.y) * 0.5);
            for j in i + 1..hs.len() {
                if hs[j].1.x - hs[i].1.x > 2.0 * maxr + req.max(0.0) {
                    break;
                }
                if via_dielectric_disjoint(b, &stack, hs[i].0, hs[j].0) || items_of_alternates(b, hs[i].0, hs[j].0) {
                    continue;
                }
                let cj = P::new((hs[j].1.x + hs[j].2.x) * 0.5, (hs[j].1.y + hs[j].2.y) * 0.5);
                if ci.sub(cj).len() <= 1.0 {
                    v.push(
                        Violation::new(
                            b,
                            "holes_co_located",
                            "holes co-located",
                            vec![hs[i].0, hs[j].0],
                            Point::new(ci.x as i64, ci.y as i64),
                            None,
                            None,
                            None,
                        )
                        .with_severity(Severity::Warning),
                    );
                    continue;
                }
                if req <= 0.0 {
                    continue;
                }
                let d = seg_seg(hs[i].1, hs[i].2, hs[j].1, hs[j].2) - hs[i].3 - hs[j].3;
                if d < req - DRC_EPSILON {
                    v.push(Violation::new(
                        b,
                        "hole_to_hole",
                        "hole to hole clearance",
                        vec![hs[i].0, hs[j].0],
                        Point::new(hs[i].1.x as i64, hs[i].1.y as i64),
                        None,
                        Some(req as Nm),
                        Some(d.max(0.0) as Nm),
                    ));
                }
            }
        }
        v
    })
}

struct HoleTarget {
    item: ItemRef,
    net: NetId,
    layers: LayerSet,
    zone_layers: LayerSet,
    prim: [Prim; 1],
    bbox: Rect,
    anchor: P,
    anchor_pt: Point,
    is_npth: bool,
}

fn collect_hole_targets(b: &Board, scope: Region) -> Vec<HoleTarget> {
    let stack = b.copper_stack();
    let mut all_copper = LayerSet::EMPTY;
    for &l in &stack {
        all_copper.insert(l);
    }

    let mut out = Vec::new();
    for (i, v) in b.vias.iter().enumerate() {
        if let Some(r) = scope
            && !r.contains(v.pos)
        {
            continue;
        }
        let prim = Prim::cap(v.pos, v.pos, v.drill / 2);
        let bbox = prim.bbox();
        let layers = via_layers(&stack, v);
        out.push(HoleTarget {
            item: ItemRef::Via(i as u32),
            net: v.net,
            layers,
            zone_layers: layers,
            prim: [prim],
            bbox,
            anchor: P::from(v.pos),
            anchor_pt: v.pos,
            is_npth: false,
        });
    }
    for (fi, f) in b.footprints.iter().enumerate() {
        for (pi, p) in f.pads.iter().enumerate() {
            let Some(d) = &p.drill else { continue };
            let c = p.pos + d.offset.rotated(p.angle);
            if let Some(r) = scope
                && !r.contains(c)
            {
                continue;
            }
            let (w, hh) = d.size;
            let half = Point::new((w - w.min(hh)) / 2, (hh - hh.min(w)) / 2).rotated(p.angle);
            let prim = Prim::cap(c - half, c + half, w.min(hh) / 2);
            let bbox = prim.bbox();
            let is_npth = p.kind == PadKind::NpThruHole;
            let pad_cu = p.layers.intersect(all_copper);
            let zone_layers = if is_npth && !pad_cu.is_empty() { pad_cu } else { all_copper };
            out.push(HoleTarget {
                item: ItemRef::Pad { fp: fi as u32, pad: pi as u32 },
                net: if is_npth { NetId::NONE } else { p.net },
                layers: all_copper,
                zone_layers,
                prim: [prim],
                bbox,
                anchor: P::from(c),
                anchor_pt: c,
                is_npth,
            });
        }
    }
    out
}

fn same_logical_pad(b: &Board, a: ItemRef, an: NetId, c: ItemRef, cn: NetId) -> bool {
    let (ItemRef::Pad { fp: f1, pad: p1 }, ItemRef::Pad { fp: f2, pad: p2 }) = (a, c) else {
        return false;
    };
    let fp = &b.footprints[f1 as usize];
    if f1 != f2 || fp.pads[p1 as usize].number != fp.pads[p2 as usize].number || fp.pads[p1 as usize].number.is_empty() {
        return false;
    }
    let (n1, n2) = (b.net_name(an), b.net_name(cn));
    an.is_none() || cn.is_none() || an == cn || (n1.starts_with("unconnected-(") && n2.starts_with("unconnected-("))
}

fn hole_clearance_in(b: &Board, idx: &CopperIndex, scope: Region, ctx: &dyn TaskCtx) -> Result<Vec<Violation>, Cancelled> {
    let (targets, hole_only_layers, flash_items, res, max_clear) = one_task(ctx, || {
        let targets = collect_hole_targets(b, scope);
        let mut hole_only_layers: HashMap<ItemRef, LayerSet> = HashMap::new();
        let mut flash_items: HashMap<(ItemRef, LayerId), u32> = HashMap::new();
        for (i, it) in idx.items.iter().enumerate() {
            if it.hole_only {
                let entry = hole_only_layers.entry(it.item).or_insert(LayerSet::EMPTY);
                *entry = entry.union(it.layers);
            } else if matches!(it.item, ItemRef::Via(_) | ItemRef::Pad { .. }) {
                for l in it.layers.iter() {
                    flash_items.insert((it.item, l), i as u32);
                }
            }
        }
        let mut res = Resolver::new(b);
        let max_clear = res.max_clearance(b).max(b.rules.min_hole_clearance);
        let mut subs: Vec<Subject<'_>> = Vec::with_capacity(targets.len() + idx.items.len());
        for t in &targets {
            subs.push(Subject { item: t.item, net: t.net, prims: &t.prim });
        }
        for it in &idx.items {
            subs.push(copper_subject(it));
        }
        res.prime_areas(b, &subs);
        (targets, hole_only_layers, flash_items, res, max_clear)
    })?;

    if targets.is_empty() {
        return Ok(Vec::new());
    }

    par_chunks(targets.len(), 64, ctx, |r| {
        let mut out = Vec::new();
        for idx_t in r {
            let h = &targets[idx_t];
            let ho = hole_only_layers.get(&h.item).copied().unwrap_or(LayerSet::EMPTY);
            let h_subj = Subject { item: h.item, net: h.net, prims: &h.prim };
            let query_box = h.bbox.inflate(max_clear);

            for l in h.layers.iter() {
                // `CopperClearanceCheck` already tests `hole_only` items on `l`.
                if ho.contains(l) {
                    continue;
                }
                let mut cand = idx.query_items(l, &query_box);
                cand.extend(idx.fills_containing(l, h.anchor));
                cand.sort_unstable();
                cand.dedup();

                let flash_idx = if h.is_npth { None } else { flash_items.get(&(h.item, l)).copied() };

                for j in cand {
                    let jt = &idx.items[j as usize];
                    if jt.item == h.item || jt.hole_only {
                        continue;
                    }
                    if jt.fill.is_some() && !h.zone_layers.contains(l) {
                        continue;
                    }
                    if (jt.net == h.net && !h.net.is_none()) || jt.has_net(h.net) {
                        continue;
                    }
                    if same_logical_pad(b, h.item, h.net, jt.item, jt.net) || items_of_alternates(b, h.item, jt.item) {
                        continue;
                    }
                    let (req, cr) = res.hole_clearance_rule(b, h_subj, true, copper_subject(jt), false, Some(l));
                    let sev = cr.map_or(Severity::Error, |(_, s)| s);
                    if sev == Severity::Ignore || !h.bbox.inflate(req).intersects(&jt.bbox) {
                        continue;
                    }
                    let g = idx.gap_prims_item(&h.prim, l, j, req as f64);
                    if g >= req as f64 - DRC_EPSILON {
                        continue;
                    }
                    // If the flashed copper on `l` already violates copper clearance, KiCad reports
                    // `clearance` rather than `hole_clearance`.
                    if let Some(fi) = flash_idx {
                        let fit = &idx.items[fi as usize];
                        let (cu_req, _, cu_cr) = res.clearance_rule(b, copper_subject(fit), copper_subject(jt), Some(l));
                        let cu_sev = cu_cr.map_or(Severity::Error, |(_, s)| s);
                        if cu_sev != Severity::Ignore && fit.bbox.inflate(cu_req).intersects(&jt.bbox) {
                            let cu_g = idx.gap_items(fi, j, l, cu_req as f64);
                            if cu_g < cu_req as f64 - DRC_EPSILON {
                                continue;
                            }
                        }
                    }
                    let rule = cr.map_or_else(|| "hole clearance".to_owned(), |(n, _)| n.to_owned());
                    out.push(
                        Violation::new(
                            b,
                            "hole_clearance",
                            rule,
                            vec![h.item, jt.item],
                            h.anchor_pt,
                            Some(l),
                            Some(req),
                            Some(g.max(0.0) as Nm),
                        )
                        .with_severity(sev),
                    );
                }
            }
        }
        out
    })
}
