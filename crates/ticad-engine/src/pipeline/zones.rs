//! Zone staleness and automatic refill stage (T1.136, T2.461, ARCH_ZONE_001, ARCH_CORE_003).

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex};
use ticad_core::changes::{ChangeSet, Event, Fills};
use ticad_core::jobs::{JobClass, JobCtx};
use ticad_core::ops::Op;
use ticad_core::pipeline::{Stage, StageKey};
use ticad_core::snapshot::{Part, Snapshot};
use ticad_model::geom::{graphic_bbox, track_bbox};
use ticad_model::{Board, LayerId, Rect, Zone};
use ticad_rules::Resolver;

pub use ticad_zone::job::{stale_in, Stale, KEY};

pub(crate) type ZoneHook = Arc<dyn Fn(&str) + Send + Sync>;
pub(crate) type ZoneHookSlot = Arc<Mutex<Option<ZoneHook>>>;

#[derive(Clone)]
struct CachedZone {
    board: Arc<Board>,
    fills: Fills,
}

#[derive(Default)]
struct AutoRefillCache {
    entries: BTreeMap<String, CachedZone>,
}

/// The zone staleness and automatic refill pipeline stage.
#[derive(Default)]
pub struct ZoneStage {
    cache: Mutex<AutoRefillCache>,
    hook: ZoneHookSlot,
}

impl ZoneStage {
    pub(crate) fn with_hook(hook: ZoneHookSlot) -> Self {
        Self { cache: Mutex::new(AutoRefillCache::default()), hook }
    }
}

/// The auto-refilled polygons published in `snap`, if the stage has a result for its revision.
pub fn auto_fills_in(snap: &Snapshot) -> Option<&BTreeMap<String, Fills>> {
    snap.stage(KEY)?.downcast_ref::<Stale>().map(|s| &s.auto_fills)
}

/// Zone UUIDs refilled in the most recent auto-refill run on `snap`.
pub fn last_refilled_in(snap: &Snapshot) -> Option<BTreeSet<String>> {
    snap.stage(KEY)?.downcast_ref::<Stale>().map(|s| s.last_refilled.clone())
}

/// Zone UUIDs freshly computed in the most recent auto-refill run on `snap`.
pub fn last_computed_in(snap: &Snapshot) -> Option<BTreeSet<String>> {
    snap.stage(KEY)?.downcast_ref::<Stale>().map(|s| s.last_computed.clone())
}

/// Zone UUIDs reused from a superseded auto-refill run on `snap`.
pub fn last_reused_in(snap: &Snapshot) -> Option<BTreeSet<String>> {
    snap.stage(KEY)?.downcast_ref::<Stale>().map(|s| s.last_reused.clone())
}

/// `snap.board` with any auto-refilled zone polygons from `snap` applied. Borrows `snap.board`
/// when no auto-refills are present.
pub fn effective_board(snap: &Snapshot) -> Cow<'_, Board> {
    let Some(fills) = auto_fills_in(snap).filter(|m| !m.is_empty()) else {
        return Cow::Borrowed(&snap.board);
    };
    Cow::Owned(apply_auto_fills(&snap.board, fills))
}

fn apply_auto_fills(b: &Board, auto_fills: &BTreeMap<String, Fills>) -> Board {
    if auto_fills.is_empty() {
        return b.clone();
    }
    let mut out = b.clone();
    for z in out.zones.iter_mut() {
        if let Some(f) = auto_fills.get(&z.uuid) {
            z.fills = f.clone();
        }
    }
    out
}

fn outline_bbox(z: &Zone) -> Rect {
    let mut r = Rect::EMPTY;
    for p in z.outline.iter().flatten() {
        r.add_point(*p);
    }
    r
}

/// Expand `initial` stale zones to include any lower-priority filled copper zones that depend on
/// them (different net, shared copper layer, overlapping reach).
fn expand_dependent_zones(b: &Board, initial: &BTreeSet<String>) -> BTreeSet<String> {
    let mut affected = initial.clone();
    if affected.is_empty() {
        return affected;
    }
    let max_reach = Resolver::new(b).max_clearance(b);
    let mut zones: Vec<&Zone> = b.zones.iter().filter(|z| z.keepout.is_none() && z.filled).collect();
    zones.sort_by_key(|z| std::cmp::Reverse(z.priority));
    let mut affected_boxes: Vec<(&Zone, Rect)> = Vec::new();
    for z in zones {
        let box_z = outline_bbox(z);
        if affected.contains(&z.uuid) {
            affected_boxes.push((z, box_z));
            continue;
        }
        let reach_z = box_z.inflate(z.clearance.max(max_reach));
        let depends = affected_boxes.iter().any(|(hi, hi_box)| {
            hi.priority > z.priority
                && hi.net != z.net
                && z.layers.copper().iter().any(|l| hi.layers.contains(l))
                && reach_z.inflate(hi.clearance).intersects(hi_box)
        });
        if depends {
            affected.insert(z.uuid.clone());
            affected_boxes.push((z, box_z));
        }
    }
    affected
}

fn zone_props_eq(a: &Zone, b: &Zone) -> bool {
    a.keepout == b.keepout
        && a.net == b.net
        && a.layers == b.layers
        && a.priority == b.priority
        && a.outline == b.outline
        && a.clearance == b.clearance
        && a.min_thickness == b.min_thickness
        && a.thermal_gap == b.thermal_gap
        && a.thermal_bridge_width == b.thermal_bridge_width
        && a.pad_connection == b.pad_connection
        && a.island_removal == b.island_removal
        && a.min_island_area == b.min_island_area
        && a.filled == b.filled
        && a.teardrop == b.teardrop
        && a.smoothing == b.smoothing
}

/// True when every input that `ticad_zone` reads to fill `zone_uuid` is identical between
/// `cached` and `current`.
fn zone_inputs_unchanged(cached: &Board, current: &Board, zone_uuid: &str) -> bool {
    let Some(zc) = cached.zones.iter().find(|z| z.uuid == zone_uuid) else {
        return false;
    };
    let Some(zn) = current.zones.iter().find(|z| z.uuid == zone_uuid) else {
        return false;
    };
    if zn.keepout.is_some() || !zn.filled || !zone_props_eq(zc, zn) {
        return false;
    }
    if !Arc::ptr_eq(&cached.rules, &current.rules)
        || cached.custom_rules != current.custom_rules
        || cached.rule_sets != current.rule_sets
        || !Arc::ptr_eq(&cached.nets, &current.nets)
        || cached.layers != current.layers
        || cached.zone_fill_styles.get(zone_uuid) != current.zone_fill_styles.get(zone_uuid)
        || cached.zone_degassing.get(zone_uuid) != current.zone_degassing.get(zone_uuid)
        || cached.zone_cutouts.get(zone_uuid) != current.zone_cutouts.get(zone_uuid)
    {
        return false;
    }
    let res = Resolver::new(current);
    let reach = outline_bbox(zn).inflate(
        zn.clearance
            .max(res.max_clearance(current))
            .max(res.max_edge_clearance(current)),
    );
    // Higher-priority other-net copper zones on shared layers whose outline reaches this zone.
    for z_cur in current.zones.iter().filter(|z| z.keepout.is_none() && z.priority > zn.priority && z.net != zn.net) {
        if zn.layers.copper().iter().any(|l| z_cur.layers.contains(l))
            && outline_bbox(z_cur).inflate(z_cur.clearance).intersects(&reach)
        {
            let Some(z_old) = cached.zones.iter().find(|z| z.uuid == z_cur.uuid) else {
                return false;
            };
            if !zone_props_eq(z_old, z_cur) || z_old.fills != z_cur.fills {
                return false;
            }
        }
    }
    // Diff changed tracks, vias, footprints, graphics, texts, barcodes, and keepout zones.
    if cached.tracks.diff_items(&current.tracks).into_iter().any(|t| zn.layers.contains(t.layer) && track_bbox(t).intersects(&reach)) {
        return false;
    }
    if cached.vias.diff_items(&current.vias).into_iter().any(|v| {
        let (lo, hi) = (v.layers.0.min(v.layers.1), v.layers.0.max(v.layers.1));
        zn.layers.copper().iter().any(|l| lo <= l && l <= hi)
            && Rect::from_points(v.pos, v.pos).inflate(v.size / 2).intersects(&reach)
    }) {
        return false;
    }
    if !cached.footprints.diff_items(&current.footprints).is_empty() {
        return false;
    }
    if cached
        .graphics
        .diff_items(&current.graphics)
        .into_iter()
        .any(|g| (g.layer == LayerId::EDGE_CUTS || zn.layers.contains(g.layer)) && graphic_bbox(g).intersects(&reach))
    {
        return false;
    }
    if !cached.texts.diff_items(&current.texts).is_empty()
        || !cached.barcodes.diff_items(&current.barcodes).is_empty()
    {
        return false;
    }
    if cached
        .zones
        .diff_items(&current.zones)
        .into_iter()
        .any(|z| z.keepout.is_some() && zn.layers.copper().iter().any(|l| z.layers.contains(l)) && outline_bbox(z).intersects(&reach))
    {
        return false;
    }
    true
}

fn publish_zones(board: &Board, next: Stale) -> Part {
    if next.auto_fills.is_empty() {
        Part::Stage(KEY, Arc::new(next))
    } else {
        let eff = Arc::new(apply_auto_fills(board, &next.auto_fills));
        Part::StageWithBoard(KEY, Arc::new(next), eff)
    }
}

impl Stage for ZoneStage {
    fn key(&self) -> StageKey {
        KEY
    }

    fn after(&self) -> &[StageKey] {
        &[]
    }

    fn class(&self) -> JobClass {
        JobClass::Pipeline
    }

    fn run(&self, ctx: &JobCtx, snap: &Snapshot, dirty: &ChangeSet, previous: Option<&Part>) -> Part {
        let prev = match previous {
            Some(Part::Stage(_, v) | Part::StageWithBoard(_, v, _)) => v.downcast_ref::<Stale>().cloned().unwrap_or_default(),
            _ => Stale::default(),
        };
        let mut next = ticad_zone::job::update(&snap.board, dirty, &prev);
        if !snap.board.auto_refill {
            // Auto-refill is off: any previously auto-refilled zones are no longer applied to
            // `snap.board`, so mark them stale again if they still exist on the board.
            for uuid in prev.auto_fills.keys() {
                if snap.board.zones.iter().any(|z| z.uuid == *uuid && z.keepout.is_none() && z.filled) {
                    next.zones.insert(uuid.clone());
                }
            }
            return Part::Stage(KEY, Arc::new(next));
        }

        // Carry over auto-refills from `previous` for zones that remain valid and were not
        // explicitly refilled by a `Refill` event or marked stale.
        let explicit_refills: BTreeSet<&str> = dirty
            .events
            .iter()
            .filter_map(|ev| match ev {
                Event::Refill { uuid, .. } => Some(uuid.as_str()),
                _ => None,
            })
            .collect();
        for z in snap.board.zones.iter().filter(|z| z.keepout.is_none() && z.filled) {
            if !next.zones.contains(&z.uuid)
                && !explicit_refills.contains(z.uuid.as_str())
                && let Some(f) = prev.auto_fills.get(&z.uuid)
            {
                next.auto_fills.insert(z.uuid.clone(), f.clone());
            }
        }

        let targets = expand_dependent_zones(&snap.board, &next.zones);
        if targets.is_empty() {
            return publish_zones(&snap.board, next);
        }

        let mut work_board = apply_auto_fills(&snap.board, &next.auto_fills);
        let mut order: Vec<(u32, String)> = snap
            .board
            .zones
            .iter()
            .filter(|z| targets.contains(&z.uuid))
            .map(|z| (z.priority, z.uuid.clone()))
            .collect();
        order.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));

        for (_, uuid) in order {
            if ctx.cancelled() {
                return publish_zones(&snap.board, next);
            }
            let cached_fills = {
                let cache = self.cache.lock().unwrap();
                cache
                    .entries
                    .get(&uuid)
                    .filter(|c| zone_inputs_unchanged(&c.board, &work_board, &uuid))
                    .map(|c| c.fills.clone())
            };
            let fills = if let Some(f) = cached_fills {
                next.last_reused.insert(uuid.clone());
                f
            } else {
                let work_arc = Arc::new(work_board.clone());
                let work_snap = Snapshot::new(snap.rev, work_arc.clone());
                let Ok(ops) = ticad_zone::job::fill_in(&work_snap, std::slice::from_ref(&uuid), &ctx.tasks()) else {
                    return publish_zones(&snap.board, next);
                };
                let f = ops
                    .into_iter()
                    .find_map(|op| match op {
                        Op::SetZoneFills { fills, .. } => Some(fills),
                        _ => None,
                    })
                    .unwrap_or_else(|| Arc::new(Vec::new()));
                {
                    let mut cache = self.cache.lock().unwrap();
                    cache.entries.insert(uuid.clone(), CachedZone { board: work_arc, fills: f.clone() });
                }
                next.last_computed.insert(uuid.clone());
                f
            };

            if let Some(z) = work_board.zones.iter_mut().find(|z| z.uuid == uuid) {
                z.fills = fills.clone();
            }
            next.auto_fills.insert(uuid.clone(), fills);
            next.zones.remove(&uuid);
            next.filled_at.insert(uuid.clone(), dirty.rev);
            next.last_refilled.insert(uuid.clone());
            if let Some(hook) = self.hook.lock().unwrap().clone() {
                hook(&uuid);
            }
        }

        publish_zones(&snap.board, next)
    }
}
