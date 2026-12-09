//! Default headless Select tool (REQ_UI_125, REQ_UI_126, REQ_UI_209, REQ_UI_210).
//!
//! Handles click picking via [`pick`], left-drag selection rectangles (enclosing
//! left-to-right, touching right-to-left) or drag-to-move according to user
//! preferences, and Escape cancellation of in-progress drags.

use crate::appearance::{Appearance, AppearanceHandle, ObjectClass, ZoneDisplayMode};
use crate::pick::{pick, Candidate, Filter};
use crate::prefs::{PrefType, PrefValue, PrefsHandle, Schema as PrefSchema, SettingDef};
use crate::select_filter::{filter_allows_uuid, SelectFilterHandle};
use crate::selection::Selection;
use crate::tool::{
    Input, Modifiers, MouseButton, Overlay, OverlayColor, OverlayPrimitive, Tool, ToolCommand,
    ToolStep,
};
use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};
use ticad_core::lock::is_locked;
use ticad_core::Snapshot;
use ticad_engine::command::{Params, Value};
use ticad_engine::pipeline::index::KEY as INDEX_STAGE_KEY;
use ticad_geom::{ItemIndex, ItemKind as ExtraKind, ItemRef};
use ticad_model::{Board, Footprint, LayerId, Nm, PadKind, Point, Rect};

/// Preference path controlling whether a left-drag draws a selection rectangle or moves the
/// object under the cursor (REQ_UI_125).
pub const PREF_LEFT_DRAG_MODE: &str = "select.left_drag_mode";

/// Preference path controlling whether dragging an unselected object moves it (REQ_UI_126).
pub const PREF_DRAG_UNSELECTED: &str = "select.drag_unselected";

const DEFAULT_PICK_RADIUS_NM: Nm = 500_000;
const DEFAULT_DRAG_THRESHOLD_NM: Nm = 100_000;
const RECT_SELECT_COLOR: OverlayColor = OverlayColor::rgba(80, 170, 255, 220);
const MOVE_PREVIEW_COLOR: OverlayColor = OverlayColor::rgba(255, 200, 80, 220);

/// What a left-drag in the Select tool does (REQ_UI_125).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LeftDragMode {
    /// Always draw a selection rectangle on left-drag.
    #[default]
    Rectangle,
    /// Move the object under the cursor if eligible; otherwise draw a selection rectangle.
    Move,
}

impl LeftDragMode {
    /// Parse a preference string (`"rectangle"` or `"move"`).
    pub fn from_pref_str(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "rectangle" | "rect" => Some(Self::Rectangle),
            "move" => Some(Self::Move),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Rectangle => "rectangle",
            Self::Move => "move",
        }
    }
}

/// Register the Select tool's drag-behaviour settings into a preference [`PrefSchema`].
pub fn register_select_prefs(schema: &mut PrefSchema) {
    if schema.get(PREF_LEFT_DRAG_MODE).is_none() {
        let _ = schema.register(
            SettingDef::new(
                PREF_LEFT_DRAG_MODE,
                "Selection",
                "Left-drag mode",
                "Choose whether left-dragging on the canvas starts a selection rectangle or moves the object under the cursor.",
                PrefValue::String(LeftDragMode::Rectangle.as_str().into()),
            )
            .with_type(PrefType::Enum(vec!["rectangle".into(), "move".into()])),
        );
    }
    if schema.get(PREF_DRAG_UNSELECTED).is_none() {
        let _ = schema.register(SettingDef::new(
            PREF_DRAG_UNSELECTED,
            "Selection",
            "Drag unselected objects",
            "Choose whether left-dragging an unselected object moves it instead of drawing a selection rectangle.",
            PrefValue::Bool(false),
        ));
    }
}

#[derive(Clone, Debug)]
struct MoveTarget {
    reference: String,
    pos: Point,
}

#[derive(Clone, Debug)]
enum SelectOp {
    /// Left button pressed; waiting to see if pointer moves past the drag threshold.
    Pending {
        start: Point,
        modifiers: Modifiers,
        hit: Option<Candidate>,
    },
    /// Drawing a selection rectangle from `start` to `current`.
    RectSelect {
        start: Point,
        current: Point,
        modifiers: Modifiers,
    },
    /// Dragging one or more objects from `start` to `current`.
    MoveDrag {
        start: Point,
        current: Point,
        targets: Vec<MoveTarget>,
    },
}

/// Default headless selection tool (`"select"`).
pub struct SelectTool {
    selection: Arc<Mutex<Selection>>,
    appearance: AppearanceHandle,
    prefs: PrefsHandle,
    select_filter: SelectFilterHandle,
    pick_radius: Nm,
    drag_threshold: Nm,
    op: Option<SelectOp>,
}

impl Default for SelectTool {
    fn default() -> Self {
        Self::new(
            Arc::new(Mutex::new(Selection::new())),
            AppearanceHandle::default(),
            PrefsHandle::default(),
        )
    }
}

impl SelectTool {
    /// Create a Select tool bound to shared `selection`, `appearance`, and `prefs`.
    /// Registers the Select drag-behaviour preferences if not yet registered.
    pub fn new(
        selection: Arc<Mutex<Selection>>,
        appearance: AppearanceHandle,
        prefs: PrefsHandle,
    ) -> Self {
        let select_filter = SelectFilterHandle::with_prefs(prefs.clone());
        Self::new_with_filter(selection, appearance, prefs, select_filter)
    }

    /// Create a Select tool bound to shared `selection`, `appearance`, `prefs`, and `select_filter`.
    pub fn new_with_filter(
        selection: Arc<Mutex<Selection>>,
        appearance: AppearanceHandle,
        prefs: PrefsHandle,
        select_filter: SelectFilterHandle,
    ) -> Self {
        let _ = prefs.register_schema(register_select_prefs);
        Self {
            selection,
            appearance,
            prefs,
            select_filter,
            pick_radius: DEFAULT_PICK_RADIUS_NM,
            drag_threshold: DEFAULT_DRAG_THRESHOLD_NM,
            op: None,
        }
    }

    pub fn with_filter(mut self, filter: Filter) -> Self {
        self.select_filter = SelectFilterHandle::from_filter(filter);
        self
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

    pub fn prefs(&self) -> &PrefsHandle {
        &self.prefs
    }

    /// Current left-drag mode from preferences (defaults to [`LeftDragMode::Rectangle`]).
    pub fn left_drag_mode(&self) -> LeftDragMode {
        self.prefs
            .get(PREF_LEFT_DRAG_MODE)
            .and_then(|v| v.as_str().and_then(LeftDragMode::from_pref_str))
            .unwrap_or_default()
    }

    /// Whether dragging an unselected object moves it (defaults to `false`).
    pub fn drag_unselected(&self) -> bool {
        self.prefs
            .get(PREF_DRAG_UNSELECTED)
            .and_then(|v| v.as_bool())
            .unwrap_or(false)
    }

    /// Whether a rectangle or move drag is currently in progress.
    pub fn is_dragging(&self) -> bool {
        matches!(
            self.op,
            Some(SelectOp::RectSelect { .. } | SelectOp::MoveDrag { .. })
        )
    }

    fn pick_top(&self, point: Point, snapshot: &Snapshot) -> Option<Candidate> {
        let app = self.appearance.get();
        let filter = self.select_filter.get();
        pick(point, self.pick_radius, &filter, &app, snapshot)
            .into_iter()
            .next()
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
        let hit = self.pick_top(point, snapshot);
        self.op = Some(SelectOp::Pending { start: point, modifiers, hit });
        ToolStep::cont()
    }

    fn handle_pointer_move(&mut self, point: Point, snapshot: &Snapshot) -> ToolStep {
        let Some(op) = self.op.take() else {
            return ToolStep::cont();
        };
        match op {
            SelectOp::Pending { start, modifiers, hit } => {
                if !self.past_drag_threshold(start, point) {
                    self.op = Some(SelectOp::Pending { start, modifiers, hit });
                    return ToolStep::cont();
                }
                if let Some(targets) = self.begin_move_targets(hit.as_ref(), modifiers, snapshot) {
                    self.op = Some(SelectOp::MoveDrag { start, current: point, targets });
                    ToolStep::cont().with_hint("Drag to move · Esc cancel")
                } else {
                    self.op = Some(SelectOp::RectSelect { start, current: point, modifiers });
                    ToolStep::cont().with_hint("Drag selection rectangle · Esc cancel")
                }
            }
            SelectOp::RectSelect { start, modifiers, .. } => {
                self.op = Some(SelectOp::RectSelect { start, current: point, modifiers });
                ToolStep::cont()
            }
            SelectOp::MoveDrag { start, targets, .. } => {
                self.op = Some(SelectOp::MoveDrag { start, current: point, targets });
                ToolStep::cont()
            }
        }
    }

    fn begin_move_targets(
        &self,
        hit: Option<&Candidate>,
        modifiers: Modifiers,
        snapshot: &Snapshot,
    ) -> Option<Vec<MoveTarget>> {
        if self.left_drag_mode() != LeftDragMode::Move {
            return None;
        }
        let cand = hit?;
        let board = &snapshot.board;
        let hit_fp = resolve_footprint_for_uuid(&cand.uuid, board)?;

        let mut sel = self.selection.lock().unwrap();
        let is_selected = sel.contains(&cand.uuid) || sel.contains(&hit_fp.uuid);
        if !is_selected {
            if !self.drag_unselected() {
                return None;
            }
            let filter = self.select_filter.get();
            if !filter_allows_uuid(board, &filter, &hit_fp.uuid) {
                return None;
            }
            if modifiers.shift {
                sel.add(hit_fp.uuid.clone());
            } else {
                sel.replace([hit_fp.uuid.clone()]);
            }
        }

        let mut seen = BTreeSet::new();
        let mut targets = Vec::new();
        for uuid in sel.items() {
            let fp = resolve_footprint_for_uuid(uuid, board)?;
            if seen.insert(fp.uuid.clone()) {
                targets.push(MoveTarget {
                    reference: fp.reference.clone(),
                    pos: fp.pos,
                });
            }
        }
        if targets.is_empty() {
            None
        } else {
            Some(targets)
        }
    }

    fn handle_pointer_up(
        &mut self,
        point: Point,
        modifiers: Modifiers,
        snapshot: &Snapshot,
    ) -> ToolStep {
        let Some(op) = self.op.take() else {
            return ToolStep::cont();
        };
        match op {
            SelectOp::Pending { hit, modifiers: down_mods, .. } => {
                let effective_mods = if modifiers.any() { modifiers } else { down_mods };
                let cand = hit.or_else(|| self.pick_top(point, snapshot));
                self.apply_click(cand.as_ref(), effective_mods);
                ToolStep::cont()
            }
            SelectOp::RectSelect { start, modifiers: down_mods, .. } => {
                let effective_mods = if modifiers.any() { modifiers } else { down_mods };
                let enclosing = point.x >= start.x;
                let rect = Rect::from_points(start, point);
                let app = self.appearance.get();
                let filter = self.select_filter.get();
                let uuids = rect_select_uuids(&rect, enclosing, &filter, &app, snapshot);
                self.apply_rect_selection(uuids, effective_mods);
                ToolStep::cont()
            }
            SelectOp::MoveDrag { start, targets, .. } => {
                let dx = point.x - start.x;
                let dy = point.y - start.y;
                if dx == 0 && dy == 0 {
                    return ToolStep::cont();
                }
                let mut step = ToolStep::cont();
                for cmd in build_move_commands(&targets, dx, dy) {
                    step = step.with_command(cmd);
                }
                step
            }
        }
    }

    fn apply_click(&self, cand: Option<&Candidate>, modifiers: Modifiers) {
        let mut sel = self.selection.lock().unwrap();
        match cand {
            Some(c) if modifiers.ctrl => {
                sel.toggle(c.uuid.clone());
            }
            Some(c) if modifiers.shift => {
                sel.add(c.uuid.clone());
            }
            Some(c) => {
                sel.replace([c.uuid.clone()]);
            }
            None if !modifiers.shift && !modifiers.ctrl => {
                sel.clear();
            }
            None => {}
        }
    }

    fn apply_rect_selection(&self, uuids: Vec<String>, modifiers: Modifiers) {
        let mut sel = self.selection.lock().unwrap();
        if modifiers.ctrl {
            for id in uuids {
                sel.toggle(id);
            }
        } else if modifiers.shift {
            for id in uuids {
                sel.add(id);
            }
        } else {
            sel.replace(uuids);
        }
    }
}

impl Tool for SelectTool {
    fn id(&self) -> &str {
        "select"
    }

    fn title(&self) -> &str {
        "Select"
    }

    fn on_input(&mut self, input: &Input, snapshot: &Snapshot) -> ToolStep {
        match input {
            Input::PointerDown { point, button: MouseButton::Left, modifiers } => {
                self.handle_pointer_down(*point, *modifiers, snapshot)
            }
            Input::PointerMove { point, .. } => self.handle_pointer_move(*point, snapshot),
            Input::PointerUp { point, button: MouseButton::Left, modifiers } => {
                self.handle_pointer_up(*point, *modifiers, snapshot)
            }
            _ => ToolStep::cont(),
        }
    }

    fn preview(&self) -> Overlay {
        let mut ov = Overlay::new();
        match &self.op {
            Some(SelectOp::RectSelect { start, current, .. }) => {
                ov.push(OverlayPrimitive::Rect {
                    a: *start,
                    b: *current,
                    filled: false,
                    color: RECT_SELECT_COLOR,
                });
            }
            Some(SelectOp::MoveDrag { start, current, .. }) => {
                ov.push(OverlayPrimitive::Line {
                    a: *start,
                    b: *current,
                    width_nm: 0,
                    color: MOVE_PREVIEW_COLOR,
                });
            }
            Some(SelectOp::Pending { .. }) | None => {}
        }
        ov
    }

    fn cancel(&mut self) -> ToolStep {
        if self.op.take().is_some() {
            ToolStep::cont().with_hint("Cancelled")
        } else {
            ToolStep::cont()
        }
    }

    fn operation_in_progress(&self) -> bool {
        matches!(
            self.op,
            Some(SelectOp::RectSelect { .. } | SelectOp::MoveDrag { .. })
        )
    }
}

fn resolve_footprint_for_uuid<'a>(uuid: &str, board: &'a Board) -> Option<&'a Footprint> {
    board
        .footprints
        .iter()
        .find(|f| f.uuid == uuid || f.pads.iter().any(|p| p.uuid == uuid))
}

fn build_move_commands(targets: &[MoveTarget], dx: Nm, dy: Nm) -> Vec<ToolCommand> {
    targets
        .iter()
        .map(|t| {
            ToolCommand::new(
                "place.move",
                Params::new()
                    .text("reference", &t.reference)
                    .with("x", Value::Length(t.pos.x + dx))
                    .with("y", Value::Length(t.pos.y + dy)),
            )
        })
        .collect()
}

fn rect_matches(outer: &Rect, inner: &Rect, enclosing: bool) -> bool {
    if enclosing {
        inner.min.x >= outer.min.x
            && inner.min.y >= outer.min.y
            && inner.max.x <= outer.max.x
            && inner.max.y <= outer.max.y
    } else {
        outer.intersects(inner)
    }
}

fn rect_select_uuids(
    rect: &Rect,
    enclosing: bool,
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
                                if p.layers.contains(LayerId::B_CU) && !p.layers.contains(LayerId::F_CU) {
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
                        let vis = filter.graphics && appearance.is_class_visible(ObjectClass::Graphic);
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
                    ItemRef::FpGraphic { fp, .. } | ItemRef::FpBarcode { fp, .. } | ItemRef::Footprint(fp) => {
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
                    ExtraKind::BoardGraphic(i) => {
                        let Some(g) = board.graphics.nth(i as usize) else { continue };
                        let vis = filter.graphics && appearance.is_class_visible(ObjectClass::Graphic);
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
            if rect_matches(rect, &bbox, enclosing) {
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
            if !bb.is_empty() && rect_matches(rect, &bb, enclosing) {
                out.insert(dim.uuid.clone());
            }
        }
    }

    out.into_iter().collect()
}
