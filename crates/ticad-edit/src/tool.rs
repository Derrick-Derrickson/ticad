//! Headless tool framework: `Tool` trait, abstract `Input`, `Overlay` preview data,
//! `Schema` for tool options, and `ToolStack` for active-tool management (ARCH_UI_006).

use crate::params::ParamSpec;
use std::sync::Arc;
use ticad_core::Snapshot;
use ticad_engine::command::{Params, Value};
use ticad_model::units::{Nm, Point};
use ticad_model::LayerId;

/// Mouse button for pointer input events.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MouseButton {
    Left,
    Right,
    Middle,
}

/// Modifier keys held during an input event.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Modifiers {
    pub shift: bool,
    pub ctrl: bool,
    pub alt: bool,
}

impl Modifiers {
    pub const NONE: Modifiers = Modifiers { shift: false, ctrl: false, alt: false };

    pub fn any(self) -> bool {
        self.shift || self.ctrl || self.alt
    }
}

/// Abstract keyboard keys consumed by tools.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Escape,
    Enter,
    Backspace,
    Delete,
    Tab,
    Up,
    Down,
    Left,
    Right,
    Char(char),
}

/// Abstract input event consumed by tools (mouse, keyboard, typed coordinates, or agents).
#[derive(Clone, Debug, PartialEq)]
pub enum Input {
    PointerMove { point: Point, modifiers: Modifiers },
    PointerDown { point: Point, button: MouseButton, modifiers: Modifiers },
    PointerUp { point: Point, button: MouseButton, modifiers: Modifiers },
    /// Direct board-space point confirmation (e.g. typed coordinates or agent step).
    Point(Point),
    Key { key: Key, modifiers: Modifiers },
    /// Typed value or tool-option update.
    Value { name: String, value: Value },
    /// Active layer changed during an interactive tool (for example via a layer hotkey).
    Layer(LayerId),
}

/// RGBA color for overlay preview primitives.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OverlayColor {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

impl OverlayColor {
    pub const fn rgba(r: u8, g: u8, b: u8, a: u8) -> Self {
        Self { r, g, b, a }
    }

    pub const fn rgb(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b, a: 255 }
    }

    /// Stands for the canvas theme's `canvas.error` token: the canvas draws it in the current
    /// theme's colour. Its own value is the dark theme's, told apart by the alpha.
    pub const CANVAS_ERROR: Self = Self::rgba(0xF0, 0x66, 0x74, 0xFE);
}

/// Pure-data geometry primitive emitted by a tool's `preview()`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OverlayPrimitive {
    Line { a: Point, b: Point, width_nm: Nm, color: OverlayColor },
    Polyline { points: Vec<Point>, closed: bool, width_nm: Nm, color: OverlayColor },
    Rect { a: Point, b: Point, filled: bool, color: OverlayColor },
    DashedRect { a: Point, b: Point, color: OverlayColor },
    Circle { center: Point, radius: Nm, filled: bool, color: OverlayColor },
    Arc { start: Point, mid: Point, end: Point, width_nm: Nm, color: OverlayColor },
    Marker { at: Point, label: Option<String>, color: OverlayColor },
    Text { at: Point, text: String, color: OverlayColor, cursor_anchored: bool },
}

/// Preview geometry returned by a tool; plain data with no drawing calls.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Overlay {
    pub primitives: Vec<OverlayPrimitive>,
}

impl Overlay {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn is_empty(&self) -> bool {
        self.primitives.is_empty()
    }

    pub fn push(&mut self, primitive: OverlayPrimitive) {
        self.primitives.push(primitive);
    }

    pub fn extend(&mut self, other: Overlay) {
        self.primitives.extend(other.primitives);
    }
}

/// The range a length option accepts, in nanometres.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OptionRange {
    /// The name of the option in the [`Schema`].
    pub name: String,
    pub min: ticad_model::Nm,
    /// `None` when nothing limits the value from above.
    pub max: Option<ticad_model::Nm>,
}

/// Per-tool options schema used to build the tool options bar.
#[derive(Clone, Debug, Default)]
pub struct Schema {
    pub options: Vec<ParamSpec>,
}

impl Schema {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn is_empty(&self) -> bool {
        self.options.is_empty()
    }

    pub fn with(mut self, spec: ParamSpec) -> Self {
        self.options.push(spec);
        self
    }
}

/// Which end of a track segment or arc is being moved.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrackEnd {
    Start,
    End,
}

/// A track endpoint currently being moved or dragged by an interactive tool.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MovedTrackEnd {
    pub track_uuid: String,
    pub end: TrackEnd,
    pub new_pos: Point,
}

/// Live move context exposed by an active move/drag tool so overlays (such as the live
/// ratsnest) reflect the in-progress move without mutating the board snapshot.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MoveContext {
    /// UUIDs of footprints currently being moved, translated by `offset`.
    pub footprints: Vec<String>,
    /// Translation delta in nanometres applied to `footprints`.
    pub offset: Point,
    /// Track endpoints currently being moved or dragged.
    pub track_ends: Vec<MovedTrackEnd>,
}

/// A registry command invocation emitted by a tool when a step is confirmed or finished.
#[derive(Clone, Debug, PartialEq)]
pub struct ToolCommand {
    pub id: String,
    pub params: Params,
}

impl ToolCommand {
    pub fn new(id: impl Into<String>, params: Params) -> Self {
        Self { id: id.into(), params }
    }
}

/// Lifecycle outcome of a single tool step.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ToolOutcome {
    /// Tool stays active on the stack.
    #[default]
    Continue,
    /// Tool completed its operation and should be popped.
    Finish,
    /// Tool cancelled and should be popped.
    Cancel,
}

/// Result of activating, stepping, cancelling, or finishing a tool.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ToolStep {
    pub commands: Vec<ToolCommand>,
    pub outcome: ToolOutcome,
    pub status_hint: Option<String>,
}

impl ToolStep {
    pub fn cont() -> Self {
        Self { commands: Vec::new(), outcome: ToolOutcome::Continue, status_hint: None }
    }

    pub fn emit(command: ToolCommand) -> Self {
        Self { commands: vec![command], outcome: ToolOutcome::Continue, status_hint: None }
    }

    pub fn finish(commands: Vec<ToolCommand>) -> Self {
        Self { commands, outcome: ToolOutcome::Finish, status_hint: None }
    }

    pub fn cancel() -> Self {
        Self { commands: Vec::new(), outcome: ToolOutcome::Cancel, status_hint: None }
    }

    pub fn with_command(mut self, command: ToolCommand) -> Self {
        self.commands.push(command);
        self
    }

    pub fn with_hint(mut self, hint: impl Into<String>) -> Self {
        self.status_hint = Some(hint.into());
        self
    }
}

/// Headless interactive tool state machine (select, move, route, draw, measure).
pub trait Tool: Send + Sync {
    /// Stable tool identifier (e.g. `"select"`, `"move"`, `"route"`, `"draw.line"`, `"measure"`).
    fn id(&self) -> &str;

    /// Human-readable tool title.
    fn title(&self) -> &str {
        self.id()
    }

    /// Called when the tool becomes active on the stack.
    fn activate(&mut self, _snapshot: &Snapshot) -> ToolStep {
        ToolStep::cont()
    }

    /// Consume an abstract input event against the current board snapshot.
    fn on_input(&mut self, input: &Input, snapshot: &Snapshot) -> ToolStep;

    /// Pure-data preview geometry for the overlay pass.
    fn preview(&self) -> Overlay {
        Overlay::default()
    }

    /// Declared per-tool options.
    fn options(&self) -> Schema {
        Schema::default()
    }

    /// The ranges of those length options that the rules bound at present.
    fn option_ranges(&self) -> Vec<OptionRange> {
        Vec::new()
    }

    /// Remove the last point or segment without cancelling the tool.
    /// Returns `true` if a step was undone.
    fn step_back(&mut self) -> bool {
        false
    }

    /// Whether the tool currently has a confirmed point or segment that [`Tool::step_back`] can remove.
    fn can_step_back(&self) -> bool {
        false
    }

    /// Last confirmed point in board coordinates (nanometres), used as the reference for
    /// relative and polar typed coordinates. Tools that return `None` fall back to
    /// `EditorState`'s tracked point history.
    fn last_point(&self) -> Option<Point> {
        None
    }

    /// Current status bar hint line for the active tool (UIG-058).
    fn status_hint(&self) -> Option<String> {
        None
    }

    /// Cancel the current operation (e.g. on Escape). Return `ToolOutcome::Continue` if an
    /// in-progress operation was cleared while staying in the tool, or `ToolOutcome::Cancel`
    /// if the tool was idle and should be popped.
    fn cancel(&mut self) -> ToolStep {
        ToolStep::cancel()
    }

    /// Finish the current operation and emit any final commands.
    fn finish(&mut self, _snapshot: &Snapshot) -> ToolStep {
        ToolStep::finish(Vec::new())
    }

    /// Whether the tool currently has an interactive operation in progress
    /// (e.g. moving, routing, drawing, or dragging).
    fn operation_in_progress(&self) -> bool {
        false
    }

    /// Poll for completed background work (e.g. off-thread selection queries) on the UI thread.
    /// Returns `true` if state changed and a repaint is needed.
    fn poll(&mut self) -> bool {
        false
    }

    /// Whether the tool currently has background work in flight.
    fn has_pending_work(&self) -> bool {
        false
    }

    /// Install a wakeup callback invoked when background work completes.
    fn set_wake(&mut self, _wake: Arc<dyn Fn() + Send + Sync>) {}

    /// Attach the shared background job scheduler (`Jobs`).
    fn set_jobs(&mut self, _jobs: Arc<ticad_core::jobs::Jobs>) {}

    /// Refresh interactive routing settings from the engine.
    fn sync_route_settings(&mut self, _settings: &ticad_route::RouteSettings) {}

    /// Synchronize the tool's route session from the engine's authoritative `Route` state.
    fn sync_route(&mut self, _route: Option<&ticad_route::Route>, _snapshot: Option<&Snapshot>) {}

    /// As [`Tool::sync_route`], for the engine's differential pair route.
    fn sync_pair_route(&mut self, _pair: Option<&ticad_route::PairRoute>, _snapshot: Option<&Snapshot>) {}

    /// Notify the tool of a completed command emitted by a prior step.
    fn on_command_result(&mut self, _cmd_id: &str, _ok: bool, _snapshot: Option<&Snapshot>) {}

    /// Downcast helper for tests and tool-specific inspection.
    fn as_any(&self) -> Option<&dyn std::any::Any> {
        None
    }

    /// Mutable downcast helper for tests and tool-specific control.
    fn as_any_mut(&mut self) -> Option<&mut dyn std::any::Any> {
        None
    }

    /// Live move context while a move or drag operation is in progress.
    fn move_context(&self) -> Option<MoveContext> {
        None
    }

    /// Capture any in-progress edit state as plain serialisable data for the recovery journal.
    /// Must be a bounded copy with no encoding or I/O (UIG-107).
    fn persist(&self) -> Option<crate::tool_state::ToolState> {
        None
    }

    /// Restore an in-progress edit from a persisted [`crate::tool_state::ToolState`] against `snapshot`.
    fn resume(
        &mut self,
        _state: crate::tool_state::ToolState,
        _snapshot: &Snapshot,
    ) -> Result<(), String> {
        Err(format!("tool '{}' does not support resume", self.id()))
    }
}

/// Stack of active tools with an optional default (base) tool such as selection.
#[derive(Default)]
pub struct ToolStack {
    default: Option<Box<dyn Tool>>,
    stack: Vec<Box<dyn Tool>>,
    wake: Option<Arc<dyn Fn() + Send + Sync>>,
    jobs: Option<Arc<ticad_core::jobs::Jobs>>,
    route_settings: Option<ticad_route::RouteSettings>,
}

impl ToolStack {
    pub fn new() -> Self {
        Self::default()
    }

    /// Create a stack with a default base tool returned to whenever no other tool is active.
    pub fn with_default(default: Box<dyn Tool>) -> Self {
        Self {
            default: Some(default),
            stack: Vec::new(),
            wake: None,
            jobs: None,
            route_settings: None,
        }
    }

    /// Push a sub-tool onto the stack and activate it.
    pub fn push(&mut self, mut tool: Box<dyn Tool>, snapshot: &Snapshot) -> ToolStep {
        if let Some(wake) = &self.wake {
            tool.set_wake(Arc::clone(wake));
        }
        if let Some(jobs) = &self.jobs {
            tool.set_jobs(Arc::clone(jobs));
        }
        if let Some(settings) = &self.route_settings {
            tool.sync_route_settings(settings);
        }
        let step = tool.activate(snapshot);
        self.stack.push(tool);
        self.apply_outcome(step.outcome, snapshot);
        step
    }

    /// Replace any non-default active tool(s) with `tool` and activate it.
    pub fn replace_top(&mut self, tool: Box<dyn Tool>, snapshot: &Snapshot) -> ToolStep {
        self.stack.clear();
        self.push(tool, snapshot)
    }

    /// Pop the top non-default tool, returning it if one was active.
    pub fn pop(&mut self, snapshot: &Snapshot) -> Option<Box<dyn Tool>> {
        let popped = self.stack.pop()?;
        if let Some(next) = self.active_mut() {
            let _ = next.activate(snapshot);
        }
        Some(popped)
    }

    /// Currently active tool (top of stack, or the default tool if the stack is empty).
    pub fn active(&self) -> Option<&dyn Tool> {
        self.stack.last().map(|t| t.as_ref()).or(self.default.as_deref())
    }

    /// Mutable reference to the currently active tool.
    pub fn active_mut(&mut self) -> Option<&mut (dyn Tool + '_)> {
        if let Some(top) = self.stack.last_mut() {
            Some(top.as_mut())
        } else {
            self.default.as_mut().map(|t| t.as_mut() as &mut (dyn Tool + '_))
        }
    }

    /// Identifier of the currently active tool, if any.
    pub fn active_id(&self) -> Option<&str> {
        self.active().map(Tool::id)
    }

    /// Number of active tools on the stack (including the default tool if present).
    pub fn depth(&self) -> usize {
        self.stack.len() + usize::from(self.default.is_some())
    }

    /// Whether the currently active tool reports an operation in progress.
    pub fn operation_in_progress(&self) -> bool {
        self.active().is_some_and(Tool::operation_in_progress)
    }

    /// Live move context from the active tool, if a move or drag is in progress.
    pub fn move_context(&self) -> Option<MoveContext> {
        self.active().and_then(Tool::move_context)
    }

    /// Capture the active tool's in-progress state, if any.
    pub fn persist(&self) -> Option<crate::tool_state::ToolState> {
        self.active().and_then(Tool::persist)
    }

    /// Resume the active tool from a persisted [`crate::tool_state::ToolState`].
    pub fn resume(
        &mut self,
        state: crate::tool_state::ToolState,
        snapshot: &Snapshot,
    ) -> Result<(), String> {
        let tool = self
            .active_mut()
            .ok_or_else(|| "no active tool to resume".to_owned())?;
        tool.resume(state, snapshot)
    }

    /// Dispatch an input event to the active tool, handling Escape cancel and Backspace step-back.
    pub fn on_input(&mut self, input: &Input, snapshot: &Snapshot) -> ToolStep {
        if let Input::Key { key: Key::Escape, modifiers } = input
            && !modifiers.any()
        {
            return self.cancel(snapshot);
        }
        if let Input::Key { key: Key::Backspace, modifiers } = input
            && !modifiers.any()
            && self.active_mut().is_some_and(Tool::step_back)
        {
            let mut step = ToolStep::cont();
            if let Some(hint) = self.status_hint() {
                step = step.with_hint(hint);
            }
            return step;
        }
        let Some(tool) = self.active_mut() else {
            return ToolStep::cont();
        };
        let step = tool.on_input(input, snapshot);
        self.apply_outcome(step.outcome, snapshot);
        step
    }

    /// Remove the last point or segment from the active tool without cancelling it (`tool.back`).
    pub fn step_back(&mut self) -> ToolStep {
        if self.active_mut().is_some_and(Tool::step_back) {
            let mut step = ToolStep::cont();
            if let Some(hint) = self.status_hint() {
                step = step.with_hint(hint);
            }
            step
        } else {
            ToolStep::cont()
        }
    }

    /// Whether the currently active tool has a confirmed point or segment that [`ToolStack::step_back`] can remove.
    pub fn can_step_back(&self) -> bool {
        self.active().is_some_and(Tool::can_step_back)
    }

    /// Last confirmed point reported by the active tool, if any.
    pub fn last_point(&self) -> Option<Point> {
        self.active().and_then(Tool::last_point)
    }

    /// Current status bar hint line from the active tool (UIG-058).
    pub fn status_hint(&self) -> Option<String> {
        self.active().and_then(Tool::status_hint)
    }

    /// Cancel the active tool's current operation, popping it if it returns `ToolOutcome::Cancel`.
    pub fn cancel(&mut self, snapshot: &Snapshot) -> ToolStep {
        let Some(tool) = self.active_mut() else {
            return ToolStep::cont();
        };
        let step = tool.cancel();
        if step.outcome == ToolOutcome::Cancel {
            self.pop(snapshot);
        }
        step
    }

    /// Finish the active tool's operation, popping it if it returns `Finish` or `Cancel`.
    pub fn finish(&mut self, snapshot: &Snapshot) -> ToolStep {
        let Some(tool) = self.active_mut() else {
            return ToolStep::cont();
        };
        let step = tool.finish(snapshot);
        self.apply_outcome(step.outcome, snapshot);
        step
    }

    /// Current preview geometry from the active tool.
    pub fn preview(&self) -> Overlay {
        self.active().map_or_default(Tool::preview)
    }

    /// Install a wakeup callback on the default tool, active stack tools, and future pushed tools.
    pub fn set_wake(&mut self, wake: Arc<dyn Fn() + Send + Sync>) {
        if let Some(default) = &mut self.default {
            default.set_wake(Arc::clone(&wake));
        }
        for tool in &mut self.stack {
            tool.set_wake(Arc::clone(&wake));
        }
        self.wake = Some(wake);
    }

    /// Attach a shared background job scheduler on the default, active, and future pushed tools.
    pub fn set_jobs(&mut self, jobs: Arc<ticad_core::jobs::Jobs>) {
        if let Some(default) = &mut self.default {
            default.set_jobs(Arc::clone(&jobs));
        }
        for tool in &mut self.stack {
            tool.set_jobs(Arc::clone(&jobs));
        }
        self.jobs = Some(jobs);
    }

    /// Forward updated routing settings to the default, active, and future pushed tools.
    pub fn sync_route_settings(&mut self, settings: &ticad_route::RouteSettings) {
        if let Some(default) = &mut self.default {
            default.sync_route_settings(settings);
        }
        for tool in &mut self.stack {
            tool.sync_route_settings(settings);
        }
        self.route_settings = Some(settings.clone());
    }

    /// Notify the active tool of a completed command result.
    pub fn on_command_result(&mut self, cmd_id: &str, ok: bool, snapshot: Option<&Snapshot>) {
        if let Some(tool) = self.active_mut() {
            tool.on_command_result(cmd_id, ok, snapshot);
        }
    }

    /// Synchronize the active tool's route session from the engine's authoritative `Route` state.
    pub fn sync_route(&mut self, route: Option<&ticad_route::Route>, snapshot: Option<&Snapshot>) {
        if let Some(tool) = self.active_mut() {
            tool.sync_route(route, snapshot);
        }
    }

    /// Synchronize the active tool's route session from the engine's differential pair route.
    pub fn sync_pair_route(&mut self, pair: Option<&ticad_route::PairRoute>, snapshot: Option<&Snapshot>) {
        if let Some(tool) = self.active_mut() {
            tool.sync_pair_route(pair, snapshot);
        }
    }

    /// Poll all tools in the stack for completed background work.
    pub fn poll(&mut self) -> bool {
        let mut changed = false;
        if let Some(default) = &mut self.default
            && default.poll()
        {
            changed = true;
        }
        for tool in &mut self.stack {
            if tool.poll() {
                changed = true;
            }
        }
        changed
    }

    /// Whether any tool in the stack has background work in flight.
    pub fn has_pending_work(&self) -> bool {
        self.default.as_deref().is_some_and(Tool::has_pending_work)
            || self.stack.iter().any(|t| t.has_pending_work())
    }

    fn apply_outcome(&mut self, outcome: ToolOutcome, snapshot: &Snapshot) {
        if matches!(outcome, ToolOutcome::Finish | ToolOutcome::Cancel) && !self.stack.is_empty() {
            self.pop(snapshot);
        }
    }
}
