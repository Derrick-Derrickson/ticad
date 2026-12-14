//! Zoom-to-fit commands and zoom-rectangle tool (REQ_UI_023, REQ_UI_024, ARCH_UI_005).
//!
//! Computes bounds from the snapshot's cached extents and spatial index (`ItemIndex` /
//! `CopperIndex`), fits them into the viewport with a configurable margin preference, and
//! provides [`ZoomRectTool`] for interactive drag-to-zoom.

use crate::prefs::{PrefType, PrefValue, PrefsHandle, Schema as PrefSchema, SettingDef};
use crate::selection::Selection;
use crate::tool::{
    Input, MouseButton, Overlay, OverlayColor, OverlayPrimitive, Tool, ToolCommand, ToolStep,
};
use crate::view::{ViewState, ViewportSize};
use crate::view_zoom::ViewHandle;
use std::collections::HashSet;
use ticad_core::Snapshot;
use ticad_engine::command::{Params, Value};
use ticad_engine::pipeline::index::KEY as INDEX_STAGE_KEY;
use ticad_geom::{ItemIndex, ItemKind, ItemRef};
use ticad_model::geom::{graphic_bbox, pad_bbox, track_bbox};
use ticad_model::{Board, Footprint, LayerId, Nm, Point, Rect};

/// Preference path controlling the viewport margin fraction used by zoom-to-fit commands.
pub const PREF_ZOOM_FIT_MARGIN: &str = "view.zoom_fit_margin";

/// Default viewport margin fraction on each side (5%).
pub const DEFAULT_FIT_MARGIN: f64 = 0.05;

const MAX_FIT_MARGIN: f64 = 0.45;
const MIN_ZOOM_RECT_NM: Nm = 1_000;
const ZOOM_RECT_STROKE: OverlayColor = OverlayColor::rgba(80, 170, 255, 230);
const ZOOM_RECT_FILL: OverlayColor = OverlayColor::rgba(80, 170, 255, 45);

/// Result of a zoom-fit or zoom-rect operation, carrying the updated view and a status-bar
/// message (UIG-115).
#[derive(Clone, Debug, PartialEq)]
pub struct FitOutcome {
    pub view: ViewState,
    pub changed: bool,
    pub status: String,
}

impl ViewHandle {
    /// Most recent status-bar message recorded by a zoom-fit or zoom-rect command, if any.
    pub fn status_message(&self) -> Option<String> {
        self.0.lock().unwrap().status_message.clone()
    }

    /// Take and clear the pending status-bar message recorded by a zoom-fit or zoom-rect command.
    pub fn take_status_message(&self) -> Option<String> {
        self.0.lock().unwrap().status_message.take()
    }

    /// Record a status-bar message on the view handle (UIG-115).
    pub fn set_status_message(&self, msg: impl Into<String>) {
        self.0.lock().unwrap().status_message = Some(msg.into());
    }

    /// Mark whether the interactive zoom-rectangle tool has been requested via `view.zoom_rect`.
    pub fn set_zoom_rect_active(&self, active: bool) {
        self.0.lock().unwrap().zoom_rect_active = active;
    }

    /// Take and clear the pending zoom-rectangle tool activation flag.
    pub fn take_zoom_rect_active(&self) -> bool {
        let mut guard = self.0.lock().unwrap();
        std::mem::take(&mut guard.zoom_rect_active)
    }
}

/// Register the zoom-to-fit margin preference in `schema`.
pub fn register_view_fit_prefs(schema: &mut PrefSchema) {
    if schema.get(PREF_ZOOM_FIT_MARGIN).is_none() {
        let _ = schema.register(
            SettingDef::new(
                PREF_ZOOM_FIT_MARGIN,
                "View",
                "Zoom-to-fit margin",
                "Fraction of the viewport reserved as margin on each side when zooming to fit (0.0 to 0.45).",
                PrefValue::Float(DEFAULT_FIT_MARGIN),
            )
            .with_type(PrefType::Float),
        );
    }
}

/// Read the configured zoom-to-fit margin fraction from `prefs`, clamped to `[0.0, 0.45]`.
pub fn fit_margin_from_prefs(prefs: &PrefsHandle) -> f64 {
    match prefs.get(PREF_ZOOM_FIT_MARGIN) {
        Some(PrefValue::Float(v)) if v.is_finite() => v.clamp(0.0, MAX_FIT_MARGIN),
        _ => DEFAULT_FIT_MARGIN,
    }
}

/// Bounding box of the board outline (`Edge.Cuts` graphics, or `board.extents` if no outline
/// graphics exist). Returns `None` when the board has no outline or extents.
pub fn board_outline_bounds(snapshot: &Snapshot) -> Option<Rect> {
    let mut rect = Rect::EMPTY;
    if let Some(idx) = item_index(snapshot) {
        for item in idx.extra() {
            if item.layers.contains(LayerId::EDGE_CUTS)
                && matches!(item.kind, ItemKind::BoardGraphic(_) | ItemKind::FpGraphic { .. })
                && !item.bbox.is_empty()
            {
                rect = rect.union(&item.bbox);
            }
        }
    } else {
        let b = &snapshot.board;
        for g in b.graphics.iter().filter(|g| g.layer == LayerId::EDGE_CUTS) {
            rect = rect.union(&graphic_bbox(g));
        }
        for fp in &b.footprints {
            for (_, g) in fp.board_graphics().filter(|(_, g)| g.layer == LayerId::EDGE_CUTS) {
                rect = rect.union(&graphic_bbox(g));
            }
        }
    }
    if !rect.is_empty() {
        return Some(rect);
    }
    snapshot.board.extents.filter(|ext| !ext.is_empty())
}

/// Bounding box of all objects on the board from the spatial index (falling back to board
/// geometry when the index is not attached). Returns `None` for an empty board.
pub fn all_objects_bounds(snapshot: &Snapshot) -> Option<Rect> {
    all_objects_bounds_with_sheet(snapshot, false)
}

/// Bounding box of all objects on the board, optionally including the drawing-sheet area when
/// `include_sheet` is `true` (REQ_UI_021).
pub fn all_objects_bounds_with_sheet(snapshot: &Snapshot, include_sheet: bool) -> Option<Rect> {
    let mut rect = Rect::EMPTY;
    if let Some(idx) = item_index(snapshot) {
        for item in &idx.copper().items {
            if !item.bbox.is_empty() {
                rect = rect.union(&item.bbox);
            }
        }
        for item in idx.extra() {
            if !item.bbox.is_empty() {
                rect = rect.union(&item.bbox);
            }
        }
    } else {
        rect = rect.union(&snapshot.board.items_bbox());
    }

    // Include unfilled zones or regions not represented in the copper/extra index.
    for z in &snapshot.board.zones {
        for pts in &z.outline {
            for &p in pts {
                rect.add_point(p);
            }
        }
    }
    for r in &snapshot.board.regions {
        for &p in &r.outline {
            rect.add_point(p);
        }
    }
    if let Some(ext) = snapshot.board.extents.filter(|e| !e.is_empty() && rect.is_empty()) {
        rect = ext;
    }
    if include_sheet {
        let (w, h) = snapshot.board.sheet.effective_size();
        if w > 0 && h > 0 {
            let sheet_rect = Rect::from_points(Point::ZERO, Point::new(w, h));
            rect = rect.union(&sheet_rect);
        }
    }
    (!rect.is_empty()).then_some(rect)
}

/// Bounding box of all objects currently in `selection`. Returns `None` when the selection is
/// empty or none of its UUIDs resolve to geometry on `snapshot`.
pub fn selection_bounds(snapshot: &Snapshot, selection: &Selection) -> Option<Rect> {
    if selection.is_empty() {
        return None;
    }
    let selected: HashSet<&str> = selection.iter().map(String::as_str).collect();
    let board = &snapshot.board;
    let mut rect = Rect::EMPTY;

    if let Some(idx) = item_index(snapshot) {
        for item in &idx.copper().items {
            if copper_item_selected(board, item.item, &selected) && !item.bbox.is_empty() {
                rect = rect.union(&item.bbox);
            }
        }
        for item in idx.extra() {
            if extra_item_selected(board, item.kind, &selected) && !item.bbox.is_empty() {
                rect = rect.union(&item.bbox);
            }
        }
    } else {
        for t in &board.tracks {
            if selected.contains(t.uuid.as_str()) {
                rect = rect.union(&track_bbox(t));
            }
        }
        for v in &board.vias {
            if selected.contains(v.uuid.as_str()) {
                rect = rect.union(&Rect::from_points(v.pos, v.pos).inflate(v.size / 2));
            }
        }
        for g in &board.graphics {
            if selected.contains(g.uuid.as_str()) {
                rect = rect.union(&graphic_bbox(g));
            }
        }
        for t in &board.texts {
            if selected.contains(t.uuid.as_str()) {
                for p in ticad_model::annot::vars::resolved_text(board, None, t)
                    .layout(Point::ZERO, 0.0)
                    .bbox
                {
                    rect.add_point(p);
                }
            }
        }
        for fp in &board.footprints {
            let fp_sel = selected.contains(fp.uuid.as_str());
            if fp_sel {
                rect = rect.union(&footprint_bbox(fp));
            } else {
                for p in &fp.pads {
                    if selected.contains(p.uuid.as_str()) {
                        rect = rect.union(&pad_bbox(p));
                    }
                }
                for (_, g) in fp.board_graphics() {
                    if selected.contains(g.uuid.as_str()) {
                        rect = rect.union(&graphic_bbox(g));
                    }
                }
            }
        }
    }

    // Cover zones (including unfilled outlines), regions, and empty footprints.
    for z in &board.zones {
        if selected.contains(z.uuid.as_str()) {
            for pts in &z.outline {
                for &p in pts {
                    rect.add_point(p);
                }
            }
        }
    }
    for r in &board.regions {
        if selected.contains(r.uuid.as_str()) {
            for &p in &r.outline {
                rect.add_point(p);
            }
        }
    }
    for fp in &board.footprints {
        if selected.contains(fp.uuid.as_str()) && rect.is_empty() {
            rect = rect.union(&footprint_bbox(fp));
        }
    }

    (!rect.is_empty()).then_some(rect)
}

/// Zoom `view` to fit the board outline with `margin_fraction` padding.
pub fn zoom_fit_board(
    view: &ViewState,
    snapshot: &Snapshot,
    viewport: ViewportSize,
    margin_fraction: f64,
) -> FitOutcome {
    match board_outline_bounds(snapshot) {
        Some(rect) => FitOutcome {
            view: view.fit_rect(rect, viewport, margin_fraction),
            changed: true,
            status: "Zoomed to fit board outline.".into(),
        },
        None => FitOutcome {
            view: view.clone(),
            changed: false,
            status: "Board outline is empty; nothing to fit.".into(),
        },
    }
}

/// Zoom `view` to fit all objects on the board with `margin_fraction` padding.
pub fn zoom_fit_all(
    view: &ViewState,
    snapshot: &Snapshot,
    viewport: ViewportSize,
    margin_fraction: f64,
) -> FitOutcome {
    zoom_fit_all_with_sheet(view, snapshot, viewport, margin_fraction, false)
}

/// Zoom `view` to fit all objects on the board, optionally including the drawing-sheet area when
/// `include_sheet` is `true` (REQ_UI_021).
pub fn zoom_fit_all_with_sheet(
    view: &ViewState,
    snapshot: &Snapshot,
    viewport: ViewportSize,
    margin_fraction: f64,
    include_sheet: bool,
) -> FitOutcome {
    match all_objects_bounds_with_sheet(snapshot, include_sheet) {
        Some(rect) => FitOutcome {
            view: view.fit_rect(rect, viewport, margin_fraction),
            changed: true,
            status: "Zoomed to fit all objects.".into(),
        },
        None => FitOutcome {
            view: view.clone(),
            changed: false,
            status: "Board is empty; nothing to fit.".into(),
        },
    }
}

/// Zoom `view` to fit the current `selection` with `margin_fraction` padding.
pub fn zoom_fit_selection(
    view: &ViewState,
    snapshot: &Snapshot,
    selection: &Selection,
    viewport: ViewportSize,
    margin_fraction: f64,
) -> FitOutcome {
    match selection_bounds(snapshot, selection) {
        Some(rect) => FitOutcome {
            view: view.fit_rect(rect, viewport, margin_fraction),
            changed: true,
            status: "Zoomed to fit selection.".into(),
        },
        None => FitOutcome {
            view: view.clone(),
            changed: false,
            status: "Selection is empty; nothing to fit.".into(),
        },
    }
}

/// Zoom `view` to fit an explicit dragged rectangle `rect`.
pub fn zoom_to_rect(view: &ViewState, rect: Rect, viewport: ViewportSize) -> FitOutcome {
    if rect.is_empty() || (rect.width() == 0 && rect.height() == 0) {
        return FitOutcome {
            view: view.clone(),
            changed: false,
            status: "Zoom rectangle is empty.".into(),
        };
    }
    FitOutcome {
        view: view.fit_rect(rect, viewport, 0.0),
        changed: true,
        status: "Zoomed to rectangle.".into(),
    }
}

/// Interactive zoom-rectangle tool (`view.zoom_rect`, REQ_UI_024).
///
/// Dragging with the left mouse button (or supplying two `Input::Point` corners) emits a
/// `view.zoom_rect` command with `x1`, `y1`, `x2`, `y2` and finishes.
#[derive(Clone, Debug, Default)]
pub struct ZoomRectTool {
    drag: Option<(Point, Point)>,
    last_rect: Option<Rect>,
}

impl ZoomRectTool {
    pub fn new() -> Self {
        Self::default()
    }

    /// Most recently completed zoom rectangle, if any.
    pub fn last_rect(&self) -> Option<Rect> {
        self.last_rect
    }

    fn complete_rect(&mut self, a: Point, b: Point) -> ToolStep {
        let rect = Rect::from_points(a, b);
        self.drag = None;
        if rect.width() < MIN_ZOOM_RECT_NM && rect.height() < MIN_ZOOM_RECT_NM {
            return ToolStep::cont().with_hint("Drag a rectangle to zoom.");
        }
        self.last_rect = Some(rect);
        let cmd = ToolCommand::new(
            "view.zoom_rect",
            Params::new()
                .with("x1", Value::Length(rect.min.x))
                .with("y1", Value::Length(rect.min.y))
                .with("x2", Value::Length(rect.max.x))
                .with("y2", Value::Length(rect.max.y)),
        );
        ToolStep::finish(vec![cmd])
    }
}

impl Tool for ZoomRectTool {
    fn id(&self) -> &str {
        "view.zoom_rect"
    }

    fn title(&self) -> &str {
        "Zoom to Rectangle"
    }

    fn activate(&mut self, _snapshot: &Snapshot) -> ToolStep {
        self.drag = None;
        ToolStep::cont().with_hint("Drag a rectangle to zoom.")
    }

    fn on_input(&mut self, input: &Input, _snapshot: &Snapshot) -> ToolStep {
        match input {
            Input::PointerDown { point, button: MouseButton::Left, .. } => {
                self.drag = Some((*point, *point));
                ToolStep::cont()
            }
            Input::PointerMove { point, .. } => {
                if let Some((_, end)) = &mut self.drag {
                    *end = *point;
                }
                ToolStep::cont()
            }
            Input::PointerUp { point, button: MouseButton::Left, .. } => {
                let Some((start, _)) = self.drag else {
                    return ToolStep::cont();
                };
                self.complete_rect(start, *point)
            }
            Input::Point(point) => match self.drag {
                None => {
                    self.drag = Some((*point, *point));
                    ToolStep::cont().with_hint("Select opposite corner for zoom rectangle.")
                }
                Some((start, _)) => self.complete_rect(start, *point),
            },
            _ => ToolStep::cont(),
        }
    }

    fn preview(&self) -> Overlay {
        let mut overlay = Overlay::new();
        if let Some((a, b)) = self.drag {
            overlay.push(OverlayPrimitive::Rect { a, b, filled: true, color: ZOOM_RECT_FILL });
            overlay.push(OverlayPrimitive::Rect { a, b, filled: false, color: ZOOM_RECT_STROKE });
        }
        overlay
    }

    fn cancel(&mut self) -> ToolStep {
        if self.drag.take().is_some() {
            ToolStep::cont()
        } else {
            ToolStep::cancel()
        }
    }
}

fn item_index(snapshot: &Snapshot) -> Option<&ItemIndex> {
    snapshot
        .stage(INDEX_STAGE_KEY)
        .and_then(|any| any.downcast_ref::<ItemIndex>())
}

fn footprint_selected(board: &Board, fp_idx: u32, selected: &HashSet<&str>) -> bool {
    board
        .footprints
        .nth(fp_idx as usize)
        .is_some_and(|fp| selected.contains(fp.uuid.as_str()))
}

fn copper_item_selected(board: &Board, kind: ItemRef, selected: &HashSet<&str>) -> bool {
    match kind {
        ItemRef::Track(i) => board
            .tracks
            .nth(i as usize)
            .is_some_and(|t| selected.contains(t.uuid.as_str())),
        ItemRef::Via(i) => board
            .vias
            .nth(i as usize)
            .is_some_and(|v| selected.contains(v.uuid.as_str())),
        ItemRef::Pad { fp, pad } => {
            footprint_selected(board, fp, selected)
                || board
                    .footprints
                    .nth(fp as usize)
                    .and_then(|f| f.pads.get(pad as usize))
                    .is_some_and(|p| selected.contains(p.uuid.as_str()))
        }
        ItemRef::ZoneFill { zone, .. } => board
            .zones
            .nth(zone as usize)
            .is_some_and(|z| selected.contains(z.uuid.as_str())),
        ItemRef::Graphic(i) => board
            .graphics
            .nth(i as usize)
            .is_some_and(|g| selected.contains(g.uuid.as_str())),
        ItemRef::FpGraphic { fp, idx } => {
            footprint_selected(board, fp, selected)
                || board
                    .footprints
                    .nth(fp as usize)
                    .and_then(|f| f.graphics.get(idx as usize))
                    .is_some_and(|g| selected.contains(g.uuid.as_str()))
        }
        ItemRef::Text(i) => board
            .texts
            .nth(i as usize)
            .is_some_and(|t| selected.contains(t.uuid.as_str())),
        ItemRef::Barcode(i) => board
            .barcodes
            .nth(i as usize)
            .is_some_and(|b| selected.contains(b.uuid.as_str())),
        ItemRef::FpBarcode { fp, idx } => {
            footprint_selected(board, fp, selected)
                || board
                    .footprints
                    .nth(fp as usize)
                    .and_then(|f| f.barcodes.get(idx as usize))
                    .is_some_and(|b| selected.contains(b.uuid.as_str()))
        }
        ItemRef::Footprint(fp) => footprint_selected(board, fp, selected),
    }
}

fn extra_item_selected(board: &Board, kind: ItemKind, selected: &HashSet<&str>) -> bool {
    match kind {
        ItemKind::BoardGraphic(i) => board
            .graphics
            .nth(i as usize)
            .is_some_and(|g| selected.contains(g.uuid.as_str())),
        ItemKind::FpGraphic { fp, idx } => {
            footprint_selected(board, fp, selected)
                || board
                    .footprints
                    .nth(fp as usize)
                    .and_then(|f| f.graphics.get(idx as usize))
                    .is_some_and(|g| selected.contains(g.uuid.as_str()))
        }
        ItemKind::Text(i) => board
            .texts
            .nth(i as usize)
            .is_some_and(|t| selected.contains(t.uuid.as_str())),
        ItemKind::Area(i) => board
            .areas
            .nth(i as usize)
            .is_some_and(|a| selected.contains(a.uuid.as_str())),
        // Its graphics (`FpGraphic`) already stand for the footprint's courtyard.
        ItemKind::Courtyard { .. } => false,
    }
}

pub(crate) fn footprint_bbox(fp: &Footprint) -> Rect {
    let mut r = Rect::EMPTY;
    for p in &fp.pads {
        r = r.union(&pad_bbox(p));
    }
    for (_, g) in fp.board_graphics() {
        r = r.union(&graphic_bbox(g));
    }
    if r.is_empty() {
        Rect::from_points(fp.pos, fp.pos)
    } else {
        r
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    #[test]
    fn outline_falls_back_to_board_extents() {
        let mut b = Board::new();
        let ext = Rect::from_points(Point::mm(0.0, 0.0), Point::mm(50.0, 40.0));
        b.extents = Some(ext);
        let snap = Snapshot::new(1, Arc::new(b));
        assert_eq!(board_outline_bounds(&snap), Some(ext));
    }

    #[test]
    fn zoom_rect_tool_supports_two_point_input() {
        let snap = Snapshot::new(1, Arc::new(Board::new()));
        let mut tool = ZoomRectTool::new();
        let s1 = tool.on_input(&Input::Point(Point::mm(10.0, 10.0)), &snap);
        assert_eq!(s1.outcome, crate::tool::ToolOutcome::Continue);
        let s2 = tool.on_input(&Input::Point(Point::mm(30.0, 20.0)), &snap);
        assert_eq!(s2.outcome, crate::tool::ToolOutcome::Finish);
        assert_eq!(
            tool.last_rect(),
            Some(Rect::from_points(Point::mm(10.0, 10.0), Point::mm(30.0, 20.0)))
        );
    }
}
