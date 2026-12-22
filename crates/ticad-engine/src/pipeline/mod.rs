//! The engine's derived-data stages (ARCH_CORE_003): the item index, then connectivity.
//!
//! The stages are registered with the session's [`ticad_core::pipeline::Pipeline`] when a board
//! opens. Queries read their results from the snapshot of the revision they ask about (see
//! `Engine::connectivity`), so no query computes them on the command thread.

pub(crate) mod drc;
pub mod conn;
pub mod index;
pub mod zones;

use std::any::Any;
use std::collections::HashSet;
use std::sync::Arc;
use ticad_core::pipeline::Stage;
use ticad_core::snapshot::{Part, Snapshot};
use ticad_core::ChangeSet;
use ticad_geom::{ItemKind as ExtraKind, ItemRef};
use ticad_model::{Board, ItemKind};

/// The stages of an engine session, in no particular order (the pipeline sorts them).
pub fn stages() -> Vec<Arc<dyn Stage>> {
    vec![
        Arc::new(index::IndexStage),
        Arc::new(conn::ConnStage::default()),
        Arc::new(zones::ZoneStage::default()),
        Arc::new(crate::place_auto::density::DensityStage),
    ]
}

/// The stages of an engine session: `index`, `conn`, `zones`, and optionally the online DRC stage.
pub(crate) fn engine_stages(
    drc: Arc<drc::DrcShared>,
    zone_hook: zones::ZoneHookSlot,
    conn_hook: Option<conn::ConnHook>,
    online_drc: bool,
) -> Vec<Arc<dyn Stage>> {
    let mut v: Vec<Arc<dyn Stage>> = vec![
        Arc::new(index::IndexStage),
        Arc::new(conn::ConnStage::with_hook(conn_hook)),
        Arc::new(zones::ZoneStage::with_hook(zone_hook)),
        Arc::new(crate::place_auto::density::DensityStage),
    ];
    if online_drc {
        v.push(Arc::new(drc::DrcStage { shared: drc }));
    }
    v
}

/// The value a stage published, if it is a `T`.
pub(crate) fn value<T: Any + Send + Sync>(p: &Part) -> Option<Arc<T>> {
    match p {
        Part::Stage(_, v) | Part::StageWithBoard(_, v, _) => v.clone().downcast::<T>().ok(),
        _ => None,
    }
}

/// The value of stage `key` in `snap`, if it is attached for the snapshot's revision and is a `T`.
pub(crate) fn current<T: Any + Send + Sync>(snap: &Snapshot, key: &str) -> Option<Arc<T>> {
    snap.stage(key).and_then(|v| v.clone().downcast::<T>().ok())
}

/// The board positions of the items a commit added or modified, per kind, so that the index and
/// connectivity stages can name them in their own numbering (the uuids of a change set are not
/// positions). Built from the new board: a removed item has no position here, and the stages do
/// not use removals to name items.
#[derive(Default)]
pub(crate) struct Changed {
    tracks: HashSet<u32>,
    vias: HashSet<u32>,
    footprints: HashSet<u32>,
    zones: HashSet<u32>,
    areas: HashSet<u32>,
    graphics: HashSet<u32>,
    texts: HashSet<u32>,
    barcodes: HashSet<u32>,
}

impl Changed {
    /// The changed positions of `dirty` on `b`. `None` when a changed item is of a kind these
    /// stages do not map, or is not on the board: the stages then compute in full.
    pub(crate) fn of(b: &Board, dirty: &ChangeSet) -> Option<Changed> {
        let mut c = Changed::default();
        let mut areas = None;
        for r in dirty.added.iter().chain(&dirty.modified) {
            let u = r.uuid.as_str();
            match r.kind {
                ItemKind::Track => c.tracks.insert(position(b.tracks.iter().map(|t| t.uuid.as_str()), u)?),
                ItemKind::Via => c.vias.insert(position(b.vias.iter().map(|v| v.uuid.as_str()), u)?),
                ItemKind::Footprint => c.footprints.insert(position(b.footprints.iter().map(|f| f.uuid.as_str()), u)?),
                ItemKind::Zone => {
                    c.zones.insert(position(b.zones.iter().map(|z| z.uuid.as_str()), u)?);
                    let area_list = areas.get_or_insert_with(|| b.areas());
                    if let Some(ai) = position(area_list.iter().map(|a| a.uuid.as_str()), u) {
                        c.areas.insert(ai);
                    }
                    true
                }
                ItemKind::Graphic => c.graphics.insert(position(b.graphics.iter().map(|g| g.uuid.as_str()), u)?),
                ItemKind::Text => c.texts.insert(position(b.texts.iter().map(|t| t.uuid.as_str()), u)?),
                ItemKind::Barcode => c.barcodes.insert(position(b.barcodes.iter().map(|k| k.uuid.as_str()), u)?),
                _ => return None,
            };
        }
        Some(c)
    }

    /// True when the copper item `it` is one of the changed items.
    pub(crate) fn copper(&self, it: ItemRef) -> bool {
        match it {
            ItemRef::Track(i) => self.tracks.contains(&i),
            ItemRef::Via(i) => self.vias.contains(&i),
            ItemRef::Pad { fp, .. } | ItemRef::FpGraphic { fp, .. } => self.footprints.contains(&fp),
            ItemRef::ZoneFill { zone, .. } => self.zones.contains(&zone),
            ItemRef::Graphic(i) => self.graphics.contains(&i),
            ItemRef::Text(i) => self.texts.contains(&i),
            ItemRef::Barcode(i) => self.barcodes.contains(&i),
            ItemRef::FpBarcode { fp, .. } | ItemRef::Footprint(fp) => self.footprints.contains(&fp),
        }
    }

    /// True when the non-copper item of kind `k` is one of the changed items.
    pub(crate) fn extra(&self, k: ExtraKind) -> bool {
        match k {
            ExtraKind::BoardGraphic(i) => self.graphics.contains(&i),
            ExtraKind::FpGraphic { fp, .. } | ExtraKind::Courtyard { fp, .. } => self.footprints.contains(&fp),
            ExtraKind::Text(i) => self.texts.contains(&i),
            ExtraKind::Area(i) => self.areas.contains(&i),
        }
    }
}

/// The position of the item with `uuid` among `uuids`.
fn position<'a>(mut uuids: impl Iterator<Item = &'a str>, uuid: &str) -> Option<u32> {
    uuids.position(|u| u == uuid).map(|i| i as u32)
}
