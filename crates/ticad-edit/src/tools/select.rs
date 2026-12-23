//! Default headless Select tool (REQ_UI_125, REQ_UI_126, REQ_UI_209, REQ_UI_210).
//!
//! Handles click picking via [`pick`], left-drag selection rectangles (enclosing
//! left-to-right, touching right-to-left) or drag-to-move according to user
//! preferences, and Escape cancellation of in-progress drags.

use crate::appearance::AppearanceHandle;
use crate::pick::{pick, Candidate, Filter};
use crate::prefs::{PrefType, PrefValue, PrefsHandle, Schema as PrefSchema, SettingDef};
use crate::select_filter::{filter_allows_uuid, SelectFilterHandle};
use crate::selection::Selection;
use crate::tool::{
    Input, Key, Modifiers, MouseButton, MoveContext, Overlay, OverlayColor, OverlayPrimitive, Tool,
    ToolCommand, ToolStep,
};
use crate::tools::select_rect::{
    apply_click_op, apply_selection_op, rect_preview, rect_select_uuids,
    register_select_rect_prefs, snapshot_item_count, RectMode, SelectModifiers, SelectionOp,
    DEFAULT_OFF_THREAD_THRESHOLD,
};
use std::collections::BTreeSet;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use ticad_core::Snapshot;
use ticad_engine::command::{Params, Value};
use ticad_model::{Board, Footprint, Nm, Point, Rect};

/// Preference path controlling whether a left-drag draws a selection rectangle or moves the
/// object under the cursor (REQ_UI_125).
pub const PREF_LEFT_DRAG_MODE: &str = "select.left_drag_mode";

/// Preference path controlling whether dragging an unselected object moves it (REQ_UI_126).
pub const PREF_DRAG_UNSELECTED: &str = "select.drag_unselected";

const DEFAULT_PICK_RADIUS_NM: Nm = 500_000;
const DEFAULT_DRAG_THRESHOLD_NM: Nm = 100_000;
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
    register_select_rect_prefs(schema);
}

#[derive(Clone, Debug)]
struct MoveTarget {
    uuid: String,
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

struct RectQueryResult {
    query_gen: u64,
    start_sel_rev: u64,
    op: crate::tools::select_rect::SelectionOp,
    uuids: Vec<String>,
}

struct PendingRectQuery {
    handle: JoinHandle<()>,
    rx: Mutex<mpsc::Receiver<RectQueryResult>>,
}

/// Default headless selection tool (`"select"`).
pub struct SelectTool {
    selection: Arc<Mutex<Selection>>,
    appearance: AppearanceHandle,
    prefs: PrefsHandle,
    select_filter: SelectFilterHandle,
    pick_radius: Nm,
    drag_threshold: Nm,
    off_thread_threshold: usize,
    op: Option<SelectOp>,
    query_generation: Arc<AtomicU64>,
    pending_query: Option<PendingRectQuery>,
    wake: Option<Arc<dyn Fn() + Send + Sync>>,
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
            off_thread_threshold: DEFAULT_OFF_THREAD_THRESHOLD,
            op: None,
            query_generation: Arc::new(AtomicU64::new(0)),
            pending_query: None,
            wake: None,
        }
    }

    pub fn with_off_thread_threshold(mut self, threshold: usize) -> Self {
        self.off_thread_threshold = threshold;
        self
    }

    pub fn with_wake(mut self, wake: Arc<dyn Fn() + Send + Sync>) -> Self {
        self.wake = Some(wake);
        self
    }

    /// Wait for any off-thread rectangle selection query to finish and apply its result on the
    /// calling thread. Returns `true` if a pending query was joined.
    pub fn wait_pending(&mut self) -> bool {
        if let Some(pending) = self.pending_query.take() {
            let _ = pending.handle.join();
            if let Ok(result) = pending.rx.lock().unwrap().try_recv() {
                let _ = self.apply_rect_query_result(result);
            }
            true
        } else {
            false
        }
    }

    fn apply_rect_query_result(&self, result: RectQueryResult) -> bool {
        if result.query_gen != self.query_generation.load(Ordering::Acquire) {
            return false;
        }
        let mut sel = self.selection.lock().unwrap();
        if sel.revision() != result.start_sel_rev {
            return false;
        }
        apply_selection_op(&mut sel, result.uuids, result.op);
        sel.revision() != result.start_sel_rev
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
            .find(|c| !c.uuid.is_empty())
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
            match SelectModifiers::from_prefs(&self.prefs).resolve(modifiers) {
                SelectionOp::Replace => {
                    sel.replace([hit_fp.uuid.clone()]);
                }
                SelectionOp::Add => {
                    sel.add(hit_fp.uuid.clone());
                }
                SelectionOp::Remove | SelectionOp::Toggle => {
                    return None;
                }
            }
        }

        let mut seen = BTreeSet::new();
        let mut targets = Vec::new();
        for uuid in sel.items() {
            let fp = resolve_footprint_for_uuid(uuid, board)?;
            if seen.insert(fp.uuid.clone()) {
                targets.push(MoveTarget {
                    uuid: fp.uuid.clone(),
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
                let mode = RectMode::from_drag(start, point);
                let rect = Rect::from_points(start, point);
                let app = self.appearance.get();
                let filter = self.select_filter.get();
                let op = SelectModifiers::from_prefs(&self.prefs).resolve(effective_mods);
                let query_gen = self.query_generation.fetch_add(1, Ordering::AcqRel) + 1;
                self.pending_query = None;
                if snapshot_item_count(snapshot) >= self.off_thread_threshold {
                    let start_sel_rev = self.selection.lock().unwrap().revision();
                    let (tx, rx) = mpsc::channel();
                    let wake = self.wake.clone();
                    let snap = snapshot.clone();
                    let handle = std::thread::spawn(move || {
                        let uuids = rect_select_uuids(&rect, mode, &filter, &app, &snap);
                        let _ = tx.send(RectQueryResult {
                            query_gen,
                            start_sel_rev,
                            op,
                            uuids,
                        });
                        if let Some(w) = wake {
                            w();
                        }
                    });
                    self.pending_query = Some(PendingRectQuery {
                        handle,
                        rx: Mutex::new(rx),
                    });
                } else {
                    let uuids = rect_select_uuids(&rect, mode, &filter, &app, snapshot);
                    let mut sel = self.selection.lock().unwrap();
                    apply_selection_op(&mut sel, uuids, op);
                }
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

    /// Delete with only wire bonds selected removes them, in one commit (REQ_RUL_220).
    fn delete_bonds(&self, snapshot: &Snapshot) -> ToolStep {
        let sel = self.selection.lock().unwrap();
        let bonds = &snapshot.board.wire_bonds;
        if sel.items().is_empty() || !sel.items().iter().all(|u| bonds.by_uuid(u).is_some()) {
            return ToolStep::cont();
        }
        let params = Params::new().text("target", &sel.items().join(" "));
        ToolStep::emit(ToolCommand::new("object.remove", params))
    }

    fn apply_click(&mut self, cand: Option<&Candidate>, modifiers: Modifiers) {
        self.pending_query = None;
        self.query_generation.fetch_add(1, Ordering::AcqRel);
        let op = SelectModifiers::from_prefs(&self.prefs).resolve(modifiers);
        let mut sel = self.selection.lock().unwrap();
        apply_click_op(&mut sel, cand.map(|c| c.uuid.as_str()), op);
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
            Input::Key { key: Key::Delete, modifiers } if !modifiers.any() => {
                self.delete_bonds(snapshot)
            }
            _ => ToolStep::cont(),
        }
    }

    fn preview(&self) -> Overlay {
        let mut ov = Overlay::new();
        match &self.op {
            Some(SelectOp::RectSelect { start, current, .. }) => {
                return rect_preview(*start, *current);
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

    fn poll(&mut self) -> bool {
        let Some(pending) = self.pending_query.take() else {
            return false;
        };
        let recv = pending.rx.lock().unwrap().try_recv();
        match recv {
            Ok(result) => {
                let _ = pending.handle.join();
                self.apply_rect_query_result(result)
            }
            Err(mpsc::TryRecvError::Empty) => {
                self.pending_query = Some(pending);
                false
            }
            Err(mpsc::TryRecvError::Disconnected) => false,
        }
    }

    fn has_pending_work(&self) -> bool {
        self.pending_query.is_some()
    }

    fn set_wake(&mut self, wake: Arc<dyn Fn() + Send + Sync>) {
        self.wake = Some(wake);
    }

    fn move_context(&self) -> Option<MoveContext> {
        let Some(SelectOp::MoveDrag {
            start,
            current,
            targets,
        }) = &self.op
        else {
            return None;
        };
        Some(MoveContext {
            footprints: targets.iter().map(|t| t.uuid.clone()).collect(),
            offset: Point::new(current.x - start.x, current.y - start.y),
            track_ends: Vec::new(),
        })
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
