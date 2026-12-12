//! Derived DRC violation marker store on the board snapshot (T2.526, ARCH_DRC_008).
//!
//! Markers are derived data keyed by [`ViolationKey`]: they are not board items and clearing them
//! does not create an undo step. Each DRC run replaces the markers of the checks and regions it
//! covered so stale markers are cleared and never accumulate.

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use ticad_core::pipeline::StageKey;
use ticad_core::snapshot::Snapshot;
use ticad_drc::{Severity, Violation, ViolationKey, ViolationState};
use ticad_geom::ItemRef;
use ticad_model::{Board, LayerId, Nm, Point, Rect};

use crate::pipeline::drc::Found;

/// The snapshot stage key under which [`MarkerStore`] is published.
pub const KEY: StageKey = "markers";

/// A single derived DRC violation marker.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Marker {
    pub key: ViolationKey,
    pub kind: &'static str,
    pub rule: String,
    pub pos: Point,
    pub layer: Option<LayerId>,
    pub required: Option<Nm>,
    pub actual: Option<Nm>,
    pub severity: Severity,
    pub state: ViolationState,
    pub items: Vec<String>,
    pub boxes: Vec<Rect>,
}

impl Marker {
    pub(crate) fn from_found(f: &Found) -> Self {
        Self {
            key: f.violation_key.clone(),
            kind: f.kind,
            rule: f.rule.clone(),
            pos: f.pos,
            layer: f.layer,
            required: f.required,
            actual: f.actual,
            severity: f.severity,
            state: f.state,
            items: f.items.clone(),
            boxes: f.boxes.clone(),
        }
    }

    pub(crate) fn from_violation(b: &Board, bbox_of: &HashMap<ItemRef, Rect>, v: &Violation) -> Self {
        let mut boxes: Vec<Rect> = v
            .items
            .iter()
            .filter(|i| !matches!(i, ItemRef::ZoneFill { .. }))
            .filter_map(|i| bbox_of.get(i).copied())
            .collect();
        let only_fills = !v.items.is_empty() && v.items.iter().all(|i| matches!(i, ItemRef::ZoneFill { .. }));
        if boxes.is_empty() && !only_fills {
            boxes.push(Rect::from_points(v.pos, v.pos));
        }
        let mut items: Vec<String> = v.items.iter().map(|i| ticad_drc::describe(b, *i)).collect();
        if items.is_empty() && !v.rule.is_empty() {
            items.push(v.rule.clone());
        }
        Self {
            key: v.key(),
            kind: v.kind,
            rule: v.rule.clone(),
            pos: v.pos,
            layer: v.layer,
            required: v.required,
            actual: v.actual,
            severity: v.severity,
            state: v.state,
            items,
            boxes,
        }
    }

    pub(crate) fn from_external(f: &ticad_drc::findings::ValidatedFinding) -> Self {
        let mut items = vec![f.source.clone()];
        if !f.description.is_empty() {
            items.push(f.description.clone());
        }
        Self {
            key: ViolationKey {
                check: "external",
                item_uuids: vec![f.id.clone()],
                layer: f.layer,
            },
            kind: "external",
            rule: f.title.clone(),
            pos: f.pos,
            layer: f.layer,
            required: None,
            actual: None,
            severity: f.severity,
            state: ViolationState::Open,
            items,
            boxes: f.boxes.clone(),
        }
    }

    /// True when this marker falls inside or touches `region`.
    pub fn in_region(&self, region: &Rect) -> bool {
        region.contains(self.pos) || self.boxes.iter().any(|b| region.intersects(b))
    }
}

/// Snapshot-attached store of DRC violation markers, keyed by [`ViolationKey`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MarkerStore {
    markers: BTreeMap<ViolationKey, Marker>,
}

impl MarkerStore {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn len(&self) -> usize {
        self.markers.len()
    }

    pub fn is_empty(&self) -> bool {
        self.markers.is_empty()
    }

    pub fn get(&self, key: &ViolationKey) -> Option<&Marker> {
        self.markers.get(key)
    }

    pub fn contains(&self, key: &ViolationKey) -> bool {
        self.markers.contains_key(key)
    }

    pub fn iter(&self) -> impl Iterator<Item = &Marker> {
        self.markers.values()
    }

    /// Delete all markers from the store.
    pub fn clear(&mut self) {
        self.markers.clear();
    }

    /// Replace the markers of the checks and region covered by a DRC run.
    ///
    /// - When `region` is `None`, every marker matching `covered_checks` (or all markers when
    ///   `covered_checks` is `None`) is removed before inserting `new_markers`.
    /// - When `region` is `Some(r)`, only markers inside `r` (and matching `covered_checks`) are
    ///   removed before inserting `new_markers`; markers outside `r` are preserved.
    pub fn replace_run(&mut self, region: Option<Rect>, covered_checks: Option<&[&'static str]>, new_markers: Vec<Marker>) {
        self.markers.retain(|_, m| {
            // Imported external findings stay until explicitly replaced or cleared.
            if m.kind == "external" && covered_checks.is_none_or(|checks| !checks.contains(&"external")) {
                return true;
            }
            let check_covered = covered_checks.is_none_or(|checks| checks.contains(&m.kind));
            let region_covered = region.is_none_or(|r| m.in_region(&r));
            !(check_covered && region_covered)
        });
        for m in new_markers {
            self.markers.insert(m.key.clone(), m);
        }
    }
}

/// Read the batch/foreground [`MarkerStore`] attached to `snap` under [`KEY`], if any.
pub fn from_snapshot(snap: &Snapshot) -> Option<Arc<MarkerStore>> {
    snap.stage(KEY)?.clone().downcast::<MarkerStore>().ok()
}

/// Read the online incremental [`MarkerStore`] from the DRC pipeline stage on `snap`, if any.
pub fn online_from_snapshot(snap: &Snapshot) -> Option<Arc<MarkerStore>> {
    snap.stage(crate::pipeline::drc::KEY)?
        .downcast_ref::<crate::pipeline::drc::DrcOut>()
        .map(|out| out.markers.clone())
}

/// Read the batch/foreground [`MarkerStore`] under [`KEY`] if present, otherwise the online
/// incremental store from the DRC pipeline stage.
pub fn any_from_snapshot(snap: &Snapshot) -> Option<Arc<MarkerStore>> {
    from_snapshot(snap).or_else(|| online_from_snapshot(snap))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mk_marker(check: &'static str, uuid: &str, x_mm: f64, y_mm: f64) -> Marker {
        let pos = Point::mm(x_mm, y_mm);
        Marker {
            key: ViolationKey {
                check,
                item_uuids: vec![uuid.to_owned()],
                layer: None,
            },
            kind: check,
            rule: check.to_owned(),
            pos,
            layer: None,
            required: None,
            actual: None,
            severity: Severity::Error,
            state: ViolationState::Open,
            items: vec![uuid.to_owned()],
            boxes: vec![Rect::from_points(pos, pos)],
        }
    }

    #[test]
    fn replace_run_clears_stale_and_deduplicates() {
        let mut store = MarkerStore::new();
        let m1 = mk_marker("clearance", "u1", 10.0, 10.0);
        let m2 = mk_marker("clearance", "u2", 40.0, 40.0);
        store.replace_run(None, None, vec![m1.clone(), m2.clone()]);
        assert_eq!(store.len(), 2);

        // Re-running full board with only m2 removes m1.
        store.replace_run(None, None, vec![m2.clone()]);
        assert_eq!(store.len(), 1);
        assert!(!store.contains(&m1.key));
        assert!(store.contains(&m2.key));
    }

    #[test]
    fn replace_run_respects_region_and_checks() {
        let mut store = MarkerStore::new();
        let m1 = mk_marker("clearance", "u1", 10.0, 10.0);
        let m2 = mk_marker("clearance", "u2", 40.0, 40.0);
        let m3 = mk_marker("track_width", "u3", 10.0, 12.0);
        store.replace_run(None, None, vec![m1.clone(), m2.clone(), m3.clone()]);

        // Replace only "clearance" in region (0..25, 0..25) with empty list.
        let r = Rect::from_points(Point::mm(0.0, 0.0), Point::mm(25.0, 25.0));
        store.replace_run(Some(r), Some(&["clearance"]), Vec::new());

        assert!(!store.contains(&m1.key), "m1 inside region and covered check must be cleared");
        assert!(store.contains(&m2.key), "m2 outside region must be preserved");
        assert!(store.contains(&m3.key), "m3 different check must be preserved");
    }
}
