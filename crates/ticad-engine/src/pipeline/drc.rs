//! The online DRC stage (ARCH_CORE_003, ARCH_DRC_001) and the check that the foreground
//! `check.drc` shares with it.
//!
//! The stage runs after every commit on the derived-data pipeline. It re-checks the rectangle a
//! commit touched and keeps the cached violations elsewhere, then publishes the whole violation
//! list into the snapshot. `check.drc` reuses that list when it is current for its revision;
//! otherwise it runs the same checks itself, incrementally from the last cached result when it can.
//! A violation is identified by [`Found::key`], so results compare equal however they were reached.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use ticad_core::jobs::JobCtx;
use ticad_core::pipeline::{Stage, StageKey};
use ticad_core::snapshot::{Part, Snapshot};
use ticad_core::ChangeSet;
use ticad_geom::{CopperIndex, ItemRef};
use ticad_model::{Board, Nm, Point, Rect};

/// The key of the DRC stage, under which its result is published in the snapshot.
pub(crate) const KEY: StageKey = "drc";

/// A violation with its items already described, so it stays valid after edits elsewhere
/// (item indices shift; descriptions and positions do not).
#[derive(Clone, Debug)]
pub(crate) struct Found {
    pub(crate) kind: &'static str,
    pub(crate) pos: Point,
    pub(crate) layer: Option<ticad_model::LayerId>,
    pub(crate) required: Option<Nm>,
    pub(crate) actual: Option<Nm>,
    pub(crate) items: Vec<String>,
    /// Bounding box of each item except zone fills: a cached violation is re-checked when an
    /// edit touches one of these (then that item is inside the re-checked area).
    pub(crate) boxes: Vec<Rect>,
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
        Found { kind: v.kind, pos: v.pos, layer: v.layer, required: v.required, actual: v.actual, items: v.items.iter().map(|i| ticad_drc::describe(b, *i)).collect(), boxes }
    }

    pub(crate) fn key(&self) -> String {
        let mut items = self.items.clone();
        items.sort();
        format!("{}|{}", self.kind, items.join("|"))
    }
}

/// The result of one DRC run on a board revision.
pub(crate) struct DrcOut {
    /// Revision of the board that was checked.
    pub(crate) rev: u64,
    /// Rules epoch the run belongs to (see [`DrcShared::invalidate`]).
    epoch: u64,
    /// Copper and edge violations: the part an incremental run keeps and re-checks.
    pub(crate) local: Vec<Found>,
    /// Every violation: `local` plus the whole-board checks.
    pub(crate) all: Vec<Found>,
}

/// State shared by the stage and the foreground check: the cache of the newest foreground check
/// (what an incremental check starts from), and the rules epoch.
#[derive(Default)]
pub(crate) struct DrcShared {
    epoch: AtomicU64,
    last: Mutex<Option<Arc<DrcOut>>>,
}

impl DrcShared {
    /// The rules changed without a commit: forget the cached result, so the next run checks all.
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
        &[]
    }

    fn run(&self, _ctx: &JobCtx, snap: &Snapshot, dirty: &ChangeSet, previous: Option<&Part>) -> Part {
        let epoch = self.shared.epoch();
        let prev = match previous {
            Some(Part::Stage(_, v)) => v.clone().downcast::<DrcOut>().ok(),
            _ => None,
        }
        .filter(|o| o.epoch == epoch);
        // A rules setting in the change set may change any check: then nothing is kept.
        let rects = if dirty.settings.is_empty() { dirty_rects(dirty) } else { None };
        let idx = index_of(snap);
        let bbox = bbox_map(&idx);
        let scope = match (&prev, rects) {
            (Some(p), Some(r)) => Scope::incremental(p, r),
            _ => Scope::Board,
        };
        let local = local_violations(&snap.board, &idx, &bbox, scope, None);
        // The stage's result goes to the snapshot only: the foreground cache (`DrcShared::last`)
        // is set by foreground checks, so an invalidated cache stays empty until one runs.
        Part::Stage(KEY, Arc::new(finish(&snap.board, &idx, &bbox, snap.rev, epoch, local)))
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

/// The index of `snap`: the one attached to it, or a fresh build.
pub(crate) fn index_of(snap: &Snapshot) -> Arc<CopperIndex> {
    snap.index().cloned().unwrap_or_else(|| Arc::new(CopperIndex::build(&snap.board)))
}

/// The bounding box of every item (union over its parts), for [`Found::new`].
pub(crate) fn bbox_map(idx: &CopperIndex) -> HashMap<ItemRef, Rect> {
    let mut m: HashMap<ItemRef, Rect> = HashMap::new();
    for it in &idx.items {
        m.entry(it.item).and_modify(|x| *x = x.union(&it.bbox)).or_insert(it.bbox);
    }
    m
}

/// The rectangles a change set touched: `None` (check everything) when it has no area.
fn dirty_rects(dirty: &ChangeSet) -> Option<Vec<Rect>> {
    match dirty.area {
        None => None,
        Some(a) if a.is_empty() => Some(Vec::new()),
        Some(a) => Some(vec![a]),
    }
}

/// Copper and edge violations of `b` in `scope`. An incremental scope keeps every cached
/// violation that touches none of its rectangles and re-checks the rectangles; `gpu` (a whole-board
/// copper search on the GPU) applies to the whole board only.
/// Copper and edge violations of `b` in `scope`. An incremental scope keeps the cached violations
/// that touch none of its rectangles and re-checks the rectangles; `gpu` (a copper search on the
/// GPU) applies to the whole board and to a region.
pub(crate) fn local_violations(b: &Board, idx: &CopperIndex, bbox: &HashMap<ItemRef, Rect>, scope: Scope, gpu: Option<&ticad_gpu::CapsuleBroadphase>) -> Vec<Found> {
    match scope {
        Scope::Board => local_checks(b, idx, &ticad_drc::DrcOptions { region: None, skip_unconnected: false }, gpu).into_iter().map(|v| Found::new(b, bbox, v)).collect(),
        Scope::Region(r) => local_checks(b, idx, &ticad_drc::DrcOptions { region: Some(r), skip_unconnected: false }, gpu).into_iter().map(|v| Found::new(b, bbox, v)).collect(),
        Scope::Incremental(prev, rects) => {
            let mut out: Vec<Found> = untouched(prev, &rects).cloned().collect();
            let mut seen: HashSet<String> = out.iter().map(Found::key).collect();
            for r in &rects {
                let o = ticad_drc::DrcOptions { region: Some(*r), skip_unconnected: true };
                for v in local_checks(b, idx, &o, None) {
                    let f = Found::new(b, bbox, v);
                    if seen.insert(f.key()) {
                        out.push(f);
                    }
                }
            }
            out
        }
    }
}

/// Add the whole-board checks to `local`, giving the complete result for `rev`.
pub(crate) fn finish(b: &Board, idx: &CopperIndex, bbox: &HashMap<ItemRef, Rect>, rev: u64, epoch: u64, local: Vec<Found>) -> DrcOut {
    let mut all = local.clone();
    // Per-item and connectivity checks are global and cheap: always run in full.
    all.extend(global_checks(b, idx).into_iter().map(|v| Found::new(b, bbox, v)));
    DrcOut { rev, epoch, local, all }
}

/// Copper clearance (each item pair once, as KiCad reports it) and copper-to-edge checks:
/// the region-restricted part of DRC.
fn local_checks(b: &Board, idx: &CopperIndex, opt: &ticad_drc::DrcOptions, gpu: Option<&ticad_gpu::CapsuleBroadphase>) -> Vec<ticad_drc::Violation> {
    let mut out = match gpu {
        Some(bp) => ticad_drc::copper_clearance_gpu(b, idx, bp, opt),
        None => ticad_drc::copper_clearance(b, idx, opt),
    };
    let mut seen = HashSet::new();
    out.retain(|v| {
        let mut k = v.items.clone();
        k.sort();
        seen.insert((v.kind, k))
    });
    out.extend(ticad_drc::edge_clearance(b, idx, opt));
    out.retain(|v| !b.rules.ignored.iter().any(|k| k == v.kind));
    out
}

/// Per-item sizes, hole-to-hole and unconnected items: whole-board, cheap.
pub(crate) fn global_checks(b: &Board, idx: &CopperIndex) -> Vec<ticad_drc::Violation> {
    let mut out = ticad_drc::sizes(b);
    out.extend(ticad_drc::hole_to_hole(b));
    out.extend(ticad_drc::starved_thermals(b));
    out.extend(ticad_drc::silk::silk_edge_clearance(b));
    out.extend(ticad_drc::silk::silk_over_copper(b));
    for e in ticad_conn::compute(b, idx).ratsnest {
        out.push(ticad_drc::Violation { kind: "unconnected_items", items: vec![e.a_item, e.b_item], pos: e.a, layer: None, required: None, actual: Some(e.length as Nm) });
    }
    out.retain(|v| !b.rules.ignored.iter().any(|k| k == v.kind));
    out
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
