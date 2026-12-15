//! Rule resolution: clearance, hole clearance, item limits and the GPU encoding.

use crate::precedence::Level;
use crate::trace::{record_considered, skip_below, step, LayerTrace, Rec, Recording, Reject, Resolved, Trace, Verdict};
use crate::stored::{via_protection, StoredRule, ViaProtection};
use crate::{areas::{AreaIndex, Membership}, model::{LayerSel, MinOptMax, Rule, RuleKind, RuleSet, Severity}, pairs::{object_type, ObjectType, PairTable}, scope::{area_names, AreaCache, Ctx, Subject}, xnet::{ExtendedNet, XNets}};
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
    has_parallel: bool,
    has_routing_layers: bool,
    has_via_in_pad: bool,
    has_via_in_pad_fill: bool,
    pub(crate) areas: AreaCache,
    pairs: PairTable,
    xnets: XNets,
}

/// Whether a via-in-pad rule allows or forbids placing a via inside an SMD pad.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ViaInPadPolicy {
    Allow,
    Forbid,
}

/// Fabrication fill/cap treatment applied to a via placed inside an SMD pad.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ViaInPadFill {
    /// IPC-4761 Type V: filled on both sides, not capped (`(filling yes) (capping no)`).
    #[default]
    Filled,
    /// IPC-4761 Type VII: filled and capped on both sides (`(filling yes) (capping yes)`).
    Capped,
}

impl ViaInPadFill {
    /// KiCad-native [`padstack::Protection`] corresponding to this fill/cap treatment.
    pub fn protection(self) -> padstack::Protection {
        match self {
            Self::Filled => padstack::IpcType::V.protection(),
            Self::Capped => padstack::IpcType::VII.protection(),
        }
    }

    /// Lowercase label for reports and diagnostics.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Filled => "filled",
            Self::Capped => "capped",
        }
    }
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
        let has_parallel = custom.iter().any(|r| r.kind == RuleKind::ParallelLength);
        let has_routing_layers = custom.iter().any(|r| r.enabled && (is_routing_layers_rule(r) || is_disallow_track_rule(r)));
        let has_via_in_pad = custom.iter().any(|r| r.enabled && is_vip_rule(r));
        let has_via_in_pad_fill = custom.iter().any(|r| r.enabled && parse_vip_fill_rule(r).is_some());
        Resolver {
            custom,
            has_custom_clearance,
            has_parallel,
            has_routing_layers,
            has_via_in_pad,
            has_via_in_pad_fill,
            areas: Default::default(),
            pairs: PairTable::from_board(b),
            xnets: XNets::default(),
        }
    }

    /// A resolver for `b` respecting per-rule `online` / `batch` enables in `b.drc_config` (REQ_RUL_013).
    pub fn new_for_mode(b: &Board, online: bool) -> Resolver {
        let mut res = Self::new(b);
        if b.drc_config.is_empty() {
            return res;
        }
        let Ok(v) = serde_json::from_str::<serde_json::Value>(&b.drc_config) else {
            return res;
        };
        let Some(enables) = v.get("enables").and_then(serde_json::Value::as_object) else {
            return res;
        };
        let key = if online { "online" } else { "batch" };
        let disabled: std::collections::HashSet<&str> = enables
            .iter()
            .filter(|(_, state)| state.get(key).and_then(serde_json::Value::as_bool) == Some(false))
            .map(|(name, _)| name.as_str())
            .collect();
        if !disabled.is_empty() && res.custom.iter().any(|r| disabled.contains(r.name.as_str())) {
            let mut filtered = (*res.custom).clone();
            for r in &mut filtered.0 {
                if disabled.contains(r.name.as_str()) {
                    r.enabled = false;
                }
            }
            res.has_custom_clearance = filtered.iter().any(|r| r.enabled && r.kind == RuleKind::Clearance);
            res.has_parallel = filtered.iter().any(|r| r.enabled && r.kind == RuleKind::ParallelLength);
            res.has_routing_layers = filtered.iter().any(|r| r.enabled && (is_routing_layers_rule(r) || is_disallow_track_rule(r)));
            res.has_via_in_pad = filtered.iter().any(|r| r.enabled && is_vip_rule(r));
            res.has_via_in_pad_fill = filtered.iter().any(|r| r.enabled && parse_vip_fill_rule(r).is_some());
            res.custom = std::sync::Arc::new(filtered);
        }
        res
    }

    /// Whether the board has any `parallel_length` custom rules.
    pub fn has_parallel_rules(&self) -> bool {
        self.has_parallel
    }

    /// Whether the board has any enabled `routing_layers`, `permitted_layers`, or `disallow track` rules.
    pub fn has_routing_layer_rules(&self) -> bool {
        self.has_routing_layers
    }

    /// Whether the board has any enabled `via_in_pad`, `vias_under_smd`, or `disallow via_in_pad` rules.
    pub fn has_via_in_pad_rules(&self) -> bool {
        self.has_via_in_pad
    }

    /// Whether the board has any enabled custom rule of `kind` (not ignored).
    pub fn has_enabled_rule(&self, kind: &RuleKind) -> bool {
        self.custom.iter().any(|r| r.enabled && r.kind == *kind && r.severity != Severity::Ignore)
    }

    /// Whether the board has any enabled custom rule of `kind` that applies to `layer`.
    pub fn has_enabled_rule_on_layer(&self, b: &Board, kind: &RuleKind, layer: LayerId) -> bool {
        self.custom.iter().any(|r| {
            r.enabled
                && r.kind == *kind
                && r.severity != Severity::Ignore
                && r.values.for_layer(Some(layer), b).is_some()
        })
    }

    /// Checks whether `subj` is permitted on `layer` by `routing_layers`, `permitted_layers`, or
    /// `disallow track` rules. Returns `Some((rule_label, severity))` when the layer is forbidden.
    pub fn permitted_layer_verdict(&self, b: &Board, subj: Subject<'_>, layer: LayerId) -> Option<(&str, Severity)> {
        if !self.has_routing_layers {
            return None;
        }
        let rctx = Ctx {
            b,
            a: subj,
            bb: None,
            layer: Some(layer),
            cache: Some(&self.areas),
            maybe: None,
        };

        let mut permitted_verdict: Option<(&str, Severity, bool)> = None;
        let mut disallow_verdict: Option<(&str, Severity)> = None;

        for r in self.custom.iter() {
            if !r.enabled || !(is_routing_layers_rule(r) || is_disallow_track_rule(r)) {
                continue;
            }
            if let Some(cond) = &r.condition
                && !rctx.matches(cond)
            {
                continue;
            }
            if is_routing_layers_rule(r) {
                if r.severity == Severity::Ignore {
                    permitted_verdict = Some((r.name.as_str(), Severity::Ignore, true));
                } else {
                    let ok = rule_permits_layer(b, r, layer);
                    permitted_verdict = Some((r.name.as_str(), r.severity, ok));
                }
            } else if is_disallow_track_rule(r) && r.value_on(&r.kind, Some(layer), b).is_some() {
                if r.severity == Severity::Ignore {
                    disallow_verdict = None;
                } else {
                    disallow_verdict = Some((r.name.as_str(), r.severity));
                }
            }
        }

        if let Some((name, sev, ok)) = permitted_verdict
            && !ok
            && sev != Severity::Ignore
        {
            let label = if name.is_empty() {
                "track on unpermitted routing layer"
            } else {
                name
            };
            return Some((label, sev));
        }

        if let Some((name, sev)) = disallow_verdict {
            let label = if name.is_empty() {
                "track disallowed on layer"
            } else {
                name
            };
            return Some((label, sev));
        }

        None
    }

    /// Evaluates `via_in_pad`, `vias_under_smd`, and `disallow via_in_pad` rules for `via_subj`
    /// inside `pad_subj` on `layer`. Returns `None` when no matching rule applies.
    pub fn via_in_pad_policy(
        &self,
        b: &Board,
        via_subj: Subject<'_>,
        pad_subj: Subject<'_>,
        layer: LayerId,
    ) -> Option<(ViaInPadPolicy, &str, Severity)> {
        if !self.has_via_in_pad {
            return None;
        }
        let via_ctx = Ctx {
            b,
            a: via_subj,
            bb: Some(pad_subj),
            layer: Some(layer),
            cache: Some(&self.areas),
            maybe: None,
        };
        let pad_ctx = Ctx {
            b,
            a: pad_subj,
            bb: Some(via_subj),
            layer: Some(layer),
            cache: Some(&self.areas),
            maybe: None,
        };

        let mut verdict: Option<(&str, Severity, ViaInPadPolicy)> = None;
        for r in self.custom.iter() {
            if !r.enabled || !layer_sel_covers(r, layer, b) {
                continue;
            }
            let Some(policy) = parse_vip_policy(r) else {
                continue;
            };
            if let Some(cond) = &r.condition
                && !(via_ctx.matches(cond) || pad_ctx.matches(cond))
            {
                continue;
            }
            verdict = Some((r.name.as_str(), r.severity, policy));
        }

        verdict.map(|(name, sev, policy)| {
            let effective = if sev == Severity::Ignore {
                ViaInPadPolicy::Allow
            } else {
                policy
            };
            let label = if name.is_empty() {
                match effective {
                    ViaInPadPolicy::Forbid => "via in SMD pad forbidden",
                    ViaInPadPolicy::Allow => "via in SMD pad allowed",
                }
            } else {
                name
            };
            (effective, label, sev)
        })
    }

    /// Evaluates `via_in_pad` / `vias_under_smd` fill/cap choice (`filled` or `capped`) for
    /// `via_subj` inside `pad_subj` on `layer`. Returns `None` when no matching rule specifies one.
    pub fn via_in_pad_fill(
        &self,
        b: &Board,
        via_subj: Subject<'_>,
        pad_subj: Subject<'_>,
        layer: LayerId,
    ) -> Option<ViaInPadFill> {
        if !self.has_via_in_pad_fill {
            return None;
        }
        let via_ctx = Ctx {
            b,
            a: via_subj,
            bb: Some(pad_subj),
            layer: Some(layer),
            cache: Some(&self.areas),
            maybe: None,
        };
        let pad_ctx = Ctx {
            b,
            a: pad_subj,
            bb: Some(via_subj),
            layer: Some(layer),
            cache: Some(&self.areas),
            maybe: None,
        };

        let mut resolved: Option<ViaInPadFill> = None;
        for r in self.custom.iter() {
            if !r.enabled || r.severity == Severity::Ignore || !layer_sel_covers(r, layer, b) {
                continue;
            }
            let Some(fill) = parse_vip_fill_rule(r) else {
                continue;
            };
            if let Some(cond) = &r.condition
                && !(via_ctx.matches(cond) || pad_ctx.matches(cond))
            {
                continue;
            }
            resolved = Some(fill);
        }
        resolved
    }

    /// Highest-priority matching `(threshold_length, parallel_clearance, rule_name)` for `(a, c)` on `layer`.
    pub fn parallel_clearance_rule(&self, b: &Board, a: Subject, c: Subject, layer: Option<LayerId>) -> Option<(Nm, Nm, &str)> {
        if !self.has_parallel {
            return None;
        }
        let ctx_ab = Ctx { b, a, bb: Some(c), layer, cache: Some(&self.areas), maybe: None };
        let ctx_ba = Ctx { b, a: c, bb: Some(a), layer, cache: Some(&self.areas), maybe: None };
        let mut out = None;
        for r_len in self.custom.iter() {
            if r_len.kind != RuleKind::ParallelLength || !r_len.enabled {
                continue;
            }
            let Some(v_len) = r_len.value_on(&RuleKind::ParallelLength, layer, b) else {
                continue;
            };
            let Some(threshold) = v_len.max.or(v_len.opt).or(v_len.min) else {
                continue;
            };
            if !r_len.condition.as_ref().is_none_or(|e| ctx_ab.matches(e) || ctx_ba.matches(e)) {
                continue;
            }
            let spacing = self
                .custom
                .iter()
                .rev()
                .filter(|r| {
                    r.kind == RuleKind::ParallelClearance
                        && r.enabled
                        && r.name == r_len.name
                        && (r.priority == r_len.priority || r.condition == r_len.condition)
                })
                .find_map(|r| {
                    r.value_on(&RuleKind::ParallelClearance, layer, b)
                        .and_then(|v| v.min.or(v.opt).or(v.max))
                });
            if let Some(sp) = spacing {
                out = Some((threshold, sp, r_len.name.as_str()));
            }
        }
        out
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
        let max_custom = self
            .custom
            .iter()
            .filter_map(|r| r.bound(&RuleKind::Clearance).or_else(|| r.bound(&RuleKind::ParallelClearance)))
            .max()
            .unwrap_or(0);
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
        let (v, lvl, _) = self.clearance_inner(b, a, c, layer, None);
        (v, lvl)
    }

    /// Like [`Resolver::clearance_source`], also returning the winning custom rule's name and
    /// severity when [`Level::CustomRule`] supplied the clearance.
    pub fn clearance_rule(&self, b: &Board, a: Subject, c: Subject, layer: Option<LayerId>) -> (Nm, Level, Option<(&str, Severity)>) {
        let (v, lvl, rule) = self.clearance_inner(b, a, c, layer, None);
        (v, lvl, rule.map(|i| (self.custom[i].name.as_str(), self.custom[i].severity)))
    }

    /// `clearance_source` with the steps and the rules considered noted into `rec` (see `trace`).
    /// The value and the level are the same with or without recording.
    fn clearance_inner(&self, b: &Board, a: Subject, c: Subject, layer: Option<LayerId>, mut rec: Rec) -> (Nm, Level, Option<usize>) {
        let min = b.rules.min_clearance;
        if let Some((v, src)) = pad_override(b, &[a.item, c.item]) {
            if let Some(r) = rec.as_deref_mut() {
                r.source = src;
            }
            step(&mut rec, Level::PadOverride, Some(v), true);
            skip_below(&mut rec, Level::PadOverride);
            return (v, Level::PadOverride, None);
        }
        step(&mut rec, Level::PadOverride, None, false);
        let mut hit = None;
        if self.has_custom_clearance {
            let ctx = Ctx { b, a, bb: Some(c), layer, cache: Some(&self.areas), maybe: None };
            let tracing = rec.is_some();
            let mut log = Vec::new();
            for (i, r) in self.custom.iter().enumerate() {
                if r.kind != RuleKind::Clearance {
                    continue;
                }
                let Some(mo) = r.value_on(&RuleKind::Clearance, layer, b) else {
                    if tracing {
                        log.push((i, Some(Reject::Layer)));
                    }
                    continue;
                };
                let Some(v) = mo.min else {
                    if tracing {
                        log.push((i, Some(Reject::NoValue)));
                    }
                    continue;
                };
                if !r.enabled {
                    if tracing {
                        log.push((i, Some(Reject::Disabled)));
                    }
                } else if !r.condition.as_ref().is_none_or(|e| ctx.matches(e)) {
                    if tracing {
                        log.push((i, Some(Reject::Scope)));
                    }
                } else {
                    hit = Some((i, v));
                    if tracing {
                        log.push((i, None));
                    }
                }
            }
            record_considered(&mut rec, &self.custom, log, [hit.map(|h| h.0), None]);
        }
        // Custom rules override the board minimum (only local overrides are clamped).
        if let Some((i, v)) = hit {
            if let Some(r) = rec.as_deref_mut() {
                r.source = self.custom[i].name.clone();
            }
            step(&mut rec, Level::CustomRule, Some(v), true);
            skip_below(&mut rec, Level::CustomRule);
            return (v, Level::CustomRule, Some(i));
        }
        step(&mut rec, Level::CustomRule, None, false);
        // The diff-pair gap of the first net of the pair that sets one (a, then c).
        let mut implicit = None;
        if b.is_coupled_pair(a.net, c.net) {
            let gap = |n: NetId| b.net_params(n).filter(|k| k.diff_pair_gap > 0 && k.diff_pair_gap < k.clearance).map(|k| k.diff_pair_gap);
            implicit = gap(a.net).map(|g| (g, a.net)).or_else(|| gap(c.net).map(|g| (g, c.net)));
        }
        let nc = |n: NetId| b.net_clearance(n);
        // The pair table replaces the board default only: a net whose netclass sets its own
        // clearance keeps the netclass value. A differential-pair gap still takes precedence.
        let own = |n: NetId| b.net_params(n).is_some_and(|k| k.clearance_set);
        let cell = if own(a.net) || own(c.net) { None } else { self.table_cell(b, a.item, c.item) };
        // The base value, the level that gave it and the source naming the net whose class gave it.
        let (base, level, base_src) = match implicit {
            Some((g, n)) => (g, Level::PairGap, format!("{} diff pair gap", class_source(b, n))),
            None => {
                let v = cell.unwrap_or_else(|| nc(a.net).max(nc(c.net)));
                let src = match cell {
                    Some(_) => "object pair table".to_owned(),
                    None => class_source(b, if nc(c.net) > nc(a.net) { c.net } else { a.net }),
                };
                (v, Level::NetClass, src)
            }
        };
        // The zone's own clearance (a zone fill item) is max'ed with the base value; when it is
        // larger, the zone is the level and the source that decided the value.
        let mut v = base;
        let mut zone = None;
        for it in [a.item, c.item] {
            if let ItemRef::ZoneFill { zone: z, .. } = it {
                let zc = b.zones[z as usize].clearance;
                if zc > v {
                    v = zc;
                    zone = Some(z as usize);
                }
            }
        }
        let lifted = zone.is_some();
        if level == Level::PairGap {
            step(&mut rec, Level::PairGap, Some(base), !lifted);
            step(&mut rec, Level::NetClass, None, false);
        } else {
            step(&mut rec, Level::PairGap, None, false);
            step(&mut rec, Level::NetClass, Some(base), !lifted);
        }
        match zone {
            Some(_) => step(&mut rec, Level::ZoneClearance, Some(v), v >= min),
            None => step(&mut rec, Level::ZoneClearance, None, false),
        }
        if v < min {
            if let Some(r) = rec.as_deref_mut() {
                r.source = "board minimum clearance".to_owned();
            }
            step(&mut rec, Level::BoardMinimum, Some(min), true);
            return (min, Level::BoardMinimum, None);
        }
        step(&mut rec, Level::BoardMinimum, None, false);
        match zone {
            Some(z) => {
                if let Some(r) = rec.as_deref_mut() {
                    r.source = format!("zone {} clearance", b.zones[z].name);
                }
                (v, Level::ZoneClearance, None)
            }
            None => {
                if let Some(r) = rec {
                    r.source = base_src;
                }
                (v, level, None)
            }
        }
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
            if let Some(m) = r.bound(&RuleKind::Clearance).or_else(|| r.bound(&RuleKind::HoleClearance))
                && r.condition.as_ref().is_none_or(|e| ctx.could_match(e)) {
                    v = v.max(m);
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
        self.hole_clearance_rule(b, a, a_hole, c, c_hole, layer).0
    }

    /// Like [`Resolver::hole_clearance`], also returning the winning custom rule's name and
    /// severity when a custom `hole_clearance` rule supplied the value.
    pub fn hole_clearance_rule(&self, b: &Board, a: Subject, a_hole: bool, c: Subject, c_hole: bool, layer: Option<LayerId>) -> (Nm, Option<(&str, Severity)>) {
        let ty = |it: ItemRef, hole: bool| if hole { Some(ObjectType::Hole) } else { object_type(b, it) };
        let cell = match (ty(a.item, a_hole), ty(c.item, c_hole)) {
            (Some(x), Some(y)) if a_hole != c_hole => self.pairs.get(x, y),
            _ => None,
        };
        let mut v = cell.unwrap_or(b.rules.min_hole_clearance);
        let mut hit = None;
        let ctx = Ctx { b, a, bb: Some(c), layer, cache: Some(&self.areas), maybe: None };
        for (i, r) in self.custom.iter().enumerate() {
            if let Some(m) = r.value_on(&RuleKind::HoleClearance, layer, b).and_then(|v| v.min)
                && r.enabled && r.condition.as_ref().is_none_or(|e| ctx.matches(e)) {
                    v = m;
                    hit = Some(i);
                }
        }
        (v, hit.map(|i| (self.custom[i].name.as_str(), self.custom[i].severity)))
    }
}

/// Thermal relief and connection style of one pad in one zone, resolved in rule-model
/// precedence order: pad > footprint > custom design rules > zone defaults.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Thermal {
    pub connection: ZoneConnection,
    pub gap: Nm,
    pub bridge_width: Nm,
    /// Spoke angle in degrees (KiCad defaults: 45 for round pads, 90 otherwise).
    pub bridge_angle: f64,
    pub spoke_count: u32,
}

fn parse_zone_connection(s: &str) -> Option<ZoneConnection> {
    match s {
        "solid" | "full" => Some(ZoneConnection::Full),
        "thermal" => Some(ZoneConnection::Thermal),
        "none" => Some(ZoneConnection::None),
        "thru_hole_only" | "tht_thermal" => Some(ZoneConnection::ThtThermal),
        _ => None,
    }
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
    /// board's tenting default for that side (`Rules::tent_vias_front` / `tent_vias_back`)
    /// decides.
    pub fn via_mask_open(b: &Board, stored: &[StoredRule], via: u32, mask: LayerId) -> bool {
        let Some(v) = b.vias.nth(via as usize) else { return false };
        let set = if mask == LayerId::F_MASK { v.padstack.protection.top } else { v.padstack.protection.bottom };
        match set {
            Some(s) => s.open,
            None => match via_protection(stored, b, via) {
                Some(p) => p == ViaProtection::Open,
                None => !if mask == LayerId::F_MASK { b.rules.tent_vias_front } else { b.rules.tent_vias_back },
            },
        }
    }

    /// Thermal relief of pad `pad` of footprint `fp` connected to `zone` (without custom rule
    /// context; prefer [`Resolver::resolve_thermal`] when a `Resolver` and layer are available).
    ///
    /// Note: when `b.custom_rules` is non-empty, this constructs a fresh [`Resolver`] on every
    /// call. Per-pad callers (such as zone fill or DRC) should construct one `Resolver` and call
    /// [`Resolver::resolve_thermal`] or [`Resolver::resolve_thermal_subject`] instead.
    pub fn thermal(b: &Board, fp: u32, pad: u32, zone: &Zone) -> Thermal {
        if b.custom_rules.is_empty() {
            let f = &b.footprints[fp as usize];
            let p = &f.pads[pad as usize];
            let round = matches!(p.shape, PadShape::Circle);
            let raw_conn = p.effective(f).zone_connect.unwrap_or(zone.pad_connection);
            let connection = match raw_conn {
                ZoneConnection::ThtThermal => {
                    if p.kind == PadKind::ThruHole { ZoneConnection::Thermal } else { ZoneConnection::Full }
                }
                c => c,
            };
            Thermal {
                connection,
                gap: p.thermal_gap.unwrap_or(zone.thermal_gap),
                bridge_width: p.thermal_bridge_width.unwrap_or(zone.thermal_bridge_width),
                bridge_angle: p.thermal_bridge_angle.unwrap_or(if round { 45.0 } else { 90.0 }),
                spoke_count: 4,
            }
        } else {
            let res = Resolver::new(b);
            let p = &b.footprints[fp as usize].pads[pad as usize];
            let sub = Subject { item: ItemRef::Pad { fp, pad }, net: p.net, prims: &[] };
            res.resolve_thermal_with(b, sub, zone, None, None)
        }
    }

    /// Resolve pad connection style and thermal relief parameters for `pad` of footprint `fp`
    /// against `zone_idx` on `layer`, consulting pad, footprint, custom rules, and zone defaults.
    pub fn resolve_thermal(&self, b: &Board, fp: u32, pad: u32, zone_idx: usize, layer: LayerId) -> Thermal {
        let p = &b.footprints[fp as usize].pads[pad as usize];
        let sub = Subject { item: ItemRef::Pad { fp, pad }, net: p.net, prims: &[] };
        self.resolve_thermal_with(b, sub, &b.zones[zone_idx], Some(zone_idx), Some(layer))
    }

    /// Like [`Resolver::resolve_thermal`], taking an existing pad [`Subject`] (with primitives).
    pub fn resolve_thermal_subject(&self, b: &Board, pad_sub: Subject<'_>, zone_idx: usize, layer: LayerId) -> Thermal {
        self.resolve_thermal_with(b, pad_sub, &b.zones[zone_idx], Some(zone_idx), Some(layer))
    }

    fn resolve_thermal_with(
        &self,
        b: &Board,
        pad_sub: Subject<'_>,
        zone: &Zone,
        zone_idx: Option<usize>,
        layer: Option<LayerId>,
    ) -> Thermal {
        let ItemRef::Pad { fp, pad } = pad_sub.item else {
            panic!("resolve_thermal_with expects ItemRef::Pad");
        };
        let f = &b.footprints[fp as usize];
        let p = &f.pads[pad as usize];
        let round = matches!(p.shape, PadShape::Circle);

        let mut rule_conn: Option<ZoneConnection> = None;
        let mut rule_gap: Option<Nm> = None;
        let mut rule_width: Option<Nm> = None;
        let mut rule_count: Option<u32> = None;
        let mut rule_angle: Option<f64> = None;

        if !self.custom.is_empty() {
            let z_sub = zone_idx.map(|zi| Subject {
                item: ItemRef::ZoneFill { zone: zi as u32, fill: 0 },
                net: zone.net,
                prims: &[],
            });
            let ctx = Ctx { b, a: pad_sub, bb: z_sub, layer, cache: Some(&self.areas), maybe: None };
            for r in self.custom.iter() {
                if !r.enabled || !r.condition.as_ref().is_none_or(|e| ctx.matches(e)) {
                    continue;
                }
                match r.kind {
                    RuleKind::ZoneConnection => {
                        if r.value_on(&RuleKind::ZoneConnection, layer, b).is_some()
                            && let Some(c) = r.choices.last().and_then(|s| parse_zone_connection(s))
                        {
                            rule_conn = Some(c);
                        }
                    }
                    RuleKind::ThermalReliefGap => {
                        if let Some(v) = r.value_on(&RuleKind::ThermalReliefGap, layer, b).and_then(|v| v.opt.or(v.min).or(v.max)) {
                            rule_gap = Some(v);
                        }
                    }
                    RuleKind::ThermalSpokeWidth => {
                        if let Some(v) = r.value_on(&RuleKind::ThermalSpokeWidth, layer, b).and_then(|v| v.opt.or(v.min).or(v.max)) {
                            rule_width = Some(v);
                        }
                    }
                    RuleKind::ThermalSpokeCount => {
                        if let Some(v) = r.value_on(&RuleKind::ThermalSpokeCount, layer, b).and_then(|v| v.opt.or(v.min).or(v.max)) {
                            rule_count = Some(v.max(0) as u32);
                        }
                    }
                    RuleKind::ThermalSpokeAngle => {
                        if let Some(v) = r.value_on(&RuleKind::ThermalSpokeAngle, layer, b).and_then(|v| v.opt.or(v.min).or(v.max)) {
                            rule_angle = Some(v as f64 / 1000.0);
                        }
                    }
                    _ => {}
                }
            }
        }

        let raw_conn = p.effective(f).zone_connect.or(rule_conn).unwrap_or(zone.pad_connection);
        let connection = match raw_conn {
            ZoneConnection::ThtThermal => {
                if p.kind == PadKind::ThruHole {
                    ZoneConnection::Thermal
                } else {
                    ZoneConnection::Full
                }
            }
            c => c,
        };

        Thermal {
            connection,
            gap: p.thermal_gap.or(rule_gap).unwrap_or(zone.thermal_gap),
            bridge_width: p.thermal_bridge_width.or(rule_width).unwrap_or(zone.thermal_bridge_width),
            bridge_angle: p.thermal_bridge_angle.or(rule_angle).unwrap_or(if round { 45.0 } else { 90.0 }),
            spoke_count: rule_count.unwrap_or(4),
        }
    }
}

/// Resolved via style (diameter and drill) for a net and position: preferred values for routing
/// and the allowed `min..max` limits for DRC.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ViaStyle {
    pub size: Nm,
    pub drill: Nm,
    pub size_limits: (Option<Nm>, Option<Nm>),
    pub drill_limits: (Option<Nm>, Option<Nm>),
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
            RuleKind::Other(k) if k == "connection_width" => min(r.min_connection),
            RuleKind::Other(k) if k == "copper_sliver" => min(r.min_sliver),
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

    /// Resolves the via style (`ViaDiameter` and `HoleSize` via `value_extended`) for `subject`:
    /// preferred `size` and `drill` (clamped and respecting `min_annular_ring`) for routing, plus
    /// the allowed `min..max` limits for DRC.
    pub fn via_style(&self, b: &Board, subject: Subject) -> ViaStyle {
        let r = &b.rules;
        let dv = self.value_extended(b, &RuleKind::HoleSize, subject, None);
        let sv = self.value_extended(b, &RuleKind::ViaDiameter, subject, None);
        let drill = dv.preferred().unwrap_or(r.min_through_hole);
        let size = sv.preferred().unwrap_or(r.min_via_diameter).max(drill + 2 * r.min_annular_ring);
        ViaStyle {
            size,
            drill,
            size_limits: (sv.min, sv.max),
            drill_limits: (dv.min, dv.max),
        }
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
        self.overlay(&ctx, Self::default_value(b, kind, it.net), kind, layer, None).0
    }

    /// The custom rule that supplies the limits (`min`, `max`) of `kind` on `layer` for the object
    /// `it`, with the values it sets: the last enabled rule whose scope matches, as in `value`.
    /// `None` when no custom rule sets a limit for the object.
    pub fn limit_rule(&self, b: &Board, kind: &RuleKind, it: Subject, layer: Option<LayerId>) -> Option<(&Rule, MinOptMax)> {
        let ctx = Ctx { b, a: it, bb: None, layer, cache: Some(&self.areas), maybe: None };
        let (i, v) = self.winners(&ctx, kind, layer, None).limit?;
        Some((&self.custom[i], v))
    }

    /// The custom rules that supply the limits and the preferred value of `kind` on `layer` for
    /// the subject in `ctx`: the last matching enabled rule that sets a limit (`min` or `max`,
    /// as KiCad's highest-priority matching rule supplies the whole constraint) and the last
    /// matching rule that sets `opt`. Notes every rule of the kind into `rec` when recording.
    fn winners(&self, ctx: &Ctx, kind: &RuleKind, layer: Option<LayerId>, mut rec: Rec) -> Winners {
        let mut w = Winners::default();
        let tracing = rec.is_some();
        let mut log = Vec::new();
        for (i, r) in self.custom.iter().enumerate() {
            if &r.kind != kind {
                continue;
            }
            let Some(v) = r.value_on(kind, layer, ctx.b) else {
                if tracing {
                    log.push((i, Some(Reject::Layer)));
                }
                continue;
            };
            let sets_limit = v.min.is_some() || v.max.is_some();
            if !sets_limit && v.opt.is_none() {
                if tracing {
                    log.push((i, Some(Reject::NoValue)));
                }
                continue;
            }
            if !r.enabled {
                if tracing {
                    log.push((i, Some(Reject::Disabled)));
                }
                continue;
            }
            if !r.condition.as_ref().is_none_or(|e| ctx.matches(e)) {
                if tracing {
                    log.push((i, Some(Reject::Scope)));
                }
                continue;
            }
            if let Some(o) = v.opt {
                w.opt = Some((i, o));
            }
            if sets_limit {
                w.limit = Some((i, v));
            }
            if tracing {
                log.push((i, None));
            }
        }
        let applied = [w.limit.as_ref().map(|x| x.0), w.opt.map(|x| x.0)];
        record_considered(&mut rec, &self.custom, log, applied);
        w
    }

    /// `base` with the limits of the last matching limit rule (its `max` replaces, `min` falls
    /// back to the base) and `opt` from the last matching rule that sets one. Also returns the
    /// rules that supplied them.
    fn overlay(&self, ctx: &Ctx, base: MinOptMax, kind: &RuleKind, layer: Option<LayerId>, rec: Rec) -> (MinOptMax, Winners) {
        let w = self.winners(ctx, kind, layer, rec);
        let mut out = base;
        if let Some((_, v)) = &w.limit {
            out.min = v.min.or(out.min);
            out.max = v.max;
        }
        if let Some((_, o)) = w.opt {
            out.opt = Some(o);
        }
        (out, w)
    }

    /// The `MinOptMax` of a pair constraint (`diff_pair_width`, `diff_pair_gap`) on `layer` for
    /// the differential pair the subjects `a` and `c` are the two nets of. The values resolve for
    /// the pair as one object, so the order of the arguments does not matter: rules see side A as
    /// the pair's positive net and side B as its negative net, and the default is the positive
    /// net's class value. `None` when `a` and `c` are not the two nets of one pair.
    pub fn pair_value(&self, b: &Board, kind: &RuleKind, a: Subject, c: Subject, layer: Option<LayerId>) -> Option<MinOptMax> {
        let (pos, neg) = ordered_pair(b, a, c)?;
        let ctx = Ctx { b, a: pos, bb: Some(neg), layer, cache: Some(&self.areas), maybe: None };
        Some(self.overlay(&ctx, Self::default_value(b, kind, pos.net), kind, layer, None).0)
    }

    /// The (min, max) limits DRC enforces for `kind` on `it`; the same resolution as `value`.
    pub fn item_limits(&self, b: &Board, kind: &RuleKind, it: Subject, layer: Option<LayerId>) -> (Option<Nm>, Option<Nm>) {
        let (min, max, _, _) = self.item_limits_rule(b, kind, it, layer);
        (min, max)
    }

    /// Like [`Resolver::item_limits`], also returning the winning custom rule's name (if any) and
    /// severity.
    pub fn item_limits_rule(&self, b: &Board, kind: &RuleKind, it: Subject, layer: Option<LayerId>) -> (Option<Nm>, Option<Nm>, Option<&str>, Severity) {
        let ctx = Ctx { b, a: it, bb: None, layer, cache: Some(&self.areas), maybe: None };
        let (v, w) = self.overlay(&ctx, Self::default_limits(b, kind), kind, layer, None);
        let (name, sev) = w.limit.map_or((None, Severity::Error), |(i, _)| (Some(self.custom[i].name.as_str()), self.custom[i].severity));
        (v.min, v.max, name, sev)
    }

    /// The `(allowed ...)` choices of the last matching enabled rule of `kind` on `layer` for
    /// `it`, together with the winning rule's name and severity.
    pub fn item_choices_rule(&self, b: &Board, kind: &RuleKind, it: Subject, layer: Option<LayerId>) -> Option<(&[String], &str, Severity)> {
        let ctx = Ctx { b, a: it, bb: None, layer, cache: Some(&self.areas), maybe: None };
        let mut winner = None;
        for r in self.custom.iter() {
            if &r.kind != kind || r.choices.is_empty() {
                continue;
            }
            if r.value_on(kind, layer, b).is_none() || !r.enabled {
                continue;
            }
            if !r.condition.as_ref().is_none_or(|e| ctx.matches(e)) {
                continue;
            }
            winner = Some((r.choices.as_slice(), r.name.as_str(), r.severity));
        }
        winner
    }

    /// Severity of the rule supplying the limits of `kind` (`Error` when none matches).
    pub fn severity(&self, b: &Board, kind: &RuleKind, it: Subject, layer: Option<LayerId>) -> Severity {
        let ctx = Ctx { b, a: it, bb: None, layer, cache: Some(&self.areas), maybe: None };
        self.winners(&ctx, kind, layer, None).limit.map_or(Severity::Error, |(i, _)| self.custom[i].severity)
    }
}

impl Resolver {
    /// The clearance between two copper items on each layer they share, with the steps, the
    /// winning source and every rule considered (REQ_UI_142, REQ_UI_143, REQ_RUL_173). Produced
    /// by the code path of `clearance_source`, so the values are the same. Empty when the items
    /// share no layer.
    pub fn explain_clearance(&self, b: &Board, a: &CopperItem, c: &CopperItem) -> Trace {
        let layers = a
            .layers
            .intersect(c.layers)
            .iter()
            .map(|l| {
                let mut rec = Recording::default();
                let (value, level, _) = self.clearance_inner(b, copper_subject(a), copper_subject(c), Some(l), Some(&mut rec));
                LayerTrace { layer: l, value, level, source: rec.source, steps: rec.steps, considered: rec.considered }
            })
            .collect();
        Trace { layers }
    }

    /// Every rule kind that applies to the object `it` on `layer` (REQ_RUL_174): the board
    /// default kinds and the kinds of the custom rules, each with the value `value` resolves and
    /// the rule or default that supplied its limits and its preferred value.
    pub fn explain_item(&self, b: &Board, it: Subject, layer: Option<LayerId>) -> Vec<Resolved> {
        let mut kinds = vec![
            RuleKind::TrackWidth,
            RuleKind::ViaDiameter,
            RuleKind::HoleSize,
            RuleKind::AnnularWidth,
            RuleKind::Clearance,
            RuleKind::HoleClearance,
            RuleKind::DiffPairWidth,
            RuleKind::DiffPairGap,
        ];
        for r in self.custom.iter() {
            if !kinds.contains(&r.kind) {
                kinds.push(r.kind.clone());
            }
        }
        let ctx = Ctx { b, a: it, bb: None, layer, cache: Some(&self.areas), maybe: None };
        let mut out = Vec::new();
        for kind in kinds {
            if let (RuleKind::Clearance, Some((v, src))) = (&kind, pad_override(b, &[it.item])) {
                out.push(Resolved {
                    kind,
                    value: MinOptMax { min: Some(v), opt: Some(v), max: None },
                    limit_source: src.clone(),
                    opt_source: src,
                    considered: Vec::new(),
                });
                continue;
            }
            let base = Self::default_value(b, &kind, it.net);
            let mut rec = Recording::default();
            let (value, w) = self.overlay(&ctx, base.clone(), &kind, layer, Some(&mut rec));
            let applies = base.min.is_some() || base.opt.is_some() || base.max.is_some() || rec.considered.iter().any(|c| c.verdict == Verdict::Applied);
            if !applies {
                continue;
            }
            let base_src = class_source(b, it.net);
            let limit_source = w.limit.as_ref().map_or_else(|| base_src.clone(), |(i, _)| self.custom[*i].name.clone());
            let opt_source = w.opt.as_ref().map_or(base_src, |(i, _)| self.custom[*i].name.clone());
            out.push(Resolved { kind, value, limit_source, opt_source, considered: rec.considered });
        }
        out
    }
}

/// The custom rules that supply the limits and the preferred value of one kind: indices into
/// `custom` with the values they set.
#[derive(Clone, Debug, Default)]
pub(crate) struct Winners {
    limit: Option<(usize, MinOptMax)>,
    opt: Option<(usize, Nm)>,
}

/// The source of a board default value for `net`: its net class, or the board default.
fn class_source(b: &Board, net: NetId) -> String {
    match b.net_params(net) {
        Some(k) if k.name != "Default" => format!("net class {}", k.name),
        _ => "board default".to_owned(),
    }
}

/// The pad-override clearance of the items (the largest pad override among them, ties going to
/// the earlier item), clamped up to the board minimum, with its source: the pad that set it, or
/// the board minimum when the clamp decided the value. `None` when no item is a pad with an
/// override. This is the only place the override value and its clamp are computed.
fn pad_override(b: &Board, items: &[ItemRef]) -> Option<(Nm, String)> {
    let mut best: Option<(Nm, ItemRef)> = None;
    for &it in items {
        if let Some(l) = Resolver::local(b, it)
            && best.is_none_or(|(m, _)| l > m) {
                best = Some((l, it));
            }
    }
    let (raw, who) = best?;
    let min = b.rules.min_clearance;
    if raw < min {
        Some((min, "board minimum clearance".to_owned()))
    } else {
        Some((raw, pad_name(b, who)))
    }
}

/// The name of a pad for a trace: `reference.number`.
fn pad_name(b: &Board, it: ItemRef) -> String {
    match it {
        ItemRef::Pad { fp, pad } => {
            let f = &b.footprints[fp as usize];
            format!("{}.{}", f.reference, f.pads[pad as usize].number)
        }
        _ => "object override".to_owned(),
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

fn is_routing_layers_rule(r: &Rule) -> bool {
    matches!(
        &r.kind,
        RuleKind::Other(k) if k == "routing_layers" || k == "permitted_layers"
    )
}

fn is_disallow_track_rule(r: &Rule) -> bool {
    matches!(&r.kind, RuleKind::Other(k) if k == "disallow")
        && r.choices
            .iter()
            .any(|c| matches!(c.to_ascii_lowercase().as_str(), "track" | "tracks" | "all"))
}

pub(crate) fn is_valid_routing_layer_choice(choice: &str) -> bool {
    let lc = choice.trim().to_ascii_lowercase();
    matches!(lc.as_str(), "any" | "all" | "*" | "outer" | "inner")
        || LayerId::from_name(choice.trim()).is_some_and(|id| id.is_copper())
}

fn layer_matches_choice(b: &Board, layer: LayerId, choice: &str) -> bool {
    let lc = choice.trim().to_ascii_lowercase();
    match lc.as_str() {
        "any" | "all" | "*" => true,
        "outer" => layer == LayerId::F_CU || layer == LayerId::B_CU,
        "inner" => {
            layer.is_copper()
                && layer != LayerId::F_CU
                && layer != LayerId::B_CU
                && b.copper_layers().contains(layer)
        }
        _ => LayerId::from_name(choice.trim())
            .or_else(|| b.layer_by_name(choice.trim()))
            .is_some_and(|id| id == layer),
    }
}

fn rule_permits_layer(b: &Board, r: &Rule, layer: LayerId) -> bool {
    if r.choices.is_empty() {
        return r.value_on(&r.kind, Some(layer), b).is_some();
    }
    r.choices.iter().any(|c| layer_matches_choice(b, layer, c))
}

pub(crate) fn parse_vip_choice(choice: &str) -> Option<ViaInPadPolicy> {
    match choice.trim().to_ascii_lowercase().as_str() {
        "no" | "false" | "disallow" | "forbid" | "forbidden" | "off" | "0" => {
            Some(ViaInPadPolicy::Forbid)
        }
        "yes" | "true" | "allow" | "allowed" | "on" | "1" => Some(ViaInPadPolicy::Allow),
        _ => None,
    }
}

fn parse_vip_policy(r: &Rule) -> Option<ViaInPadPolicy> {
    match &r.kind {
        RuleKind::Other(k) if k == "via_in_pad" || k == "vias_under_smd" => {
            if r.severity == Severity::Ignore {
                return Some(ViaInPadPolicy::Allow);
            }
            for c in &r.choices {
                if let Some(p) = parse_vip_choice(c) {
                    return Some(p);
                }
            }
            if let Some((_, v)) = r.values.0.first()
                && let Some(opt) = v.opt
            {
                return Some(if opt == 0 {
                    ViaInPadPolicy::Forbid
                } else {
                    ViaInPadPolicy::Allow
                });
            }
            None
        }
        RuleKind::Other(k) if k == "disallow" => {
            let targets_vip = r.choices.iter().any(|c| {
                matches!(
                    c.trim().to_ascii_lowercase().as_str(),
                    "via_in_pad" | "vias_under_smd"
                )
            });
            if !targets_vip {
                return None;
            }
            if r.severity == Severity::Ignore {
                Some(ViaInPadPolicy::Allow)
            } else {
                Some(ViaInPadPolicy::Forbid)
            }
        }
        _ => None,
    }
}

pub(crate) fn parse_vip_fill(choice: &str) -> Option<ViaInPadFill> {
    match choice.trim().to_ascii_lowercase().as_str() {
        "filled" => Some(ViaInPadFill::Filled),
        "capped" => Some(ViaInPadFill::Capped),
        _ => None,
    }
}

fn parse_vip_fill_rule(r: &Rule) -> Option<ViaInPadFill> {
    match &r.kind {
        RuleKind::Other(k) if k == "via_in_pad" || k == "vias_under_smd" => {
            r.choices.iter().filter_map(|c| parse_vip_fill(c)).next_back()
        }
        _ => None,
    }
}

fn is_vip_rule(r: &Rule) -> bool {
    parse_vip_policy(r).is_some()
}

fn layer_sel_covers(r: &Rule, layer: LayerId, b: &Board) -> bool {
    r.values.0.iter().any(|(sel, _)| match sel {
        LayerSel::Any => true,
        LayerSel::Outer => layer == LayerId::F_CU || layer == LayerId::B_CU,
        LayerSel::Inner => {
            layer.is_copper()
                && layer != LayerId::F_CU
                && layer != LayerId::B_CU
                && b.copper_layers().contains(layer)
        }
        LayerSel::One(target) => *target == layer,
    }) || r.values.0.is_empty()
}
