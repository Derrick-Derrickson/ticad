//! The zone staleness stage (ARCH_ZONE_001, ARCH_CORE_003).
//!
//! A zone fill is out of date once a commit touched copper or rules it depends on. The stage
//! marks such zones and publishes the set of marks in the snapshot under [`KEY`]. The marks are
//! derived data: they are never saved, and a refill clears them.
//!
//! The stage replays the events of the changes since its last published result, in order (see
//! `ticad_core::changes::Event`), so the marks do not depend on how commits are grouped into runs:
//! - an area change on one of a zone's layers, within its outline grown by its clearance, marks it;
//! - a change of a net's membership marks the zones of that net;
//! - a whole-board change marks every zone;
//! - a refill clears a mark, and an undo of a refill (it puts back the fills the refill replaced,
//!   recognised by identity) marks the zone again.
//!
//! The automatic refill preference is not part of this stage.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use ticad_core::changes::{ChangeSet, Event, Fills};
use ticad_core::jobs::JobCtx;
use ticad_core::pipeline::Stage;
use ticad_core::snapshot::{Part, Snapshot};
use ticad_model::{Board, Rect, Zone};

/// Key of this stage in the pipeline and in the snapshot.
pub const KEY: &str = "zones.stale";

/// The published result: the uuids of the zones whose fills are out of date, and, for each zone
/// whose mark a refill cleared, the stale fills that refill replaced.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Stale {
    pub zones: BTreeSet<String>,
    replaced: BTreeMap<String, Fills>,
}

/// The zone staleness stage.
pub struct ZoneStage;

/// The stale set published in `snap`, if the stage has a result for its revision.
pub fn stale_in(snap: &Snapshot) -> Option<BTreeSet<String>> {
    snap.stage(KEY)?.downcast_ref::<Stale>().map(|s| s.zones.clone())
}

impl Stage for ZoneStage {
    fn key(&self) -> &'static str {
        KEY
    }

    fn after(&self) -> &[&'static str] {
        &[]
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
    /// The zone's outline grown by its clearance: a change within it can knock the fill back.
    reach: Rect,
    stale: bool,
    replaced: Option<Fills>,
}

/// The stale state after the events of `dirty` on `b`, given the state `prev` published before them.
fn update(b: &Board, dirty: &ChangeSet, prev: &Stale) -> Stale {
    let mut zs: Vec<Track> = b
        .zones
        .iter()
        .filter(|z| z.keepout.is_none())
        .map(|z| {
            let mut outline = Rect::EMPTY;
            for p in z.outline.iter().flatten() {
                outline.add_point(*p);
            }
            Track {
                zone: z,
                reach: outline.inflate(z.clearance),
                stale: prev.zones.contains(&z.uuid),
                replaced: prev.replaced.get(&z.uuid).cloned(),
            }
        })
        .collect();
    for ev in &dirty.events {
        match ev {
            Event::Area { layer, area } => {
                for t in zs.iter_mut().filter(|t| t.zone.layers.contains(*layer) && area.intersects(&t.reach)) {
                    t.stale = true;
                }
            }
            Event::Members(nets) => {
                for t in zs.iter_mut().filter(|t| nets.contains(b.net_name(t.zone.net))) {
                    t.stale = true;
                }
            }
            Event::Whole => zs.iter_mut().for_each(|t| t.stale = true),
            Event::Refill { uuid, old, new } => {
                if let Some(t) = zs.iter_mut().find(|t| t.zone.uuid == *uuid) {
                    // Undoing a refill that cleared a mark restores the stale fills: stale again.
                    if t.replaced.as_ref().is_some_and(|r| Arc::ptr_eq(r, new)) {
                        t.stale = true;
                    } else if t.stale {
                        t.replaced = Some(old.clone());
                        t.stale = false;
                    }
                }
            }
        }
    }
    Stale {
        zones: zs.iter().filter(|t| t.stale).map(|t| t.zone.uuid.clone()).collect(),
        replaced: zs.iter().filter_map(|t| Some((t.zone.uuid.clone(), t.replaced.clone()?))).collect(),
    }
}
