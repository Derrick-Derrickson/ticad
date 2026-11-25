//! Rule resolution: clearance, hole clearance, item limits and the GPU encoding.

use crate::precedence::Level;
use crate::stored::{via_protection, StoredRule, ViaProtection};
use crate::{areas::{AreaIndex, Membership}, model::{MinOptMax, RuleKind, RuleSet, Severity}, pairs::{object_type, ObjectType, PairTable}, scope::{area_names, AreaCache, Ctx, Subject}, xnet::{ExtendedNet, XNets}};
use ticad_geom::par::{par_items, NoCtx};
use ticad_geom::{CopperIndex, CopperItem, ItemRef};
use ticad_model::*;

/// Clearance resolution following KiCad's DRC_ENGINE::EvalRules precedence:
/// local overrides (max of both, board min) > custom rules (last matching wins) >
/// netclass diff-pair override > netclass clearance (max of both) > board default >
/// board minimum. The object-pair table (REQ_RUL_031) gives the board-default level: a cell
/// replaces the board default only, so a net class that sets its own clearance keeps it.
///
/// A `Resolver` holds no lock and no mutable state after construction: the area table is
/// filled by `prime_areas` before a fan-out and only read during it, so every `clearance`
/// call is a pure function of its arguments.
pub struct Resolver {
    pub custom: std::sync::Arc<RuleSet>,
    has_custom_clearance: bool,
    areas: AreaCache,
    pairs: PairTable,
    xnets: XNets,
}

/// The rule subject of a copper item.
pub fn copper_subject(it: &CopperItem) -> Subject<'_> {
    Subject { item: it.item, net: it.net, prims: &it.prims }
}

fn custom_rules(b: &Board) -> std::sync::Arc<RuleSet> {
    use std::collections::HashMap;
    use std::hash::{Hash, Hasher};
    use std::sync::{Arc, Mutex, OnceLock};
    static CACHE: OnceLock<Mutex<HashMap<u64, Arc<RuleSet>>>> = OnceLock::new();
    let mut h = std::collections::hash_map::DefaultHasher::new();
    b.custom_rules.hash(&mut h);
    let k = h.finish();
    let mut c = CACHE.get_or_init(Default::default).lock().unwrap();
    c.entry(k).or_insert_with(|| Arc::new(RuleSet::parse(&b.custom_rules))).clone()
}

impl Resolver {
    /// A resolver for `b`: the custom rules and the object-pair table (REQ_RUL_031) of the board.
    pub fn new(b: &Board) -> Resolver {
        let custom = custom_rules(b);
        let has_custom_clearance = custom.iter().any(|r| r.kind == RuleKind::Clearance);
        Resolver { custom, has_custom_clearance, areas: Default::default(), pairs: PairTable::from_board(b), xnets: XNets::default() }
    }

    /// The object-pair clearance table this resolver consults.
    pub fn pairs(&self) -> &PairTable {
        &self.pairs
    }

    /// The table value for the pair of items, when both are keyed by the table and the cell is set.
    fn table_cell(&self, b: &Board, a: ItemRef, c: ItemRef) -> Option<Nm> {
        if self.pairs.is_empty() {
            return None;
        }
        self.pairs.get(object_type(b, a)?, object_type(b, c)?)
    }

    fn local(b: &Board, it: ItemRef) -> Option<Nm> {
        match it {
            // Only pads (incl. footprint-level overrides) override clearance in KiCad's DRC;
            // a zone's own clearance drives the filler, not DRC.
            ItemRef::Pad { fp, pad } => {
                let f = &b.footprints[fp as usize];
                f.pads[pad as usize].effective(f).clearance
            }
            _ => None,
        }
    }

    /// Fills the area-membership table for `subjects` and every area name the custom rules test.
    /// Call it before a parallel fan-out: the lookups made during the fan-out are then read-only.
    /// The table is computed through `par_items`, one task per subject. Subjects not listed are
    /// still resolved, just by computing their membership on each lookup (the same answer, slower),
    /// so the caller picks the subjects a run can touch and nothing else is needed for correctness.
    pub fn prime_areas(&mut self, b: &Board, subjects: &[Subject<'_>]) {
        let mut names = Vec::new();
        for r in self.custom.iter() {
            if let Some(c) = &r.condition {
                area_names(c, &mut names);
            }
        }
        names.sort();
        names.dedup();
        if names.is_empty() || subjects.is_empty() {
            return;
        }
        // The geometry of every zone is built once here, in a spatial index shared by every subject.
        let index = AreaIndex::new(b);
        let rows: Vec<Vec<((ItemRef, String), Membership)>> = par_items(subjects, &NoCtx, |_, s, _| {
            if s.prims.is_empty() || matches!(s.item, ItemRef::Track(u32::MAX)) {
                return Vec::new();
            }
            names.iter().map(|n| ((s.item, n.clone()), index.membership(b, n, s.prims))).collect()
        })
        .expect("no cancellation");
        self.areas.extend(rows.into_iter().flatten());
    }

    /// `prime_areas` for the indexed items `ids` (the candidates a call is about to look at).
    pub fn prime_items(&mut self, b: &Board, idx: &CopperIndex, ids: &[u32]) {
        let subs: Vec<Subject<'_>> = ids.iter().map(|&j| copper_subject(&idx.items[j as usize])).collect();
        self.prime_areas(b, &subs);
    }

    /// Required clearance between copper item `it` (a drilled hole when `hole`) and the board
    /// edge: the board-outline cell of its type, else the board copper-to-edge minimum.
    pub fn edge_clearance(&self, b: &Board, it: ItemRef, hole: bool) -> Nm {
        let t = if hole { Some(ObjectType::Hole) } else { object_type(b, it) };
        t.and_then(|t| self.pairs.get(t, ObjectType::BoardOutline)).unwrap_or(b.rules.min_copper_edge_clearance)
    }

    /// Upper bound of [`Resolver::edge_clearance`] over every item: the search margin for edges.
    pub fn max_edge_clearance(&self, b: &Board) -> Nm {
        b.rules.min_copper_edge_clearance.max(self.pairs.max_for(ObjectType::BoardOutline))
    }

    /// Largest clearance any pair of items on `b` can be required to keep (board minimums,
    /// netclasses, zone and pad overrides, custom rules). Search margin for every tool.
    pub fn max_clearance(&self, b: &Board) -> Nm {
        let max_custom = self.custom.iter().filter_map(|r| r.bound(&RuleKind::Clearance)).max().unwrap_or(0);
        b.rules
            .netclasses()
            .iter()
            .filter_map(|c| c.clearance)
            .chain([b.rules.clearance, b.rules.min_clearance])
            .chain(b.zones.iter().map(|z| z.clearance))
            .chain(b.footprints.iter().flat_map(|f| f.pads.iter().filter_map(|p| p.effective(f).clearance)))
            .max()
            .unwrap_or(0)
            .max(max_custom)
            .max(b.rules.min_hole_clearance)
            .max(self.pairs.max_all())
    }

    /// Required copper clearance between two items on `layer`. Pure: no memo, no lock.
    pub fn clearance(&self, b: &Board, a: Subject, c: Subject, layer: Option<LayerId>) -> Nm {
        self.clearance_source(b, a, c, layer).0
    }

    /// The clearance and the precedence level that supplied it (see `precedence`). This is the
    /// only place the clearance order is coded; `clearance` returns its value.
    pub fn clearance_source(&self, b: &Board, a: Subject, c: Subject, layer: Option<LayerId>) -> (Nm, Level) {
        let min = b.rules.min_clearance;
        let (la, lc) = (Self::local(b, a.item), Self::local(b, c.item));
        if la.is_some() || lc.is_some() {
            return (la.unwrap_or(0).max(lc.unwrap_or(0)).max(min), Level::PadOverride);
        }
        if self.has_custom_clearance {
            let ctx = Ctx { b, a, bb: Some(c), layer, cache: Some(&self.areas), maybe: None };
            let mut hit = None;
            for r in self.custom.iter() {
                let Some(v) = r.value_on(&RuleKind::Clearance, layer, b).and_then(|v| v.min) else { continue };
                if r.enabled && r.condition.as_ref().is_none_or(|e| ctx.matches(e)) {
                    hit = Some(v);
                }
            }
            if let Some(v) = hit {
                // Custom rules override the board minimum (only local overrides are clamped).
                return (v, Level::CustomRule);
            }
        }
        let mut implicit = None;
        if b.is_coupled_pair(a.net, c.net) {
            let gap = |n: NetId| b.net_params(n).filter(|k| k.diff_pair_gap > 0 && k.diff_pair_gap < k.clearance).map(|k| k.diff_pair_gap);
            implicit = gap(a.net).or(gap(c.net));
        }
        let nc = |n: NetId| b.net_clearance(n);
        // The pair table replaces the board default only: a net whose netclass sets its own
        // clearance keeps the netclass value. A differential-pair gap still takes precedence.
        let own = |n: NetId| b.net_params(n).is_some_and(|k| k.clearance_set);
        let cell = if own(a.net) || own(c.net) { None } else { self.table_cell(b, a.item, c.item) };
        let (mut v, mut level) = match implicit {
            Some(g) => (g, Level::PairGap),
            None => match cell {
                Some(g) => (g, Level::NetClass),
                None => (nc(a.net).max(nc(c.net)), Level::NetClass),
            },
        };
        // Implicit results are max'ed with "classic" local clearances (zones) and the board min.
        for it in [a.item, c.item] {
            if let ItemRef::ZoneFill { zone, .. } = it {
                v = v.max(b.zones[zone as usize].clearance);
            }
        }
        if v < min {
            v = min;
            level = Level::BoardMinimum;
        }
        (v, level)
    }

    /// Upper bound on the clearance item `a` can require against *any* other item (sound:
    /// every custom rule that could match is included). Used to filter GPU candidates.
    pub fn clearance_bound(&self, b: &Board, a: Subject) -> Nm {
        let nc = |n: NetId| b.net_clearance(n);
        let max_nc = b.rules.netclasses().iter().filter_map(|k| k.clearance).chain([b.rules.clearance]).max().unwrap_or(0);
        let mut v = nc(a.net).max(b.rules.min_clearance).max(b.rules.min_hole_clearance);
        if let Some(l) = Self::local(b, a.item) {
            v = v.max(l);
        }
        if let ItemRef::ZoneFill { zone, .. } = a.item {
            v = v.max(b.zones[zone as usize].clearance);
        }
        if let Some(t) = object_type(b, a.item) {
            v = v.max(self.pairs.max_for(t));
        }
        let ctx = Ctx { b, a, bb: None, layer: None, cache: Some(&self.areas), maybe: None };
        for r in self.custom.iter() {
            if let Some(m) = r.bound(&RuleKind::Clearance).or_else(|| r.bound(&RuleKind::HoleClearance)) {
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
            .filter_map(|r| r.bound(&RuleKind::Clearance).or_else(|| r.bound(&RuleKind::HoleClearance)))
            .take(32)
            .map(|m| (m as f64 / 1e6) as f32)
            .collect()
    }

    /// Per-item GPU filter data: implicit bound (mm), and for each clearance rule whether the
    /// item could be its A side / B side. Rules beyond 32 are folded into the base (sound).
    pub fn gpu_masks(&self, b: &Board, a: Subject) -> (f32, u32, u32) {
        let nc = |n: NetId| b.net_clearance(n);
        let mut base = nc(a.net).max(b.rules.min_clearance).max(b.rules.min_hole_clearance);
        if let Some(l) = Self::local(b, a.item) {
            base = base.max(l);
        }
        if let ItemRef::ZoneFill { zone, .. } = a.item {
            base = base.max(b.zones[zone as usize].clearance);
        }
        if let Some(t) = object_type(b, a.item) {
            base = base.max(self.pairs.max_for(t));
        }
        let ctx = Ctx { b, a, bb: None, layer: None, cache: Some(&self.areas), maybe: None };
        let (mut ma, mut mb) = (0u32, 0u32);
        let mut k = 0usize;
        for r in self.custom.iter() {
            let Some(m) = r.bound(&RuleKind::Clearance).or_else(|| r.bound(&RuleKind::HoleClearance)) else { continue };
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

    /// Required clearance between a drilled hole and copper. `a_hole` and `c_hole` say which side
    /// is the hole (a via or pad drill, `CopperItem::hole_only`). The table cell for (hole, the
    /// other side's type) replaces the board hole-clearance default; custom rules still override.
    pub fn hole_clearance(&self, b: &Board, a: Subject, a_hole: bool, c: Subject, c_hole: bool, layer: Option<LayerId>) -> Nm {
        let ty = |it: ItemRef, hole: bool| if hole { Some(ObjectType::Hole) } else { object_type(b, it) };
        let cell = match (ty(a.item, a_hole), ty(c.item, c_hole)) {
            (Some(x), Some(y)) if a_hole != c_hole => self.pairs.get(x, y),
            _ => None,
        };
        let mut v = cell.unwrap_or(b.rules.min_hole_clearance);
        let ctx = Ctx { b, a, bb: Some(c), layer, cache: Some(&self.areas), maybe: None };
        for r in self.custom.iter() {
            if let Some(m) = r.value_on(&RuleKind::HoleClearance, layer, b).and_then(|v| v.min) {
                if r.enabled && r.condition.as_ref().is_none_or(|e| ctx.matches(e)) {
                    v = m;
                }
            }
        }
        v
    }
}

/// Thermal relief of one pad in one zone: the pad's value where it sets one, else the zone's.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Thermal {
    pub gap: Nm,
    pub bridge_width: Nm,
    /// Spoke angle in degrees (KiCad defaults: 45 for round pads, 90 otherwise).
    pub bridge_angle: f64,
}

impl Resolver {
    /// Solder mask expansion of pad `pad` of footprint `fp`: the pad's `mask_margin` in place of
    /// the board's `pad_to_mask`.
    pub fn mask_expansion(b: &Board, fp: u32, pad: u32) -> Nm {
        let f = &b.footprints[fp as usize];
        ticad_model::pad::resolve_mask_paste(b, f, &f.pads[pad as usize]).mask_margin
    }

    /// Whether the solder mask is open over via `via` (its position in `Board::vias`) on the
    /// mask layer `mask`. The via's padstack value on that side decides when it is set; when it
    /// is unset the stored via rule decides (`stored` is `stored_rules(b)`); with neither the
    /// via is tented.
    pub fn via_mask_open(b: &Board, stored: &[StoredRule], via: u32, mask: LayerId) -> bool {
        let Some(v) = b.vias.nth(via as usize) else { return false };
        let set = if mask == LayerId::F_MASK { v.padstack.protection.top } else { v.padstack.protection.bottom };
        match set {
            Some(s) => s.open,
            None => via_protection(stored, b, via) == Some(ViaProtection::Open),
        }
    }

    /// Thermal relief of pad `pad` of footprint `fp` connected to `zone`.
    pub fn thermal(b: &Board, fp: u32, pad: u32, zone: &Zone) -> Thermal {
        let p = &b.footprints[fp as usize].pads[pad as usize];
        let round = matches!(p.shape, PadShape::Circle);
        Thermal {
            gap: p.thermal_gap.unwrap_or(zone.thermal_gap),
            bridge_width: p.thermal_bridge_width.unwrap_or(zone.thermal_bridge_width),
            bridge_angle: p.thermal_bridge_angle.unwrap_or(if round { 45.0 } else { 90.0 }),
        }
    }
}

impl Resolver {
    /// Board-level default for `kind`: the limits DRC enforces and the preferred value tools use.
    fn default_limits(b: &Board, kind: &RuleKind) -> MinOptMax {
        let r = &b.rules;
        let min = |m: Nm| MinOptMax { min: Some(m), ..Default::default() };
        match kind {
            RuleKind::TrackWidth => min(r.min_track_width),
            RuleKind::ViaDiameter => min(r.min_via_diameter),
            RuleKind::HoleSize => min(r.min_through_hole),
            RuleKind::AnnularWidth => min(r.min_annular_ring),
            RuleKind::HoleClearance => min(r.min_hole_clearance),
            _ => MinOptMax::default(),
        }
    }

    fn default_value(b: &Board, kind: &RuleKind, net: NetId) -> MinOptMax {
        let r = &b.rules;
        let nc = b.net_params(net);
        let set = |v: Nm, d: Nm| if v != 0 { v } else { d };
        match kind {
            RuleKind::TrackWidth => MinOptMax { min: Some(r.min_track_width), opt: Some(b.net_track_width(net).max(r.min_track_width)), max: None },
            RuleKind::ViaDiameter => MinOptMax { min: Some(r.min_via_diameter), opt: Some(nc.map_or(r.via_size, |c| set(c.via_diameter, r.via_size)).max(r.min_via_diameter)), max: None },
            RuleKind::HoleSize => MinOptMax { min: Some(r.min_through_hole), opt: Some(nc.map_or(r.via_drill, |c| set(c.via_drill, r.via_drill)).max(r.min_through_hole)), max: None },
            RuleKind::AnnularWidth => MinOptMax { min: Some(r.min_annular_ring), ..Default::default() },
            RuleKind::Clearance => {
                let c = b.net_clearance(net).max(r.min_clearance);
                MinOptMax { min: Some(c), opt: Some(c), max: None }
            }
            RuleKind::HoleClearance => MinOptMax { min: Some(r.min_hole_clearance), ..Default::default() },
            RuleKind::DiffPairWidth => MinOptMax { opt: nc.map(|c| c.diff_pair_width).filter(|v| *v > 0), ..Default::default() },
            RuleKind::DiffPairGap => MinOptMax { opt: nc.map(|c| c.diff_pair_gap).filter(|v| *v > 0), ..Default::default() },
            _ => MinOptMax::default(),
        }
    }

    /// Installs the extended nets rules resolve through (T1.075). Empty by default.
    pub fn set_extended_nets(&mut self, x: XNets) {
        self.xnets = x;
    }

    /// The extended net `net` belongs to, if any.
    pub fn extended_net(&self, net: NetId) -> Option<&ExtendedNet> {
        self.xnets.of_net(net)
    }

    /// The `MinOptMax` for `it` when its net is a member of an extended net: the value of each
    /// member net (`value` with the member as the net), combined so that every member's limits
    /// apply to the whole path (the largest minimum, the smallest maximum) and the preferred
    /// value comes from the first member that sets one. Without an extended net, `value`.
    pub fn value_extended(&self, b: &Board, kind: &RuleKind, it: Subject, layer: Option<LayerId>) -> MinOptMax {
        let Some(x) = self.xnets.of_net(it.net) else {
            return self.value(b, kind, it, layer);
        };
        let mut out = MinOptMax::default();
        for &net in &x.nets {
            let v = if net == it.net {
                self.value(b, kind, it, layer)
            } else {
                self.value(b, kind, Subject { item: it.item, net, prims: &[] }, layer)
            };
            out.min = match (out.min, v.min) {
                (Some(a), Some(c)) => Some(a.max(c)),
                (a, c) => a.or(c),
            };
            out.max = match (out.max, v.max) {
                (Some(a), Some(c)) => Some(a.min(c)),
                (a, c) => a.or(c),
            };
            out.opt = out.opt.or(v.opt);
        }
        out
    }

    /// The `MinOptMax` that applies to `item` on `layer` for `kind`: the board default overlaid
    /// by each matching enabled custom rule in priority order. Tools use `opt`, DRC `min`/`max`.
    pub fn value(&self, b: &Board, kind: &RuleKind, it: Subject, layer: Option<LayerId>) -> MinOptMax {
        let ctx = Ctx { b, a: it, bb: None, layer, cache: Some(&self.areas), maybe: None };
        self.overlay(&ctx, Self::default_value(b, kind, it.net), kind, layer)
    }

    /// The last matching enabled rule of `kind` that sets a limit (`min` or `max`), as KiCad's
    /// highest-priority matching rule supplies the whole constraint.
    fn limit_rule(&self, ctx: &Ctx, kind: &RuleKind, layer: Option<LayerId>) -> Option<(MinOptMax, Severity)> {
        let mut out = None;
        for r in self.custom.iter() {
            if !r.enabled {
                continue;
            }
            if let Some(v) = r.value_on(kind, layer, ctx.b) {
                if (v.min.is_some() || v.max.is_some()) && r.condition.as_ref().is_none_or(|e| ctx.matches(e)) {
                    out = Some((v, r.severity));
                }
            }
        }
        out
    }

    /// `base` with the limits of the last matching limit rule (its `max` replaces, `min` falls
    /// back to the base) and `opt` from the last matching rule that sets one.
    fn overlay(&self, ctx: &Ctx, base: MinOptMax, kind: &RuleKind, layer: Option<LayerId>) -> MinOptMax {
        let mut out = base.clone();
        if let Some((v, _)) = self.limit_rule(ctx, kind, layer) {
            out.min = v.min.or(base.min);
            out.max = v.max;
        }
        for r in self.custom.iter() {
            if !r.enabled {
                continue;
            }
            if let Some(o) = r.value_on(kind, layer, ctx.b).and_then(|v| v.opt) {
                if r.condition.as_ref().is_none_or(|e| ctx.matches(e)) {
                    out.opt = Some(o);
                }
            }
        }
        out
    }

    /// The `MinOptMax` of a pair constraint (`diff_pair_width`, `diff_pair_gap`) on `layer` for
    /// the differential pair the subjects `a` and `c` are the two nets of. The values resolve for
    /// the pair as one object, so the order of the arguments does not matter: rules see side A as
    /// the pair's positive net and side B as its negative net, and the default is the positive
    /// net's class value. `None` when `a` and `c` are not the two nets of one pair.
    pub fn pair_value(&self, b: &Board, kind: &RuleKind, a: Subject, c: Subject, layer: Option<LayerId>) -> Option<MinOptMax> {
        let (pos, neg) = ordered_pair(b, a, c)?;
        let ctx = Ctx { b, a: pos, bb: Some(neg), layer, cache: Some(&self.areas), maybe: None };
        Some(self.overlay(&ctx, Self::default_value(b, kind, pos.net), kind, layer))
    }

    /// The (min, max) limits DRC enforces for `kind` on `it`; the same resolution as `value`.
    pub fn item_limits(&self, b: &Board, kind: &RuleKind, it: Subject, layer: Option<LayerId>) -> (Option<Nm>, Option<Nm>) {
        let ctx = Ctx { b, a: it, bb: None, layer, cache: Some(&self.areas), maybe: None };
        let v = self.overlay(&ctx, Self::default_limits(b, kind), kind, layer);
        (v.min, v.max)
    }

    /// Severity of the rule supplying the limits of `kind` (`Error` when none matches).
    pub fn severity(&self, b: &Board, kind: &RuleKind, it: Subject, layer: Option<LayerId>) -> Severity {
        let ctx = Ctx { b, a: it, bb: None, layer, cache: Some(&self.areas), maybe: None };
        self.limit_rule(&ctx, kind, layer).map_or(Severity::Error, |(_, s)| s)
    }
}

/// The two subjects of a differential pair in a fixed order (positive, negative), or `None` when
/// `a` and `c` are not the two nets of one pair.
fn ordered_pair<'a>(b: &Board, a: Subject<'a>, c: Subject<'a>) -> Option<(Subject<'a>, Subject<'a>)> {
    let (na, nc) = (b.net_name(a.net), b.net_name(c.net));
    let pair = crate::diffpair::pair_of(b, na)?;
    if pair.other(na)? != nc {
        return None;
    }
    if pair.positive == na {
        Some((a, c))
    } else {
        Some((c, a))
    }
}
