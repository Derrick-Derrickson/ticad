//! Native DRC engine.
//!
//! Checks (KiCad violation type names in brackets):
//! copper clearance [clearance], shorts [shorting_items], board-edge clearance
//! [copper_edge_clearance], track width [track_width], via diameter [via_diameter],
//! annular ring [annular_width], minimum hole [drill_out_of_range], hole-to-hole
//! [hole_to_hole], unconnected [unconnected_items].

pub mod rules;
pub mod silk;

use rayon::prelude::*;
use ticad_geom::prim::{gap, seg_seg, P};
use ticad_geom::{CopperIndex, ItemRef, Prim};
use ticad_model::*;

/// KiCad's DRC epsilon (ADVANCED_CFG m_DRCEpsilon = 0.5 µm): violations must exceed this.
pub const DRC_EPSILON: f64 = 500.0;

#[derive(Clone, Debug, PartialEq)]
pub struct Violation {
    pub kind: &'static str,
    pub items: Vec<ItemRef>,
    pub pos: Point,
    pub layer: Option<LayerId>,
    /// Required value (nm), if applicable.
    pub required: Option<Nm>,
    /// Actual value (nm), if applicable.
    pub actual: Option<Nm>,
}

#[derive(Default, Clone, Debug)]
pub struct DrcOptions {
    pub skip_unconnected: bool,
    /// Restrict copper checks to items intersecting this region.
    pub region: Option<Rect>,
}

/// Clearance resolution following KiCad's DRC_ENGINE::EvalRules precedence:
/// local overrides (max of both, board min) > custom rules (last matching wins) >
/// netclass diff-pair override > netclass clearance (max of both) > board minimum.
pub struct Resolver {
    pub custom: std::sync::Arc<Vec<rules::Rule>>,
    has_custom_clearance: bool,
    areas: rules::AreaCache,
    /// Clearance memo for boards whose rule conditions don't depend on geometry.
    memo: Option<std::sync::RwLock<std::collections::HashMap<ClearKey, Nm>>>,
}

/// Everything a geometry-free clearance resolution can depend on.
#[derive(Clone, PartialEq, Eq, Hash)]
struct ClearKey {
    nets: (NetId, NetId),
    kinds: (u8, u8),
    own_layers: (u8, u8),
    locals: (Option<Nm>, Option<Nm>),
    zones: (Nm, Nm),
    fps: (u32, u32),
    layer: u8,
}

fn custom_rules(b: &Board) -> std::sync::Arc<Vec<rules::Rule>> {
    use std::collections::HashMap;
    use std::hash::{Hash, Hasher};
    use std::sync::{Arc, Mutex, OnceLock};
    static CACHE: OnceLock<Mutex<HashMap<u64, Arc<Vec<rules::Rule>>>>> = OnceLock::new();
    let mut h = std::collections::hash_map::DefaultHasher::new();
    b.custom_rules.hash(&mut h);
    let k = h.finish();
    let mut c = CACHE.get_or_init(Default::default).lock().unwrap();
    c.entry(k).or_insert_with(|| Arc::new(rules::parse_rules(&b.custom_rules))).clone()
}

impl Resolver {
    pub fn new(b: &Board) -> Resolver {
        let custom = custom_rules(b);
        let has_custom_clearance = custom.iter().any(|r| r.constraint("clearance").is_some());
        // Conditions that look at geometry (areas, membership) defeat memoisation.
        let geometric = custom.iter().filter_map(|r| r.condition.as_ref()).any(|c| {
            let t = format!("{c:?}");
            ["intersectsArea", "enclosedByArea", "insideArea", "memberOf", "Reference", "existsOnLayer"].iter().any(|k| t.contains(k))
        });
        Resolver { custom, has_custom_clearance, areas: Default::default(), memo: (!geometric).then(Default::default) }
    }

    fn local(b: &Board, it: ItemRef) -> Option<Nm> {
        match it {
            // Only pads (incl. footprint-level overrides) override clearance in KiCad's DRC;
            // a zone's own clearance drives the filler, not DRC.
            ItemRef::Pad { fp, pad } => b.footprints[fp as usize].pads[pad as usize].clearance,
            _ => None,
        }
    }

    /// Required copper clearance between two items on `layer`.
    pub fn clearance(&self, b: &Board, a: rules::Subject, c: rules::Subject, layer: Option<LayerId>) -> Nm {
        let Some(memo) = &self.memo else { return self.clearance_uncached(b, a, c, layer) };
        let kind = |i: ItemRef| match i {
            ItemRef::Track(_) => 0u8,
            ItemRef::Via(_) => 1,
            ItemRef::Pad { .. } => 2,
            ItemRef::ZoneFill { .. } => 3,
            _ => 4,
        };
        let own = |i: ItemRef| match i {
            ItemRef::Track(t) if (t as usize) < b.tracks.len() => b.tracks[t as usize].layer.0,
            ItemRef::Pad { fp, .. } => b.footprints[fp as usize].layer.0,
            ItemRef::ZoneFill { zone, .. } => b.zones[zone as usize].layers.iter().next().map_or(255, |l| l.0),
            _ => 255,
        };
        let zc = |i: ItemRef| match i {
            ItemRef::ZoneFill { zone, .. } => b.zones[zone as usize].clearance,
            _ => 0,
        };
        let fpi = |i: ItemRef| match i {
            ItemRef::Pad { fp, .. } | ItemRef::FpGraphic { fp, .. } => fp,
            _ => u32::MAX,
        };
        let key = ClearKey {
            nets: (a.net, c.net),
            kinds: (kind(a.item), kind(c.item)),
            own_layers: (own(a.item), own(c.item)),
            locals: (Self::local(b, a.item), Self::local(b, c.item)),
            zones: (zc(a.item), zc(c.item)),
            fps: (fpi(a.item), fpi(c.item)),
            layer: layer.map_or(255, |l| l.0),
        };
        if let Some(v) = memo.read().unwrap().get(&key) {
            return *v;
        }
        let v = self.clearance_uncached(b, a, c, layer);
        memo.write().unwrap().insert(key, v);
        v
    }

    fn clearance_uncached(&self, b: &Board, a: rules::Subject, c: rules::Subject, layer: Option<LayerId>) -> Nm {
        let min = b.rules.min_clearance;
        let (la, lc) = (Self::local(b, a.item), Self::local(b, c.item));
        if la.is_some() || lc.is_some() {
            return la.unwrap_or(0).max(lc.unwrap_or(0)).max(min);
        }
        if self.has_custom_clearance {
            let ctx = rules::Ctx { b, a, bb: Some(c), layer, cache: Some(&self.areas), maybe: None };
            let mut hit = None;
            for r in self.custom.iter() {
                let Some(v) = r.constraint("clearance").and_then(|v| v.min) else { continue };
                if r.layer_ok(layer, b) && r.condition.as_ref().is_none_or(|e| ctx.matches(e)) {
                    hit = Some(v);
                }
            }
            if let Some(v) = hit {
                // Custom rules override the board minimum (only local overrides are clamped).
                return v;
            }
        }
        let mut implicit = None;
        if b.is_coupled_pair(a.net, c.net) {
            let gap = |n: NetId| b.netclass_for(n).filter(|k| k.diff_pair_gap > 0 && k.diff_pair_gap < k.clearance).map(|k| k.diff_pair_gap);
            implicit = gap(a.net).or(gap(c.net));
        }
        let nc = |n: NetId| b.netclass_for(n).map_or(b.rules.clearance, |k| k.clearance);
        let mut v = implicit.unwrap_or_else(|| nc(a.net).max(nc(c.net)));
        // Implicit results are max'ed with "classic" local clearances (zones) and the board min.
        for it in [a.item, c.item] {
            if let ItemRef::ZoneFill { zone, .. } = it {
                v = v.max(b.zones[zone as usize].clearance);
            }
        }
        v.max(min)
    }

    /// Upper bound on the clearance item `a` can require against *any* other item (sound:
    /// every custom rule that could match is included). Used to filter GPU candidates.
    pub fn clearance_bound(&self, b: &Board, a: rules::Subject) -> Nm {
        let nc = |n: NetId| b.netclass_for(n).map_or(b.rules.clearance, |k| k.clearance);
        let max_nc = b.rules.netclasses.iter().map(|k| k.clearance).chain([b.rules.clearance]).max().unwrap_or(0);
        let mut v = nc(a.net).max(b.rules.min_clearance).max(b.rules.min_hole_clearance);
        if let Some(l) = Self::local(b, a.item) {
            v = v.max(l);
        }
        if let ItemRef::ZoneFill { zone, .. } = a.item {
            v = v.max(b.zones[zone as usize].clearance);
        }
        let ctx = rules::Ctx { b, a, bb: None, layer: None, cache: Some(&self.areas), maybe: None };
        for r in self.custom.iter() {
            if let Some(m) = r.constraint("clearance").and_then(|c| c.min).or_else(|| r.constraint("hole_clearance").and_then(|c| c.min)) {
                if r.condition.as_ref().is_none_or(|e| ctx.could_match(e)) {
                    v = v.max(m);
                }
            }
        }
        // The *other* item's netclass may be larger; the pair threshold is max(bound_a, bound_b),
        // and bound_b covers it. Pad local overrides are included above.
        let _ = max_nc;
        v
    }

    /// Clearance-type custom rules usable by the GPU filter (at most 32), with their minimum.
    pub fn gpu_rule_mins(&self) -> Vec<f32> {
        self.custom
            .iter()
            .filter_map(|r| r.constraint("clearance").and_then(|c| c.min).or_else(|| r.constraint("hole_clearance").and_then(|c| c.min)))
            .take(32)
            .map(|m| (m as f64 / 1e6) as f32)
            .collect()
    }

    /// Per-item GPU filter data: implicit bound (mm), and for each clearance rule whether the
    /// item could be its A side / B side. Rules beyond 32 are folded into the base (sound).
    pub fn gpu_masks(&self, b: &Board, a: rules::Subject) -> (f32, u32, u32) {
        let nc = |n: NetId| b.netclass_for(n).map_or(b.rules.clearance, |k| k.clearance);
        let mut base = nc(a.net).max(b.rules.min_clearance).max(b.rules.min_hole_clearance);
        if let Some(l) = Self::local(b, a.item) {
            base = base.max(l);
        }
        if let ItemRef::ZoneFill { zone, .. } = a.item {
            base = base.max(b.zones[zone as usize].clearance);
        }
        let ctx = rules::Ctx { b, a, bb: None, layer: None, cache: Some(&self.areas), maybe: None };
        let (mut ma, mut mb) = (0u32, 0u32);
        let mut k = 0usize;
        for r in self.custom.iter() {
            let Some(m) = r.constraint("clearance").and_then(|c| c.min).or_else(|| r.constraint("hole_clearance").and_then(|c| c.min)) else { continue };
            let (ca, cb) = match &r.condition {
                None => (true, true),
                Some(e) => (ctx.could_be_a(e), ctx.could_be_b(e)),
            };
            if k < 32 {
                if ca {
                    ma |= 1 << k;
                }
                if cb {
                    mb |= 1 << k;
                }
            } else if ca || cb {
                base = base.max(m);
            }
            k += 1;
        }
        ((base as f64 / 1e6) as f32, ma, mb)
    }

    /// Required clearance between a drilled hole and copper.
    pub fn hole_clearance(&self, b: &Board, a: rules::Subject, c: rules::Subject, layer: Option<LayerId>) -> Nm {
        let mut v = b.rules.min_hole_clearance;
        let ctx = rules::Ctx { b, a, bb: Some(c), layer, cache: Some(&self.areas), maybe: None };
        for r in self.custom.iter() {
            if let Some(m) = r.constraint("hole_clearance").and_then(|v| v.min) {
                if r.layer_ok(layer, b) && r.condition.as_ref().is_none_or(|e| ctx.matches(e)) {
                    v = m;
                }
            }
        }
        v
    }
}

/// KiCad's short-vs-clearance classification for an overlapping pair, which depends on the
/// DRC code path: pad/zone paths need real nets on both sides; track/graphic paths order the
/// pair by UUID and call it a short when the higher-UUID item is a connected item.
fn is_short(b: &Board, it: &ticad_geom::CopperItem, jt: &ticad_geom::CopperItem) -> bool {
    let graphic = |i: ItemRef| matches!(i, ItemRef::Graphic(_) | ItemRef::FpGraphic { .. });
    let track = |i: ItemRef| matches!(i, ItemRef::Track(_) | ItemRef::Via(_));
    let zone = |i: ItemRef| matches!(i, ItemRef::ZoneFill { .. });
    let (a, c) = (it.item, jt.item);
    // testItemAgainstZone only ever reports DRCE_CLEARANCE.
    if zone(a) || zone(c) {
        return false;
    }
    if !graphic(a) && !graphic(c) && !track(a) && !track(c) {
        return !it.net.is_none() && !jt.net.is_none();
    }
    let (ua, uc) = (item_uuid_any(b, a), item_uuid_any(b, c));
    let other = if ua > uc { a } else { c };
    connectable(other)
}

fn item_uuid_any(b: &Board, i: ItemRef) -> String {
    match i {
        ItemRef::Graphic(g) => b.graphics[g as usize].uuid.clone(),
        ItemRef::FpGraphic { fp, idx } => b.footprints[fp as usize].graphics[idx as usize].uuid.clone(),
        _ => item_uuid(b, i).unwrap_or_default(),
    }
}

/// Items KiCad treats as connected (BOARD_CONNECTED_ITEM with a real shape).
fn connectable(i: ItemRef) -> bool {
    matches!(i, ItemRef::Track(_) | ItemRef::Via(_) | ItemRef::Pad { .. } | ItemRef::ZoneFill { .. })
}

fn subj(it: &ticad_geom::CopperItem) -> rules::Subject<'_> {
    rules::Subject { item: it.item, net: it.net, prims: &it.prims }
}

/// Convenience for callers without geometry (no area conditions): required clearance.
pub fn pair_clearance(b: &Board, a: ItemRef, an: NetId, c: ItemRef, cn: NetId) -> Nm {
    Resolver::new(b).clearance(b, rules::Subject { item: a, net: an, prims: &[] }, rules::Subject { item: c, net: cn, prims: &[] }, None)
}

fn anchor(prims: &[Prim]) -> Point {
    match prims.first() {
        Some(p) => {
            let (a, b) = p.ends();
            Point::new(((a.x + b.x) / 2.0) as i64, ((a.y + b.y) / 2.0) as i64)
        }
        None => Point::ZERO,
    }
}

pub fn run(b: &Board, idx: &CopperIndex, opt: &DrcOptions) -> Vec<Violation> {
    run_with(b, idx, opt, None)
}

/// Full DRC; the copper-clearance search runs on the GPU when `gpu` is given.
pub fn run_with(b: &Board, idx: &CopperIndex, opt: &DrcOptions, gpu: Option<&ticad_gpu::CapsuleBroadphase>) -> Vec<Violation> {
    let mut out = match gpu {
        Some(bp) => copper_clearance_gpu(b, idx, bp, opt),
        None => copper_clearance(b, idx, opt),
    };
    // KiCad reports an item pair once, not once per shared layer.
    let mut seen = std::collections::HashSet::new();
    out.retain(|v| {
        let mut k = v.items.clone();
        k.sort();
        seen.insert((v.kind, k))
    });
    out.extend(edge_clearance(b, idx, opt));
    out.extend(sizes(b));
    out.extend(hole_to_hole(b));
    out.extend(starved_thermals(b));
    out.extend(silk::silk_edge_clearance(b));
    out.extend(silk::silk_over_copper(b));
    // Kinds the project sets to "ignore" are never reported (KiCad rule_severities).
    out.retain(|v| !b.rules.ignored.iter().any(|k| k == v.kind));
    if !opt.skip_unconnected {
        for e in ticad_conn::compute(b, idx).ratsnest {
            out.push(Violation {
                kind: "unconnected_items",
                items: vec![e.a_item, e.b_item],
                pos: e.a,
                layer: None,
                required: None,
                actual: Some(e.length as Nm),
            });
        }
    }
    out
}

fn is_capsule_item(it: &ticad_geom::CopperItem) -> bool {
    it.fill.is_none() && !it.hole_only && !it.prims.is_empty() && it.prims.iter().all(|p| matches!(p, Prim::Cap { .. }))
}

/// Exact check of one item pair on shared layers (CPU, f64, full rule resolution).
fn check_pair(b: &Board, idx: &CopperIndex, res: &Resolver, i: u32, j: u32, out: &mut Vec<Violation>) {
    let (it, jt) = (&idx.items[i as usize], &idx.items[j as usize]);
    if (jt.net == it.net && !it.net.is_none()) || it.has_net(jt.net) || jt.has_net(it.net) {
        return;
    }
    if it.hole_only && jt.hole_only {
        return;
    }
    // KiCad SameLogicalPadAs: pads with the same number in one footprint must share a net;
    // no-net or both "unconnected-(" nets are fine.
    if let (ItemRef::Pad { fp: f1, pad: p1 }, ItemRef::Pad { fp: f2, pad: p2 }) = (it.item, jt.item) {
        let fp = &b.footprints[f1 as usize];
        if f1 == f2 && fp.pads[p1 as usize].number == fp.pads[p2 as usize].number && !fp.pads[p1 as usize].number.is_empty() {
            let (n1, n2) = (b.net_name(it.net), b.net_name(jt.net));
            if it.net.is_none() || jt.net.is_none() || it.net == jt.net || (n1.starts_with("unconnected-(") && n2.starts_with("unconnected-(")) {
                return;
            }
        }
    }
    // Two copper graphics of the same (or no) net are never tested (itemNet == otherNet).
    let gfx = |i: ItemRef| matches!(i, ItemRef::Graphic(_) | ItemRef::FpGraphic { .. });
    if gfx(it.item) && gfx(jt.item) && it.net == jt.net {
        return;
    }
    // KiCad: graphics of one footprint are compound shapes; never checked against each other.
    if let (ItemRef::FpGraphic { fp: f1, .. }, ItemRef::FpGraphic { fp: f2, .. }) = (it.item, jt.item) {
        if f1 == f2 {
            return;
        }
    }
    let hole = it.hole_only || jt.hole_only;
    for l in it.layers.intersect(jt.layers).iter() {
        let req = if hole { res.hole_clearance(b, subj(it), subj(jt), Some(l)) } else { res.clearance(b, subj(it), subj(jt), Some(l)) };
        if !it.bbox.inflate(req).intersects(&jt.bbox) {
            continue;
        }
        let g = idx.gap_items(i, j, l, req as f64);
        if g < req as f64 - DRC_EPSILON {
            let short = !hole && g <= 0.0 && is_short(b, it, jt);
            out.push(Violation {
                kind: if hole { "hole_clearance" } else if short { "shorting_items" } else { "clearance" },
                items: vec![it.item, jt.item],
                pos: anchor(if it.fill.is_none() { &it.prims } else { &jt.prims }),
                layer: Some(l),
                required: Some(req),
                actual: Some(g.max(0.0) as Nm),
            });
        }
    }
}

/// Copper clearance with the pair search on the GPU.
///
/// Every primitive becomes capsules for the GPU (polygon and zone-fill edges as radius-0
/// capsules, arcs as chords padded by their sagitta), so the GPU finds *all* candidate item
/// pairs; the CPU confirms each candidate exactly (f64, full rule resolution). A cheap CPU
/// containment pass catches items lying wholly inside another net's polygon or fill.
pub fn copper_clearance_gpu(b: &Board, idx: &CopperIndex, bp: &ticad_gpu::CapsuleBroadphase, opt: &DrcOptions) -> Vec<Violation> {
    let tstart = std::time::Instant::now();
    let res = Resolver::new(b);
    let max_clear = max_clearance(b, &res);
    let bb = b.bbox().union(&idx.items.iter().fold(Rect::EMPTY, |r, it| r.union(&it.bbox)));
    let (ox, oy) = (bb.min.x as f64, bb.min.y as f64);
    let to = |p: P| [((p.x - ox) / 1e6) as f32, ((p.y - oy) / 1e6) as f32];
    // Exact geometry behind each GPU capsule: a segment (a, b, r) or a reference to an arc prim.
    #[derive(Clone, Copy)]
    enum Exact {
        Seg(P, P, f64),
        Arc(u32, u32),
    }
    let mut caps = Vec::new();
    let mut owner = Vec::new();
    let mut exact = Vec::new();
    let masks: Vec<(f32, u32, u32)> = idx.items.par_iter().map(|it| res.gpu_masks(b, subj(it))).collect();
    for (i, it) in idx.items.iter().enumerate() {
        if opt.region.is_some_and(|r| !r.intersects(&it.bbox)) {
            continue;
        }
        let lm = it.layers.0;
        let (base, ma, mb) = masks[i];
        let mut push = |a: P, e: P, r: f64, ex: Exact| {
            caps.push(ticad_gpu::GpuCap { a: to(a), b: to(e), r: (r / 1e6) as f32, net: it.net.0, layers_lo: lm as u32, layers_hi: (lm >> 32) as u32, reach: base, mask_a: ma, mask_b: mb, _pad: 0 });
            owner.push(i as u32);
            exact.push(ex);
        };
        if let Some(f) = &it.fill {
            for k in 0..f.pts.len() as u32 {
                let (a, e) = f.edge(k);
                push(a, e, 0.0, Exact::Seg(a, e, 0.0));
            }
            continue;
        }
        for (pi, p) in it.prims.iter().enumerate() {
            match p {
                Prim::Cap { a, b: e, r } => push(*a, *e, *r, Exact::Seg(*a, *e, *r)),
                Prim::Poly { pts } => {
                    for k in 0..pts.len() {
                        let (a, e) = (pts[k], pts[(k + 1) % pts.len()]);
                        push(a, e, 0.0, Exact::Seg(a, e, 0.0));
                    }
                }
                Prim::Arc { w, .. } => {
                    let a = p.arc_c().unwrap();
                    // Chords with the sagitta added to the radius: a conservative cover.
                    let n = ((a.sweep.abs() * a.r / 50_000.0).ceil() as usize).clamp(2, 256);
                    let sag = a.r * (1.0 - (a.sweep.abs() / n as f64 / 2.0).cos());
                    for k in 0..n {
                        push(a.point(k as f64 / n as f64), a.point((k + 1) as f64 / n as f64), *w + sag, Exact::Arc(i as u32, pi as u32));
                    }
                }
            }
        }
    }
    let exact_prim = |e: Exact| -> Prim {
        match e {
            Exact::Seg(a, b, r) => Prim::Cap { a, b, r },
            Exact::Arc(i, p) => idx.items[i as usize].prims[p as usize].clone(),
        }
    };
    let prof = std::env::var("TICAD_PROF").is_ok();
    if prof {
        eprintln!("  build caps: {:?}", tstart.elapsed());
    }
    let t0 = std::time::Instant::now();
    let margin = 0.002; // mm; covers f32 error, confirmed exactly on the CPU
    bp.set_rules(&res.gpu_rule_mins());
    let pairs = bp.pairs(&caps, (max_clear as f64 / 1e6) as f32 + margin);
    if prof {
        eprintln!("  gpu pairs: {} caps -> {} cap pairs in {:?}", caps.len(), pairs.len(), t0.elapsed());
    }
    let t1 = std::time::Instant::now();
    // Exact f64 distance for each candidate primitive pair; min per item pair.
    let mut gaps: Vec<((u32, u32), f64)> = pairs
        .par_iter()
        .filter_map(|&(a, c)| {
            let (ia, ic) = (owner[a as usize], owner[c as usize]);
            if ia == ic {
                return None;
            }
            let g = gap(&exact_prim(exact[a as usize]), &exact_prim(exact[c as usize]));
            Some(((ia.min(ic), ia.max(ic)), g))
        })
        .collect();
    gaps.par_sort_unstable_by(|x, y| x.0.cmp(&y.0).then(x.1.total_cmp(&y.1)));
    gaps.dedup_by_key(|x| x.0);
    // Containment: an item entirely inside another net's fill or polygon has no nearby edges.
    let contained: Vec<(u32, u32)> = (0..idx.items.len() as u32)
        .into_par_iter()
        .flat_map_iter(|i| {
            let it = &idx.items[i as usize];
            let mut v = Vec::new();
            if it.fill.is_some() || it.prims.is_empty() || opt.region.is_some_and(|r| !r.intersects(&it.bbox)) {
                return v.into_iter();
            }
            let probe = it.prims[0].anchor();
            let pt = Point::new(probe.x as i64, probe.y as i64);
            for l in it.layers.iter() {
                for f in idx.fills_containing(l, probe) {
                    v.push((i.min(f), i.max(f)));
                }
                for j in idx.query_items(l, &Rect::from_points(pt, pt)) {
                    let jt = &idx.items[j as usize];
                    if j != i && jt.prims.iter().any(|q| matches!(q, Prim::Poly { pts } if ticad_geom::prim::pt_in_poly(probe, pts))) {
                        v.push((i.min(j), i.max(j)));
                    }
                }
            }
            v.into_iter()
        })
        .collect();
    // Containment means overlap (gap 0).
    let mut map: std::collections::HashMap<(u32, u32), f64> = gaps.into_iter().collect();
    for p in contained {
        map.insert(p, 0.0);
    }
    if prof {
        eprintln!("  exact pair gaps + containment: {} item pairs in {:?}", map.len(), t1.elapsed());
    }
    // A gap at or beyond the largest clearance anywhere can never violate: skip rule work.
    let pairs: Vec<((u32, u32), f64)> = map.into_iter().filter(|(_, g)| *g < max_clear as f64).collect();
    if prof {
        eprintln!("  {} pairs need rule resolution, {:?}", pairs.len(), t1.elapsed());
    }
    let t2 = std::time::Instant::now();
    let out: Vec<Violation> = pairs
        .par_iter()
        .flat_map_iter(|&((i, j), g)| {
            let mut v = Vec::new();
            judge_pair(b, idx, &res, i, j, g, &mut v);
            v.into_iter()
        })
        .collect();
    if prof {
        eprintln!("  judge: {:?}; total {:?}", t2.elapsed(), tstart.elapsed());
    }
    out
}

/// Rule check for an item pair whose exact gap is already known.
fn judge_pair(b: &Board, idx: &CopperIndex, res: &Resolver, i: u32, j: u32, g: f64, out: &mut Vec<Violation>) {
    let (it, jt) = (&idx.items[i as usize], &idx.items[j as usize]);
    if (jt.net == it.net && !it.net.is_none()) || it.has_net(jt.net) || jt.has_net(it.net) || (it.hole_only && jt.hole_only) {
        return;
    }
    // KiCad SameLogicalPadAs: pads with the same number in one footprint must share a net;
    // no-net or both "unconnected-(" nets are fine.
    if let (ItemRef::Pad { fp: f1, pad: p1 }, ItemRef::Pad { fp: f2, pad: p2 }) = (it.item, jt.item) {
        let fp = &b.footprints[f1 as usize];
        if f1 == f2 && fp.pads[p1 as usize].number == fp.pads[p2 as usize].number && !fp.pads[p1 as usize].number.is_empty() {
            let (n1, n2) = (b.net_name(it.net), b.net_name(jt.net));
            if it.net.is_none() || jt.net.is_none() || it.net == jt.net || (n1.starts_with("unconnected-(") && n2.starts_with("unconnected-(")) {
                return;
            }
        }
    }
    // Two copper graphics of the same (or no) net are never tested (itemNet == otherNet).
    let gfx = |i: ItemRef| matches!(i, ItemRef::Graphic(_) | ItemRef::FpGraphic { .. });
    if gfx(it.item) && gfx(jt.item) && it.net == jt.net {
        return;
    }
    // KiCad: graphics of one footprint are compound shapes; never checked against each other.
    if let (ItemRef::FpGraphic { fp: f1, .. }, ItemRef::FpGraphic { fp: f2, .. }) = (it.item, jt.item) {
        if f1 == f2 {
            return;
        }
    }
    let hole = it.hole_only || jt.hole_only;
    for l in it.layers.intersect(jt.layers).iter() {
        let req = if hole { res.hole_clearance(b, subj(it), subj(jt), Some(l)) } else { res.clearance(b, subj(it), subj(jt), Some(l)) };
        if g < req as f64 - DRC_EPSILON {
            let short = !hole && g <= 0.0 && is_short(b, it, jt);
            out.push(Violation {
                kind: if hole { "hole_clearance" } else if short { "shorting_items" } else { "clearance" },
                items: vec![it.item, jt.item],
                pos: anchor(if it.fill.is_none() { &it.prims } else { &jt.prims }),
                layer: Some(l),
                required: Some(req),
                actual: Some(g.max(0.0) as Nm),
            });
        }
    }
}

/// Hybrid: capsule-vs-capsule candidates from the GPU, everything involving polygons, arcs,
/// fills or holes on the CPU (fills stay in their slab index, which the CPU handles well).
pub fn copper_clearance_gpu_caps(b: &Board, idx: &CopperIndex, bp: &ticad_gpu::CapsuleBroadphase, opt: &DrcOptions) -> Vec<Violation> {
    let res = Resolver::new(b);
    let max_clear = max_clearance(b, &res);
    let bb = b.bbox().union(&idx.items.iter().fold(Rect::EMPTY, |r, it| r.union(&it.bbox)));
    let (ox, oy) = (bb.min.x as f64, bb.min.y as f64);
    let mut caps = Vec::new();
    let mut owner = Vec::new();
    for (i, it) in idx.items.iter().enumerate() {
        if !is_capsule_item(it) || opt.region.is_some_and(|r| !r.intersects(&it.bbox)) {
            continue;
        }
        let lm = it.layers.0;
        for p in &it.prims {
            if let Prim::Cap { a, b: e, r } = p {
                caps.push(ticad_gpu::GpuCap {
                    a: [((a.x - ox) / 1e6) as f32, ((a.y - oy) / 1e6) as f32],
                    b: [((e.x - ox) / 1e6) as f32, ((e.y - oy) / 1e6) as f32],
                    r: (*r / 1e6) as f32,
                    net: it.net.0,
                    layers_lo: lm as u32,
                    layers_hi: (lm >> 32) as u32,
                    reach: (max_clear as f64 / 1e6) as f32,
                    mask_a: 0,
                    mask_b: 0,
                    _pad: 0,
                });
                owner.push(i as u32);
            }
        }
    }
    let pairs = bp.pairs(&caps, (max_clear as f64 / 1e6) as f32 + 0.002);
    let mut ip: Vec<(u32, u32)> = pairs.into_iter().map(|(a, c)| (owner[a as usize], owner[c as usize])).filter(|(a, c)| a != c).map(|(a, c)| (a.min(c), a.max(c))).collect();
    ip.sort_unstable();
    ip.dedup();
    let mut out: Vec<Violation> = ip
        .par_iter()
        .flat_map_iter(|&(i, j)| {
            let mut v = Vec::new();
            check_pair(b, idx, &res, i, j, &mut v);
            v.into_iter()
        })
        .collect();
    out.extend(cpu_pairs(b, idx, &res, max_clear, opt, true));
    out
}

fn max_clearance(b: &Board, res: &Resolver) -> Nm {
    let max_custom = res.custom.iter().filter_map(|r| r.constraint("clearance").and_then(|c| c.min)).max().unwrap_or(0);
    b.rules
        .netclasses
        .iter()
        .map(|c| c.clearance)
        .chain([b.rules.clearance, b.rules.min_clearance])
        .chain(b.zones.iter().map(|z| z.clearance))
        .chain(b.footprints.iter().flat_map(|f| f.pads.iter().filter_map(|p| p.clearance)))
        .max()
        .unwrap_or(0)
        .max(max_custom)
        .max(b.rules.min_hole_clearance)
}

fn cpu_pairs(b: &Board, idx: &CopperIndex, res: &Resolver, max_clear: Nm, opt: &DrcOptions, skip_capsule_pairs: bool) -> Vec<Violation> {
    (0..idx.items.len() as u32)
        .into_par_iter()
        .flat_map_iter(|i| {
            let it = &idx.items[i as usize];
            let mut v = Vec::new();
            // In a region check, fills (whose boxes span the board) are reached from the other
            // item: via their nearby edges or because they contain it.
            if opt.region.is_some_and(|r| !r.intersects(&it.bbox) || it.fill.is_some()) {
                return v.into_iter();
            }
            let cap_i = is_capsule_item(it);
            let mut cand = Vec::new();
            let mut seen = std::collections::HashSet::new();
            for l in it.layers.iter() {
                cand.clear();
                idx.query(l, &it.bbox.inflate(max_clear + 1), &mut cand);
                // Fills are indexed by their edges: an item lying wholly inside another net's
                // fill has no nearby fill edge, so add the fills containing it explicitly.
                if it.fill.is_none() && !it.prims.is_empty() {
                    for f in idx.fills_containing(l, it.prims[0].anchor()) {
                        cand.push((f, 0));
                    }
                }
                for &(j, _) in &cand {
                    // Each pair once, from its lower index. In a region check a pair whose
                    // lower item lies outside the region is checked from the higher one.
                    let lower_checked = opt.region.is_none_or(|r| {
                        let jt = &idx.items[j as usize];
                        jt.fill.is_none() && r.intersects(&jt.bbox)
                    });
                    if j == i || (j < i && lower_checked) || !seen.insert(j) {
                        continue;
                    }
                    if skip_capsule_pairs && cap_i && is_capsule_item(&idx.items[j as usize]) {
                        continue;
                    }
                    check_pair(b, idx, res, i, j, &mut v);
                }
            }
            v.into_iter()
        })
        .collect()
}

pub fn copper_clearance(b: &Board, idx: &CopperIndex, opt: &DrcOptions) -> Vec<Violation> {
    let res = Resolver::new(b);
    let max_clear = max_clearance(b, &res);
    cpu_pairs(b, idx, &res, max_clear, opt, false)
}

#[allow(dead_code)]
fn copper_clearance_old(b: &Board, idx: &CopperIndex, opt: &DrcOptions) -> Vec<Violation> {
    let res = Resolver::new(b);
    let max_custom = res.custom.iter().filter_map(|r| r.constraint("clearance").and_then(|c| c.min)).max().unwrap_or(0);
    let max_clear = b
        .rules
        .netclasses
        .iter()
        .map(|c| c.clearance)
        .chain([b.rules.clearance])
        .chain(b.zones.iter().map(|z| z.clearance))
        .chain(b.footprints.iter().flat_map(|f| f.pads.iter().filter_map(|p| p.clearance)))
        .max()
        .unwrap_or(0)
        .max(max_custom)
        .max(b.rules.min_hole_clearance);
    (0..idx.items.len() as u32)
        .into_par_iter()
        .flat_map_iter(|i| {
            let it = &idx.items[i as usize];
            let mut v = Vec::new();
            if opt.region.is_some_and(|r| !r.intersects(&it.bbox)) {
                return v.into_iter();
            }
            let mut cand = Vec::new();
            for l in it.layers.iter() {
                cand.clear();
                idx.query(l, &it.bbox.inflate(max_clear + 1), &mut cand);
                cand.sort_unstable();
                cand.dedup_by_key(|e| e.0);
                for &(j, _) in &cand {
                    if j <= i {
                        continue;
                    }
                    let jt = &idx.items[j as usize];
                    if (jt.net == it.net && !it.net.is_none()) || it.has_net(jt.net) || jt.has_net(it.net) {
                        continue;
                    }
                    if it.hole_only && jt.hole_only {
                        continue; // hole-to-hole is its own check
                    }
                    let hole = it.hole_only || jt.hole_only;
                    let req = if hole { res.hole_clearance(b, subj(it), subj(jt), Some(l)) } else { res.clearance(b, subj(it), subj(jt), Some(l)) };
                    if !it.bbox.inflate(req).intersects(&jt.bbox) {
                        continue;
                    }
                    let g = idx.gap_items(i, j, l, req as f64);
                    if g < req as f64 - DRC_EPSILON {
                        let short = !hole && g <= 0.0 && is_short(b, it, jt);
                        v.push(Violation {
                            kind: if hole { "hole_clearance" } else if short { "shorting_items" } else { "clearance" },
                            items: vec![it.item, jt.item],
                            pos: anchor(if it.fill.is_none() { &it.prims } else { &jt.prims }),
                            layer: Some(l),
                            required: Some(req),
                            actual: Some(g.max(0.0) as Nm),
                        });
                    }
                }
            }
            v.into_iter()
        })
        .collect()
}

/// Edge.Cuts segments approximated as capsules of zero radius.
/// Closed board outline polygon, if the Edge.Cuts form a single loop we can chain.
pub fn board_outline_poly(b: &Board) -> Option<Vec<P>> {
    let edges = edge_prims(b);
    let segs: Vec<(P, P)> = edges
        .iter()
        .flat_map(|e| match e {
            Prim::Cap { a, b, .. } => vec![(*a, *b)],
            Prim::Arc { .. } => {
                // Chain arcs by their end points (outline polygon approximates the arc chord).
                let c = e.arc_c().unwrap();
                (0..16).map(|i| (c.point(i as f64 / 16.0), c.point((i + 1) as f64 / 16.0))).collect()
            }
            _ => vec![],
        })
        .collect();
    if segs.len() < 3 {
        return None;
    }
    // Chain greedily from the first segment, matching endpoints within 10 µm.
    let close = |p: P, q: P| (p.x - q.x).abs() < 10_000.0 && (p.y - q.y).abs() < 10_000.0;
    // Try each starting segment; return the largest closed loop (the outer outline).
    let mut best: Option<Vec<P>> = None;
    for start in 0..segs.len() {
        if let Some(l) = chain(&segs, start, &close) {
            let area = poly_area(&l).abs();
            if best.as_ref().is_none_or(|b| poly_area(b).abs() < area) {
                best = Some(l);
            }
        }
        if start > 64 {
            break;
        }
    }
    best
}

fn poly_area(p: &[P]) -> f64 {
    let n = p.len();
    (0..n).map(|i| p[i].cross(p[(i + 1) % n])).sum::<f64>() / 2.0
}

fn chain(segs: &[(P, P)], start: usize, close: &impl Fn(P, P) -> bool) -> Option<Vec<P>> {
    let mut used = vec![false; segs.len()];
    let mut pts = vec![segs[start].0, segs[start].1];
    used[start] = true;
    loop {
        let last = *pts.last().unwrap();
        if close(last, pts[0]) && pts.len() > 3 {
            pts.pop();
            return Some(pts);
        }
        let Some((i, rev)) = segs.iter().enumerate().find_map(|(i, s)| {
            if used[i] {
                None
            } else if close(s.0, last) {
                Some((i, false))
            } else if close(s.1, last) {
                Some((i, true))
            } else {
                None
            }
        }) else {
            return None;
        };
        used[i] = true;
        pts.push(if rev { segs[i].0 } else { segs[i].1 });
    }
}

pub fn edge_prims(b: &Board) -> Vec<Prim> {
    let mut v = Vec::new();
    let mut add = |g: &Graphic| {
        let mut g = g.clone();
        g.width = 0;
        v.extend(ticad_geom::index::graphic_prims(&g).into_iter().filter(|p| !matches!(p, Prim::Poly { .. })));
    };
    for g in b.graphics.iter().filter(|g| g.layer == LayerId::EDGE_CUTS) {
        add(g);
    }
    for f in &b.footprints {
        for g in f.graphics.iter().filter(|g| g.layer == LayerId::EDGE_CUTS) {
            add(g);
        }
    }
    v
}

pub fn edge_clearance(b: &Board, idx: &CopperIndex, opt: &DrcOptions) -> Vec<Violation> {
    let edges = edge_prims(b);
    let req = b.rules.min_copper_edge_clearance;
    if edges.is_empty() {
        return Vec::new();
    }
    // With a zero edge clearance KiCad still flags copper touching/crossing the edge.
    let violates = |g: f64| if req > 0 { g < req as f64 - DRC_EPSILON } else { g <= 0.0 };
    let ebox: Vec<Rect> = edges.iter().map(|e| e.bbox()).collect();
    // Zone fills against the edge: KiCad checks them too (fills are normally inset already).
    let mut fill_v: Vec<Violation> = idx
        .items
        .par_iter()
        // Fills only change on a refill, which is always a whole-board check: a region check
        // (incremental DRC) leaves them out.
        .filter(|it| it.fill.is_some() && opt.region.is_none())
        .filter_map(|it| {
            let f = it.fill.as_ref().unwrap();
            let mut best = f64::INFINITY;
            for (e, eb) in edges.iter().zip(&ebox) {
                if !eb.inflate(req).intersects(&it.bbox) {
                    continue;
                }
                for k in 0..f.pts.len() as u32 {
                    let (a, c) = f.edge(k);
                    best = best.min(ticad_geom::gap(&Prim::Cap { a, b: c, r: 0.0 }, e));
                }
            }
            violates(best).then(|| Violation {
                kind: "copper_edge_clearance",
                items: vec![it.item],
                pos: Point::new(f.pts[0].x as i64, f.pts[0].y as i64),
                layer: it.layers.iter().next(),
                required: Some(req),
                actual: Some(best.max(0.0) as Nm),
            })
        })
        .collect();
    let mut v: Vec<Violation> = idx.items
        .par_iter()
        .filter(|it| it.fill.is_none() && opt.region.is_none_or(|r| r.intersects(&it.bbox)))
        .filter_map(|it| {
            let mut best = f64::INFINITY;
            for (e, eb) in edges.iter().zip(&ebox) {
                if !eb.inflate(req).intersects(&it.bbox) {
                    continue;
                }
                for p in &it.prims {
                    best = best.min(ticad_geom::gap(p, e));
                }
            }
            violates(best).then(|| Violation {
                kind: "copper_edge_clearance",
                items: vec![it.item],
                pos: anchor(&it.prims),
                layer: it.layers.iter().next(),
                required: Some(req),
                actual: Some(best.max(0.0) as Nm),
            })
        })
        .collect();
    v.append(&mut fill_v);
    v
}

impl Resolver {
    /// Last matching custom rule's (min, max) for a single-item constraint, else `default`.
    pub fn item_limits(&self, b: &Board, kind: &str, it: rules::Subject, layer: Option<LayerId>, default: (Option<Nm>, Option<Nm>)) -> (Option<Nm>, Option<Nm>) {
        let ctx = rules::Ctx { b, a: it, bb: None, layer, cache: Some(&self.areas), maybe: None };
        let mut out = default;
        for r in self.custom.iter() {
            if let Some(v) = r.constraint(kind) {
                if r.layer_ok(layer, b) && r.condition.as_ref().is_none_or(|e| ctx.matches(e)) {
                    out = (v.min.or(out.0), v.max);
                }
            }
        }
        out
    }
}

pub fn sizes(b: &Board) -> Vec<Violation> {
    let r = &b.rules;
    let res = Resolver::new(b);
    let mut v = Vec::new();
    let mut check = |kind: &'static str, it: ItemRef, prims: &[Prim], net: NetId, pos: Point, layer: Option<LayerId>, actual: Nm, default_min: Nm| {
        let s = rules::Subject { item: it, net, prims };
        let (min, max) = res.item_limits(b, match kind {
            "drill_out_of_range" => "hole_size",
            k => k,
        }, s, layer, (Some(default_min), None));
        let bad_min = min.is_some_and(|m| (actual as f64) < m as f64 - DRC_EPSILON);
        let bad_max = max.is_some_and(|m| (actual as f64) > m as f64 + DRC_EPSILON);
        if bad_min || bad_max {
            v.push(Violation { kind, items: vec![it], pos, layer, required: if bad_min { min } else { max }, actual: Some(actual) });
        }
    };
    for (i, t) in b.tracks.iter().enumerate() {
        let (a, _) = t.endpoints();
        let prims = ticad_geom::index::track_prims(t);
        check("track_width", ItemRef::Track(i as u32), &prims, t.net, a, Some(t.layer), t.width, r.min_track_width);
    }
    for (i, via) in b.vias.iter().enumerate() {
        let it = ItemRef::Via(i as u32);
        let prims = [Prim::cap(via.pos, via.pos, via.size / 2)];
        check("via_diameter", it, &prims, via.net, via.pos, None, via.size, r.min_via_diameter);
        check("annular_width", it, &prims, via.net, via.pos, None, (via.size - via.drill) / 2, r.min_annular_ring);
        check("drill_out_of_range", it, &prims, via.net, via.pos, None, via.drill, r.min_through_hole);
    }
    for (fi, f) in b.footprints.iter().enumerate() {
        for (pi, p) in f.pads.iter().enumerate() {
            let Some(d) = &p.drill else { continue };
            let m = d.size.0.min(d.size.1);
            if m <= 0 {
                continue;
            }
            let it = ItemRef::Pad { fp: fi as u32, pad: pi as u32 };
            let prims = ticad_geom::index::pad_prims(p);
            if p.kind == PadKind::ThruHole {
                check("drill_out_of_range", it, &prims, p.net, p.pos, None, m, r.min_through_hole);
                let mut ring = (p.size.0.min(p.size.1) - m) / 2;
                // KiCad aggregates same-number pads and subtracts *their* holes: if another
                // same-number pad's hole covers this pad's centre, the ring is 0.
                let centre = P::from(p.pos + d.offset.rotated(p.angle));
                for (qi, q) in f.pads.iter().enumerate() {
                    if qi == pi || q.number != p.number {
                        continue;
                    }
                    if let Some(qd) = &q.drill {
                        let qc = P::from(q.pos + qd.offset.rotated(q.angle));
                        if ticad_geom::prim::pt_seg(centre, qc, qc) <= qd.size.0.min(qd.size.1) as f64 / 2.0 {
                            ring = 0;
                        }
                    }
                }
                if matches!(p.shape, PadShape::Circle | PadShape::Oval | PadShape::Rect | PadShape::RoundRect { .. } | PadShape::ChamferedRect { .. }) && d.offset == Point::ZERO {
                    check("annular_width", it, &prims, p.net, p.pos, None, ring, r.min_annular_ring);
                }
            }
        }
    }
    v
}

/// Holes as capsules (centreline + radius).
/// Thermal reliefs with too few spokes ("starved"), as KiCad checks them: for a pad joined
/// to a zone by thermal relief, count the places where the zone fill crosses the pad outline
/// grown by half the thermal gap (only spokes cross there; 2 crossings per spoke), plus
/// same-net tracks with one end in that outline and the other in the fill. Fewer than 2 is
/// starved; pads the fill does not reach at all are left to the unconnected check.
pub fn starved_thermals(b: &Board) -> Vec<Violation> {
    let min_spokes = b.rules.min_resolved_spokes as usize;
    if min_spokes == 0 {
        return Vec::new();
    }
    let mut out = Vec::new();
    for (zi, z) in b.zones.iter().enumerate() {
        if z.keepout.is_some() || z.net.is_none() {
            continue;
        }
        let fills: Vec<(usize, LayerId, &Vec<Point>, Rect, Vec<P>)> = z
            .fills
            .iter()
            .enumerate()
            .filter(|(_, (_, pts))| pts.len() >= 3)
            .map(|(k, (l, pts))| (k, *l, pts, pts.iter().fold(Rect::EMPTY, |r, p| r.union(&Rect::from_points(*p, *p))), pts.iter().map(|q| P::from(*q)).collect()))
            .collect();
        for &l in fills.iter().map(|f| &f.1).collect::<std::collections::BTreeSet<_>>() {
            let layer_fills: Vec<&(usize, LayerId, &Vec<Point>, Rect, Vec<P>)> = fills.iter().filter(|f| f.1 == l).collect();
            let zb = layer_fills.iter().fold(Rect::EMPTY, |r, f| r.union(&f.3));
            for (fi, f) in b.footprints.iter().enumerate() {
                for (pi, p) in f.pads.iter().enumerate() {
                    if p.net != z.net || p.kind == PadKind::NpThruHole || !p.layers.contains(l) || !ticad_model::geom::pad_bbox(p).intersects(&zb) {
                        continue;
                    }
                    let conn = match p.zone_connect.unwrap_or(z.pad_connection) {
                        ZoneConnection::ThtThermal if p.kind == PadKind::ThruHole => ZoneConnection::Thermal,
                        ZoneConnection::ThtThermal => ZoneConnection::Full,
                        c => c,
                    };
                    if conn != ZoneConnection::Thermal {
                        continue;
                    }
                    let mid_gap = p.thermal_gap.unwrap_or(z.thermal_gap) as f64 / 2.0;
                    let outline = offset_convex(&ticad_model::geom::pad_polygon(p, 2_000.0), mid_gap, 2_000.0);
                    let ob = outline.iter().fold(Rect::EMPTY, |r, q| r.union(&Rect::from_points(*q, *q)));
                    let op: Vec<P> = outline.iter().map(|q| P::from(*q)).collect();
                    let mut spokes = 0usize;
                    let mut fill_k = layer_fills[0].0;
                    for (k, _, pts, fbb, _) in &layer_fills {
                        if !fbb.intersects(&ob) {
                            continue;
                        }
                        let mut uniq: Vec<(i64, i64)> = Vec::new();
                        for i in 0..pts.len() {
                            let (a, c) = (pts[i], pts[(i + 1) % pts.len()]);
                            if !Rect::from_points(a, c).intersects(&ob) {
                                continue;
                            }
                            for j in 0..outline.len() {
                                if let Some(x) = seg_intersection(a, c, outline[j], outline[(j + 1) % outline.len()]) {
                                    if !uniq.contains(&x) {
                                        uniq.push(x);
                                    }
                                }
                            }
                        }
                        if uniq.len() >= 2 {
                            spokes += uniq.len() / 2;
                            fill_k = *k;
                        }
                    }
                    if spokes == 0 || spokes >= min_spokes {
                        continue;
                    }
                    // Tracks acting as spokes: one end in the outline, the other in the fill.
                    let in_fill = |q: Point| layer_fills.iter().any(|f| f.3.contains(q) && ticad_geom::prim::pt_in_poly(P::from(q), &f.4));
                    for t in b.tracks.iter().filter(|t| t.net == p.net && t.layer == l) {
                        let (a, c) = t.endpoints();
                        let ia = ticad_geom::prim::pt_in_poly(P::from(a), &op);
                        let ic = ticad_geom::prim::pt_in_poly(P::from(c), &op);
                        if (ia && in_fill(c)) || (!ia && ic && in_fill(a)) {
                            spokes += 1;
                        }
                    }
                    if spokes < min_spokes {
                        out.push(Violation {
                            kind: "starved_thermal",
                            items: vec![ItemRef::ZoneFill { zone: zi as u32, fill: fill_k as u32 }, ItemRef::Pad { fp: fi as u32, pad: pi as u32 }],
                            pos: p.pos,
                            layer: Some(l),
                            required: Some(min_spokes as Nm),
                            actual: Some(spokes as Nm),
                        });
                    }
                }
            }
        }
    }
    out
}

/// Grow a convex polygon by `d` (edges pushed out, round corners within `err`).
fn offset_convex(poly: &[Point], d: f64, err: f64) -> Vec<Point> {
    let n = poly.len();
    if n < 3 || d <= 0.0 {
        return poly.to_vec();
    }
    let area: f64 = (0..n).map(|i| poly[i].x as f64 * poly[(i + 1) % n].y as f64 - poly[(i + 1) % n].x as f64 * poly[i].y as f64).sum();
    let pts: Vec<(f64, f64)> = if area > 0.0 { poly.iter().map(|p| (p.x as f64, p.y as f64)).collect() } else { poly.iter().rev().map(|p| (p.x as f64, p.y as f64)).collect() };
    let step = (2.0 * (1.0 - err / (d + err)).acos()).max(0.05);
    let mut out = Vec::new();
    for i in 0..n {
        let (prev, cur, next) = (pts[(i + n - 1) % n], pts[i], pts[(i + 1) % n]);
        let a0 = (cur.1 - prev.1).atan2(cur.0 - prev.0) - std::f64::consts::FRAC_PI_2;
        let mut a1 = (next.1 - cur.1).atan2(next.0 - cur.0) - std::f64::consts::FRAC_PI_2;
        while a1 < a0 {
            a1 += std::f64::consts::TAU;
        }
        // ERROR_OUTSIDE: corner arc points on a radius slightly larger than d.
        let r = d / (step / 2.0).cos().max(0.5);
        let k = ((a1 - a0) / step).ceil().max(1.0) as usize;
        for j in 0..=k {
            let a = a0 + (a1 - a0) * j as f64 / k as f64;
            let rr = if j == 0 || j == k { d } else { r };
            out.push(Point::new((cur.0 + rr * a.cos()).round() as i64, (cur.1 + rr * a.sin()).round() as i64));
        }
    }
    out.dedup();
    out
}

/// Intersection point of segments a-b and c-d (rounded to nm), if they meet.
fn seg_intersection(a: Point, b: Point, c: Point, d: Point) -> Option<(i64, i64)> {
    let (r, s) = ((b.x - a.x) as f64, (b.y - a.y) as f64);
    let (u, v) = ((d.x - c.x) as f64, (d.y - c.y) as f64);
    let den = r * v - s * u;
    if den.abs() < 1e-9 {
        return None;
    }
    let (qx, qy) = ((c.x - a.x) as f64, (c.y - a.y) as f64);
    let t = (qx * v - qy * u) / den;
    let w = (qx * s - qy * r) / den;
    ((0.0..=1.0).contains(&t) && (0.0..=1.0).contains(&w)).then(|| ((a.x as f64 + t * r).round() as i64, (a.y as f64 + t * s).round() as i64))
}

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
                h.push((ItemRef::Pad { fp: fi as u32, pad: pi as u32 }, P::from(c - half), P::from(c + half), w.min(hh) as f64 / 2.0));
            }
        }
    }
    h
}

pub fn hole_to_hole(b: &Board) -> Vec<Violation> {
    let req = b.rules.min_hole_to_hole as f64;
    if req <= 0.0 {
        return Vec::new();
    }
    let mut hs = holes(b);
    hs.sort_by(|x, y| x.1.x.total_cmp(&y.1.x));
    let maxr = hs.iter().map(|h| h.3 + (h.2.sub(h.1)).len()).fold(0.0, f64::max);
    let mut v = Vec::new();
    for i in 0..hs.len() {
        for j in i + 1..hs.len() {
            if hs[j].1.x - hs[i].1.x > 2.0 * maxr + req {
                break;
            }
            let d = seg_seg(hs[i].1, hs[i].2, hs[j].1, hs[j].2) - hs[i].3 - hs[j].3;
            // Co-located identical holes are a different check (holes_co_located); skip them.
            if d < req - DRC_EPSILON && seg_seg(hs[i].1, hs[i].2, hs[j].1, hs[j].2) > 1.0 {
                v.push(Violation {
                    kind: "hole_to_hole",
                    items: vec![hs[i].0, hs[j].0],
                    pos: Point::new(hs[i].1.x as i64, hs[i].1.y as i64),
                    layer: None,
                    required: Some(req as Nm),
                    actual: Some(d.max(0.0) as Nm),
                });
            }
        }
    }
    v
}

/// Human-readable description of an item for reports and tool results.
pub fn describe(b: &Board, it: ItemRef) -> String {
    match it {
        ItemRef::Track(i) => {
            let t = &b.tracks[i as usize];
            let (a, e) = t.endpoints();
            format!("track [{}] {} {}->{} w{}", b.net_name(t.net), t.layer, a, e, fmt_mm(t.width))
        }
        ItemRef::Via(i) => {
            let v = &b.vias[i as usize];
            format!("via [{}] at {} d{}", b.net_name(v.net), v.pos, fmt_mm(v.size))
        }
        ItemRef::Pad { fp, pad } => {
            let f = &b.footprints[fp as usize];
            let p = &f.pads[pad as usize];
            format!("pad {}.{} [{}] at {}", f.reference, p.number, b.net_name(p.net), p.pos)
        }
        ItemRef::ZoneFill { zone, .. } => {
            let z = &b.zones[zone as usize];
            format!("zone [{}] {}", b.net_name(z.net), z.name)
        }
        ItemRef::Graphic(i) => format!("{} on {}", graphic_kind(&b.graphics[i as usize]), b.graphics[i as usize].layer),
        ItemRef::FpGraphic { fp, idx } => {
            let f = &b.footprints[fp as usize];
            let g = &f.graphics[idx as usize];
            format!("{} of {} on {}", graphic_kind(g), f.reference, g.layer)
        }
    }
}

fn graphic_kind(g: &Graphic) -> String {
    match &g.geom {
        GraphicGeom::Text { text, .. } => format!("text \"{}\"", text.chars().take(24).collect::<String>()),
        GraphicGeom::Simple(Shape::Segment { .. }) => "line".into(),
        GraphicGeom::Simple(Shape::Arc { .. }) => "arc".into(),
        GraphicGeom::Simple(Shape::Circle { .. }) => "circle".into(),
        GraphicGeom::Simple(Shape::Rect { .. }) => "rectangle".into(),
        GraphicGeom::Poly(_) => "polygon".into(),
    }
}

/// Stable KiCad uuid for an item (for cross-checking with KiCad).
pub fn item_uuid(b: &Board, it: ItemRef) -> Option<String> {
    Some(match it {
        ItemRef::Track(i) => b.tracks.get(i as usize)?.uuid.clone(),
        ItemRef::Via(i) => b.vias.get(i as usize)?.uuid.clone(),
        ItemRef::Pad { fp, pad } => b.footprints.get(fp as usize)?.pads.get(pad as usize)?.uuid.clone(),
        ItemRef::ZoneFill { zone, .. } => b.zones.get(zone as usize)?.uuid.clone(),
        ItemRef::Graphic(i) => b.graphics.get(i as usize)?.uuid.clone(),
        ItemRef::FpGraphic { fp, idx } => b.footprints.get(fp as usize)?.graphics.get(idx as usize)?.uuid.clone(),
    })
}
