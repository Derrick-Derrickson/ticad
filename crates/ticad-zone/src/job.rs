//! Cancellable zone fill job and fill revision stamps (T2.407, ARCH_ZONE_001, ARCH_CORE_003).
//!
//! [`fill`] fills a chosen set of zones on a [`Snapshot`] through a [`JobCtx`], with progress and
//! cancellation between tasks, returning [`Op::SetZoneFills`] operations for one commit.
//!
//! [`ZoneStage`] tracks which zones are out of date and records on each zone the commit revision
//! it was filled at (derived from [`ChangeSet::rev`], never wall-clock time). [`out_of_date`]
//! reads that stage's published result from a [`Snapshot`].

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use ticad_core::changes::{ChangeSet, Event, Fills};
use ticad_core::jobs::JobCtx;
use ticad_core::ops::Op;
use ticad_core::pipeline::Stage;
use ticad_core::snapshot::{Part, Snapshot};
use ticad_geom::par::{Cancelled, TaskCtx};
use ticad_model::{Board, LayerId, Rect, Zone};
use ticad_rules::Resolver;

use crate::{fill_selected_core, STRIP_SPAN};

/// Identifier of a zone on a board (its UUID).
pub type ZoneId = String;

/// Key of the zone staleness stage in the pipeline and in the snapshot.
pub const KEY: &str = "zones.stale";

/// The published staleness state: out-of-date zone UUIDs, the revision each zone was last filled
/// at, and the stale fills a refill replaced (so undo restores staleness).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Stale {
    pub zones: BTreeSet<String>,
    pub filled_at: BTreeMap<String, u64>,
    /// Auto-refilled polygons per zone UUID published as derived snapshot data (REQ_RTE_143).
    pub auto_fills: BTreeMap<String, Fills>,
    /// Zone UUIDs refilled in the most recent auto-refill run (computed or kept from superseded run).
    pub last_refilled: BTreeSet<String>,
    /// Zone UUIDs whose fill was freshly computed in the most recent auto-refill run.
    pub last_computed: BTreeSet<String>,
    /// Zone UUIDs whose fill was reused from a superseded auto-refill run.
    pub last_reused: BTreeSet<String>,
    replaced: BTreeMap<String, Fills>,
    prev_filled_at: BTreeMap<String, u64>,
}

/// The zone staleness pipeline stage.
pub struct ZoneStage;

/// The stale set published in `snap`, if the stage has a result for its revision.
pub fn stale_in(snap: &Snapshot) -> Option<BTreeSet<String>> {
    snap.stage(KEY)?.downcast_ref::<Stale>().map(|s| s.zones.clone())
}

/// The fill revision stamps published in `snap`, if the stage has a result for its revision.
pub fn filled_at_in(snap: &Snapshot) -> Option<&BTreeMap<String, u64>> {
    snap.stage(KEY)?.downcast_ref::<Stale>().map(|s| &s.filled_at)
}

/// The zones whose fills are out of date in `snapshot`, reading the published [`ZoneStage`]
/// result. Returns an empty list if the stage has not published for `snapshot`'s revision.
pub fn out_of_date(snapshot: &Snapshot) -> Vec<ZoneId> {
    stale_in(snapshot).map(|s| s.into_iter().collect()).unwrap_or_default()
}

/// Fill the chosen `zones` on `snapshot` with progress and cancellation between tasks, returning
/// `Op::SetZoneFills` operations for one commit.
pub fn fill(snapshot: &Snapshot, zones: &[ZoneId], ctx: &JobCtx) -> Result<Vec<Op>, Cancelled> {
    fill_in(snapshot, zones, &ctx.tasks())
}

/// Fill the chosen `zones` on `snapshot` through an explicit [`TaskCtx`], returning
/// `Op::SetZoneFills` operations for one commit.
pub fn fill_in(snapshot: &Snapshot, zones: &[ZoneId], tasks: &dyn TaskCtx) -> Result<Vec<Op>, Cancelled> {
    fill_in_with_stats(snapshot, zones, tasks).map(|(ops, _)| ops)
}

/// Fill the chosen `zones` on `snapshot` through an explicit [`TaskCtx`], returning
/// `Op::SetZoneFills` operations for one commit along with fill statistics.
pub fn fill_in_with_stats(
    snapshot: &Snapshot,
    zones: &[ZoneId],
    tasks: &dyn TaskCtx,
) -> Result<(Vec<Op>, crate::FillStats), Cancelled> {
    fill_in_with_stats_dispatch(snapshot, zones, tasks, None)
}

/// [`fill_in_with_stats`] with the fill's candidate stages routed through `dispatch` (which may
/// run them on the GPU; the ops are the same either way, REQ_UI_297). `None` runs them on the CPU.
pub fn fill_in_with_stats_dispatch(
    snapshot: &Snapshot,
    zones: &[ZoneId],
    tasks: &dyn TaskCtx,
    dispatch: Option<&ticad_gpu::Dispatch>,
) -> Result<(Vec<Op>, crate::FillStats), Cancelled> {
    if zones.is_empty() {
        return Ok((Vec::new(), crate::FillStats::default()));
    }
    let selected: BTreeSet<&str> = zones.iter().map(String::as_str).collect();
    let (fills, stats) = fill_selected_core(&snapshot.board, Some(&selected), STRIP_SPAN, tasks, dispatch)?;
    let ops = snapshot
        .board
        .zones
        .iter()
        .zip(fills)
        .filter(|(z, _)| z.keepout.is_none() && selected.contains(z.uuid.as_str()))
        .map(|(z, f)| Op::SetZoneFills { uuid: z.uuid.clone(), fills: Arc::new(f) })
        .collect();
    Ok((ops, stats))
}

impl Stage for ZoneStage {
    fn key(&self) -> &'static str {
        KEY
    }

    fn after(&self) -> &[&'static str] {
        &[]
    }

    // `Engine::stale_zones` (and `fill_zones`, `fill_stale_zones`, `drc_warning`) waits
    // synchronously on this stage, so it stays `JobClass::Pipeline` (the default).
    fn class(&self) -> ticad_core::jobs::JobClass {
        ticad_core::jobs::JobClass::Pipeline
    }

    fn run(&self, _ctx: &JobCtx, snap: &Snapshot, dirty: &ChangeSet, previous: Option<&Part>) -> Part {
        let prev = match previous {
            Some(Part::Stage(_, v)) => v.downcast_ref::<Stale>().cloned().unwrap_or_default(),
            _ => Stale::default(),
        };
        let next = update(&snap.board, dirty, &prev);
        Part::Stage(KEY, Arc::new(next))
    }
}

/// The state of one zone while the events are replayed.
struct Track<'a> {
    zone: &'a Zone,
    /// The zone's outline grown by the largest applicable clearance: a change within it can knock
    /// the fill back.
    reach: Rect,
    stale: bool,
    filled_at: Option<u64>,
    replaced: Option<Fills>,
    prev_filled_at: Option<u64>,
}

/// The stale state after the events of `dirty` on `b`, given the state `prev` published before them.
pub fn update(b: &Board, dirty: &ChangeSet, prev: &Stale) -> Stale {
    let res = Resolver::new(b);
    let max_reach = res.max_clearance(b).max(res.max_edge_clearance(b));
    let mut zs: Vec<Track> = b
        .zones
        .iter()
        .filter(|z| z.keepout.is_none() && z.filled)
        .map(|z| {
            let mut outline = Rect::EMPTY;
            for p in z.outline.iter().flatten() {
                outline.add_point(*p);
            }
            Track {
                zone: z,
                reach: outline.inflate(z.clearance.max(max_reach)),
                stale: prev.zones.contains(&z.uuid),
                filled_at: prev.filled_at.get(&z.uuid).copied(),
                replaced: prev.replaced.get(&z.uuid).cloned(),
                prev_filled_at: prev.prev_filled_at.get(&z.uuid).copied(),
            }
        })
        .collect();
    for ev in &dirty.events {
        match ev {
            Event::Area { layer, area } => {
                // Watch the zone's copper layers as well as Edge.Cuts (board outline clips every
                // copper layer).
                let is_outline = *layer == LayerId::EDGE_CUTS;
                for t in zs.iter_mut().filter(|t| (is_outline || t.zone.layers.contains(*layer)) && area.intersects(&t.reach)) {
                    t.stale = true;
                }
            }
            Event::Members(nets) => {
                for t in zs.iter_mut().filter(|t| nets.contains(b.net_name(t.zone.net))) {
                    t.stale = true;
                }
            }
            Event::Whole => zs.iter_mut().for_each(|t| t.stale = true),
            Event::Refill { rev, uuid, old, new } => {
                if let Some(t) = zs.iter_mut().find(|t| t.zone.uuid == *uuid) {
                    // Undoing a refill that cleared a mark restores the stale fills: stale again.
                    if t.replaced.as_ref().is_some_and(|r| Arc::ptr_eq(r, new)) {
                        t.stale = true;
                        t.filled_at = t.prev_filled_at;
                    } else {
                        if t.stale {
                            t.replaced = Some(old.clone());
                            t.stale = false;
                        }
                        t.prev_filled_at = t.filled_at;
                        t.filled_at = Some(*rev);
                    }
                }
            }
        }
    }
    Stale {
        zones: zs.iter().filter(|t| t.stale).map(|t| t.zone.uuid.clone()).collect(),
        filled_at: zs.iter().filter_map(|t| Some((t.zone.uuid.clone(), t.filled_at?))).collect(),
        auto_fills: BTreeMap::new(),
        last_refilled: BTreeSet::new(),
        last_computed: BTreeSet::new(),
        last_reused: BTreeSet::new(),
        replaced: zs.iter().filter_map(|t| Some((t.zone.uuid.clone(), t.replaced.clone()?))).collect(),
        prev_filled_at: zs.iter().filter_map(|t| Some((t.zone.uuid.clone(), t.prev_filled_at?))).collect(),
    }
}
