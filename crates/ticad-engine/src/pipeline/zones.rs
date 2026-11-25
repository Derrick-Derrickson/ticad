//! The zone staleness stage (ARCH_ZONE_001, ARCH_CORE_003).
//!
//! A zone fill is out of date once a commit touched copper or rules it depends on. The stage
//! marks such zones and publishes the set of marks in the snapshot under [`KEY`]. The marks are
//! derived data: they are never saved, and a refill clears them.
//!
//! Rules, applied to the union of the changes since the stage's last published result:
//! - a zone whose fills were replaced by a commit that touched it (a refill) is cleared;
//! - a zone is marked when a changed area meets its outline, grown by its clearance, on one of
//!   its layers;
//! - a zone is marked when a net of it gained or lost an item (its membership changed);
//! - when the whole board may have changed (no area), every zone is marked if a rule setting
//!   changed or an item other than a zone was added, removed or modified, so a refill commit
//!   (which only replaces zone fills) marks nothing.
//!
//! The automatic refill preference is not part of this stage.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use ticad_core::changes::ChangeSet;
use ticad_core::jobs::JobCtx;
use ticad_core::pipeline::Stage;
use ticad_core::snapshot::{Part, Snapshot};
use ticad_model::{Board, ItemKind, LayerId, Point, Rect, Zone};

/// Key of this stage in the pipeline and in the snapshot.
pub const KEY: &str = "zones.stale";

type Fills = Arc<Vec<(LayerId, Vec<Point>)>>;

/// The published result: the uuids of the zones whose fills are out of date, and the fills each
/// zone had when the stage last looked (a changed fill means the zone was refilled).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Stale {
    pub zones: BTreeSet<String>,
    seen: BTreeMap<String, Fills>,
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

/// The stale state after `dirty` on `b`, given the state `prev` published before it.
fn update(b: &Board, dirty: &ChangeSet, prev: &Stale) -> Stale {
    let whole = dirty.is_whole_board();
    let other_items = dirty
        .added
        .iter()
        .chain(&dirty.removed)
        .chain(&dirty.modified)
        .any(|r| r.kind != ItemKind::Zone);
    let membership = !dirty.added.is_empty() || !dirty.removed.is_empty();
    let mut out = Stale::default();
    for z in b.zones.iter().filter(|z| z.keepout.is_none()) {
        let refilled = dirty.modified.iter().any(|r| r.kind == ItemKind::Zone && r.uuid == z.uuid)
            && prev.seen.get(&z.uuid).is_some_and(|f| !Arc::ptr_eq(f, &z.fills));
        let was_stale = prev.zones.contains(&z.uuid);
        let mark = if refilled {
            false
        } else if whole {
            !dirty.settings.is_empty() || other_items || was_stale
        } else {
            was_stale || meets(z, dirty) || (membership && dirty.nets.contains(b.net_name(z.net)))
        };
        if mark {
            out.zones.insert(z.uuid.clone());
        }
        out.seen.insert(z.uuid.clone(), z.fills.clone());
    }
    out
}

/// True when a changed area on one of the zone's layers meets the zone's outline.
fn meets(z: &Zone, dirty: &ChangeSet) -> bool {
    let Some(areas) = &dirty.layer_areas else { return false };
    // A change within the clearance of the outline can knock the fill back, so grow the outline.
    let bbox = outline_box(z).inflate(z.clearance);
    areas.iter().any(|(layer, r)| z.layers.contains(*layer) && r.intersects(&bbox))
}

fn outline_box(z: &Zone) -> Rect {
    let mut r = Rect::EMPTY;
    for p in z.outline.iter().flatten() {
        r.add_point(*p);
    }
    r
}
