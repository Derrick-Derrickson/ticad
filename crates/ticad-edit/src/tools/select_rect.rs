//! Rectangle selection and configurable selection modifiers (REQ_UI_109, REQ_UI_110).
//!
//! Left-to-right drags select enclosed objects with a solid rectangle preview;
//! right-to-left drags select touched objects with a dashed rectangle preview.
//! User preferences assign the modifier combinations for add, remove, and toggle
//! (defaults: `Shift`, `Ctrl+Shift`, `Ctrl`).

use crate::appearance::{Appearance, ObjectClass, ZoneDisplayMode};
use crate::pick::Filter;
use crate::prefs::{PrefType, PrefValue, PrefsHandle, Schema as PrefSchema, SettingDef};
use crate::selection::Selection;
use crate::tool::{Modifiers, Overlay, OverlayColor, OverlayPrimitive};
use std::collections::BTreeSet;
use std::sync::Arc;
use ticad_core::lock::is_locked;
use ticad_core::Snapshot;
use ticad_engine::pipeline::index::KEY as INDEX_STAGE_KEY;
use ticad_geom::{ItemIndex, ItemKind as ExtraKind, ItemRef};
use ticad_model::{LayerId, PadKind, Point, Rect};
use ticad_model::wire_bond::bond_ends;

/// Preference path for the modifier combination that adds to the selection (default `Shift`).
pub const PREF_MOD_ADD: &str = "select.modifier_add";

/// Preference path for the modifier combination that removes from the selection (default `Ctrl+Shift`).
pub const PREF_MOD_REMOVE: &str = "select.modifier_remove";

/// Preference path for the modifier combination that toggles items in the selection (default `Ctrl`).
pub const PREF_MOD_TOGGLE: &str = "select.modifier_toggle";

/// Default board item count above which rectangle selection runs off the UI thread.
pub const DEFAULT_OFF_THREAD_THRESHOLD: usize = 2_000;

const RECT_ENCLOSING_COLOR: OverlayColor = OverlayColor::rgba(80, 170, 255, 220);
const RECT_TOUCHING_COLOR: OverlayColor = OverlayColor::rgba(100, 220, 140, 220);

/// Drag rectangle selection mode determined by horizontal drag direction (UIG-084).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RectMode {
    /// Left-to-right drag: select objects fully enclosed by the rectangle.
    Enclosing,
    /// Right-to-left drag: select objects touched (intersected) by the rectangle.
    Touching,
}

impl RectMode {
    /// Determine rectangle mode from drag start and current points.
    pub fn from_drag(start: Point, current: Point) -> Self {
        if current.x >= start.x {
            Self::Enclosing
        } else {
            Self::Touching
        }
    }
}

/// How a click or rectangle selection updates the active selection.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SelectionOp {
    Replace,
    Add,
    Remove,
    Toggle,
}

/// Configured modifier key combinations for add, remove, and toggle (REQ_UI_109, UIG-087).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SelectModifiers {
    pub add: Modifiers,
    pub remove: Modifiers,
    pub toggle: Modifiers,
}

impl Default for SelectModifiers {
    fn default() -> Self {
        Self {
            add: Modifiers { shift: true, ctrl: false, alt: false },
            remove: Modifiers { shift: true, ctrl: true, alt: false },
            toggle: Modifiers { shift: false, ctrl: true, alt: false },
        }
    }
}

impl SelectModifiers {
    /// Load configured modifiers from preferences, falling back to defaults for any missing
    /// or unparseable setting.
    pub fn from_prefs(prefs: &PrefsHandle) -> Self {
        let def = Self::default();
        let read = |key: &str, fallback: Modifiers| {
            prefs
                .get(key)
                .and_then(|v| v.as_str().and_then(parse_modifiers))
                .unwrap_or(fallback)
        };
        Self {
            add: read(PREF_MOD_ADD, def.add),
            remove: read(PREF_MOD_REMOVE, def.remove),
            toggle: read(PREF_MOD_TOGGLE, def.toggle),
        }
    }

    /// Resolve held `modifiers` into a [`SelectionOp`].
    ///
    /// A configured modifier of `Modifiers::NONE` disables that operation so unmodified
    /// input always resolves to [`SelectionOp::Replace`].
    pub fn resolve(&self, modifiers: Modifiers) -> SelectionOp {
        if self.remove.any() && modifiers == self.remove {
            SelectionOp::Remove
        } else if self.add.any() && modifiers == self.add {
            SelectionOp::Add
        } else if self.toggle.any() && modifiers == self.toggle {
            SelectionOp::Toggle
        } else {
            SelectionOp::Replace
        }
    }
}

/// Parse a modifier string (e.g. `"Shift"`, `"Ctrl+Shift"`, `"Ctrl"`, `"Alt"`, `"None"`).
pub fn parse_modifiers(s: &str) -> Option<Modifiers> {
    let trimmed = s.trim();
    if trimmed.is_empty() {
        return None;
    }
    if trimmed.eq_ignore_ascii_case("none") {
        return Some(Modifiers::NONE);
    }
    let mut out = Modifiers::NONE;
    for part in trimmed.split('+') {
        match part.trim().to_ascii_lowercase().as_str() {
            "shift" => out.shift = true,
            "ctrl" | "control" => out.ctrl = true,
            "alt" => out.alt = true,
            _ => return None,
        }
    }
    Some(out)
}

/// Format a [`Modifiers`] value into canonical preference text.
pub fn format_modifiers(m: Modifiers) -> String {
    if !m.any() {
        return "None".into();
    }
    let mut parts = Vec::new();
    if m.ctrl {
        parts.push("Ctrl");
    }
    if m.alt {
        parts.push("Alt");
    }
    if m.shift {
        parts.push("Shift");
    }
    parts.join("+")
}

/// Register the selection modifier preferences into `schema`.
pub fn register_select_rect_prefs(schema: &mut PrefSchema) {
    let defs = [
        (
            PREF_MOD_ADD,
            "Add to selection modifier",
            "Modifier keys held while clicking or dragging to add objects to the selection.",
            "Shift",
        ),
        (
            PREF_MOD_REMOVE,
            "Remove from selection modifier",
            "Modifier keys held while clicking or dragging to remove objects from the selection.",
            "Ctrl+Shift",
        ),
        (
            PREF_MOD_TOGGLE,
            "Toggle selection modifier",
            "Modifier keys held while clicking or dragging to toggle objects in the selection.",
            "Ctrl",
        ),
    ];
    for (path, label, description, default) in defs {
        if schema.get(path).is_none() {
            let _ = schema.register(
                SettingDef::new(
                    path,
                    "Selection",
                    label,
                    description,
                    PrefValue::String(default.into()),
                )
                .with_type(PrefType::String),
            );
        }
    }
}

/// Build the preview overlay for a drag rectangle from `start` to `current`.
///
/// Enclosing (left-to-right) draws a solid rectangle; touching (right-to-left) draws a
/// dashed rectangle.
pub fn rect_preview(start: Point, current: Point) -> Overlay {
    let mut ov = Overlay::new();
    match RectMode::from_drag(start, current) {
        RectMode::Enclosing => ov.push(OverlayPrimitive::Rect {
            a: start,
            b: current,
            filled: false,
            color: RECT_ENCLOSING_COLOR,
        }),
        RectMode::Touching => ov.push(OverlayPrimitive::DashedRect {
            a: start,
            b: current,
            color: RECT_TOUCHING_COLOR,
        }),
    }
    ov
}

/// Apply a [`SelectionOp`] for a single clicked object (or empty space when `uuid` is `None`).
pub fn apply_click_op(sel: &mut Selection, uuid: Option<&str>, op: SelectionOp) {
    match (uuid, op) {
        (Some(id), SelectionOp::Replace) => {
            sel.replace([id.to_string()]);
        }
        (Some(id), SelectionOp::Add) => {
            sel.add(id.to_string());
        }
        (Some(id), SelectionOp::Remove) => {
            sel.remove(id);
        }
        (Some(id), SelectionOp::Toggle) => {
            sel.toggle(id.to_string());
        }
        (None, SelectionOp::Replace) => {
            sel.clear();
        }
        (None, SelectionOp::Add | SelectionOp::Remove | SelectionOp::Toggle) => {}
    }
}

/// Apply a [`SelectionOp`] for a batch of object UUIDs from a rectangle selection.
pub fn apply_selection_op(sel: &mut Selection, uuids: Vec<String>, op: SelectionOp) {
    match op {
        SelectionOp::Replace => {
            sel.replace(uuids);
        }
        SelectionOp::Add => {
            for id in uuids {
                sel.add(id);
            }
        }
        SelectionOp::Remove => {
            for id in uuids {
                sel.remove(&id);
            }
        }
        SelectionOp::Toggle => {
            for id in uuids {
                sel.toggle(id);
            }
        }
    }
}

/// Estimate the number of indexable items on `snapshot` for deciding whether to query off-thread.
pub fn snapshot_item_count(snapshot: &Snapshot) -> usize {
    if let Some(idx) = snapshot
        .stage(INDEX_STAGE_KEY)
        .and_then(|v| v.clone().downcast::<ItemIndex>().ok())
    {
        return idx.copper_count() + idx.extra().len();
    }
    let b = &snapshot.board;
    b.tracks.len()
        + b.vias.len()
        + b.footprints.len()
        + b.zones.len()
        + b.graphics.len()
        + b.texts.len()
        + b.barcodes.len()
        + b.dimensions.len()
}

fn rect_matches(outer: &Rect, inner: &Rect, mode: RectMode) -> bool {
    match mode {
        RectMode::Enclosing => {
            inner.min.x >= outer.min.x
                && inner.min.y >= outer.min.y
                && inner.max.x <= outer.max.x
                && inner.max.y <= outer.max.y
        }
        RectMode::Touching => outer.intersects(inner),
    }
}

/// Query the spatial index for all visible, filter-matching object UUIDs matching `rect`
/// under `mode`.
pub fn rect_select_uuids(
    rect: &Rect,
    mode: RectMode,
    filter: &Filter,
    appearance: &Appearance,
    snapshot: &Snapshot,
) -> Vec<String> {
    let board = &snapshot.board;
    let idx = snapshot
        .stage(INDEX_STAGE_KEY)
        .and_then(|v| v.clone().downcast::<ItemIndex>().ok())
        .unwrap_or_else(|| Arc::new(ItemIndex::build(board)));
    let copper_count = idx.copper_count();
    let areas = board.areas();
    let mut out = BTreeSet::new();

    for layer in appearance.visible_layers() {
        if !filter.matches_layer(layer) {
            continue;
        }
        for item_idx in idx.query(layer, rect) {
            let (uuid, bbox, visible) = if (item_idx as usize) < copper_count {
                let citem = &idx.copper().items[item_idx as usize];
                match citem.item {
                    ItemRef::Track(i) => {
                        let Some(t) = board.tracks.nth(i as usize) else { continue };
                        let vis = filter.tracks && appearance.is_class_visible(ObjectClass::Track);
                        (t.uuid.clone(), citem.bbox, vis)
                    }
                    ItemRef::Via(i) => {
                        let Some(v) = board.vias.nth(i as usize) else { continue };
                        let vis = filter.vias && appearance.is_class_visible(ObjectClass::Via);
                        (v.uuid.clone(), citem.bbox, vis)
                    }
                    ItemRef::Pad { fp, pad } => {
                        let Some(f) = board.footprints.nth(fp as usize) else { continue };
                        let Some(p) = f.pads.get(pad as usize) else { continue };
                        let cls = match p.kind {
                            PadKind::ThruHole | PadKind::NpThruHole => ObjectClass::PadThru,
                            PadKind::Smd | PadKind::Connect | PadKind::Aperture => {
                                if p.layers.contains(LayerId::B_CU)
                                    && !p.layers.contains(LayerId::F_CU)
                                {
                                    ObjectClass::PadBack
                                } else {
                                    ObjectClass::PadFront
                                }
                            }
                        };
                        let vis = filter.pads && appearance.is_class_visible(cls);
                        (p.uuid.clone(), citem.bbox, vis)
                    }
                    ItemRef::ZoneFill { zone, .. } => {
                        let Some(z) = board.zones.nth(zone as usize) else { continue };
                        let vis = filter.zones
                            && appearance.is_class_visible(ObjectClass::Zone)
                            && appearance.zone_display() != ZoneDisplayMode::Hidden;
                        (z.uuid.clone(), citem.bbox, vis)
                    }
                    ItemRef::Graphic(i) => {
                        let Some(g) = board.graphics.nth(i as usize) else { continue };
                        let vis =
                            filter.graphics && appearance.is_class_visible(ObjectClass::Graphic);
                        (g.uuid.clone(), citem.bbox, vis)
                    }
                    ItemRef::Text(i) => {
                        let Some(t) = board.texts.nth(i as usize) else { continue };
                        let vis = filter.text && appearance.is_class_visible(ObjectClass::Text);
                        (t.uuid.clone(), citem.bbox, vis)
                    }
                    ItemRef::Barcode(i) => {
                        let Some(b) = board.barcodes.nth(i as usize) else { continue };
                        let vis = filter.other
                            && filter.barcodes
                            && appearance.is_class_visible(ObjectClass::Graphic);
                        (b.uuid.clone(), citem.bbox, vis)
                    }
                    ItemRef::FpGraphic { fp, .. }
                    | ItemRef::FpBarcode { fp, .. }
                    | ItemRef::Footprint(fp) => {
                        let Some(f) = board.footprints.nth(fp as usize) else { continue };
                        let cls = if f.layer == LayerId::B_CU {
                            ObjectClass::FootprintBack
                        } else {
                            ObjectClass::FootprintFront
                        };
                        let vis = filter.footprints && appearance.is_class_visible(cls);
                        (f.uuid.clone(), citem.bbox, vis)
                    }
                }
            } else {
                let extra = &idx.extra()[item_idx as usize - copper_count];
                match extra.kind {
                    // The footprint is selected through its courtyard graphics (`FpGraphic`).
                    ExtraKind::Courtyard { .. } => continue,
                    ExtraKind::BoardGraphic(i) => {
                        let Some(g) = board.graphics.nth(i as usize) else { continue };
                        let vis =
                            filter.graphics && appearance.is_class_visible(ObjectClass::Graphic);
                        (g.uuid.clone(), extra.bbox, vis)
                    }
                    ExtraKind::Text(i) => {
                        let Some(t) = board.texts.nth(i as usize) else { continue };
                        let vis = filter.text && appearance.is_class_visible(ObjectClass::Text);
                        (t.uuid.clone(), extra.bbox, vis)
                    }
                    ExtraKind::Area(i) => {
                        let Some(a) = areas.get(i as usize) else { continue };
                        let vis = filter.rule_areas && appearance.is_class_visible(ObjectClass::Zone);
                        (a.uuid.clone(), extra.bbox, vis)
                    }
                    ExtraKind::FpGraphic { fp, .. } => {
                        let Some(f) = board.footprints.nth(fp as usize) else { continue };
                        let cls = if f.layer == LayerId::B_CU {
                            ObjectClass::FootprintBack
                        } else {
                            ObjectClass::FootprintFront
                        };
                        let vis = filter.footprints && appearance.is_class_visible(cls);
                        (f.uuid.clone(), extra.bbox, vis)
                    }
                }
            };
            if !visible || !filter.matches_locked(is_locked(board, &uuid)) {
                continue;
            }
            if rect_matches(rect, &bbox, mode) {
                out.insert(uuid);
            }
        }
    }

    if filter.dimensions && appearance.is_class_visible(ObjectClass::Text) {
        for dim in &board.dimensions {
            if !appearance.is_layer_visible(dim.layer)
                || !filter.matches_layer(dim.layer)
                || !filter.matches_locked(is_locked(board, &dim.uuid))
            {
                continue;
            }
            let layout = dim.layout(board);
            let mut bb = Rect::EMPTY;
            for (a, b) in &layout.lines {
                bb = bb.union(&Rect::from_points(*a, *b));
            }
            if !bb.is_empty() && rect_matches(rect, &bb, mode) {
                out.insert(dim.uuid.clone());
            }
        }
    }

    if filter.tracks && appearance.is_class_visible(ObjectClass::WireBond) {
        for (bond, ends) in board.wire_bonds.iter().zip(bond_ends(board)) {
            let Some(e) = ends else { continue };
            if !filter.matches_layer(e.die_layer)
                || !filter.matches_locked(is_locked(board, &bond.uuid))
            {
                continue;
            }
            let bb = Rect::from_points(e.die, e.finger).inflate(bond.diameter / 2);
            if rect_matches(rect, &bb, mode) {
                out.insert(bond.uuid.clone());
            }
        }
    }

    out.into_iter().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rect_mode_direction() {
        assert_eq!(
            RectMode::from_drag(Point::mm(0.0, 0.0), Point::mm(10.0, 5.0)),
            RectMode::Enclosing
        );
        assert_eq!(
            RectMode::from_drag(Point::mm(10.0, 0.0), Point::mm(10.0, 5.0)),
            RectMode::Enclosing
        );
        assert_eq!(
            RectMode::from_drag(Point::mm(10.0, 0.0), Point::mm(9.0, 5.0)),
            RectMode::Touching
        );
    }

    #[test]
    fn parse_and_format_modifiers_round_trip() {
        assert_eq!(
            parse_modifiers("shift"),
            Some(Modifiers { shift: true, ctrl: false, alt: false })
        );
        assert_eq!(
            parse_modifiers("Shift + Ctrl"),
            Some(Modifiers { shift: true, ctrl: true, alt: false })
        );
        assert_eq!(parse_modifiers("none"), Some(Modifiers::NONE));
        assert_eq!(parse_modifiers(""), None);
        assert_eq!(parse_modifiers("Bogus"), None);

        let m = Modifiers { shift: true, ctrl: true, alt: false };
        assert_eq!(format_modifiers(m), "Ctrl+Shift");
        assert_eq!(format_modifiers(Modifiers::NONE), "None");
    }

    #[test]
    fn modifier_resolution_respects_disabled_none() {
        let mods = SelectModifiers {
            add: Modifiers::NONE,
            remove: Modifiers { shift: true, ctrl: false, alt: false },
            toggle: Modifiers { shift: false, ctrl: true, alt: false },
        };
        assert_eq!(mods.resolve(Modifiers::NONE), SelectionOp::Replace);
        assert_eq!(
            mods.resolve(Modifiers { shift: true, ctrl: false, alt: false }),
            SelectionOp::Remove
        );
    }
}
