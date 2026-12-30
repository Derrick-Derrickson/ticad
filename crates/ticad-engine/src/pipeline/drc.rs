//! The online DRC stage (ARCH_CORE_003, ARCH_DRC_001) and the check that the foreground
//! `check.drc` shares with it.
//!
//! The stage runs after every commit on the derived-data pipeline, once the index and connectivity
//! stages have published their results for the commit. It re-checks the rectangles a commit
//! touched and keeps the cached violations elsewhere, then publishes the whole violation list
//! into the snapshot. `check.drc` reuses that list when it is current for its revision; otherwise
//! it runs the same checks ([`Check`]) on a worker, incrementally from the last cached result when
//! it can. Violations are listed in the order of [`Found::key`] (then position), so the result is
//! the same however it was reached.

use super::{conn, current, index, value};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use ticad_conn::Connectivity;
use ticad_core::jobs::{JobClass, JobCtx};
use ticad_core::pipeline::{Stage, StageKey};
use ticad_core::snapshot::{Part, Snapshot};
use ticad_core::ChangeSet;
use ticad_geom::par::TaskCtx as _;
use ticad_geom::{ItemIndex, ItemRef};
use ticad_gpu::{CapsuleBroadphase, Dispatch};
use ticad_model::{Board, Nm, Point, Rect};

/// The key of the DRC stage, under which its result is published in the snapshot.
pub(crate) const KEY: StageKey = "drc";

const AFTER: &[StageKey] = &[index::KEY, conn::KEY];

/// A violation with its items already described, so it stays valid after edits elsewhere
/// (item indices shift; descriptions and positions do not).
#[derive(Clone, Debug)]
pub(crate) struct Found {
    pub(crate) kind: &'static str,
    pub(crate) pos: Point,
    pub(crate) layer: Option<ticad_model::LayerId>,
    pub(crate) required: Option<Nm>,
    pub(crate) actual: Option<Nm>,
    pub(crate) severity: ticad_drc::Severity,
    pub(crate) rule: String,
    pub(crate) items: Vec<String>,
    /// Stable cross-run identity key from `ticad_drc::Violation::key`.
    pub(crate) violation_key: ticad_drc::ViolationKey,
    /// Current state (`Open` or `Waived`).
    pub(crate) state: ticad_drc::ViolationState,
    /// Bounding box of each item except zone fills: a cached violation is re-checked when an
    /// edit touches one of these (then that item is inside the re-checked area).
    pub(crate) boxes: Vec<Rect>,
    /// Net names of the items in this violation, for per-net incremental caching.
    pub(crate) net_names: Vec<String>,
    /// Precomputed [`Found::key`] for fast stable sorting.
    sort_key: String,
}

fn item_net(b: &Board, item: ItemRef) -> Option<ticad_model::NetId> {
    match item {
        ItemRef::Track(i) => ((i as usize) < b.tracks.len()).then(|| b.tracks[i as usize].net),
        ItemRef::Via(i) => ((i as usize) < b.vias.len()).then(|| b.vias[i as usize].net),
        ItemRef::Pad { fp, pad } => ((fp as usize) < b.footprints.len())
            .then(|| b.footprints[fp as usize].pads.get(pad as usize).map(|p| p.net))
            .flatten(),
        ItemRef::ZoneFill { zone, .. } => ((zone as usize) < b.zones.len()).then(|| b.zones[zone as usize].net),
        _ => None,
    }
}

impl Found {
    pub(crate) fn new(b: &Board, bbox_of: &HashMap<ItemRef, Rect>, v: ticad_drc::Violation) -> Found {
        // Zone fills only change through a refill (which invalidates everything), and copper
        // checks reach a fill from the other item, so a fill does not widen the box.
        // Violations among fills only (fill-to-fill, fill-to-edge) change only on a refill,
        // which invalidates the whole cache: they get no boxes and are never re-checked locally.
        let only_fills = v.items.iter().all(|i| matches!(i, ItemRef::ZoneFill { .. }));
        let mut boxes: Vec<Rect> = v.items.iter().filter(|i| !matches!(i, ItemRef::ZoneFill { .. })).filter_map(|i| bbox_of.get(i).copied()).collect();
        if boxes.is_empty() && !only_fills {
            boxes.push(Rect::from_points(v.pos, v.pos));
        }
        let mut net_names: Vec<String> = v
            .items
            .iter()
            .filter_map(|&i| item_net(b, i))
            .map(|n| b.net_name(n).to_owned())
            .collect();
        net_names.sort();
        net_names.dedup();
        let mut items: Vec<String> = v.items.iter().map(|i| ticad_drc::describe(b, *i)).collect();
        if items.is_empty() && !v.rule.is_empty() {
            items.push(v.rule.clone());
        }
        let violation_key = v.key();
        let mut sorted_items = items.clone();
        sorted_items.sort();
        let sort_key = format!("{}|{}", v.kind, sorted_items.join("|"));
        Found { kind: v.kind, pos: v.pos, layer: v.layer, required: v.required, actual: v.actual, severity: v.severity, rule: v.rule, items, violation_key, state: v.state, boxes, net_names, sort_key }
    }

    pub(crate) fn key(&self) -> String {
        self.sort_key.clone()
    }
}

/// The result of one DRC run on a board revision. Both lists are sorted by [`Found::key`], then
/// by position.
pub(crate) struct DrcOut {
    /// Revision of the board that was checked.
    pub(crate) rev: u64,
    /// Rules epoch the run belongs to (see [`DrcShared::invalidate`]).
    epoch: u64,
    /// Whether this result was produced for `Online` or `Batch` mode.
    pub(crate) mode: ticad_drc::DrcMode,
    /// Tile-scoped violations (`Unit::Tile`): the part an incremental run caches by rect.
    pub(crate) local: Vec<Found>,
    /// Net-scoped violations (`Unit::Net`): the part an incremental run caches by net.
    pub(crate) net_scoped: Vec<Found>,
    /// Every violation: `local` plus `net_scoped` plus `Unit::Board` checks.
    pub(crate) all: Vec<Found>,
    /// Derived marker store for this run.
    pub(crate) markers: Arc<crate::markers::MarkerStore>,
    /// Library comparison results when computed on the worker.
    pub(crate) library: Option<ticad_drc::checks::library::LibraryComparison>,
    /// Informational or error notice from netlist parity (e.g. no netlist imported, or corrupt
    /// stored netlist), surfaced once in the DRC reply without inflating violation counts.
    pub(crate) parity_notice: Option<String>,
}

impl DrcOut {
    /// The check of a footprint document: the footprint checker alone, which reports the defects
    /// the board checks would and those only a footprint has.
    pub(crate) fn of_footprint(snap: &Snapshot, region: Option<Rect>) -> DrcOut {
        let boxes = HashMap::new();
        let mut all: Vec<Found> = ticad_lib::fpdoc::check_document(&snap.board)
            .into_iter()
            .filter(|v| region.is_none_or(|r| r.contains(v.pos)))
            .map(|v| Found::new(&snap.board, &boxes, v))
            .collect();
        all.sort_by_cached_key(|f| (f.key(), f.pos.x, f.pos.y));
        DrcOut {
            rev: snap.rev,
            epoch: 0,
            mode: ticad_drc::DrcMode::Batch,
            local: Vec::new(),
            net_scoped: Vec::new(),
            markers: Arc::new(crate::markers::MarkerStore::new()),
            all,
            library: None,
            parity_notice: None,
        }
    }
}

#[cfg(test)]
impl DrcOut {
    pub(crate) fn for_test(rev: u64, all: Vec<Found>) -> Self {
        Self {
            rev,
            epoch: 0,
            mode: ticad_drc::DrcMode::Batch,
            local: Vec::new(),
            net_scoped: Vec::new(),
            all,
            markers: Arc::new(crate::markers::MarkerStore::new()),
            library: None,
            parity_notice: None,
        }
    }
}

/// State shared by the stage and the foreground check: the cache of the newest foreground check
/// (what an incremental check starts from), the rules epoch, and the derived marker store.
#[derive(Default)]
pub(crate) struct DrcShared {
    epoch: AtomicU64,
    last: Mutex<Option<Arc<DrcOut>>>,
    markers: Mutex<crate::markers::MarkerStore>,
    /// Where the online stage's copper search runs, once the engine has built a device pool.
    dispatch: Mutex<Option<Arc<Dispatch>>>,
}

impl DrcShared {
    /// The dispatch table the online stage uses from now on (`None`: the CPU).
    pub(crate) fn set_dispatch(&self, dispatch: Option<Arc<Dispatch>>) {
        *self.dispatch.lock().unwrap() = dispatch;
    }

    /// The online stage's dispatch table: a CPU-only one until the engine set one.
    fn dispatch(&self) -> Arc<Dispatch> {
        self.dispatch.lock().unwrap().clone().unwrap_or_else(|| Arc::new(Dispatch::new(None)))
    }

    /// Update the marker store for a DRC run and return the new snapshot-ready store.
    pub(crate) fn update_markers(
        &self,
        region: Option<Rect>,
        covered_checks: Option<&[&'static str]>,
        new_markers: Vec<crate::markers::Marker>,
    ) -> Arc<crate::markers::MarkerStore> {
        let mut store = self.markers.lock().unwrap();
        store.replace_run(region, covered_checks, new_markers);
        Arc::new(store.clone())
    }

    /// Replace only `"external"` markers (imported DFM findings), preserving DRC markers.
    pub(crate) fn replace_external_markers(
        &self,
        new_markers: Vec<crate::markers::Marker>,
    ) -> Arc<crate::markers::MarkerStore> {
        let mut store = self.markers.lock().unwrap();
        store.replace_run(None, Some(&["external"]), new_markers);
        Arc::new(store.clone())
    }

    /// Clear all markers in the store and return the empty snapshot-ready store.
    pub(crate) fn clear_markers(&self) -> Arc<crate::markers::MarkerStore> {
        let mut store = self.markers.lock().unwrap();
        store.clear();
        Arc::new(store.clone())
    }

    /// Return a clone of the current marker store.
    pub(crate) fn markers(&self) -> Arc<crate::markers::MarkerStore> {
        Arc::new(self.markers.lock().unwrap().clone())
    }

    /// Return a clone of only the `"external"` markers currently in the store.
    pub(crate) fn external_markers(&self) -> Vec<crate::markers::Marker> {
        self.markers
            .lock()
            .unwrap()
            .iter()
            .filter(|m| m.kind == "external")
            .cloned()
            .collect()
    }
    /// The rules changed: forget the cached result, and let runs that started before this call
    /// know they are stale (their results carry the old epoch and are never reused).
    pub(crate) fn invalidate(&self) {
        self.epoch.fetch_add(1, Ordering::SeqCst);
        *self.last.lock().unwrap() = None;
    }

    pub(crate) fn epoch(&self) -> u64 {
        self.epoch.load(Ordering::SeqCst)
    }

    /// The newest cached result, if it belongs to the current rules.
    pub(crate) fn last(&self) -> Option<Arc<DrcOut>> {
        let last = self.last.lock().unwrap();
        last.as_ref().filter(|o| o.epoch == self.epoch()).cloned()
    }

    /// The result the pipeline published in `snap`, if it is for the current rules.
    pub(crate) fn online(&self, snap: &Snapshot) -> Option<Arc<DrcOut>> {
        let out = snap.stage(KEY)?.clone().downcast::<DrcOut>().ok()?;
        (out.epoch == self.epoch()).then_some(out)
    }

    /// Cache `out` unless a newer result is cached already.
    pub(crate) fn keep(&self, out: Arc<DrcOut>) {
        if out.epoch != self.epoch() {
            return;
        }
        let mut last = self.last.lock().unwrap();
        if last.as_ref().is_none_or(|o| o.rev <= out.rev) {
            *last = Some(out);
        }
    }
}

/// The online DRC stage: publishes the violation list of every revision.
pub(crate) struct DrcStage {
    pub(crate) shared: Arc<DrcShared>,
}

impl Stage for DrcStage {
    fn key(&self) -> StageKey {
        KEY
    }

    fn after(&self) -> &[StageKey] {
        AFTER
    }

    /// Online DRC is heavy and no synchronous query waits on it; running it as `Background` keeps
    /// it from delaying or blocking index and connectivity stages of any board.
    fn class(&self) -> JobClass {
        JobClass::Background
    }

    fn run(&self, ctx: &JobCtx, snap: &Snapshot, dirty: &ChangeSet, previous: Option<&Part>) -> Part {
        let epoch = self.shared.epoch();
        let mode = ticad_drc::DrcMode::Online;
        // A result of an older rules epoch or different mode is never a base for an incremental run.
        let prev = previous.and_then(value::<DrcOut>).filter(|o| o.epoch == epoch && o.mode == mode);
        // A rules setting in the change set may change any check: then nothing is kept.
        // Non-DRC settings (sheet size, board extents, origins, dimension defaults, fab flags)
        // leave the DRC cache intact.
        let auto_refilled = super::zones::last_refilled_in(snap).is_some_and(|s| !s.is_empty())
            || dirty.settings.iter().any(|s| s == "zones.auto_refill");
        let incremental_ok = !auto_refilled && dirty.settings.iter().all(|s| !drc_setting(s));
        let rects = if incremental_ok { dirty_rects(dirty) } else { None };
        let ix = index_of(snap);
        let conn = conn_of(snap, &ix);
        let bbox = bbox_map(ix.copper());
        let (scope, net_scope) = match (&prev, rects) {
            (Some(p), Some(r)) => {
                let ns = if !dirty.is_whole_board() && dirty.removed_nets == 0 {
                    if let Some(mut nets) = super::conn::touched_nets(&snap.board, snap, dirty, ix.copper()) {
                        if !dirty.removed.is_empty() && !nets.contains(&ticad_model::NetId::NONE) {
                            nets.push(ticad_model::NetId::NONE);
                        }
                        NetScope::Incremental(p, nets, &dirty.nets)
                    } else {
                        NetScope::Board
                    }
                } else {
                    NetScope::Board
                };
                (Scope::incremental(p, r), ns)
            }
            _ => (Scope::Board, NetScope::Board),
        };
        let tasks = ctx.tasks();
        let out = local_violations(&snap.board, ix.copper(), &bbox, scope, mode, &self.shared.dispatch(), &tasks)
            .and_then(|local| {
                let mut out = finish(&snap.board, ix.copper(), &conn, &bbox, snap.rev, epoch, mode, None, net_scope, None, None, local, &tasks)?;
                if tasks.cancelled() {
                    return None;
                }
                out.markers = build_online_markers(&self.shared, &out.all);
                Some(out)
            });
        match out {
            Some(out) => Part::Stage(KEY, Arc::new(out)),
            // A superseded run. The pipeline discards its part (see `run_stage`), so this only
            // has to be some part: the previous result, or an empty marker.
            None => previous.cloned().unwrap_or(Part::Stage(KEY, Arc::new(()))),
        }
    }
}

/// What a check covers.
pub(crate) enum Scope<'a> {
    /// The whole board.
    Board,
    /// One region, as a foreground `check.drc region=` asks.
    Region(Rect),
    /// The cached result, re-checked in these rectangles only (merged, see [`merge_rects`]).
    Incremental(&'a DrcOut, Vec<Rect>),
}

impl<'a> Scope<'a> {
    /// An incremental scope: re-check `rects` on top of the cached result `prev`.
    pub(crate) fn incremental(prev: &'a DrcOut, rects: Vec<Rect>) -> Scope<'a> {
        Scope::Incremental(prev, merge_rects(rects, 24))
    }
}

/// The cached violations an incremental check keeps: those that touch none of `rects`.
pub(crate) fn untouched<'a>(prev: &'a DrcOut, rects: &'a [Rect]) -> impl Iterator<Item = &'a Found> + 'a {
    prev.local.iter().filter(move |f| !rects.iter().any(|r| f.boxes.iter().any(|x| r.intersects(x))))
}

/// The copper index of `snap`: the one the index stage published for it, or a fresh build.
pub(crate) fn index_of(snap: &Snapshot) -> Arc<ItemIndex> {
    current::<ItemIndex>(snap, index::KEY).unwrap_or_else(|| Arc::new(ItemIndex::build(&snap.board)))
}

/// The connectivity of `snap`: the one the connectivity stage published for it, or a fresh one.
fn conn_of(snap: &Snapshot, ix: &ItemIndex) -> Arc<Connectivity> {
    current::<Connectivity>(snap, conn::KEY).unwrap_or_else(|| Arc::new(ticad_conn::compute(&snap.board, ix.copper())))
}

/// The bounding box of every item (union over its parts), for [`Found::new`].
pub(crate) fn bbox_map(idx: &ticad_geom::CopperIndex) -> HashMap<ItemRef, Rect> {
    let mut m: HashMap<ItemRef, Rect> = HashMap::new();
    for it in &idx.items {
        m.entry(it.item).and_modify(|x| *x = x.union(&it.bbox)).or_insert(it.bbox);
    }
    m
}

/// True when a setting path can affect DRC results.
fn drc_setting(path: &str) -> bool {
    !matches!(path, "sheet.size" | "board.extents" | "origins")
        && !path.starts_with("dimension.")
        && !path.starts_with("fab.")
}

/// The rectangles a change set touched: `None` (check everything) when it has no area.
fn dirty_rects(dirty: &ChangeSet) -> Option<Vec<Rect>> {
    match dirty.area {
        None => None,
        Some(a) if a.is_empty() => Some(Vec::new()),
        Some(a) => Some(vec![a]),
    }
}

/// Copper and edge violations of `b` in `scope`, or `None` when `task` says the run was
/// cancelled. An incremental scope keeps the cached violations that touch none of its rectangles
/// and re-checks the rectangles. `dispatch` says where the copper search of each check runs, by
/// how much of the board it covers.
pub(crate) fn local_violations(
    b: &Board,
    idx: &ticad_geom::CopperIndex,
    bbox: &HashMap<ItemRef, Rect>,
    scope: Scope,
    mode: ticad_drc::DrcMode,
    dispatch: &Dispatch,
    task: &dyn ticad_geom::par::TaskCtx,
) -> Option<Vec<Found>> {
    let full = |region: Option<Rect>| {
        if task.cancelled() {
            return None;
        }
        let opt = ticad_drc::DrcOptions { region, skip_unconnected: false, mode };
        local_checks(b, idx, &opt, dispatch, task)
            .ok()
            .map(|vs| vs.into_iter().map(|v| Found::new(b, bbox, v)).collect())
    };
    match scope {
        Scope::Board => full(None),
        Scope::Region(r) => full(Some(r)),
        Scope::Incremental(prev, rects) => {
            let mut out: Vec<Found> = untouched(prev, &rects).cloned().collect();
            let mut seen: HashSet<String> = out.iter().map(Found::key).collect();
            for r in &rects {
                if task.cancelled() {
                    return None;
                }
                let o = ticad_drc::DrcOptions { region: Some(*r), skip_unconnected: true, mode };
                for v in local_checks(b, idx, &o, dispatch, task).ok()? {
                    let f = Found::new(b, bbox, v);
                    if seen.insert(f.key()) {
                        out.push(f);
                    }
                }
            }
            Some(out)
        }
    }
}

/// What per-net checks cover.
pub(crate) enum NetScope<'a> {
    /// Check all nets on the board.
    Board,
    /// Keep cached `Unit::Net` violations for untouched nets and re-check only `touched`.
    Incremental(&'a DrcOut, Vec<ticad_model::NetId>, &'a BTreeSet<String>),
}

/// Add the per-net and whole-board checks to `local`, giving the complete result for `rev`.
/// Lists are sorted into the stable order. `None` when `task` says the run was cancelled.
#[allow(clippy::too_many_arguments)]
pub(crate) fn finish(
    b: &Board,
    idx: &ticad_geom::CopperIndex,
    conn: &Connectivity,
    bbox: &HashMap<ItemRef, Rect>,
    rev: u64,
    epoch: u64,
    mode: ticad_drc::DrcMode,
    region: Option<Rect>,
    net_scope: NetScope<'_>,
    library: Option<&ticad_drc::checks::library::LibraryComparison>,
    parity: Option<&ticad_drc::checks::parity::NetlistParity>,
    mut local: Vec<Found>,
    task: &dyn ticad_geom::par::TaskCtx,
) -> Option<DrcOut> {
    if task.cancelled() {
        return None;
    }
    let mut net_scoped = net_violations(b, idx, conn, bbox, net_scope, mode, region, task)?;
    let board_scoped = board_checks(b, idx, conn, mode, region, library, parity, task).ok()?;
    let mut all = local.clone();
    all.extend(net_scoped.iter().cloned());
    all.extend(board_scoped.into_iter().map(|v| Found::new(b, bbox, v)));
    ticad_geom::par::one_task(task, || {
        apply_waivers_to_found(b, &mut local);
        apply_waivers_to_found(b, &mut net_scoped);
        apply_waivers_to_found(b, &mut all);
        sort_stable(&mut local);
        sort_stable(&mut net_scoped);
        sort_stable(&mut all);
    })
    .ok()?;
    Some(DrcOut {
        rev,
        epoch,
        mode,
        local,
        net_scoped,
        all,
        markers: Arc::new(crate::markers::MarkerStore::new()),
        library: library.cloned(),
        parity_notice: None,
    })
}

fn build_online_markers(shared: &DrcShared, all: &[Found]) -> Arc<crate::markers::MarkerStore> {
    // Pure stage output: build the snapshot's MarkerStore from `out.all` plus any imported
    // `"external"` markers without mutating `DrcShared` from a background pipeline worker.
    let mut store = crate::markers::MarkerStore::new();
    let mut new_markers = shared.external_markers();
    new_markers.extend(all.iter().map(crate::markers::Marker::from_found));
    store.replace_run(None, None, new_markers);
    Arc::new(store)
}

fn apply_waivers_to_found(b: &Board, items: &mut [Found]) {
    let active: Vec<_> = if b.waivers.trim().is_empty() {
        Vec::new()
    } else {
        ticad_drc::waiver::parse_waivers(&b.waivers)
            .into_iter()
            .filter(|w| w.is_valid_for(b))
            .collect()
    };
    for f in items {
        f.state = if active.iter().any(|w| w.matches_key(&f.violation_key)) {
            ticad_drc::ViolationState::Waived
        } else {
            ticad_drc::ViolationState::Open
        };
    }
}

/// The stable listing order: by [`Found::key`], then by position.
fn sort_stable(v: &mut [Found]) {
    v.sort_by(|a, b| {
        a.sort_key
            .cmp(&b.sort_key)
            .then_with(|| a.pos.x.cmp(&b.pos.x))
            .then_with(|| a.pos.y.cmp(&b.pos.y))
    });
}

/// Tile-scoped checks from the DRC check registry (`Unit::Tile`).
fn local_checks(
    b: &Board,
    idx: &ticad_geom::CopperIndex,
    opt: &ticad_drc::DrcOptions,
    dispatch: &Dispatch,
    task: &dyn ticad_geom::par::TaskCtx,
) -> Result<Vec<ticad_drc::Violation>, ticad_geom::par::Cancelled> {
    let cfg = ticad_drc::DrcConfig::from_board(b);
    let drc_ctx = ticad_drc::check::Ctx::new(b, idx, opt)
        .with_dispatch(Some(dispatch))
        .with_task(task);
    let reg = ticad_drc::check::Registry::default_checks();
    let mut out = Vec::new();
    for check in reg.checks() {
        if check.unit() == ticad_drc::check::Unit::Tile
            && cfg.is_enabled(check.id(), opt.mode)
            && check.enabled(&drc_ctx)
        {
            out.extend(check.run_in(&drc_ctx, opt.region)?);
        }
    }
    ticad_drc::config::filter_and_stamp(b, opt.mode, &mut out);
    Ok(out)
}

#[allow(clippy::too_many_arguments)]
fn net_violations(
    b: &Board,
    idx: &ticad_geom::CopperIndex,
    conn: &Connectivity,
    bbox: &HashMap<ItemRef, Rect>,
    net_scope: NetScope<'_>,
    mode: ticad_drc::DrcMode,
    region: Option<Rect>,
    task: &dyn ticad_geom::par::TaskCtx,
) -> Option<Vec<Found>> {
    match net_scope {
        NetScope::Board => {
            let vs = run_unit_checks(b, idx, conn, ticad_drc::check::Unit::Net, mode, region, None, None, None, task).ok()?;
            Some(vs.into_iter().map(|v| Found::new(b, bbox, v)).collect())
        }
        NetScope::Incremental(prev, touched, dirty_net_names) => {
            let mut touched_names: HashSet<&str> = touched.iter().map(|&n| b.net_name(n)).collect();
            touched_names.extend(dirty_net_names.iter().map(String::as_str));
            let mut out: Vec<Found> = prev
                .net_scoped
                .iter()
                .filter(|f| !f.net_names.iter().any(|n| touched_names.contains(n.as_str())))
                .cloned()
                .collect();
            if !touched.is_empty() {
                let mut seen: HashSet<String> = out.iter().map(Found::key).collect();
                let vs = run_unit_checks(b, idx, conn, ticad_drc::check::Unit::Net, mode, region, Some(&touched), None, None, task).ok()?;
                for v in vs {
                    let f = Found::new(b, bbox, v);
                    if seen.insert(f.key()) {
                        out.push(f);
                    }
                }
            }
            Some(out)
        }
    }
}

/// Board-scoped checks from the DRC check registry (`Unit::Board`).
#[allow(clippy::too_many_arguments)]
fn board_checks(
    b: &Board,
    idx: &ticad_geom::CopperIndex,
    conn: &Connectivity,
    mode: ticad_drc::DrcMode,
    region: Option<Rect>,
    library: Option<&ticad_drc::checks::library::LibraryComparison>,
    parity: Option<&ticad_drc::checks::parity::NetlistParity>,
    task: &dyn ticad_geom::par::TaskCtx,
) -> Result<Vec<ticad_drc::Violation>, ticad_geom::par::Cancelled> {
    run_unit_checks(b, idx, conn, ticad_drc::check::Unit::Board, mode, region, None, library, parity, task)
}

/// Run every enabled registry check of `unit` (`Unit::Net` or `Unit::Board`).
///
/// Shared by both batch `check.drc` and online DRC so both paths run the exact same enabled
/// registry checks and produce identical violation sets (REQ_RUL_150).
#[allow(clippy::too_many_arguments)]
fn run_unit_checks(
    b: &Board,
    idx: &ticad_geom::CopperIndex,
    conn: &Connectivity,
    unit: ticad_drc::check::Unit,
    mode: ticad_drc::DrcMode,
    region: Option<Rect>,
    nets: Option<&[ticad_model::NetId]>,
    library: Option<&ticad_drc::checks::library::LibraryComparison>,
    parity: Option<&ticad_drc::checks::parity::NetlistParity>,
    task: &dyn ticad_geom::par::TaskCtx,
) -> Result<Vec<ticad_drc::Violation>, ticad_geom::par::Cancelled> {
    let cfg = ticad_drc::DrcConfig::from_board(b);
    let opts = ticad_drc::DrcOptions {
        region,
        skip_unconnected: false,
        mode,
    };
    let drc_ctx = ticad_drc::check::Ctx::new(b, idx, &opts)
        .with_library(library)
        .with_parity(parity)
        .with_conn(Some(conn))
        .with_nets(nets)
        .with_task(task);
    let reg = ticad_drc::check::Registry::default_checks();
    let active: Vec<&dyn ticad_drc::check::Check> = reg
        .checks()
        .iter()
        .map(|c| c.as_ref())
        .filter(|check| {
            if check.unit() != unit {
                return false;
            }
            // `lib_footprint_issues` is reported separately as a summary note in `drc_report_with`.
            if check.id() == "lib_footprint_issues" {
                return false;
            }
            if check.id() == "lib_footprint_mismatch" && library.is_none() {
                return false;
            }
            if matches!(check.id(), "schematic_parity" | "footprint_net") && parity.is_none() {
                return false;
            }
            cfg.is_enabled(check.id(), mode) && check.enabled(&drc_ctx)
        })
        .collect();
    let mut out = Vec::new();
    if unit == ticad_drc::check::Unit::Board && !active.is_empty() {
        let parts = ticad_geom::par::par_items(&active, task, |_, check, _| {
            check.run_in(&drc_ctx, region)
        })?;
        for part in parts {
            out.extend(part?);
        }
    } else {
        for check in active {
            out.extend(check.run_in(&drc_ctx, region)?);
        }
    }
    ticad_drc::config::filter_and_stamp(b, mode, &mut out);
    Ok(out)
}

/// Merge overlapping rectangles; past `max` of them, collapse to their overall bounding box.
pub(crate) fn merge_rects(mut rs: Vec<Rect>, max: usize) -> Vec<Rect> {
    let mut changed = true;
    while changed {
        changed = false;
        'outer: for i in 0..rs.len() {
            for j in i + 1..rs.len() {
                if rs[i].intersects(&rs[j]) {
                    let u = rs[i].union(&rs[j]);
                    rs.swap_remove(j);
                    rs[i] = u;
                    changed = true;
                    break 'outer;
                }
            }
        }
    }
    if rs.len() > max {
        let u = rs.iter().fold(Rect::EMPTY, |a, r| a.union(r));
        rs = vec![u];
    }
    rs
}

/// Returns whether batch DRC on `b` in `region` needs library footprint comparison.
pub(crate) fn needs_library(b: &Board, region: Option<Rect>) -> bool {
    let mode = ticad_drc::DrcMode::Batch;
    let cfg = ticad_drc::DrcConfig::from_board(b);
    cfg.is_enabled("lib_footprint_mismatch", mode)
        || (region.is_none()
            && cfg.is_enabled("lib_footprint_issues", mode)
            && !ticad_drc::config::is_ignored(b, "lib_footprint_issues"))
}

pub(crate) fn needs_parity(b: &Board) -> bool {
    let mode = ticad_drc::DrcMode::Batch;
    let cfg = ticad_drc::DrcConfig::from_board(b);
    cfg.is_enabled("schematic_parity", mode) || cfg.is_enabled("footprint_net", mode)
}

/// A foreground check, prepared on the engine's thread: everything it reads is captured here, so
/// it runs on a worker with no access to the engine.
pub(crate) struct Check {
    pub(crate) snap: Arc<Snapshot>,
    pub(crate) board_path: Option<std::path::PathBuf>,
    pub(crate) region: Option<Rect>,
    /// The cached result to start from, and the rectangles changed since it (incremental runs).
    pub(crate) from: Option<(Arc<DrcOut>, Vec<Rect>)>,
    /// The rules epoch at capture time; the result is only cached while it is still current.
    pub(crate) epoch: u64,
    /// Where the copper search runs (the GPU for a large board, or when asked for).
    pub(crate) dispatch: Arc<Dispatch>,
    /// The GPU differential of `TICAD_DRC=both`: the GPU copper search, to compare with the CPU's.
    pub(crate) diff: Option<Arc<CapsuleBroadphase>>,
}

impl Check {
    /// Run the check; `None` when `task` says it was cancelled. Returns the result and the note
    /// the reply shows about how it was computed.
    pub(crate) fn run(&self, task: &dyn ticad_geom::par::TaskCtx) -> Option<(Arc<DrcOut>, String)> {
        let snap = &*self.snap;
        let b = &snap.board;
        let ix = index_of(snap);
        let idx = ix.copper();
        let conn = conn_of(snap, &ix);
        let bbox = bbox_map(idx);
        let scope = match &self.from {
            Some((p, r)) => Scope::incremental(p, r.clone()),
            None => match self.region {
                Some(r) => Scope::Region(r),
                None => Scope::Board,
            },
        };
        let mut note = match &scope {
            Scope::Incremental(p, r) => format!(" | incremental: {} areas re-checked, {} cached", r.len(), untouched(p, r).count()),
            _ => String::new(),
        };
        let incremental = matches!(scope, Scope::Incremental(..));
        let mode = ticad_drc::DrcMode::Batch;
        let local = local_violations(b, idx, &bbox, scope, mode, &self.dispatch, task)?;
        if !incremental && self.dispatch.stats().gpu_runs > 0 {
            note = " | copper search on GPU".into();
        }
        if let Some(bp) = &self.diff {
            let opts = ticad_drc::DrcOptions { region: self.region, skip_unconnected: false, mode };
            let cpu: BTreeSet<String> = local.iter().filter(|x| matches!(x.kind, "clearance" | "shorting_items" | "tracks_crossing" | "hole_clearance")).map(Found::key).collect();
            let g: BTreeSet<String> = ticad_drc::copper_clearance_gpu(b, idx, bp, &opts).into_iter().map(|v| Found::new(b, &bbox, v).key()).collect();
            note = format!(" | gpu differential: {} cpu-only, {} gpu-only", cpu.difference(&g).count(), g.difference(&cpu).count());
        }
        let lib_cmp = needs_library(b, self.region).then(|| {
            let libs = crate::structure::FootprintLibs::new(&[], self.board_path.as_deref());
            crate::library_compare::compare_board(b, &libs)
        });
        let (parity, parity_notice) = if needs_parity(b) {
            match crate::eco::parity::for_board_path(snap, self.board_path.as_deref()) {
                Ok(ticad_drc::checks::parity::NetlistParity::Compared(diff)) => {
                    (Some(ticad_drc::checks::parity::NetlistParity::Compared(diff)), None)
                }
                Ok(ticad_drc::checks::parity::NetlistParity::NoNetlist) => {
                    (None, Some("info: schematic_parity: no netlist imported".to_owned()))
                }
                Err(e) => {
                    (None, Some(format!("warning: schematic_parity: failed to check stored netlist: {e}")))
                }
            }
        } else {
            (None, None)
        };
        let mut out = finish(
            b,
            idx,
            &conn,
            &bbox,
            snap.rev,
            self.epoch,
            mode,
            self.region,
            NetScope::Board,
            lib_cmp.as_ref(),
            parity.as_ref(),
            local,
            task,
        )?;
        out.parity_notice = parity_notice;
        Some((Arc::new(out), note))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Condvar, Mutex};
    use std::time::{Duration, Instant};
    use ticad_core::jobs::Jobs;
    use ticad_core::pipeline::Pipeline;
    use ticad_core::Session;

    struct Held {
        inner: Arc<dyn Stage>,
        started: Arc<AtomicBool>,
        gate: Arc<(Mutex<bool>, Condvar)>,
    }

    impl Stage for Held {
        fn key(&self) -> StageKey {
            self.inner.key()
        }
        fn after(&self) -> &[StageKey] {
            self.inner.after()
        }
        fn class(&self) -> JobClass {
            self.inner.class()
        }
        fn run(&self, ctx: &JobCtx, snap: &Snapshot, dirty: &ChangeSet, previous: Option<&Part>) -> Part {
            self.started.store(true, Ordering::SeqCst);
            let (m, cv) = &*self.gate;
            let mut open = m.lock().unwrap();
            let t0 = Instant::now();
            while !*open {
                assert!(t0.elapsed() < Duration::from_secs(10), "drc gate never opened");
                open = cv.wait_timeout(open, Duration::from_millis(10)).unwrap().0;
            }
            self.inner.run(ctx, snap, dirty, previous)
        }
    }

    #[test]
    fn drc_stage_runs_as_background_job_class() {
        let jobs = Arc::new(Jobs::new(2));
        let board = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/boards/pic_programmer/pic_programmer.kicad_pcb");
        let mut s = Session::open(&board).unwrap();

        let started = Arc::new(AtomicBool::new(false));
        let gate = Arc::new((Mutex::new(false), Condvar::new()));
        let stages: Vec<Arc<dyn Stage>> = crate::pipeline::engine_stages(Arc::new(DrcShared::default()), Default::default(), None, true)
            .into_iter()
            .map(|st| {
                if st.key() == KEY {
                    Arc::new(Held { inner: st, started: started.clone(), gate: gate.clone() }) as Arc<dyn Stage>
                } else {
                    st
                }
            })
            .collect();
        let pipe = Arc::new(Pipeline::new(jobs.clone(), s.latest(), stages).unwrap());
        s.set_pipeline(pipe.clone());

        let t0 = Instant::now();
        while !started.load(Ordering::SeqCst) {
            assert!(t0.elapsed() < Duration::from_secs(10), "drc stage did not start");
            std::thread::sleep(Duration::from_millis(1));
        }

        let drc_job = jobs.list().into_iter().find(|j| j.title == KEY).expect("drc job in jobs.list()");
        assert_eq!(drc_job.class, JobClass::Background);

        *gate.0.lock().unwrap() = true;
        gate.1.notify_all();
        let t1 = Instant::now();
        while !pipe.is_current() {
            assert!(t1.elapsed() < Duration::from_secs(10), "pipeline did not finish");
            std::thread::sleep(Duration::from_millis(1));
        }
        let t2 = Instant::now();
        while !jobs.list().is_empty() {
            assert!(t2.elapsed() < Duration::from_secs(10), "jobs did not drain");
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    #[test]
    fn superseded_drc_stage_never_publishes_stale_markers() {
        use ticad_core::ops::Op;
        use ticad_model::{NetId, Track};

        let jobs = Arc::new(Jobs::new(2));
        let board = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../corpus/boards/pic_programmer/pic_programmer.kicad_pcb");
        let mut s = Session::open(&board).unwrap();

        let shared = Arc::new(DrcShared::default());
        let started = Arc::new(AtomicBool::new(false));
        let gate = Arc::new((Mutex::new(false), Condvar::new()));
        let stages: Vec<Arc<dyn Stage>> =
            crate::pipeline::engine_stages(shared.clone(), Default::default(), None, true)
                .into_iter()
                .map(|st| {
                    if st.key() == KEY {
                        Arc::new(Held {
                            inner: st,
                            started: started.clone(),
                            gate: gate.clone(),
                        }) as Arc<dyn Stage>
                    } else {
                        st
                    }
                })
                .collect();
        let pipe = Arc::new(Pipeline::new(jobs.clone(), s.latest(), stages).unwrap());
        s.set_pipeline(pipe.clone());

        // Let initial run start and wait at the gate, then open it so rev=0 completes.
        let t0 = Instant::now();
        while !started.load(Ordering::SeqCst) {
            assert!(t0.elapsed() < Duration::from_secs(10));
            std::thread::sleep(Duration::from_millis(1));
        }
        *gate.0.lock().unwrap() = true;
        gate.1.notify_all();
        while !pipe.is_current() {
            assert!(t0.elapsed() < Duration::from_secs(10));
            std::thread::sleep(Duration::from_millis(1));
        }

        // Now close the gate again and commit a violation (rev=1).
        *gate.0.lock().unwrap() = false;
        started.store(false, Ordering::SeqCst);
        let viol_uuid = "dddddddd-0000-0000-0000-000000000001".to_owned();
        let track = {
            let ref_t = &s.board.tracks[0];
            Track {
                geom: ref_t.geom.clone(),
                width: ref_t.width,
                layer: ref_t.layer,
                net: NetId(if ref_t.net.0 == 1 { 2 } else { 1 }),
                locked: false,
                uuid: viol_uuid.clone(),
            }
        };
        s.apply(vec![Op::AddTrack(track)]).unwrap();

        let t1 = Instant::now();
        while !started.load(Ordering::SeqCst) {
            assert!(t1.elapsed() < Duration::from_secs(10));
            std::thread::sleep(Duration::from_millis(1));
        }

        // Supersede rev=1 with rev=2 (removing the violating track) before rev=1 finishes!
        s.apply(vec![Op::RemoveTrack { uuid: viol_uuid.clone() }])
            .unwrap();
        *gate.0.lock().unwrap() = true;
        gate.1.notify_all();

        let t2 = Instant::now();
        while !pipe.is_current() {
            assert!(t2.elapsed() < Duration::from_secs(10));
            std::thread::sleep(Duration::from_millis(1));
        }
        let snap = s.latest().load();
        let store = crate::markers::online_from_snapshot(&snap).expect("markers published for rev=2");
        assert!(
            store
                .iter()
                .all(|m| m.key.item_uuids.iter().all(|u| u != &viol_uuid)),
            "superseded rev=1 leaked stale marker"
        );
        assert!(
            shared.markers().is_empty(),
            "DrcStage must remain pure and never mutate DrcShared::markers"
        );
    }

    #[test]
    fn per_net_checks_run_online_and_cache_untouched_nets() {
        use ticad_core::ops::Op;
        use ticad_model::{LayerId, NetId, Track, TrackGeom};

        let jobs = Arc::new(Jobs::new(2));
        let board = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../corpus/boards/pic_programmer/pic_programmer.kicad_pcb");
        let mut s = Session::open(&board).unwrap();

        let shared = Arc::new(DrcShared::default());
        let stages = crate::pipeline::engine_stages(shared.clone(), Default::default(), None, true);
        let pipe = Arc::new(Pipeline::new(jobs, s.latest(), stages).unwrap());
        s.set_pipeline(pipe.clone());

        let t0 = Instant::now();
        while !pipe.is_current() {
            assert!(t0.elapsed() < Duration::from_secs(10));
            std::thread::sleep(Duration::from_millis(1));
        }

        // Add a dangling track on net 1.
        let dangling_uuid = "dddddddd-0000-0000-0000-000000000099".to_owned();
        s.apply(vec![Op::AddTrack(Track {
            geom: TrackGeom::Segment {
                a: Point::mm(5.0, 5.0),
                b: Point::mm(7.0, 5.0),
            },
            width: 250_000,
            layer: LayerId::F_CU,
            net: NetId(1),
            locked: false,
            uuid: dangling_uuid.clone(),
        })])
        .unwrap();

        let t1 = Instant::now();
        while !pipe.is_current() {
            assert!(t1.elapsed() < Duration::from_secs(10));
            std::thread::sleep(Duration::from_millis(1));
        }
        let snap1 = s.latest().load();
        let out1 = shared.online(&snap1).expect("online DrcOut at rev=1");
        assert!(
            out1.net_scoped
                .iter()
                .any(|f| f.kind == "track_dangling" && f.violation_key.item_uuids.contains(&dangling_uuid)),
            "expected track_dangling in online net_scoped violations"
        );

        // Edit a different net (net 2): the cached track_dangling on net 1 must be preserved.
        s.apply(vec![Op::AddTrack(Track {
            geom: TrackGeom::Segment {
                a: Point::mm(20.0, 20.0),
                b: Point::mm(22.0, 20.0),
            },
            width: 250_000,
            layer: LayerId::F_CU,
            net: NetId(2),
            locked: false,
            uuid: "dddddddd-0000-0000-0000-000000000098".to_owned(),
        })])
        .unwrap();

        let t2 = Instant::now();
        while !pipe.is_current() {
            assert!(t2.elapsed() < Duration::from_secs(10));
            std::thread::sleep(Duration::from_millis(1));
        }
        let snap2 = s.latest().load();
        let out2 = shared.online(&snap2).expect("online DrcOut at rev=2");
        assert!(
            out2.net_scoped
                .iter()
                .any(|f| f.kind == "track_dangling" && f.violation_key.item_uuids.contains(&dangling_uuid)),
            "cached track_dangling on untouched net 1 was lost"
        );
    }

    #[test]
    fn net_violations_preserves_cached_netless_violation() {
        let mut board = Board::default();
        board.nets = vec!["".to_owned(), "VCC".to_owned(), "GND".to_owned()].into();
        let idx = ticad_geom::CopperIndex::build(&board);
        let conn = ticad_conn::compute(&board, &idx);
        let bbox = HashMap::new();
        let netless = Found::new(
            &board,
            &bbox,
            ticad_drc::Violation {
                kind: "synthetic_netless",
                rule: "synthetic_netless".to_owned(),
                pos: Point::mm(1.0, 1.0),
                layer: None,
                required: None,
                actual: None,
                severity: ticad_drc::Severity::Warning,
                items: Vec::new(),
                item_uuids: Vec::new(),
                state: ticad_drc::ViolationState::Open,
            },
        );
        assert!(netless.net_names.is_empty());
        let prev = DrcOut {
            rev: 1,
            epoch: 0,
            mode: ticad_drc::DrcMode::Online,
            local: Vec::new(),
            net_scoped: vec![netless.clone()],
            all: vec![netless.clone()],
            markers: Arc::new(crate::markers::MarkerStore::new()),
            library: None,
            parity_notice: None,
        };
        let dirty_nets = BTreeSet::new();
        let out = net_violations(
            &board,
            &idx,
            &conn,
            &bbox,
            NetScope::Incremental(&prev, vec![ticad_model::NetId(1)], &dirty_nets),
            ticad_drc::DrcMode::Online,
            None,
            &ticad_geom::par::NoCtx,
        )
        .expect("incremental net_violations");
        assert!(
            out.iter().any(|f| f.kind == "synthetic_netless"),
            "cached net-scoped violation with no net_names was dropped"
        );
    }
}
