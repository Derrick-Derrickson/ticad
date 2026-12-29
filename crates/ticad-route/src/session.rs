//! Interactive route session on an immutable board [`Snapshot`] plus pending items.

use crate::locked::is_protected;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use ticad_core::{new_uuid, snapshot::Part, Op, Snapshot};
use ticad_geom::contour::{pt_in_bodies, Body};
use ticad_geom::prim::{gap, ArcC, P};
use ticad_geom::{CopperIndex, ItemRef, Prim};
use ticad_model::*;

use crate::settings::{ConflictMode, CornerStyle, Posture, RouteOptions, RouteSettings, ViaChoice, WidthChoice};

#[derive(Clone, Debug, PartialEq)]
pub struct Blocker {
    pub item: Option<ItemRef>,
    pub what: String,
    pub required: Nm,
    pub actual: Nm,
    pub at: Point,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Outcome {
    Accepted {
        head: Point,
        /// Same-net pad reached at the head, if any ("U3.7").
        reached_pad: Option<String>,
    },
    Rejected {
        blocker: Blocker,
        /// Furthest legal point along the attempted segment (== head if none).
        furthest: Point,
    },
}

#[derive(Clone)]
pub struct Route {
    pub net: NetId,
    pub layer: LayerId,
    pub width: Nm,
    pub clearance: Nm,
    pub via_size: Nm,
    pub via_drill: Nm,
    pub diff_pair_width: Option<Nm>,
    pub diff_pair_gap: Option<Nm>,
    pub diff_pair_via_gap: Option<Nm>,
    pub head: Point,
    pub start: Point,
    pub start_pad: Option<String>,
    /// Pending items (not yet committed).
    pub tracks: Vec<Track>,
    pub vias: Vec<Via>,
    pub zones: Vec<ticad_model::Zone>,
    pub groups: Vec<ticad_model::group::Group>,
    /// Undo stack of pending steps: true = via, false = track.
    pub(crate) steps: Vec<(bool, Point, LayerId)>,
    /// Return vias and stitching capacitors added by layer changes (see [`crate::return_via`]).
    pub(crate) returns: Vec<crate::return_via::ReturnPath>,
    /// What layer changes had to say about return paths, until the caller takes it.
    pub(crate) step_notes: Vec<String>,
    /// Extra `(step, tracks, vias, zones, groups)` counts of multi-item chain/structure steps.
    chain_batches: Vec<(usize, usize, usize, usize, usize)>,
    /// Clearance violations created in `ConflictMode::Ignore`, keyed by step index.
    step_violations: Vec<(usize, Blocker)>,
    /// Violations created by the most recent accepted step.
    last_step_violations: Vec<Blocker>,
    /// Push-and-shove edits performed in `ConflictMode::Shove`, keyed by step index.
    step_shoves: Vec<(usize, crate::shove::Pushed)>,
    /// Cached board + copper index with `step_shoves` applied.
    shove_cache: ShoveCache,
    pub opts: RouteOptions,
    pub settings: RouteSettings,
    /// Set on a route of one leg of a differential pair alone (see [`crate::pair_leg`]).
    pub(crate) leg: Option<crate::pair_leg::Leg>,
    snapshot: Option<Arc<Snapshot>>,
    pub(crate) edges: Vec<Prim>,
    pub(crate) bodies: Vec<Body>,
    start_split: Option<crate::endpoints::TrackSplit>,
    net_endpoints: Option<crate::endpoints::NetEndpoints>,
    /// Cursor trail since the last fixed point, used for `Posture::Auto` inference.
    trail: Vec<Point>,
    /// Manual posture override set by `toggle_posture`, held until the next fixed point.
    manual_posture: Option<Posture>,
    /// Monotonically increasing revision counter for change detection across threads.
    rev: u64,
}

static NEXT_ROUTE_REV: AtomicU64 = AtomicU64::new(1);

pub(crate) fn next_route_rev() -> u64 {
    NEXT_ROUTE_REV.fetch_add(1, Ordering::Relaxed)
}

impl std::fmt::Debug for Route {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Route")
            .field("net", &self.net)
            .field("layer", &self.layer)
            .field("width", &self.width)
            .field("head", &self.head)
            .field("tracks", &self.tracks.len())
            .field("vias", &self.vias.len())
            .field("settings", &self.settings)
            .finish_non_exhaustive()
    }
}

#[derive(Default)]
struct ShoveCache {
    inner: std::sync::Mutex<Option<ShoveCacheEntry>>,
}

struct ShoveCacheEntry {
    shove_len: usize,
    base_ptr: usize,
    data: Arc<(Board, CopperIndex)>,
}

impl ShoveCache {
    fn invalidate(&self) {
        if let Ok(mut guard) = self.inner.lock() {
            *guard = None;
        }
    }
}

impl Clone for ShoveCache {
    fn clone(&self) -> Self {
        let entry = self.inner.lock().ok().and_then(|g| {
            g.as_ref().map(|e| ShoveCacheEntry {
                shove_len: e.shove_len,
                base_ptr: e.base_ptr,
                data: Arc::clone(&e.data),
            })
        });
        Self { inner: std::sync::Mutex::new(entry) }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct RouteError(pub String);
impl std::fmt::Display for RouteError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for RouteError {}

/// Where to start a route.
#[derive(Clone, Copy, Debug)]
pub enum Start<'a> {
    Pad(&'a str),
    Point { at: Point, layer: LayerId, net: Option<&'a str> },
    Via { index: usize, layer: Option<LayerId> },
    TrackEnd { index: usize, at_b: bool },
    /// Start anywhere along an existing track (splits the track in the route's commit if in the middle).
    Track { index: usize, at: Point },
    Ratsnest { index: usize, near: Point },
}

fn store_get<T: Clone>(s: &ticad_model::store::Store<T>, i: usize) -> Option<&T> {
    if i < s.len() { Some(&s[i]) } else { None }
}

fn layer_for_item(b: &Board, item: ItemRef) -> LayerId {
    match item {
        ItemRef::Pad { fp, pad } => store_get(&b.footprints, fp as usize)
            .and_then(|f| f.pads.get(pad as usize))
            .and_then(|p| p.layers.copper().iter().next())
            .unwrap_or(LayerId::F_CU),
        ItemRef::Track(i) => store_get(&b.tracks, i as usize).map(|t| t.layer).unwrap_or(LayerId::F_CU),
        ItemRef::Via(i) => store_get(&b.vias, i as usize).map(|v| v.layers.0).unwrap_or(LayerId::F_CU),
        _ => LayerId::F_CU,
    }
}

impl Route {
    /// Start a route on an immutable [`Snapshot`], using its attached copper index (or building
    /// one if absent) and storing `settings`.
    pub fn begin_on(
        snap: Arc<Snapshot>,
        start: Start,
        layer: Option<LayerId>,
        width: Option<Nm>,
        settings: RouteSettings,
    ) -> Result<Route, RouteError> {
        let snap = if snap.index().is_some() {
            snap
        } else {
            let idx = Arc::new(CopperIndex::build(&snap.board));
            Arc::new(snap.with_part(snap.rev, Part::Index(idx)))
        };
        let mut r = {
            let b = &snap.board;
            let idx = snap.index().expect("index attached above");
            Self::begin_inner(b, idx, snap.connectivity().map(|c| c.as_ref()), start, layer, width, &settings)?
        };
        r.snapshot = Some(snap);
        Ok(r)
    }

    /// When a route starts on a multi-layer pad without an explicit layer, prefer a copper layer
    /// shared with the nearest unrouted target pad on the same net (e.g. a THT start pad going to
    /// an SMD pad on the bottom).
    pub fn prefer_shared_start_layer(&mut self, conn: &ticad_conn::Connectivity) {
        let Some(spec) = self.start_pad.as_deref() else {
            return;
        };
        let Some(snap) = self.snapshot.as_ref() else {
            return;
        };
        let b = &snap.board;
        let Some((fi, pi)) = b.find_pad(spec) else {
            return;
        };
        let start_layers = b.footprints[fi].pads[pi].layers.copper();
        let mut best: Option<(f64, LayerId)> = None;
        for e in conn.ratsnest.iter().filter(|e| e.net == self.net) {
            for (pt, it) in [(e.a, e.a_item), (e.b, e.b_item)] {
                if pt == self.start {
                    continue;
                }
                if let ItemRef::Pad { fp, pad } = it {
                    let tl = b.footprints[fp as usize].pads[pad as usize]
                        .layers
                        .copper()
                        .intersect(start_layers);
                    if let Some(l) = tl.iter().next() {
                        let d = pt.dist(self.start);
                        if best.is_none_or(|b| d < b.0) {
                            best = Some((d, if tl.contains(self.layer) { self.layer } else { l }));
                        }
                    }
                }
            }
        }
        if let Some((_, l)) = best {
            self.layer = l;
        }
    }

    pub fn begin(b: &Board, idx: &CopperIndex, start: Start, layer: Option<LayerId>, width: Option<Nm>) -> Result<Route, RouteError> {
        let settings = RouteSettings::default();
        Self::begin_inner(b, idx, None, start, layer, width, &settings)
    }

    fn begin_inner(
        b: &Board,
        idx: &CopperIndex,
        conn: Option<&ticad_conn::Connectivity>,
        start: Start,
        layer: Option<LayerId>,
        width: Option<Nm>,
        settings: &RouteSettings,
    ) -> Result<Route, RouteError> {
        let (pos, net, mut lyr, pad, start_item, start_split) = match start {
            Start::Pad(spec) => {
                let (fi, pi) = b.find_pad(spec).ok_or_else(|| RouteError(format!("no pad '{spec}' (use REF.NUMBER, e.g. U3.7)")))?;
                let p = &b.footprints[fi].pads[pi];
                let cu = p.layers.copper();
                let l = match layer {
                    Some(l) if cu.contains(l) => l,
                    Some(l) => return Err(RouteError(format!("pad {spec} is not on {l} (on {})", cu.iter().map(|l| l.name()).collect::<Vec<_>>().join(", ")))),
                    None => cu.iter().next().ok_or_else(|| RouteError(format!("pad {spec} has no copper")))?,
                };
                (p.pos, p.net, l, Some(spec.to_owned()), Some(ItemRef::Pad { fp: fi as u32, pad: pi as u32 }), None)
            }
            Start::Point { at, layer: l, net } => {
                let net = match net {
                    Some(n) => b.net(n).ok_or_else(|| RouteError(format!("no net '{n}'")))?,
                    None => {
                        // Inherit the net of copper under the point, or start on an unassigned net in free space.
                        let pp = P::from(at);
                        let probe = Prim::Cap { a: pp, b: pp, r: 1.0 };
                        let mut found = NetId::NONE;
                        for j in idx.query_items(l, &Rect::from_points(at, at).inflate(10)) {
                            let it = &idx.items[j as usize];
                            if it.fill.is_none() && !it.net.is_none() && idx.gap_prims_item(std::slice::from_ref(&probe), l, j, 10.0) <= 0.0 {
                                found = it.net;
                                break;
                            }
                        }
                        found
                    }
                };
                (at, net, l, None, None, None)
            }
            Start::Via { index, layer: via_layer } => {
                let v = store_get(&b.vias, index).ok_or_else(|| RouteError(format!("no via at index {index}")))?;
                if v.net.is_none() {
                    return Err(RouteError(format!("via {index} has no net")));
                }
                let l = via_layer.unwrap_or(v.layers.0);
                (v.pos, v.net, l, None, Some(ItemRef::Via(index as u32)), None)
            }
            Start::TrackEnd { index, at_b } => {
                let t = store_get(&b.tracks, index).ok_or_else(|| RouteError(format!("no track at index {index}")))?;
                if t.net.is_none() {
                    return Err(RouteError(format!("track {index} has no net")));
                }
                let pt = match t.geom {
                    TrackGeom::Segment { a, b } => if at_b { b } else { a },
                    TrackGeom::Arc { start, end, .. } => if at_b { end } else { start },
                };
                (pt, t.net, t.layer, None, Some(ItemRef::Track(index as u32)), None)
            }
            Start::Track { index, at } => {
                let (pt, l, n, split) = crate::endpoints::plan_track_start(b, index, at)?;
                (pt, n, l, None, Some(ItemRef::Track(index as u32)), split)
            }
            Start::Ratsnest { index, near } => {
                let computed;
                let rn = match conn {
                    Some(c) => &c.ratsnest,
                    None => {
                        computed = ticad_conn::ratsnest(b);
                        &computed
                    }
                };
                let e = rn.get(index).ok_or_else(|| RouteError(format!("no ratsnest line at index {index}")))?;
                let (pt, item) = if e.a.dist(near) <= e.b.dist(near) {
                    (e.a, e.a_item)
                } else {
                    (e.b, e.b_item)
                };
                let l = layer_for_item(b, item);
                let pad_spec = match item {
                    ItemRef::Pad { fp, pad } => store_get(&b.footprints, fp as usize)
                        .and_then(|f| f.pads.get(pad as usize).map(|p| format!("{}.{}", f.reference, p.number))),
                    _ => None,
                };
                (pt, e.net, l, pad_spec, Some(item), None)
            }
        };
        if let Some(l) = layer {
            lyr = l;
        }
        if !b.copper_layers().contains(lyr) {
            return Err(RouteError(format!("{lyr} is not a copper layer of this board")));
        }
        {
            let res = ticad_rules::Resolver::new(b);
            let start_prim = Prim::cap(pos, pos, 1);
            if let Some(blocker) = crate::limits_region::check_permitted_layer(b, &res, net, lyr, pos, &start_prim) {
                return Err(RouteError(blocker.what));
            }
        }
        let resolved = crate::sizes::resolve_sizes(b, net, lyr, pos);
        let chosen_width = width.or(match settings.width_choice {
            WidthChoice::Rule => None,
            WidthChoice::Fixed(w) => Some(w),
        });
        let mut settings = settings.clone();
        let width = match chosen_width {
            Some(w) => {
                let w = crate::sizes::validate_track_width(b, resolved.track_width_limits, w).map_err(RouteError)?;
                settings.width_choice = WidthChoice::Fixed(w);
                w
            }
            None => resolved.track_width,
        };
        let (via_size, via_drill) = match settings.via_choice {
            ViaChoice::Rule => (resolved.via_size, resolved.via_drill),
            ViaChoice::Fixed { size, drill } => (size, drill),
        };
        let net_endpoints = if net.is_none() {
            None
        } else {
            Some(crate::endpoints::NetEndpoints::build(b, idx, conn, net, pos, lyr, start_item))
        };
        Ok(Route {
            net,
            layer: lyr,
            width,
            clearance: resolved.clearance,
            via_size,
            via_drill,
            diff_pair_width: resolved.diff_pair_width,
            diff_pair_gap: resolved.diff_pair_gap,
            diff_pair_via_gap: resolved.diff_pair_via_gap,
            head: pos,
            start: pos,
            start_pad: pad,
            tracks: Vec::new(),
            vias: Vec::new(),
            zones: Vec::new(),
            groups: Vec::new(),
            steps: Vec::new(),
            returns: Vec::new(),
            step_notes: Vec::new(),
            chain_batches: Vec::new(),
            step_violations: Vec::new(),
            last_step_violations: Vec::new(),
            step_shoves: Vec::new(),
            shove_cache: ShoveCache::default(),
            opts: RouteOptions::default(),
            settings,
            leg: None,
            snapshot: None,
            edges: ticad_drc::edge_prims(b),
            bodies: board_bodies(b),
            start_split,
            net_endpoints,
            trail: vec![pos],
            manual_posture: None,
            rev: next_route_rev(),
        })
    }

    /// Monotonically increasing revision counter bumped whenever the route state changes.
    pub fn rev(&self) -> u64 {
        self.rev
    }

    /// Bump the revision counter after direct field mutations (e.g. `settings`).
    pub fn bump_rev(&mut self) {
        self.rev = next_route_rev();
    }

    pub fn snapshot(&self) -> Option<&Arc<Snapshot>> {
        self.snapshot.as_ref()
    }

    /// Replace the attached snapshot (e.g. after a shove commit advances the board revision).
    pub fn set_snapshot(&mut self, snap: Arc<Snapshot>) {
        if !self.net.is_none()
            && let Some(idx) = snap.index()
        {
            self.net_endpoints = Some(crate::endpoints::NetEndpoints::build(
                &snap.board,
                idx,
                snap.connectivity().map(|c| c.as_ref()),
                self.net,
                self.start,
                self.layer,
                None,
            ));
        }
        self.snapshot = Some(snap);
        self.bump_rev();
    }

    /// Resolve track width, clearance, via size, and differential-pair values for the current
    /// net, layer, and head position.
    pub fn resolved_sizes(&self, b: &Board) -> crate::sizes::ResolvedSizes {
        crate::sizes::resolve_sizes(b, self.net, self.layer, self.head)
    }

    /// Refresh rule-derived sizes at the current head and layer.
    pub fn refresh_sizes(&mut self, b: &Board) {
        let resolved = self.resolved_sizes(b);
        self.clearance = resolved.clearance;
        self.diff_pair_width = resolved.diff_pair_width;
        self.diff_pair_gap = resolved.diff_pair_gap;
        self.diff_pair_via_gap = resolved.diff_pair_via_gap;
        if matches!(self.settings.width_choice, WidthChoice::Rule) {
            self.width = self.leg_width(b).unwrap_or(resolved.track_width);
        }
        if matches!(self.settings.via_choice, ViaChoice::Rule) {
            self.via_size = resolved.via_size;
            self.via_drill = resolved.via_drill;
        }
    }

    /// Override the active track width, validating against the rules at the head.
    pub fn set_width(&mut self, b: &Board, width: Nm) -> Result<Nm, RouteError> {
        let resolved = self.resolved_sizes(b);
        crate::sizes::validate_track_width(b, resolved.track_width_limits, width).map_err(RouteError)?;
        self.width = width;
        self.settings.width_choice = WidthChoice::Fixed(width);
        self.bump_rev();
        Ok(width)
    }

    /// Revert track width selection to the rule-resolved preferred width at the head.
    pub fn use_rule_width(&mut self, b: &Board) -> Nm {
        let resolved = self.resolved_sizes(b);
        self.settings.width_choice = WidthChoice::Rule;
        self.width = self.leg_width(b).unwrap_or(resolved.track_width);
        self.bump_rev();
        self.width
    }

    /// Override the active via size and drill, validating against the rules at the head.
    pub fn set_via_size(&mut self, b: &Board, size: Nm, drill: Nm) -> Result<(Nm, Nm), RouteError> {
        let resolved = self.resolved_sizes(b);
        crate::sizes::is_via_permitted(b, &resolved, ticad_model::defaults::ViaSize { diameter: size, drill })
            .map_err(RouteError)?;
        self.via_size = size;
        self.via_drill = drill;
        self.settings.via_choice = ViaChoice::Fixed { size, drill };
        self.bump_rev();
        Ok((size, drill))
    }

    /// Revert via size selection to the rule-resolved preferred via style at the head.
    pub fn use_rule_via_size(&mut self, b: &Board) -> (Nm, Nm) {
        let resolved = self.resolved_sizes(b);
        self.settings.via_choice = ViaChoice::Rule;
        self.via_size = resolved.via_size;
        self.via_drill = resolved.via_drill;
        self.bump_rev();
        (self.via_size, self.via_drill)
    }

    /// Required clearance between the new `prim` (an item of kind `me`: a via or a track) and `other`.
    pub(crate) fn clearance_for(&self, b: &Board, res: &ticad_rules::Resolver, me: ItemRef, prim: &Prim, other: &ticad_geom::CopperItem, layer: LayerId) -> Nm {
        let subj = ticad_rules::Subject { item: me, net: self.net, prims: std::slice::from_ref(prim) };
        self.clearance_for_subject(b, res, subj, other, layer)
    }

    pub(crate) fn clearance_for_subject(&self, b: &Board, res: &ticad_rules::Resolver, me: ticad_rules::Subject<'_>, other: &ticad_geom::CopperItem, layer: LayerId) -> Nm {
        let them = ticad_rules::Subject { item: other.item, net: other.net, prims: &other.prims };
        if other.hole_only {
            res.hole_clearance(b, me, false, them, true, Some(layer))
        } else {
            res.clearance(b, me, them, Some(layer))
        }
    }

    /// Check a primitive on given layers. Returns the worst blocker, if any.
    pub fn check(&self, b: &Board, idx: &CopperIndex, prim: &Prim, layers: &[LayerId]) -> Option<Blocker> {
        self.check_item(b, idx, prim, layers, false)
    }

    /// [`Route::check`] for a track (`is_via` false) or a via: a rule area forbids each
    /// separately ("no tracks" still lets a via through, as in KiCad).
    pub fn check_item(&self, b: &Board, idx: &CopperIndex, prim: &Prim, layers: &[LayerId], is_via: bool) -> Option<Blocker> {
        self.check_item_with_rule_prim(b, idx, prim, prim, layers, is_via)
    }

    pub(crate) fn check_item_with_rule_prim(
        &self,
        b: &Board,
        idx: &CopperIndex,
        prim: &Prim,
        rule_prim: &Prim,
        layers: &[LayerId],
        is_via: bool,
    ) -> Option<Blocker> {
        self.check_item_for_net(b, idx, self.net, (prim, rule_prim), layers, is_via)
    }

    pub(crate) fn check_item_for_net(
        &self,
        b: &Board,
        idx: &CopperIndex,
        net: NetId,
        prims: (&Prim, &Prim),
        layers: &[LayerId],
        is_via: bool,
    ) -> Option<Blocker> {
        let (prim, rule_prim) = prims;
        let mut res = ticad_rules::Resolver::new(b);
        let max_clear = res.max_clearance(b) + 1_000_000;
        let bb = prim.bbox();
        let cands: Vec<u32> = layers.iter().flat_map(|&l| idx.query_items(l, &bb.inflate(max_clear))).collect();
        res.prime_items(b, idx, &cands);
        let me_item = if is_via { ItemRef::Via(u32::MAX) } else { ItemRef::Track(u32::MAX) };
        let areas = b.areas();
        let mut worst: Option<(f64, Blocker)> = None;
        for &l in layers {
            for j in idx.query_items(l, &bb.inflate(max_clear)) {
                let it = &idx.items[j as usize];
                if crate::net_tie::copper_item_connectable_from(b, it, net) {
                    continue;
                }
                if it.fill.is_some() && !self.opts.zones_are_obstacles {
                    continue;
                }
                let subj = ticad_rules::Subject { item: me_item, net, prims: std::slice::from_ref(rule_prim) };
                let mut req = self.clearance_for_subject(b, &res, subj, it, l);
                let mut note = None;
                if !is_via
                    && let Some((par_req, par_note)) = crate::limits_net::parallel_clearance_for(
                        b, idx, &res, net, &self.tracks, prim, it, l, req,
                    )
                {
                    req = par_req;
                    note = Some(par_note);
                }
                let g = idx.gap_prims_item(std::slice::from_ref(prim), l, j, req as f64);
                if g < req as f64 - ticad_drc::DRC_EPSILON {
                    let deficit = req as f64 - g;
                    if worst.as_ref().is_none_or(|w| deficit > w.0) {
                        let desc = ticad_drc::describe(b, it.item);
                        let what = match note {
                            Some(n) => format!("{desc} on {l} ({n})"),
                            None => format!("{desc} on {l}"),
                        };
                        worst = Some((
                            deficit,
                            Blocker {
                                item: Some(it.item),
                                what,
                                required: req,
                                actual: g.max(0.0) as Nm,
                                at: it.bbox.center(),
                            },
                        ));
                    }
                }
            }
            // Rule areas (keepouts) that forbid tracks or vias on this layer.
            for a in &areas {
                if !a.layers.contains(l) || !(if is_via { a.forbids.via } else { a.forbids.track }) {
                    continue;
                }
                let Some(outer) = a.outline.first().filter(|r| r.len() >= 3) else { continue };
                let outer_poly = Prim::Poly { pts: outer.iter().map(|p| P::from(*p)).collect() };
                if gap(prim, &outer_poly) <= 0.0 {
                    let (pa, pb) = prim.ends();
                    let in_hole = a.outline[1..].iter().any(|hole| {
                        if hole.len() < 3 {
                            return false;
                        }
                        let hp: Vec<P> = hole.iter().map(|p| P::from(*p)).collect();
                        if !ticad_geom::prim::pt_in_poly(pa, &hp)
                            || !ticad_geom::prim::pt_in_poly(pb, &hp)
                        {
                            return false;
                        }
                        let crosses_edge = match prim {
                            Prim::Cap { a, b, .. } => (0..hp.len()).any(|i| {
                                ticad_geom::prim::seg_intersect(*a, *b, hp[i], hp[(i + 1) % hp.len()])
                            }),
                            Prim::Arc { .. } => {
                                let arc = prim.arc_c().unwrap();
                                (0..hp.len()).any(|i| {
                                    ticad_geom::prim::seg_arc(hp[i], hp[(i + 1) % hp.len()], &arc) <= 0.0
                                })
                            }
                            Prim::Poly { .. } => false,
                        };
                        !crosses_edge && gap(prim, &Prim::Poly { pts: hp }) < 0.0
                    });
                    if !in_hole {
                        let what = if is_via { "vias" } else { "tracks" };
                        return Some(Blocker { item: None, what: format!("rule area '{}' on {} (no {what} allowed)", a.name, l), required: 0, actual: 0, at: outer[0] });
                    }
                }
            }
        }
        if self.opts.check_edges {
            let req = res.edge_clearance(b, me_item, false);
            for e in self.edges.iter() {
                let g = gap(prim, e);
                if g < req as f64 - ticad_drc::DRC_EPSILON {
                    let deficit = req as f64 - g;
                    if worst.as_ref().is_none_or(|w| deficit > w.0) {
                        let a = e.anchor();
                        let at = Point::new(a.x as i64, a.y as i64);
                        worst = Some((deficit, Blocker { item: None, what: "board edge (Edge.Cuts)".into(), required: req, actual: g.max(0.0) as Nm, at }));
                    }
                }
            }
            // Must stay inside one of the board bodies.
            if !self.bodies.is_empty() {
                let (a, bpt) = prim.ends();
                if !pt_in_bodies(a, &self.bodies) || !pt_in_bodies(bpt, &self.bodies) {
                    return Some(Blocker { item: None, what: "outside the board outline".into(), required: 0, actual: 0, at: Point::new(bpt.x as i64, bpt.y as i64) });
                }
            }
        }
        // Check against pending other-net items and pending keepout zones (e.g. placed via structures).
        if !self.vias.is_empty() || !self.tracks.is_empty() || !self.zones.is_empty() {
            let stack = b.copper_stack();
            let subj = ticad_rules::Subject {
                item: me_item,
                net,
                prims: std::slice::from_ref(rule_prim),
            };
            for &l in layers {
                for pv in &self.vias {
                    if pv.net == net {
                        continue;
                    }
                    let pv_layers = crate::via::span_layers_of(&stack, pv.layers);
                    if !pv_layers.contains(&l) {
                        continue;
                    }
                    let pv_prim = Prim::cap(pv.pos, pv.pos, pv.size / 2);
                    let them = ticad_rules::Subject {
                        item: ItemRef::Via(u32::MAX),
                        net: pv.net,
                        prims: std::slice::from_ref(&pv_prim),
                    };
                    let req = res.clearance(b, subj, them, Some(l));
                    let g = gap(prim, &pv_prim);
                    if g < req as f64 - ticad_drc::DRC_EPSILON {
                        let deficit = req as f64 - g;
                        if worst.as_ref().is_none_or(|w| deficit > w.0) {
                            worst = Some((
                                deficit,
                                Blocker {
                                    item: None,
                                    what: format!("pending via ({}) on {l}", b.net_name(pv.net)),
                                    required: req,
                                    actual: g.max(0.0) as Nm,
                                    at: pv.pos,
                                },
                            ));
                        }
                    }
                }
                for pt in &self.tracks {
                    if pt.net == net || pt.layer != l {
                        continue;
                    }
                    let pt_prim = match pt.geom {
                        TrackGeom::Segment { a, b: tb } => Prim::cap(a, tb, pt.width / 2),
                        TrackGeom::Arc { start, mid, end } => Prim::arc(start, mid, end, pt.width / 2),
                    };
                    let them = ticad_rules::Subject {
                        item: ItemRef::Track(u32::MAX),
                        net: pt.net,
                        prims: std::slice::from_ref(&pt_prim),
                    };
                    let req = res.clearance(b, subj, them, Some(l));
                    let g = gap(prim, &pt_prim);
                    if g < req as f64 - ticad_drc::DRC_EPSILON {
                        let deficit = req as f64 - g;
                        if worst.as_ref().is_none_or(|w| deficit > w.0) {
                            worst = Some((
                                deficit,
                                Blocker {
                                    item: None,
                                    what: format!("pending track ({}) on {l}", b.net_name(pt.net)),
                                    required: req,
                                    actual: g.max(0.0) as Nm,
                                    at: pt.endpoints().0,
                                },
                            ));
                        }
                    }
                }
                for pz in &self.zones {
                    let Some(k) = &pz.keepout else { continue };
                    if !pz.layers.contains(l) || !(if is_via { k.vias } else { k.tracks }) {
                        continue;
                    }
                    let Some(outer) = pz.outline.first().filter(|r| r.len() >= 3) else { continue };
                    let outer_poly = Prim::Poly { pts: outer.iter().map(|p| P::from(*p)).collect() };
                    if gap(prim, &outer_poly) <= 0.0 {
                        let what = if is_via { "vias" } else { "tracks" };
                        return Some(Blocker {
                            item: None,
                            what: format!("pending rule area on {l} (no {what} allowed)"),
                            required: 0,
                            actual: 0,
                            at: outer[0],
                        });
                    }
                }
            }
        }
        worst.map(|w| w.1)
    }

    /// Every foreign item that blocks `prim` on the current layer (for shove decisions).
    /// Returns None if something unmovable (pad, via, zone, edge, keepout) blocks.
    pub fn movable_blockers(&self, b: &Board, idx: &CopperIndex, prim: &Prim) -> Option<Vec<u32>> {
        let mut res = ticad_rules::Resolver::new(b);
        let l = self.layer;
        let mut out = Vec::new();
        let cands = idx.query_items(l, &prim.bbox().inflate(res.max_clearance(b).max(5_000_000)));
        res.prime_items(b, idx, &cands);
        for j in cands {
            let it = &idx.items[j as usize];
            if crate::net_tie::copper_item_connectable_from(b, it, self.net) {
                continue;
            }
            if it.fill.is_some() && !self.opts.zones_are_obstacles {
                continue;
            }
            let req = self.clearance_for(b, &res, ItemRef::Track(u32::MAX), prim, it, l);
            let g = idx.gap_prims_item(std::slice::from_ref(prim), l, j, req as f64);
            if g < req as f64 - ticad_drc::DRC_EPSILON {
                match it.item {
                    ItemRef::Track(t) if !is_protected(b, &b.tracks[t as usize]) => out.push(t),
                    _ => return None,
                }
            }
        }
        // Pending other-net vias, tracks, and keepout zones are unmovable.
        if !self.vias.is_empty() || !self.tracks.is_empty() || !self.zones.is_empty() {
            let stack = b.copper_stack();
            let subj = ticad_rules::Subject {
                item: ItemRef::Track(u32::MAX),
                net: self.net,
                prims: std::slice::from_ref(prim),
            };
            for pv in &self.vias {
                if pv.net == self.net || !crate::via::span_layers_of(&stack, pv.layers).contains(&l) {
                    continue;
                }
                let pv_prim = Prim::cap(pv.pos, pv.pos, pv.size / 2);
                let them = ticad_rules::Subject {
                    item: ItemRef::Via(u32::MAX),
                    net: pv.net,
                    prims: std::slice::from_ref(&pv_prim),
                };
                let req = res.clearance(b, subj, them, Some(l));
                if gap(prim, &pv_prim) < req as f64 - ticad_drc::DRC_EPSILON {
                    return None;
                }
            }
            for pt in &self.tracks {
                if pt.net == self.net || pt.layer != l {
                    continue;
                }
                let pt_prim = match pt.geom {
                    TrackGeom::Segment { a, b: tb } => Prim::cap(a, tb, pt.width / 2),
                    TrackGeom::Arc { start, mid, end } => Prim::arc(start, mid, end, pt.width / 2),
                };
                let them = ticad_rules::Subject {
                    item: ItemRef::Track(u32::MAX),
                    net: pt.net,
                    prims: std::slice::from_ref(&pt_prim),
                };
                let req = res.clearance(b, subj, them, Some(l));
                if gap(prim, &pt_prim) < req as f64 - ticad_drc::DRC_EPSILON {
                    return None;
                }
            }
            for pz in &self.zones {
                let Some(k) = &pz.keepout else { continue };
                if !pz.layers.contains(l) || !k.tracks {
                    continue;
                }
                let Some(outer) = pz.outline.first().filter(|r| r.len() >= 3) else { continue };
                let outer_poly = Prim::Poly { pts: outer.iter().map(|p| P::from(*p)).collect() };
                if gap(prim, &outer_poly) <= 0.0 {
                    return None;
                }
            }
        }
        Some(out)
    }

    /// Return the effective two-segment posture for the current preview/step.
    ///
    /// A manual toggle (`toggle_posture`) holds until the next fixed point; otherwise
    /// `Posture::Auto` infers the posture from the cursor trail since the last fixed point.
    pub fn effective_posture(&self) -> Posture {
        if let Some(p) = self.manual_posture {
            return p;
        }
        match self.settings.posture {
            Posture::Auto => crate::posture::infer_posture(&self.trail),
            p => p,
        }
    }

    /// Toggle the active route's two-segment corner posture between diagonal-first and
    /// straight-first. The manual toggle holds until the next fixed point.
    pub fn toggle_posture(&mut self) -> Posture {
        let next = self.effective_posture().flipped();
        self.manual_posture = Some(next);
        self.bump_rev();
        next
    }

    /// Set the route's configured posture and clear any temporary manual toggle.
    pub fn set_posture(&mut self, posture: Posture) {
        self.settings.posture = posture;
        self.manual_posture = None;
        self.bump_rev();
    }

    /// Record a cursor position since the last fixed point for posture inference.
    pub fn record_cursor(&mut self, pt: Point) {
        if self.trail.last() != Some(&pt) {
            self.trail.push(pt);
        }
    }

    /// Cursor positions recorded since the last fixed point.
    pub fn trail(&self) -> &[Point] {
        &self.trail
    }

    /// Returns `true` if a manual posture toggle is currently holding until the next fixed point.
    pub fn has_manual_posture(&self) -> bool {
        self.manual_posture.is_some()
    }

    fn on_fixed_point(&mut self) {
        self.manual_posture = None;
        self.trail.clear();
        self.trail.push(self.head);
        self.bump_rev();
    }

    fn finish_accepted_step(&mut self, b: &Board, idx: &CopperIndex) {
        self.on_fixed_point();
        if self.settings.optimiser_effort != crate::OptimiserEffort::Off
            && self.settings.conflict_mode != ConflictMode::Ignore
        {
            if let Some(eff) = self.effective_board_and_index(b) {
                crate::live_optimise::optimise_pending(self, &eff.0, &eff.1);
            } else {
                crate::live_optimise::optimise_pending(self, b, idx);
            }
        }
    }

    /// Plan waypoints from `self.head` to `to` according to [`RouteSettings::corner_style`]
    /// and [`Route::effective_posture`].
    pub fn plan_to(&self, to: Point) -> Vec<Point> {
        plan_waypoints(self.head, to, self.settings.corner_style, self.effective_posture())
    }

    /// Plan track geometries from `self.head` to `to` according to [`RouteSettings::corner_style`],
    /// [`RouteSettings::posture`], and [`RouteSettings::arc_radius`].
    fn plan_geoms(&self, to: Point) -> Vec<TrackGeom> {
        let wps = self.plan_to(to);
        if wps.is_empty() {
            return Vec::new();
        }
        let mut pts = Vec::with_capacity(wps.len() + 1);
        pts.push(self.head);
        for wp in wps {
            if Some(&wp) != pts.last() {
                pts.push(wp);
            }
        }
        if pts.len() < 2 {
            return Vec::new();
        }
        if matches!(self.settings.corner_style, CornerStyle::Arc45 | CornerStyle::Arc90) {
            crate::arc_corner::fillet_polyline(&pts, self.settings.arc_radius)
        } else {
            pts.windows(2).map(|w| TrackGeom::Segment { a: w[0], b: w[1] }).collect()
        }
    }

    /// Set the corner arc radius (`None` for auto) for following bends.
    pub fn set_arc_radius(&mut self, radius: Option<Nm>) {
        self.settings.arc_radius = radius;
        self.bump_rev();
    }

    /// Adjust the corner arc radius by one step up (`increase = true`) or down (`increase = false`).
    pub fn step_arc_radius(&mut self, increase: bool) -> Nm {
        let next = crate::arc_corner::step_arc_radius(self.settings.arc_radius, increase);
        self.settings.arc_radius = Some(next);
        self.bump_rev();
        next
    }

    pub(crate) fn check_arc(&self, b: &Board, idx: &CopperIndex, start: Point, mid: Point, end: Point) -> Result<(), (Blocker, Point)> {
        let prim = Prim::arc(start, mid, end, self.width / 2);
        if let Some(full_blocker) = self.check(b, idx, &prim, &[self.layer]) {
            if let Some(arc) = ArcC::from_3pts(start.into(), mid.into(), end.into()) {
                let pt_at = |t: f64| -> Point {
                    let a = arc.a0 + arc.sweep * t;
                    Point::new((arc.c.x + arc.r * a.cos()).round() as i64, (arc.c.y + arc.r * a.sin()).round() as i64)
                };
                let sub_prim = |t: f64| -> Prim {
                    if t <= 1e-6 {
                        Prim::cap(start, start, self.width / 2)
                    } else {
                        Prim::arc(start, pt_at(t * 0.5), pt_at(t), self.width / 2)
                    }
                };
                let (mut lo, mut hi) = (0.0, 1.0);
                for _ in 0..24 {
                    let mid_t = (lo + hi) * 0.5;
                    if self.check(b, idx, &sub_prim(mid_t), &[self.layer]).is_none() {
                        lo = mid_t;
                    } else {
                        hi = mid_t;
                    }
                }
                let furthest = if lo <= 1e-6 { start } else { pt_at(lo) };
                let blocker = self.check(b, idx, &sub_prim(hi), &[self.layer]).unwrap_or(full_blocker);
                return Err((blocker, furthest));
            }
            return Err((full_blocker, start));
        }
        Ok(())
    }

    pub(crate) fn check_segment(&self, b: &Board, idx: &CopperIndex, from: Point, to: Point) -> Result<(), (Blocker, Point)> {
        self.check_segment_with_width(b, idx, from, to, self.width)
    }

    pub(crate) fn check_segment_with_width(&self, b: &Board, idx: &CopperIndex, from: Point, to: Point, width: Nm) -> Result<(), (Blocker, Point)> {
        self.check_segment_with_rule_prim(b, idx, from, to, width, &Prim::cap(from, to, width / 2))
    }

    pub(crate) fn check_segment_with_rule_prim(
        &self,
        b: &Board,
        idx: &CopperIndex,
        from: Point,
        to: Point,
        width: Nm,
        rule_prim: &Prim,
    ) -> Result<(), (Blocker, Point)> {
        let seg = |t: f64| {
            let p = Point::new(from.x + ((to.x - from.x) as f64 * t) as i64, from.y + ((to.y - from.y) as f64 * t) as i64);
            (p, Prim::cap(from, p, width / 2))
        };
        let (_, full) = seg(1.0);
        if let Some(full_blocker) = self.check_item_with_rule_prim(b, idx, &full, rule_prim, &[self.layer], false) {
            let (mut lo, mut hi) = (0.0, 1.0);
            for _ in 0..24 {
                let mid = (lo + hi) / 2.0;
                if self.check_item_with_rule_prim(b, idx, &seg(mid).1, rule_prim, &[self.layer], false).is_none() {
                    lo = mid;
                } else {
                    hi = mid;
                }
            }
            let furthest = seg(lo).0;
            let blocker = self.check_item_with_rule_prim(b, idx, &seg(hi).1, rule_prim, &[self.layer], false).unwrap_or(full_blocker);
            let furthest = Point::new((furthest.x / 1000) * 1000, (furthest.y / 1000) * 1000);
            return Err((blocker, furthest));
        }
        Ok(())
    }

    /// All clearance violations created by pending steps in [`ConflictMode::Ignore`].
    pub fn violations(&self) -> Vec<Blocker> {
        self.step_violations.iter().map(|(_, b)| b.clone()).collect()
    }

    /// Clearance violations created by the most recent accepted step.
    pub fn last_step_violations(&self) -> &[Blocker] {
        &self.last_step_violations
    }

    /// Switch the session's conflict mode without altering pending segments or the route head.
    pub fn set_conflict_mode(&mut self, mode: ConflictMode) {
        self.settings.conflict_mode = mode;
        self.bump_rev();
    }

    /// Cycle to the next conflict mode in the fixed order without altering pending segments.
    pub fn next_conflict_mode(&mut self) -> ConflictMode {
        let next = self.settings.conflict_mode.next();
        self.settings.conflict_mode = next;
        self.bump_rev();
        next
    }

    fn geom_prim(&self, geom: &TrackGeom) -> Prim {
        match *geom {
            TrackGeom::Segment { a, b } => Prim::cap(a, b, self.width / 2),
            TrackGeom::Arc { start, mid, end } => Prim::arc(start, mid, end, self.width / 2),
        }
    }

    fn walk_to(&self, b: &Board, idx: &CopperIndex, to: Point, use_snapshot: bool) -> crate::walk::Walked {
        let mut walk_settings = self.settings.clone();
        walk_settings.posture = self.effective_posture();
        let pending = crate::walk::Pending::from_route(self);
        if use_snapshot
            && let Some(snap) = &self.snapshot
        {
            crate::walk::around(snap, &pending, self.head, to, &walk_settings)
        } else {
            crate::walk::around_board(b, idx, &pending, self.head, to, &walk_settings)
        }
    }

    fn hug_to(&self, b: &Board, idx: &CopperIndex, to: Point, use_snapshot: bool) -> crate::hug::Hugged {
        let mut hug_settings = self.settings.clone();
        hug_settings.posture = self.effective_posture();
        let pending = crate::walk::Pending::from_route(self);
        if use_snapshot
            && self.leg.is_none()
            && let Some(snap) = &self.snapshot
        {
            crate::hug::around_or_push(snap, &pending, self.head, to, &hug_settings)
        } else {
            // Holding the partner only locks it: the copper index of `b` still fits.
            crate::hug::around_or_push_board(&self.held_board(b), idx, &pending, self.head, to, &hug_settings)
        }
    }

    fn shove_options(&self) -> crate::shove::ShoveOptions {
        crate::shove::ShoveOptions {
            max_lines: 12,
            shove_vias: self.settings.shove_vias,
        }
    }

    fn apply_shove_to_board(board: &mut Board, pushed: &crate::shove::Pushed) {
        if !pushed.removed.is_empty() {
            board.tracks.retain(|t| !pushed.removed.iter().any(|u| u == &t.uuid));
        }
        if !pushed.removed_vias.is_empty() {
            board.vias.retain(|v| !pushed.removed_vias.iter().any(|u| u == &v.uuid));
        }
        for t in &pushed.added {
            board.tracks.push(t.clone());
        }
        for v in &pushed.added_vias {
            board.vias.push(v.clone());
        }
    }

    fn update_shove_board(slot: &mut Option<(Board, CopperIndex)>, base: &Board, pushed: &crate::shove::Pushed) {
        match slot {
            Some((wb, wi)) => {
                Self::apply_shove_to_board(wb, pushed);
                *wi = CopperIndex::build(wb);
            }
            None => {
                let mut wb = base.clone();
                Self::apply_shove_to_board(&mut wb, pushed);
                let wi = CopperIndex::build(&wb);
                *slot = Some((wb, wi));
            }
        }
    }

    /// Forget the cached board of [`Route::effective_board_and_index`].
    pub(crate) fn invalidate_effective(&self) {
        self.shove_cache.invalidate();
    }

    /// `b` with the pending pushes applied and the pending stitching capacitors placed, when
    /// there are any.
    pub(crate) fn effective_board_and_index(&self, b: &Board) -> Option<Arc<(Board, CopperIndex)>> {
        // A board that already holds the capacitors (a pair's or a bus's) is used as it is, and
        // stays out of the cache, which tells boards apart by address.
        if self.step_shoves.is_empty() && self.pending_footprints().all(|f| b.footprints.by_uuid(&f.uuid).is_some()) {
            return None;
        }
        let shove_len = self.step_shoves.len();
        let base_ptr = b as *const Board as usize;
        if let Ok(guard) = self.shove_cache.inner.lock()
            && let Some(entry) = guard.as_ref()
            && entry.shove_len == shove_len
            && (entry.base_ptr == base_ptr || std::ptr::eq(b, &entry.data.0))
        {
            return Some(Arc::clone(&entry.data));
        }
        let mut out = b.clone();
        for (_, pushed) in &self.step_shoves {
            Self::apply_shove_to_board(&mut out, pushed);
        }
        for f in self.pending_footprints() {
            if out.footprints.by_uuid(&f.uuid).is_none() {
                out.footprints.push(f.clone());
            }
        }
        let idx = CopperIndex::build(&out);
        let data = Arc::new((out, idx));
        if let Ok(mut guard) = self.shove_cache.inner.lock() {
            *guard = Some(ShoveCacheEntry { shove_len, base_ptr, data: Arc::clone(&data) });
        }
        Some(data)
    }

    fn coalesced_shove_ops(&self) -> Vec<Op> {
        if self.step_shoves.is_empty() {
            return Vec::new();
        }
        let mut removed_tracks: Vec<String> = Vec::new();
        let mut added_tracks: Vec<Track> = Vec::new();
        let mut removed_vias: Vec<String> = Vec::new();
        let mut added_vias: Vec<Via> = Vec::new();
        for (_, p) in &self.step_shoves {
            for u in &p.removed {
                if let Some(pos) = added_tracks.iter().position(|t| &t.uuid == u) {
                    added_tracks.remove(pos);
                } else if !removed_tracks.contains(u) {
                    removed_tracks.push(u.clone());
                }
            }
            added_tracks.extend(p.added.iter().cloned());
            for u in &p.removed_vias {
                if let Some(pos) = added_vias.iter().position(|v| &v.uuid == u) {
                    added_vias.remove(pos);
                } else if !removed_vias.contains(u) {
                    removed_vias.push(u.clone());
                }
            }
            added_vias.extend(p.added_vias.iter().cloned());
        }
        let mut ops: Vec<Op> = Vec::new();
        ops.extend(removed_tracks.into_iter().map(|uuid| Op::RemoveTrack { uuid }));
        ops.extend(removed_vias.into_iter().map(|uuid| Op::RemoveVia { uuid }));
        ops.extend(added_tracks.into_iter().map(Op::AddTrack));
        ops.extend(added_vias.into_iter().map(Op::AddVia));
        ops
    }
    /// Rule-checked preview of the planned segments from `self.head` to `to`, without mutating `self`.
    pub fn preview_to(&self, b: &Board, idx: &CopperIndex, to: Point) -> Result<Vec<Track>, (Blocker, Point)> {
        let eff = self.effective_board_and_index(b);
        let (b, idx): (&Board, &CopperIndex) = match &eff {
            Some(arc) => (&arc.0, &arc.1),
            None => (b, idx),
        };
        {
            let res = ticad_rules::Resolver::new(b);
            let step_prim = Prim::cap(self.head, to, (self.width / 2).max(1));
            if let Some(blocker) = crate::limits_region::check_permitted_layer(b, &res, self.net, self.layer, self.head, &step_prim) {
                return Err((blocker, self.head));
            }
        }
        if self.settings.conflict_mode == ConflictMode::Walkaround {
            let walked = self.walk_to(b, idx, to, eff.is_none());
            return if walked.reached {
                Ok(walked.tracks)
            } else {
                Err((
                    walked.blocker.unwrap_or_else(|| Blocker {
                        item: None,
                        what: "blocked".into(),
                        required: 0,
                        actual: 0,
                        at: walked.head,
                    }),
                    walked.head,
                ))
            };
        }
        if self.settings.conflict_mode == ConflictMode::HugAndPush {
            let hugged = self.hug_to(b, idx, to, eff.is_none());
            return if hugged.reached {
                Ok(hugged.tracks)
            } else {
                Err((
                    hugged.blocker.unwrap_or_else(|| Blocker {
                        item: None,
                        what: "blocked".into(),
                        required: 0,
                        actual: 0,
                        at: hugged.head,
                    }),
                    hugged.head,
                ))
            };
        }
        let geoms = self.plan_geoms(to);
        if self.settings.conflict_mode == ConflictMode::Ignore {
            return Ok(geoms
                .into_iter()
                .map(|geom| Track {
                    geom,
                    width: self.width,
                    layer: self.layer,
                    net: self.net,
                    locked: false,
                    uuid: String::new(),
                })
                .collect());
        }
        if self.settings.conflict_mode == ConflictMode::Stop {
            let mut out = Vec::with_capacity(geoms.len());
            let mut first_err = None;
            for geom in geoms {
                match geom {
                    TrackGeom::Segment { a, b: seg_b } => {
                        match crate::modes::stop_segment(self, b, idx, a, seg_b) {
                            Ok(pt) => out.push(Track {
                                geom: TrackGeom::Segment { a, b: pt },
                                width: self.width,
                                layer: self.layer,
                                net: self.net,
                                locked: false,
                                uuid: String::new(),
                            }),
                            Err((blocker, furthest)) => {
                                if furthest != a {
                                    out.push(Track {
                                        geom: TrackGeom::Segment { a, b: furthest },
                                        width: self.width,
                                        layer: self.layer,
                                        net: self.net,
                                        locked: false,
                                        uuid: String::new(),
                                    });
                                } else if out.is_empty() {
                                    first_err = Some((blocker, a));
                                }
                                break;
                            }
                        }
                    }
                    TrackGeom::Arc { start, mid, end } => {
                        match crate::modes::stop_arc(self, b, idx, start, mid, end) {
                            Ok((s, m, e)) => out.push(Track {
                                geom: TrackGeom::Arc { start: s, mid: m, end: e },
                                width: self.width,
                                layer: self.layer,
                                net: self.net,
                                locked: false,
                                uuid: String::new(),
                            }),
                            Err((blocker, sub_mid, furthest)) => {
                                if furthest != start {
                                    out.push(Track {
                                        geom: TrackGeom::Arc { start, mid: sub_mid, end: furthest },
                                        width: self.width,
                                        layer: self.layer,
                                        net: self.net,
                                        locked: false,
                                        uuid: String::new(),
                                    });
                                } else if out.is_empty() {
                                    first_err = Some((blocker, start));
                                }
                                break;
                            }
                        }
                    }
                }
            }
            if out.is_empty()
                && let Some(err) = first_err
            {
                return Err(err);
            }
            return Ok(out);
        }
        if self.settings.conflict_mode == ConflictMode::Shove {
            let mut out = Vec::with_capacity(geoms.len());
            let mut sim_tracks = self.tracks.clone();
            let mut sim_board: Option<(Board, CopperIndex)> = None;
            let shove_opts = self.shove_options();
            for geom in geoms {
                match geom {
                    TrackGeom::Segment { a, b: seg_b } => {
                        let (cb, cidx) = match &sim_board {
                            Some((sb, si)) => (sb, si),
                            None => (b, idx),
                        };
                        match crate::neck::plan_segment(self, cb, cidx, a, seg_b) {
                            Ok(segs) => {
                                for seg in segs {
                                    let tr = Track {
                                        geom: TrackGeom::Segment { a: seg.a, b: seg.b },
                                        width: seg.width,
                                        layer: self.layer,
                                        net: self.net,
                                        locked: false,
                                        uuid: String::new(),
                                    };
                                    sim_tracks.push(tr.clone());
                                    out.push(tr);
                                }
                            }
                            Err((blocker, furthest)) => {
                                let tr = Track {
                                    geom: TrackGeom::Segment { a, b: seg_b },
                                    width: self.width,
                                    layer: self.layer,
                                    net: self.net,
                                    locked: false,
                                    uuid: String::new(),
                                };
                                match self.push_aside(cb, &sim_tracks, &self.vias, &tr, shove_opts) {
                                    Ok(pushed) => {
                                        if !pushed.removed.is_empty() || !pushed.removed_vias.is_empty() {
                                            Self::update_shove_board(&mut sim_board, b, &pushed);
                                        }
                                        sim_tracks.push(tr.clone());
                                        out.push(tr);
                                    }
                                    Err(why) => {
                                        return Err((Blocker { what: why, ..blocker }, furthest));
                                    }
                                }
                            }
                        }
                    }
                    TrackGeom::Arc { start, mid, end } => {
                        let (cb, cidx) = match &sim_board {
                            Some((sb, si)) => (sb, si),
                            None => (b, idx),
                        };
                        self.check_arc(cb, cidx, start, mid, end)?;
                        let tr = Track {
                            geom,
                            width: self.width,
                            layer: self.layer,
                            net: self.net,
                            locked: false,
                            uuid: String::new(),
                        };
                        sim_tracks.push(tr.clone());
                        out.push(tr);
                    }
                }
            }
            return Ok(out);
        }
        let mut out = Vec::with_capacity(geoms.len());
        for geom in geoms {
            match geom {
                TrackGeom::Segment { a, b: seg_b } => {
                    for seg in crate::neck::plan_segment(self, b, idx, a, seg_b)? {
                        out.push(Track {
                            geom: TrackGeom::Segment { a: seg.a, b: seg.b },
                            width: seg.width,
                            layer: self.layer,
                            net: self.net,
                            locked: false,
                            uuid: String::new(),
                        });
                    }
                }
                TrackGeom::Arc { start, mid, end } => {
                    self.check_arc(b, idx, start, mid, end)?;
                    out.push(Track {
                        geom,
                        width: self.width,
                        layer: self.layer,
                        net: self.net,
                        locked: false,
                        uuid: String::new(),
                    });
                }
            }
        }
        Ok(out)
    }

    /// Rule-checked preview using the attached [`Snapshot`].
    pub fn preview(&self, to: Point) -> Result<Vec<Track>, (Blocker, Point)> {
        let snap = self.snapshot.as_ref().expect("Route::preview requires a snapshot (use Route::begin_on)");
        let idx = snap.index().expect("snapshot has copper index");
        self.preview_to(&snap.board, idx, to)
    }

    /// Extend the route to `to` using the session's step planner (`settings.corner_style` and
    /// `settings.posture`), checking every segment against the design rules.
    pub fn step_to(&mut self, b: &Board, idx: &CopperIndex, to: Point) -> Outcome {
        self.last_step_violations.clear();
        let eff = self.effective_board_and_index(b);
        let (b, idx): (&Board, &CopperIndex) = match &eff {
            Some(arc) => (&arc.0, &arc.1),
            None => (b, idx),
        };
        {
            let res = ticad_rules::Resolver::new(b);
            let step_prim = Prim::cap(self.head, to, (self.width / 2).max(1));
            if let Some(blocker) = crate::limits_region::check_permitted_layer(b, &res, self.net, self.layer, self.head, &step_prim) {
                return Outcome::Rejected { blocker, furthest: self.head };
            }
        }
        if self.settings.conflict_mode == ConflictMode::Walkaround {
            let walked = self.walk_to(b, idx, to, eff.is_none());
            return if walked.reached {
                for tr in walked.tracks {
                    let next_head = match tr.geom {
                        TrackGeom::Segment { b, .. } => b,
                        TrackGeom::Arc { end, .. } => end,
                    };
                    self.tracks.push(tr);
                    self.steps.push((false, self.head, self.layer));
                    self.head = next_head;
                }
                self.finish_accepted_step(b, idx);
                Outcome::Accepted {
                    head: self.head,
                    reached_pad: self.pad_at(b, self.head),
                }
            } else {
                Outcome::Rejected {
                    blocker: walked.blocker.unwrap_or_else(|| Blocker {
                        item: None,
                        what: "blocked".into(),
                        required: 0,
                        actual: 0,
                        at: walked.head,
                    }),
                    furthest: walked.head,
                }
            };
        }
        if self.settings.conflict_mode == ConflictMode::HugAndPush {
            let hugged = self.hug_to(b, idx, to, eff.is_none());
            return if hugged.reached {
                let step_base = self.steps.len();
                for pushed in hugged.shoves {
                    if !pushed.removed.is_empty() || !pushed.removed_vias.is_empty() {
                        self.step_shoves.push((step_base, pushed));
                        self.shove_cache.invalidate();
                    }
                }
                for tr in hugged.tracks {
                    let next_head = match tr.geom {
                        TrackGeom::Segment { b, .. } => b,
                        TrackGeom::Arc { end, .. } => end,
                    };
                    self.tracks.push(tr);
                    self.steps.push((false, self.head, self.layer));
                    self.head = next_head;
                }
                self.finish_accepted_step(b, idx);
                Outcome::Accepted {
                    head: self.head,
                    reached_pad: self.pad_at(b, self.head),
                }
            } else {
                Outcome::Rejected {
                    blocker: hugged.blocker.unwrap_or_else(|| Blocker {
                        item: None,
                        what: "blocked".into(),
                        required: 0,
                        actual: 0,
                        at: hugged.head,
                    }),
                    furthest: hugged.head,
                }
            };
        }
        let geoms = self.plan_geoms(to);
        if geoms.is_empty() {
            return Outcome::Accepted { head: self.head, reached_pad: self.pad_at(b, to) };
        }
        if self.settings.conflict_mode == ConflictMode::Ignore {
            for geom in geoms {
                let prim = self.geom_prim(&geom);
                let vios = crate::modes::check_all_violations(self, b, idx, &prim, &[self.layer], false);
                let step_idx = self.steps.len();
                for v in vios {
                    self.last_step_violations.push(v.clone());
                    self.step_violations.push((step_idx, v));
                }
                let next_head = match geom {
                    TrackGeom::Segment { b: seg_b, .. } => seg_b,
                    TrackGeom::Arc { end, .. } => end,
                };
                self.tracks.push(Track {
                    geom,
                    width: self.width,
                    layer: self.layer,
                    net: self.net,
                    locked: false,
                    uuid: new_uuid(),
                });
                self.steps.push((false, self.head, self.layer));
                self.head = next_head;
            }
            self.refresh_sizes(b);
            self.on_fixed_point();
            return Outcome::Accepted { head: self.head, reached_pad: self.pad_at(b, self.head) };
        }
        if self.settings.conflict_mode == ConflictMode::Shove {
            let mark = self.pending_len();
            let shove_opts = self.shove_options();
            let mut work_board: Option<(Board, CopperIndex)> = None;
            for geom in geoms {
                match geom {
                    TrackGeom::Segment { a, b: seg_b } => {
                        let (cb, cidx) = match &work_board {
                            Some((wb, wi)) => (wb, wi),
                            None => (b, idx),
                        };
                        match crate::neck::plan_segment(self, cb, cidx, a, seg_b) {
                            Ok(segs) => {
                                for seg in segs {
                                    self.tracks.push(Track {
                                        geom: TrackGeom::Segment { a: seg.a, b: seg.b },
                                        width: seg.width,
                                        layer: self.layer,
                                        net: self.net,
                                        locked: false,
                                        uuid: new_uuid(),
                                    });
                                    self.steps.push((false, self.head, self.layer));
                                    self.head = seg.b;
                                }
                            }
                            Err((blocker, furthest)) => {
                                let seg = Track {
                                    geom: TrackGeom::Segment { a, b: seg_b },
                                    width: self.width,
                                    layer: self.layer,
                                    net: self.net,
                                    locked: false,
                                    uuid: new_uuid(),
                                };
                                match self.push_aside(cb, &self.tracks, &self.vias, &seg, shove_opts) {
                                    Ok(pushed) => {
                                        if !pushed.removed.is_empty() || !pushed.removed_vias.is_empty() {
                                            Self::update_shove_board(&mut work_board, b, &pushed);
                                            self.step_shoves.push((self.steps.len(), pushed));
                                            self.shove_cache.invalidate();
                                        }
                                        self.tracks.push(seg);
                                        self.steps.push((false, self.head, self.layer));
                                        self.head = seg_b;
                                    }
                                    Err(why) => {
                                        self.undo(self.pending_len() - mark);
                                        return Outcome::Rejected {
                                            blocker: Blocker { what: why, ..blocker },
                                            furthest,
                                        };
                                    }
                                }
                            }
                        }
                    }
                    TrackGeom::Arc { start, mid, end } => {
                        let (cb, cidx) = match &work_board {
                            Some((wb, wi)) => (wb, wi),
                            None => (b, idx),
                        };
                        if let Err((blocker, furthest)) = self.check_arc(cb, cidx, start, mid, end) {
                            self.undo(self.pending_len() - mark);
                            return Outcome::Rejected { blocker, furthest };
                        }
                        self.tracks.push(Track {
                            geom,
                            width: self.width,
                            layer: self.layer,
                            net: self.net,
                            locked: false,
                            uuid: new_uuid(),
                        });
                        self.steps.push((false, self.head, self.layer));
                        self.head = end;
                    }
                }
            }
            let final_b = work_board.as_ref().map(|(wb, _)| wb).unwrap_or(b);
            self.refresh_sizes(final_b);
            self.on_fixed_point();
            return Outcome::Accepted { head: self.head, reached_pad: self.pad_at(final_b, self.head) };
        }
        if self.settings.conflict_mode == ConflictMode::Stop {
            let mark = self.pending_len();
            let mut blocked: Option<(Blocker, Point)> = None;
            for geom in geoms {
                match geom {
                    TrackGeom::Segment { a, b: seg_b } => {
                        match crate::modes::stop_segment(self, b, idx, a, seg_b) {
                            Ok(pt) => {
                                self.tracks.push(Track {
                                    geom: TrackGeom::Segment { a, b: pt },
                                    width: self.width,
                                    layer: self.layer,
                                    net: self.net,
                                    locked: false,
                                    uuid: new_uuid(),
                                });
                                self.steps.push((false, self.head, self.layer));
                                self.head = pt;
                            }
                            Err((blocker, furthest)) => {
                                if furthest != a {
                                    self.tracks.push(Track {
                                        geom: TrackGeom::Segment { a, b: furthest },
                                        width: self.width,
                                        layer: self.layer,
                                        net: self.net,
                                        locked: false,
                                        uuid: new_uuid(),
                                    });
                                    self.steps.push((false, self.head, self.layer));
                                    self.head = furthest;
                                } else {
                                    blocked = Some((blocker, a));
                                }
                                break;
                            }
                        }
                    }
                    TrackGeom::Arc { start, mid, end } => {
                        match crate::modes::stop_arc(self, b, idx, start, mid, end) {
                            Ok((s, m, e)) => {
                                self.tracks.push(Track {
                                    geom: TrackGeom::Arc { start: s, mid: m, end: e },
                                    width: self.width,
                                    layer: self.layer,
                                    net: self.net,
                                    locked: false,
                                    uuid: new_uuid(),
                                });
                                self.steps.push((false, self.head, self.layer));
                                self.head = e;
                            }
                            Err((blocker, sub_mid, furthest)) => {
                                if furthest != start {
                                    self.tracks.push(Track {
                                        geom: TrackGeom::Arc { start, mid: sub_mid, end: furthest },
                                        width: self.width,
                                        layer: self.layer,
                                        net: self.net,
                                        locked: false,
                                        uuid: new_uuid(),
                                    });
                                    self.steps.push((false, self.head, self.layer));
                                    self.head = furthest;
                                } else {
                                    blocked = Some((blocker, start));
                                }
                                break;
                            }
                        }
                    }
                }
            }
            if self.pending_len() == mark
                && let Some((blocker, furthest)) = blocked
            {
                return Outcome::Rejected { blocker, furthest };
            }
            self.refresh_sizes(b);
            self.finish_accepted_step(b, idx);
            return Outcome::Accepted { head: self.head, reached_pad: self.pad_at(b, self.head) };
        }
        let mark = self.pending_len();
        for geom in geoms {
            match geom {
                TrackGeom::Segment { a, b: seg_b } => {
                    let segs = match crate::neck::plan_segment(self, b, idx, a, seg_b) {
                        Ok(s) => s,
                        Err((blocker, furthest)) => {
                            self.undo(self.pending_len() - mark);
                            return Outcome::Rejected { blocker, furthest };
                        }
                    };
                    for seg in segs {
                        self.tracks.push(Track {
                            geom: TrackGeom::Segment { a: seg.a, b: seg.b },
                            width: seg.width,
                            layer: self.layer,
                            net: self.net,
                            locked: false,
                            uuid: new_uuid(),
                        });
                        self.steps.push((false, self.head, self.layer));
                        self.head = seg.b;
                    }
                }
                TrackGeom::Arc { start, mid, end } => {
                    if let Err((blocker, furthest)) = self.check_arc(b, idx, start, mid, end) {
                        self.undo(self.pending_len() - mark);
                        return Outcome::Rejected { blocker, furthest };
                    }
                    self.tracks.push(Track {
                        geom,
                        width: self.width,
                        layer: self.layer,
                        net: self.net,
                        locked: false,
                        uuid: new_uuid(),
                    });
                    self.steps.push((false, self.head, self.layer));
                    self.head = end;
                }
            }
        }
        self.refresh_sizes(b);
        self.finish_accepted_step(b, idx);
        Outcome::Accepted { head: self.head, reached_pad: self.pad_at(b, self.head) }
    }

    /// [`Route::step_to`] using the attached [`Snapshot`].
    pub fn step(&mut self, to: Point) -> Outcome {
        let snap = self.snapshot.clone().expect("Route::step requires a snapshot (use Route::begin_on)");
        let idx = snap.index().expect("snapshot has copper index");
        self.step_to(&snap.board, idx, to)
    }

    /// Follow `item` (board edge, flex outline, or existing route) at `offset` from `self.head`
    /// to the projection of `cursor` onto the offset curve, checking every generated segment and
    /// arc against the design rules.
    pub fn follow(&mut self, b: &Board, idx: &CopperIndex, item: &str, offset: Nm, cursor: Point) -> Result<Outcome, RouteError> {
        let eff = self.effective_board_and_index(b);
        let (b, idx): (&Board, &CopperIndex) = match &eff {
            Some(arc) => (&arc.0, &arc.1),
            None => (b, idx),
        };
        let pending = crate::walk::Pending::from_route(self);
        let followed = crate::contour::follow_board(b, &pending, self.head, cursor, item, offset, &self.settings)?;
        if followed.tracks.is_empty() {
            return Ok(Outcome::Accepted {
                head: self.head,
                reached_pad: self.pad_at(b, self.head),
            });
        }
        let mark = self.pending_len();
        for tr in followed.tracks {
            let check = match tr.geom {
                TrackGeom::Segment { a, b: seg_b } => self.check_segment(b, idx, a, seg_b),
                TrackGeom::Arc { start, mid, end } => self.check_arc(b, idx, start, mid, end),
            };
            if let Err((blocker, furthest)) = check {
                self.undo(self.pending_len() - mark);
                return Ok(Outcome::Rejected { blocker, furthest });
            }
            let next_head = tr.endpoints().1;
            self.tracks.push(tr);
            self.steps.push((false, self.head, self.layer));
            self.head = next_head;
        }
        self.refresh_sizes(b);
        Ok(Outcome::Accepted {
            head: self.head,
            reached_pad: self.pad_at(b, self.head),
        })
    }

    /// Try to extend the route with a straight segment to `to`.
    pub fn to(&mut self, b: &Board, idx: &CopperIndex, to: Point) -> Outcome {
        self.last_step_violations.clear();
        if to == self.head {
            return Outcome::Accepted { head: self.head, reached_pad: self.pad_at(b, to) };
        }
        let eff = self.effective_board_and_index(b);
        let (b, idx): (&Board, &CopperIndex) = match &eff {
            Some(arc) => (&arc.0, &arc.1),
            None => (b, idx),
        };
        {
            let res = ticad_rules::Resolver::new(b);
            let step_prim = Prim::cap(self.head, to, (self.width / 2).max(1));
            if let Some(blocker) = crate::limits_region::check_permitted_layer(b, &res, self.net, self.layer, self.head, &step_prim) {
                return Outcome::Rejected { blocker, furthest: self.head };
            }
        }
        if self.settings.conflict_mode == ConflictMode::Ignore {
            let prim = Prim::cap(self.head, to, self.width / 2);
            let vios = crate::modes::check_all_violations(self, b, idx, &prim, &[self.layer], false);
            let step_idx = self.steps.len();
            for v in vios {
                self.last_step_violations.push(v.clone());
                self.step_violations.push((step_idx, v));
            }
            self.tracks.push(Track {
                geom: TrackGeom::Segment { a: self.head, b: to },
                width: self.width,
                layer: self.layer,
                net: self.net,
                locked: false,
                uuid: new_uuid(),
            });
            self.steps.push((false, self.head, self.layer));
            self.head = to;
            self.on_fixed_point();
            return Outcome::Accepted { head: to, reached_pad: self.pad_at(b, to) };
        }
        if self.settings.conflict_mode == ConflictMode::Stop {
            return match crate::modes::stop_segment(self, b, idx, self.head, to) {
                Ok(pt) => {
                    self.tracks.push(Track {
                        geom: TrackGeom::Segment { a: self.head, b: pt },
                        width: self.width,
                        layer: self.layer,
                        net: self.net,
                        locked: false,
                        uuid: new_uuid(),
                    });
                    self.steps.push((false, self.head, self.layer));
                    self.head = pt;
                    self.finish_accepted_step(b, idx);
                    Outcome::Accepted { head: pt, reached_pad: self.pad_at(b, pt) }
                }
                Err((blocker, furthest)) => {
                    if furthest != self.head {
                        self.tracks.push(Track {
                            geom: TrackGeom::Segment { a: self.head, b: furthest },
                            width: self.width,
                            layer: self.layer,
                            net: self.net,
                            locked: false,
                            uuid: new_uuid(),
                        });
                        self.steps.push((false, self.head, self.layer));
                        self.head = furthest;
                        self.finish_accepted_step(b, idx);
                        Outcome::Accepted { head: furthest, reached_pad: self.pad_at(b, furthest) }
                    } else {
                        Outcome::Rejected { blocker, furthest }
                    }
                }
            };
        }
        if self.settings.conflict_mode == ConflictMode::Shove {
            return match crate::neck::plan_segment(self, b, idx, self.head, to) {
                Ok(segs) => {
                    for seg in segs {
                        self.tracks.push(Track { geom: TrackGeom::Segment { a: seg.a, b: seg.b }, width: seg.width, layer: self.layer, net: self.net, locked: false, uuid: new_uuid() });
                        self.steps.push((false, self.head, self.layer));
                        self.head = seg.b;
                    }
                    self.finish_accepted_step(b, idx);
                    Outcome::Accepted { head: to, reached_pad: self.pad_at(b, to) }
                }
                Err((blocker, furthest)) => {
                    let seg = Track {
                        geom: TrackGeom::Segment { a: self.head, b: to },
                        width: self.width,
                        layer: self.layer,
                        net: self.net,
                        locked: false,
                        uuid: new_uuid(),
                    };
                    match self.push_aside(b, &self.tracks, &self.vias, &seg, self.shove_options()) {
                        Ok(pushed) => {
                            let reached = if !pushed.removed.is_empty() || !pushed.removed_vias.is_empty() {
                                let mut eb = b.clone();
                                Self::apply_shove_to_board(&mut eb, &pushed);
                                self.step_shoves.push((self.steps.len(), pushed));
                                self.shove_cache.invalidate();
                                self.pad_at(&eb, to)
                            } else {
                                self.pad_at(b, to)
                            };
                            self.tracks.push(seg);
                            self.steps.push((false, self.head, self.layer));
                            self.head = to;
                            self.finish_accepted_step(b, idx);
                            Outcome::Accepted { head: to, reached_pad: reached }
                        }
                        Err(why) => Outcome::Rejected {
                            blocker: Blocker { what: why, ..blocker },
                            furthest,
                        },
                    }
                }
            };
        }
        let segs = match crate::neck::plan_segment(self, b, idx, self.head, to) {
            Ok(s) => s,
            Err((blocker, furthest)) => return Outcome::Rejected { blocker, furthest },
        };
        for seg in segs {
            self.tracks.push(Track { geom: TrackGeom::Segment { a: seg.a, b: seg.b }, width: seg.width, layer: self.layer, net: self.net, locked: false, uuid: new_uuid() });
            self.steps.push((false, self.head, self.layer));
            self.head = seg.b;
        }
        self.refresh_sizes(b);
        self.finish_accepted_step(b, idx);
        Outcome::Accepted { head: to, reached_pad: self.pad_at(b, to) }
    }

    /// Place a via (or microvia chain when the span needs more than one microvia) at the head
    /// and switch to `layer`.
    pub fn via(&mut self, b: &Board, idx: &CopperIndex, layer: LayerId) -> Outcome {
        let eff = self.effective_board_and_index(b);
        let (b, idx): (&Board, &CopperIndex) = match &eff {
            Some(arc) => (&arc.0, &arc.1),
            None => (b, idx),
        };
        {
            let res = ticad_rules::Resolver::new(b);
            let via_prim = Prim::cap(self.head, self.head, 1);
            if let Some(blocker) = crate::limits_region::check_permitted_layer(b, &res, self.net, layer, self.head, &via_prim) {
                return Outcome::Rejected { blocker, furthest: self.head };
            }
        }
        if let Some(style) = crate::microvia::needs_microvia_chain_with_kind(
            b,
            self.layer,
            layer,
            self.settings.via_kind,
        ) {
            let step = self.steps.len();
            let out = self.place_microvia_chain(b, idx, layer, style);
            if matches!(out, Outcome::Accepted { .. }) {
                crate::return_via::add_return_path(self, b, idx, step, &[], None);
            }
            return out;
        }
        let mut pad = match crate::via::via_for_board_with_kind(
            b,
            self.net,
            self.layer,
            layer,
            self.head,
            self.settings.via_kind,
        ) {
            Ok(p) => p,
            Err(e) => {
                return Outcome::Rejected {
                    blocker: Blocker { item: None, what: e.0, required: 0, actual: 0, at: self.head },
                    furthest: self.head,
                };
            }
        };
        if let ViaChoice::Fixed { size, drill } = self.settings.via_choice {
            pad.size = size;
            pad.drill = drill;
        }
        let mut via = pad.to_via(self.head, self.net, new_uuid());
        let vip_hits = match self.check_via_candidate_hits(b, idx, &via, &[]) {
            Ok(hits) => hits,
            Err(blocker) => {
                let via_layers = pad.span_layers(&b.copper_stack());
                let furthest = crate::layer_change::nearest_legal_via_point(self, b, idx, &pad, &via_layers);
                return Outcome::Rejected { blocker, furthest };
            }
        };
        let res = ticad_rules::Resolver::new(b);
        crate::via_in_pad::apply_via_in_pad_protection(
            b,
            &mut via,
            &vip_hits,
            &res,
            self.settings.via_in_pad_fill,
        );
        self.vias.push(via);
        self.steps.push((true, self.head, self.layer));
        self.layer = layer;
        self.refresh_sizes(b);
        self.on_fixed_point();
        crate::return_via::add_return_path(self, b, idx, self.steps.len() - 1, &[], None);
        Outcome::Accepted { head: self.head, reached_pad: self.pad_at(b, self.head) }
    }

    fn is_microvia_span(b: &Board, stack: &[LayerId], layers: (LayerId, LayerId)) -> bool {
        let pos = |l: LayerId| stack.iter().position(|&x| x == l);
        let uid_of = |id: LayerId| {
            let name = b.layer_name(id);
            b.stack
                .layers
                .iter()
                .find(|l| l.kind == ticad_model::stack::StackKind::Copper && l.name == name)
                .map(|l| l.uid)
        };
        let (Some(u0), Some(u1)) = (uid_of(layers.0), uid_of(layers.1)) else {
            return false;
        };
        if b.stack.spans_between(u0, u1).iter().any(|s| {
            matches!(
                s.kind,
                ticad_model::stack::ViaKind::Micro
                    | ticad_model::stack::ViaKind::StackedMicro
                    | ticad_model::stack::ViaKind::StaggeredMicro
            )
        }) {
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
            if !matches!(
                s.kind,
                ticad_model::stack::ViaKind::StackedMicro
                    | ticad_model::stack::ViaKind::StaggeredMicro
            ) {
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

    fn via_dielectric_disjoint(
        b: &Board,
        stack: &[LayerId],
        a: (LayerId, LayerId),
        c: (LayerId, LayerId),
        same_net: bool,
    ) -> bool {
        let pos = |l: LayerId| stack.iter().position(|&x| x == l);
        let (Some(a0), Some(a1), Some(c0), Some(c1)) = (pos(a.0), pos(a.1), pos(c.0), pos(c.1)) else {
            return false;
        };
        let (alo, ahi) = (a0.min(a1), a0.max(a1));
        let (clo, chi) = (c0.min(c1), c0.max(c1));
        if ahi < clo || chi < alo {
            return true;
        }
        (ahi == clo || chi == alo)
            && same_net
            && Self::is_microvia_span(b, stack, a)
            && Self::is_microvia_span(b, stack, c)
    }

    /// Place a named single-via structure at the head and switch to `layer`.
    pub fn via_structure(
        &mut self,
        b: &Board,
        idx: &CopperIndex,
        layer: LayerId,
        structure_name: &str,
    ) -> Outcome {
        let eff = self.effective_board_and_index(b);
        let (b, idx): (&Board, &CopperIndex) = match &eff {
            Some(arc) => (&arc.0, &arc.1),
            None => (b, idx),
        };
        crate::via_structure::place_single_via_structure(self, b, idx, layer, structure_name)
    }

    pub(crate) fn push_structure_batch(
        &mut self,
        b: &Board,
        tracks: Vec<Track>,
        vias: Vec<Via>,
        zones: Vec<ticad_model::Zone>,
        group: Option<ticad_model::group::Group>,
        layer: LayerId,
    ) {
        let step_idx = self.steps.len();
        let n_tracks = tracks.len();
        let n_vias = vias.len();
        let n_zones = zones.len();
        self.tracks.extend(tracks);
        self.vias.extend(vias);
        self.zones.extend(zones);
        let n_groups = usize::from(group.is_some());
        self.groups.extend(group);
        self.steps.push((true, self.head, self.layer));
        self.chain_batches.push((step_idx, n_tracks, n_vias, n_zones, n_groups));
        self.layer = layer;
        self.refresh_sizes(b);
        self.on_fixed_point();
    }

    fn check_via_candidate_hits(
        &self,
        b: &Board,
        idx: &CopperIndex,
        via: &Via,
        extra_vias: &[Via],
    ) -> Result<Vec<crate::via_in_pad::ViaInPadHit>, Blocker> {
        self.check_via_candidate_hits_for_net(b, idx, via, self.net, extra_vias)
    }

    pub(crate) fn check_via_candidate_hits_for_net(
        &self,
        b: &Board,
        idx: &CopperIndex,
        via: &Via,
        net: NetId,
        extra_vias: &[Via],
    ) -> Result<Vec<crate::via_in_pad::ViaInPadHit>, Blocker> {
        let stack = b.copper_stack();
        let via_layers = crate::via::span_layers_of(&stack, via.layers);
        let prim = Prim::cap(via.pos, via.pos, via.size / 2);
        let res = ticad_rules::Resolver::new(b);
        if let Some(blocker) = crate::limits_net::check_via_limit(b, &res, net, &self.vias, via.pos, &prim) {
            return Err(blocker);
        }
        if let Some(blocker) = self.check_item_for_net(b, idx, net, (&prim, &prim), &via_layers, true) {
            return Err(blocker);
        }
        let vip_hits = crate::via_in_pad::check_via_in_pad(b, idx, via, &res)?;
        let min_h2h = b.rules.min_hole_to_hole as f64;
        let hp = P::from(via.pos);
        for (it, a, c, r) in ticad_drc::holes(b) {
            let d = ticad_geom::prim::pt_seg(hp, a, c) - r - via.drill as f64 / 2.0;
            if d < min_h2h - ticad_drc::DRC_EPSILON && d > -(r + via.drill as f64) {
                let (same, disjoint) = match it {
                    ItemRef::Via(i) => {
                        let bv = &b.vias[i as usize];
                        let same = bv.net == net;
                        (same, Self::via_dielectric_disjoint(b, &stack, bv.layers, via.layers, same))
                    }
                    _ => (false, false),
                };
                if (!same || d < 0.0) && !disjoint {
                    return Err(Blocker {
                        item: Some(it),
                        what: format!("hole of {}", ticad_drc::describe(b, it)),
                        required: min_h2h as Nm,
                        actual: d.max(0.0) as Nm,
                        at: via.pos,
                    });
                }
            }
        }
        for pv in self.vias.iter().chain(extra_vias.iter()) {
            let same = pv.net == net;
            if Self::via_dielectric_disjoint(b, &stack, pv.layers, via.layers, same) {
                continue;
            }
            let vp = P::from(pv.pos);
            let r = pv.drill as f64 / 2.0;
            let d = ticad_geom::prim::pt_seg(hp, vp, vp) - r - via.drill as f64 / 2.0;
            if d < 0.0 || (!same && d < min_h2h - ticad_drc::DRC_EPSILON) {
                return Err(Blocker {
                    item: None,
                    what: "pending via hole".into(),
                    required: if same { 0 } else { min_h2h as Nm },
                    actual: d.max(0.0) as Nm,
                    at: via.pos,
                });
            }
        }
        Ok(vip_hits)
    }

    fn place_microvia_chain(
        &mut self,
        b: &Board,
        idx: &CopperIndex,
        layer: LayerId,
        style: crate::microvia::MicroviaStyle,
    ) -> Outcome {
        let offset = match style {
            crate::microvia::MicroviaStyle::Stacked => Point::ZERO,
            crate::microvia::MicroviaStyle::Staggered => {
                crate::microvia::default_stagger_offset(b, self.net, self.head)
            }
        };
        let mut chain = match crate::microvia::microvia_chain_board(b, self.net, self.layer, layer, self.head, style, offset) {
            Ok(c) => c,
            Err(e) => {
                return Outcome::Rejected {
                    blocker: Blocker { item: None, what: e.0, required: 0, actual: 0, at: self.head },
                    furthest: self.head,
                };
            }
        };
        if let ViaChoice::Fixed { size, drill } = self.settings.via_choice {
            for v in &mut chain.vias {
                v.size = size;
                v.drill = drill;
            }
        }
        let mut hits_per_via = Vec::with_capacity(chain.vias.len());
        for (i, via) in chain.vias.iter().enumerate() {
            match self.check_via_candidate_hits(b, idx, via, &chain.vias[..i]) {
                Ok(hits) => hits_per_via.push(hits),
                Err(blocker) => return Outcome::Rejected { blocker, furthest: self.head },
            }
        }
        let res = ticad_rules::Resolver::new(b);
        for (via, hits) in chain.vias.iter_mut().zip(hits_per_via.iter()) {
            crate::via_in_pad::apply_via_in_pad_protection(
                b,
                via,
                hits,
                &res,
                self.settings.via_in_pad_fill,
            );
        }
        for t in &chain.tracks {
            let (a, c) = t.endpoints();
            let prim = Prim::cap(a, c, t.width / 2);
            if let Some(blocker) = self.check_item(b, idx, &prim, &[t.layer], false) {
                return Outcome::Rejected { blocker, furthest: self.head };
            }
        }
        let step_idx = self.steps.len();
        let n_tracks = chain.tracks.len();
        let n_vias = chain.vias.len();
        self.tracks.extend(chain.tracks);
        self.vias.extend(chain.vias);
        self.groups.push(chain.group);
        self.steps.push((true, self.head, self.layer));
        self.chain_batches.push((step_idx, n_tracks, n_vias, 0, 1));
        self.head = chain.end_pos;
        self.layer = layer;
        self.refresh_sizes(b);
        self.on_fixed_point();
        Outcome::Accepted { head: self.head, reached_pad: self.pad_at(b, self.head) }
    }

    /// [`Route::via`] using the attached [`Snapshot`].
    pub fn via_on_snapshot(&mut self, layer: LayerId) -> Outcome {
        let snap = self.snapshot.clone().expect("Route::via_on_snapshot requires a snapshot (use Route::begin_on)");
        let idx = snap.index().expect("snapshot has copper index");
        self.via(&snap.board, idx, layer)
    }

    /// Pending vias of the via steps after step `step`: one each, or as many as its chain or
    /// structure placed.
    pub(crate) fn vias_after_step(&self, step: usize) -> usize {
        (step + 1..self.steps.len())
            .filter(|&s| self.steps[s].0)
            .map(|s| self.chain_batches.iter().find(|c| c.0 == s).map_or(1, |c| c.2))
            .sum()
    }

    pub fn undo(&mut self, n: usize) -> usize {
        self.last_step_violations.clear();
        let mut k = 0;
        while k < n {
            let step_idx = self.steps.len().saturating_sub(1);
            let Some((is_via, head, layer)) = self.steps.pop() else { break };
            // First, so that the via removal below takes the signal via.
            self.drop_return_path(step_idx);
            if self.chain_batches.last().is_some_and(|&(idx, ..)| idx == step_idx) {
                let (_, nt, nv, nz, ng) = self.chain_batches.pop().unwrap();
                self.tracks.truncate(self.tracks.len().saturating_sub(nt));
                self.vias.truncate(self.vias.len().saturating_sub(nv));
                self.zones.truncate(self.zones.len().saturating_sub(nz));
                self.groups.truncate(self.groups.len().saturating_sub(ng));
            } else if is_via {
                self.vias.pop();
            } else {
                self.tracks.pop();
            }
            self.head = head;
            self.layer = layer;
            k += 1;
        }
        let keep = self.steps.len();
        self.step_violations.retain(|(idx, _)| *idx < keep);
        if k > 0 {
            self.on_fixed_point();
        }
        let prev_shoves = self.step_shoves.len();
        self.step_shoves.retain(|(idx, _)| *idx < keep);
        if self.step_shoves.len() != prev_shoves {
            self.shove_cache.invalidate();
        }
        // The pair width of a single leg is per layer, which the undone steps may have changed.
        if k > 0
            && self.leg.is_some()
            && let Some(snap) = self.snapshot.clone()
        {
            self.refresh_sizes(&snap.board);
        }
        k
    }

    /// Same-net or net-tie-connected pad whose copper contains `p` on the current layer.
    pub fn pad_at(&self, b: &Board, p: Point) -> Option<String> {
        for (fi, f) in b.footprints.iter().enumerate() {
            for (pi, pad) in f.pads.iter().enumerate() {
                let connectable = pad.net == self.net
                    || crate::net_tie::pad_connectable_from(b, fi, pi, self.net);
                if !connectable || !pad.layers.contains(self.layer) {
                    continue;
                }
                let pr = ticad_geom::index::pad_prims(pad);
                let pp = P::from(p);
                if pr.iter().any(|x| gap(x, &Prim::Cap { a: pp, b: pp, r: 0.0 }) <= 0.0) {
                    return Some(format!("{}.{}", f.reference, pad.number));
                }
            }
        }
        None
    }

    pub(crate) fn net_endpoints(&self) -> Option<&crate::endpoints::NetEndpoints> {
        self.net_endpoints.as_ref()
    }

    /// Snap the end of the route to the nearest unconnected pad or track of the same net on the
    /// active layer within `snap_radius` of `cursor` (REQ_RTE_024).
    pub fn snap_end(&self, cursor: Point, snap_radius: Nm) -> Option<crate::endpoints::SnapTarget> {
        let snap = self.snapshot.as_ref()?;
        let idx = snap.index()?;
        self.snap_end_on(&snap.board, idx, self.head, cursor, snap_radius)
    }

    /// [`Route::snap_end`] against an explicit board and copper index.
    pub fn snap_end_on(
        &self,
        b: &Board,
        idx: &CopperIndex,
        head: Point,
        cursor: Point,
        snap_radius: Nm,
    ) -> Option<crate::endpoints::SnapTarget> {
        let eff = self.effective_board_and_index(b);
        let (b, idx): (&Board, &CopperIndex) = match &eff {
            Some(arc) => (&arc.0, &arc.1),
            None => (b, idx),
        };
        crate::endpoints::snap_end(self, b, idx, head, cursor, snap_radius)
    }

    /// Remaining ratsnest connection from `self.head` to the nearest unconnected item of the
    /// active net (REQ_RTE_025).
    pub fn head_ratsnest(&self) -> Option<crate::endpoints::HeadRatsnest> {
        let snap = self.snapshot.as_ref()?;
        let idx = snap.index()?;
        self.head_ratsnest_on(&snap.board, idx)
    }

    /// [`Route::head_ratsnest`] against an explicit board and copper index.
    pub fn head_ratsnest_on(&self, b: &Board, idx: &CopperIndex) -> Option<crate::endpoints::HeadRatsnest> {
        let eff = self.effective_board_and_index(b);
        let (b, idx): (&Board, &CopperIndex) = match &eff {
            Some(arc) => (&arc.0, &arc.1),
            None => (b, idx),
        };
        crate::endpoints::head_ratsnest(self, b, idx)
    }

    /// Ops that commit the pending route (including any start track split and automatic loop removal).
    pub fn commit_ops(&self) -> Vec<Op> {
        let mut ops = self.coalesced_shove_ops();
        let loop_removals = if let Some(snap) = &self.snapshot {
            let eff = self.effective_board_and_index(&snap.board);
            let b: &Board = match &eff {
                Some(arc) => &arc.0,
                None => &snap.board,
            };
            crate::loops::redundant_ops(b, self, self.start_split.as_ref())
        } else {
            Vec::new()
        };
        let removed_uuids: Vec<&str> = loop_removals
            .iter()
            .filter_map(|op| match op {
                Op::RemoveTrack { uuid } => Some(uuid.as_str()),
                _ => None,
            })
            .collect();

        if (!self.tracks.is_empty() || !self.vias.is_empty())
            && let Some(split) = &self.start_split
        {
            ops.push(Op::RemoveTrack { uuid: split.remove_uuid.clone() });
            for part in &split.parts {
                if !removed_uuids.contains(&part.uuid.as_str()) {
                    ops.push(Op::AddTrack(part.clone()));
                }
            }
        }
        ops.extend(self.tracks.iter().cloned().map(Op::AddTrack));
        ops.extend(self.vias.iter().cloned().map(Op::AddVia));
        ops.extend(self.zones.iter().cloned().map(|z| Op::Add(ticad_model::item::Item::Zone(z))));
        ops.extend(self.groups.iter().cloned().map(|g| Op::Add(ticad_model::item::Item::Group(g))));
        ops.extend(self.pending_footprints().cloned().map(|f| Op::Add(ticad_model::item::Item::Footprint(f))));
        ops.extend(self.pending_marks().cloned().map(|t| Op::Add(ticad_model::item::Item::Text(t))));
        if let Some(split) = &self.start_split {
            let split_uuids = [split.parts[0].uuid.as_str(), split.parts[1].uuid.as_str()];
            ops.extend(loop_removals.into_iter().filter(|op| {
                !matches!(op, Op::RemoveTrack { uuid } if split_uuids.contains(&uuid.as_str()))
            }));
        } else {
            ops.extend(loop_removals);
        }
        ops
    }

    pub fn pending_len(&self) -> usize {
        self.steps.len()
    }

    /// Return the index range of the first contiguous run of tracks on a single layer before any
    /// via or layer change. Returns `None` if `tracks` is empty or the route starts with a via.
    pub fn first_track_run(&self) -> Option<std::ops::Range<usize>> {
        if self.tracks.is_empty() {
            return None;
        }
        let layer0 = self.tracks[0].layer;
        if self.steps.len() == self.tracks.len() + self.step_via_count() {
            if self.steps.first().is_some_and(|&(is_via, _, _)| is_via) {
                return None;
            }
            let mut track_idx = 0;
            for &(is_via, _, _) in &self.steps {
                if is_via || self.tracks[track_idx].layer != layer0 {
                    break;
                }
                track_idx += 1;
            }
            return (track_idx > 0).then_some(0..track_idx);
        }
        let start_pt = self.tracks[0].endpoints().0;
        if self.vias.iter().any(|v| v.pos == start_pt) {
            return None;
        }
        let mut end = 1;
        while end < self.tracks.len() {
            if self.tracks[end].layer != layer0 {
                break;
            }
            let join = self.tracks[end].endpoints().0;
            if self.vias.iter().any(|v| v.pos == join) {
                break;
            }
            end += 1;
        }
        Some(0..end)
    }

    /// Return the index range of the last contiguous run of tracks on a single layer after any
    /// via or layer change. Returns `None` if `tracks` is empty or the route ends with a via.
    pub fn last_track_run(&self) -> Option<std::ops::Range<usize>> {
        if self.tracks.is_empty() {
            return None;
        }
        let n = self.tracks.len();
        let layer_last = self.tracks[n - 1].layer;
        if self.steps.len() == self.tracks.len() + self.step_via_count() {
            if self.steps.last().is_some_and(|&(is_via, _, _)| is_via) {
                return None;
            }
            let mut track_idx = n;
            for &(is_via, _, _) in self.steps.iter().rev() {
                if is_via || self.tracks[track_idx - 1].layer != layer_last {
                    break;
                }
                track_idx -= 1;
            }
            return (track_idx < n).then_some(track_idx..n);
        }
        let end_pt = self.tracks[n - 1].endpoints().1;
        if self.vias.iter().any(|v| v.pos == end_pt) {
            return None;
        }
        let mut start = n - 1;
        while start > 0 {
            if self.tracks[start - 1].layer != layer_last {
                break;
            }
            let join = self.tracks[start].endpoints().0;
            if self.vias.iter().any(|v| v.pos == join) {
                break;
            }
            start -= 1;
        }
        Some(start..n)
    }

    /// Replace a contiguous same-layer run of pending tracks `range` with `new_tracks`, rebuilding
    /// the corresponding `steps` entries and updating `start`/`head` if an endpoint moved.
    pub fn replace_track_run(&mut self, range: std::ops::Range<usize>, new_tracks: Vec<Track>) {
        assert!(range.start < range.end && range.end <= self.tracks.len(), "invalid track run range");
        assert!(!new_tracks.is_empty(), "replacement track run must not be empty");
        let old_len = self.tracks.len();
        let has_matching_steps = self.steps.len() == self.tracks.len() + self.step_via_count();
        let mut ends_with_track_step = !has_matching_steps && self.vias.is_empty();
        let mut starts_with_track_step = !has_matching_steps && self.vias.is_empty();

        if has_matching_steps {
            starts_with_track_step = !self.steps.first().is_some_and(|&(is_via, _, _)| is_via);
            ends_with_track_step = !self.steps.last().is_some_and(|&(is_via, _, _)| is_via);

            let mut step_start = None;
            let mut step_end = None;
            let mut t_idx = 0;
            for (s_idx, &(is_via, _, _)) in self.steps.iter().enumerate() {
                if !is_via {
                    if t_idx == range.start {
                        step_start = Some(s_idx);
                    }
                    if t_idx + 1 == range.end {
                        step_end = Some(s_idx + 1);
                        break;
                    }
                    t_idx += 1;
                }
            }
            if let (Some(s0), Some(s1)) = (step_start, step_end) {
                let new_steps: Vec<(bool, Point, LayerId)> = new_tracks
                    .iter()
                    .map(|t| (false, t.endpoints().0, t.layer))
                    .collect();
                self.steps.splice(s0..s1, new_steps);
            }
        }

        self.tracks.splice(range.clone(), new_tracks);

        if range.start == 0 && starts_with_track_step {
            self.start = self.tracks[0].endpoints().0;
        }
        if range.end == old_len && ends_with_track_step {
            self.head = self.tracks.last().unwrap().endpoints().1;
        }
    }

    /// Fixed track segments currently committed in this in-progress route session.
    pub fn fixed_tracks(&self) -> &[Track] {
        &self.tracks
    }

    /// Capture the current route session state as plain serialisable data referencing board
    /// objects by UUID/name (T2.581, REQ_UI_180).
    pub fn persist(&self, b: &Board) -> crate::session_state::RouteSessionState {
        use crate::session_state::{
            RouteSegmentState, RouteSessionState, RouteSettingsState, RouteStepState, RouteViaState,
        };
        RouteSessionState {
            net_id: self.net.0,
            net_name: b.net_name(self.net).to_owned(),
            layer: self.layer.name().to_owned(),
            start: [self.start.x, self.start.y],
            start_pad: self.start_pad.clone(),
            start_track_uuid: self.start_split.as_ref().map(|s| s.remove_uuid.clone()),
            head: [self.head.x, self.head.y],
            width: self.width,
            clearance: self.clearance,
            via_size: self.via_size,
            via_drill: self.via_drill,
            segments: self.tracks.iter().map(RouteSegmentState::from_track).collect(),
            vias: self.vias.iter().map(RouteViaState::from_via).collect(),
            steps: self
                .steps
                .iter()
                .map(|&(is_via, pt, l)| RouteStepState {
                    is_via,
                    point: [pt.x, pt.y],
                    layer: l.name().to_owned(),
                })
                .collect(),
            settings: RouteSettingsState::from_settings(&self.settings, &self.opts),
            single_leg: self.is_single_leg(),
            return_paths: self.return_path_states(b),
        }
    }

    /// Resume a route session from a persisted [`crate::session_state::RouteSessionState`] against
    /// `snap` (T2.581, REQ_UI_180).
    pub fn resume(
        state: crate::session_state::RouteSessionState,
        snap: Arc<Snapshot>,
    ) -> Result<Route, RouteError> {
        let layer = LayerId::from_name(&state.layer)
            .ok_or_else(|| RouteError(format!("unknown layer '{}'", state.layer)))?;
        let (settings, opts) = state.settings.to_settings(&snap.board);
        let start_pt = Point::new(state.start[0], state.start[1]);

        let mut route = {
            let b = &snap.board;
            let net_opt = if state.net_name.is_empty() {
                None
            } else if b.net(&state.net_name).is_some() {
                Some(state.net_name.as_str())
            } else {
                return Err(RouteError(format!(
                    "route net '{}' no longer exists",
                    state.net_name
                )));
            };
            if let Some(ref pad) = state.start_pad {
                if b.find_pad(pad).is_none() {
                    return Err(RouteError(format!(
                        "route start pad '{pad}' no longer exists"
                    )));
                }
                Self::begin_on(
                    snap.clone(),
                    Start::Pad(pad),
                    None,
                    state.settings.width_nm,
                    settings,
                )?
            } else if let Some(ref trk_uuid) = state.start_track_uuid {
                let idx = b
                    .tracks
                    .iter()
                    .position(|t| t.uuid == *trk_uuid)
                    .ok_or_else(|| {
                        RouteError(format!(
                            "route start track '{trk_uuid}' no longer exists"
                        ))
                    })?;
                Self::begin_on(
                    snap.clone(),
                    Start::Track { index: idx, at: start_pt },
                    None,
                    state.settings.width_nm,
                    settings,
                )?
            } else {
                Self::begin_on(
                    snap.clone(),
                    Start::Point { at: start_pt, layer, net: net_opt },
                    Some(layer),
                    state.settings.width_nm,
                    settings,
                )?
            }
        };

        if state.single_leg {
            route.hold_partner(&snap.board);
        }
        route.layer = layer;
        route.head = Point::new(state.head[0], state.head[1]);
        route.width = state.width;
        route.clearance = state.clearance;
        route.via_size = state.via_size;
        route.via_drill = state.via_drill;
        route.opts = opts;
        route.trail = vec![route.head];

        let mut tracks = Vec::with_capacity(state.segments.len());
        for seg in &state.segments {
            tracks.push(seg.to_track(route.net).map_err(RouteError)?);
        }
        let mut vias = Vec::with_capacity(state.vias.len());
        for via in &state.vias {
            vias.push(via.to_via(route.net).map_err(RouteError)?);
        }
        let mut steps = Vec::with_capacity(state.steps.len());
        for st in &state.steps {
            let l = LayerId::from_name(&st.layer)
                .ok_or_else(|| RouteError(format!("unknown step layer '{}'", st.layer)))?;
            steps.push((st.is_via, Point::new(st.point[0], st.point[1]), l));
        }
        route.tracks = tracks;
        route.vias = vias;
        route.steps = steps;
        route.restore_return_paths(&snap.board, &state.return_paths);
        Ok(route)
    }
}

/// All closed board bodies on `Edge.Cuts` (outer contour with holes).
pub fn board_bodies(b: &Board) -> Vec<Body> {
    ticad_drc::board_bodies(b)
}

/// First closed board body's outer contour on `Edge.Cuts` (first-body only; use [`board_bodies`] for multi-body boards).
pub fn board_outline(b: &Board) -> Option<Vec<P>> {
    ticad_drc::board_outline_poly(b)
}

pub(crate) use crate::corner::plan_waypoints;
