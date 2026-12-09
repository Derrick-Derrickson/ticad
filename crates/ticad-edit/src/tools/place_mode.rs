//! Component placement editing mode tool (`PlaceModeTool`, REQ_BRD_120, ARCH_UI_006).
//!
//! Single click selects and drags components, tracks and other copper are ignored via the
//! selection [`Filter`], and the context menu lists only placement commands registered for
//! components.

use crate::appearance::AppearanceHandle;
use crate::context::{ContextMenu, ContextMenuItem};
use crate::pick::{pick, Filter};
use crate::registry::{CommandSpec, Registry};
use crate::select_filter::SelectFilterHandle;
use crate::selection::Selection;
use crate::tool::{
    Input, Modifiers, MouseButton, Overlay, OverlayColor, OverlayPrimitive, Tool, ToolCommand,
    ToolStep,
};
use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};
use ticad_core::Snapshot;
use ticad_engine::command::{Params, Value};
use ticad_model::{Board, Footprint, Nm, Point};

/// Stable tool identifier for component placement mode.
pub const PLACE_MODE_TOOL_ID: &str = "place_mode";

const DEFAULT_PICK_RADIUS_NM: Nm = 500_000;
const DEFAULT_DRAG_THRESHOLD_NM: Nm = 100_000;
const MOVE_PREVIEW_COLOR: OverlayColor = OverlayColor::rgba(255, 200, 80, 220);

#[derive(Clone, Debug)]
struct FootprintTarget {
    uuid: String,
    reference: String,
    pos: Point,
}

#[derive(Clone, Debug)]
enum PlaceOp {
    /// Left button pressed; waiting to see if pointer moves past the drag threshold.
    Pending {
        start: Point,
        modifiers: Modifiers,
        hit_fp: Option<FootprintTarget>,
    },
    /// Dragging one or more components from `start` to `current`.
    MoveDrag {
        start: Point,
        current: Point,
        targets: Vec<FootprintTarget>,
    },
}

/// Interactive component placement editing mode (`"place_mode"`).
pub struct PlaceModeTool {
    selection: Arc<Mutex<Selection>>,
    appearance: AppearanceHandle,
    select_filter: SelectFilterHandle,
    pick_radius: Nm,
    drag_threshold: Nm,
    op: Option<PlaceOp>,
}

impl Default for PlaceModeTool {
    fn default() -> Self {
        Self::new(
            Arc::new(Mutex::new(Selection::new())),
            AppearanceHandle::default(),
        )
    }
}

impl PlaceModeTool {
    /// Create a placement mode tool bound to shared `selection` and `appearance`.
    pub fn new(selection: Arc<Mutex<Selection>>, appearance: AppearanceHandle) -> Self {
        Self::new_with_filter(selection, appearance, SelectFilterHandle::default())
    }

    /// Create a placement mode tool bound to shared `selection`, `appearance`, and `select_filter`.
    pub fn new_with_filter(
        selection: Arc<Mutex<Selection>>,
        appearance: AppearanceHandle,
        select_filter: SelectFilterHandle,
    ) -> Self {
        Self {
            selection,
            appearance,
            select_filter,
            pick_radius: DEFAULT_PICK_RADIUS_NM,
            drag_threshold: DEFAULT_DRAG_THRESHOLD_NM,
            op: None,
        }
    }

    pub fn with_pick_radius(mut self, radius: Nm) -> Self {
        self.pick_radius = radius.max(0);
        self
    }

    pub fn with_drag_threshold(mut self, threshold: Nm) -> Self {
        self.drag_threshold = threshold.max(0);
        self
    }

    pub fn selection(&self) -> &Arc<Mutex<Selection>> {
        &self.selection
    }

    pub fn appearance(&self) -> &AppearanceHandle {
        &self.appearance
    }

    pub fn is_dragging(&self) -> bool {
        matches!(self.op, Some(PlaceOp::MoveDrag { .. }))
    }

    /// Selection filter used for picking in placement mode: allows components (footprints and
    /// their pads) and ignores tracks, vias, zones, and all other non-component items.
    pub fn selection_filter(&self) -> Filter {
        let mut filter = self.select_filter.get();
        filter.tracks = false;
        filter.vias = false;
        filter.zones = false;
        filter.rule_areas = false;
        filter.text = false;
        filter.graphics = false;
        filter.dimensions = false;
        filter.points = false;
        filter.other = false;
        filter.barcodes = false;
        filter.footprints = true;
        filter.pads = true;
        filter
    }

    /// Build the placement-mode context menu model from `registry` for `(under_cursor, selection)`,
    /// retaining only placement commands registered for components or placement mode.
    pub fn context_menu(
        &self,
        registry: &Registry,
        under_cursor: Option<&str>,
        selection: &[&str],
    ) -> ContextMenu {
        let items = registry
            .iter()
            .filter(|spec| {
                spec.context.as_ref().is_some_and(|ctx| {
                    ctx.matches(under_cursor, selection, Some(self.id()))
                        && is_placement_command(spec)
                })
            })
            .map(|spec| ContextMenuItem {
                id: spec.id.clone(),
                title: spec.title.clone(),
                binding: spec.bindings.first().cloned(),
            })
            .collect();
        ContextMenu { items }
    }

    fn pick_component(&self, point: Point, snapshot: &Snapshot) -> Option<FootprintTarget> {
        let app = self.appearance.get();
        let filter = self.selection_filter();
        let candidates = pick(point, self.pick_radius, &filter, &app, snapshot);
        for cand in candidates {
            if let Some(fp) = resolve_footprint_for_uuid(&cand.uuid, &snapshot.board)
                && filter.matches_locked(fp.locked)
            {
                return Some(FootprintTarget {
                    uuid: fp.uuid.clone(),
                    reference: fp.reference.clone(),
                    pos: fp.pos,
                });
            }
        }
        None
    }

    fn past_drag_threshold(&self, a: Point, b: Point) -> bool {
        let dx = (b.x - a.x) as i128;
        let dy = (b.y - a.y) as i128;
        let t = self.drag_threshold as i128;
        dx * dx + dy * dy >= t * t
    }

    fn handle_pointer_down(
        &mut self,
        point: Point,
        modifiers: Modifiers,
        snapshot: &Snapshot,
    ) -> ToolStep {
        let hit_fp = self.pick_component(point, snapshot);
        {
            let mut sel = self.selection.lock().unwrap();
            match &hit_fp {
                Some(fp) if modifiers.shift => {
                    sel.add(fp.uuid.clone());
                }
                Some(fp) if !modifiers.ctrl && !sel.contains(&fp.uuid) => {
                    sel.replace([fp.uuid.clone()]);
                }
                None if !modifiers.shift && !modifiers.ctrl => {
                    sel.clear();
                }
                _ => {}
            }
        }
        if hit_fp.is_some() {
            self.op = Some(PlaceOp::Pending {
                start: point,
                modifiers,
                hit_fp,
            });
        } else {
            self.op = None;
        }
        ToolStep::cont()
    }

    fn handle_pointer_move(&mut self, point: Point, snapshot: &Snapshot) -> ToolStep {
        let Some(op) = self.op.take() else {
            return ToolStep::cont();
        };
        match op {
            PlaceOp::Pending {
                start,
                modifiers,
                hit_fp,
            } => {
                if !self.past_drag_threshold(start, point) {
                    self.op = Some(PlaceOp::Pending {
                        start,
                        modifiers,
                        hit_fp,
                    });
                    return ToolStep::cont();
                }
                let Some(primary) = hit_fp else {
                    return ToolStep::cont();
                };
                let targets = self.collect_drag_targets(primary, &snapshot.board);
                self.op = Some(PlaceOp::MoveDrag {
                    start,
                    current: point,
                    targets,
                });
                ToolStep::cont().with_hint("Drag to move component · Esc cancel")
            }
            PlaceOp::MoveDrag { start, targets, .. } => {
                self.op = Some(PlaceOp::MoveDrag {
                    start,
                    current: point,
                    targets,
                });
                ToolStep::cont()
            }
        }
    }

    fn collect_drag_targets(&self, primary: FootprintTarget, board: &Board) -> Vec<FootprintTarget> {
        let sel = self.selection.lock().unwrap();
        let mut seen = BTreeSet::new();
        let mut targets = Vec::new();
        for uuid in sel.items() {
            if let Some(fp) = resolve_footprint_for_uuid(uuid, board)
                && seen.insert(fp.uuid.clone())
            {
                targets.push(FootprintTarget {
                    uuid: fp.uuid.clone(),
                    reference: fp.reference.clone(),
                    pos: fp.pos,
                });
            }
        }
        if seen.insert(primary.uuid.clone()) {
            targets.push(primary);
        }
        targets
    }

    fn handle_pointer_up(&mut self, point: Point, modifiers: Modifiers) -> ToolStep {
        let Some(op) = self.op.take() else {
            return ToolStep::cont();
        };
        match op {
            PlaceOp::Pending {
                modifiers: down_mods,
                hit_fp,
                ..
            } => {
                let effective_mods = if modifiers.any() { modifiers } else { down_mods };
                if effective_mods.ctrl
                    && let Some(fp) = hit_fp
                {
                    self.selection.lock().unwrap().toggle(fp.uuid);
                }
                ToolStep::cont()
            }
            PlaceOp::MoveDrag { start, targets, .. } => {
                let dx = point.x - start.x;
                let dy = point.y - start.y;
                if dx == 0 && dy == 0 {
                    return ToolStep::cont();
                }
                let mut step = ToolStep::cont();
                for t in targets {
                    step = step.with_command(ToolCommand::new(
                        "place.move",
                        Params::new()
                            .text("reference", &t.reference)
                            .with("x", Value::Length(t.pos.x + dx))
                            .with("y", Value::Length(t.pos.y + dy)),
                    ));
                }
                step
            }
        }
    }
}

impl Tool for PlaceModeTool {
    fn id(&self) -> &str {
        PLACE_MODE_TOOL_ID
    }

    fn title(&self) -> &str {
        "Placement Mode"
    }

    fn on_input(&mut self, input: &Input, snapshot: &Snapshot) -> ToolStep {
        match input {
            Input::PointerDown {
                point,
                button: MouseButton::Left,
                modifiers,
            } => self.handle_pointer_down(*point, *modifiers, snapshot),
            Input::PointerMove { point, .. } => self.handle_pointer_move(*point, snapshot),
            Input::PointerUp {
                point,
                button: MouseButton::Left,
                modifiers,
            } => self.handle_pointer_up(*point, *modifiers),
            _ => ToolStep::cont(),
        }
    }

    fn preview(&self) -> Overlay {
        let mut ov = Overlay::new();
        if let Some(PlaceOp::MoveDrag { start, current, .. }) = &self.op {
            ov.push(OverlayPrimitive::Line {
                a: *start,
                b: *current,
                width_nm: 0,
                color: MOVE_PREVIEW_COLOR,
            });
        }
        ov
    }

    fn status_hint(&self) -> Option<String> {
        if self.is_dragging() {
            Some("Drag to move component · Esc cancel".into())
        } else {
            Some("Placement mode: click and drag component · Esc exit".into())
        }
    }

    fn cancel(&mut self) -> ToolStep {
        if self.op.take().is_some() {
            ToolStep::cont().with_hint("Cancelled")
        } else {
            ToolStep::cancel()
        }
    }

    fn operation_in_progress(&self) -> bool {
        self.is_dragging()
    }
}

fn resolve_footprint_for_uuid<'a>(uuid: &str, board: &'a Board) -> Option<&'a Footprint> {
    board
        .footprints
        .iter()
        .find(|f| f.uuid == uuid || f.pads.iter().any(|p| p.uuid == uuid))
}

fn is_placement_command(spec: &CommandSpec) -> bool {
    let is_place_id = spec.id.starts_with("place.")
        || spec.id.starts_with("component.")
        || spec.id.starts_with("align.")
        || spec.id.starts_with("array.");
    if is_place_id {
        return true;
    }
    let Some(ctx) = &spec.context else {
        return false;
    };
    let targets_tool = ctx.tools.iter().any(|t| t == PLACE_MODE_TOOL_ID);
    let targets_component = ctx
        .cursor_kinds
        .iter()
        .chain(ctx.selection_kinds.iter())
        .any(|k| k == "footprint" || k == "component");
    targets_tool || targets_component
}
