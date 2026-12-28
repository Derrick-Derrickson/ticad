//! Headless editor state holding view, selection, and the active-tool stack (ARCH_UI_006).
//! Independent of egui/winit so agents and tests drive it directly.

pub use crate::grid_region::RegionalGridList;
pub use crate::highlight::HighlightHandle;
pub use crate::macro_rec::MacroHandle;
pub use crate::online_drc::OnlineDrcHandle;
pub use crate::origin::{CoordDisplay, RelativeOriginHandle};
pub use crate::ratsnest_view::RatsnestViewHandle;
pub use crate::route_status::{RouteStatus, RouteViaStatus};
pub use crate::select_filter::SelectFilterHandle;
pub use crate::select_slots::SelectionSlots;
pub use crate::selection::{Selection, SelectionHandle};
use crate::snap::{SnapContext, SnapKind, SnapResult, Snapper};
use crate::tool::{
    Input, Key, MouseButton, MoveContext, Overlay, Tool, ToolCommand, ToolOutcome, ToolStack,
    ToolStep,
};
pub use crate::units::UnitsHandle;
pub use crate::view::ViewState;
use std::collections::BTreeSet;
use ticad_core::Snapshot;
use ticad_model::numeric::LengthUnit;
use ticad_model::units::Point;
use ticad_model::NetId;

/// Interactive rule-enforcement mode during routing, moving, and placement (REQ_RUL_172).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RuleMode {
    Block,
    #[default]
    Highlight,
    Ignore,
}

impl RuleMode {
    /// Parse an online DRC mode name (`"block"`, `"highlight"`, or `"ignore"`).
    pub fn parse(s: &str) -> Result<Self, String> {
        match s.trim().to_ascii_lowercase().as_str() {
            "block" => Ok(Self::Block),
            "highlight" => Ok(Self::Highlight),
            "ignore" => Ok(Self::Ignore),
            other => Err(format!(
                "unknown online DRC mode '{other}' (expected block, highlight, or ignore)"
            )),
        }
    }

    /// Canonical lowercase identifier for this mode.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Block => "block",
            Self::Highlight => "highlight",
            Self::Ignore => "ignore",
        }
    }
}

/// Current canvas pointer and snap state for cursor/crosshair and readout overlays.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CursorState {
    /// Raw pointer position in board coordinates.
    pub raw: Point,
    /// Snapped position in board coordinates.
    pub snapped: Point,
    /// Snap source kind that produced `snapped`.
    pub snap_kind: SnapKind,
    /// Optional specific snap target name (e.g. "Pad centre", "Track end").
    pub snap_target: Option<String>,
}

/// Headless editor state: view, selection, active tool stack, and rule mode.
pub struct EditorState {
    pub view: ViewState,
    pub selection: Selection,
    pub select_slots: SelectionSlots,
    highlighted_nets: BTreeSet<NetId>,
    highlight_revision: u64,
    pub tools: ToolStack,
    pub snapper: Snapper,
    online_drc: OnlineDrcHandle,
    macro_rec: MacroHandle,
    relative_origin: RelativeOriginHandle,
    ratsnest: RatsnestViewHandle,
    highlight: HighlightHandle,
    select_filter: SelectFilterHandle,
    shared_selection: Option<SelectionHandle>,
    last_command: Option<ToolCommand>,
    route_status: Option<RouteStatus>,
    cursor: Option<CursorState>,
    point_history: Vec<Point>,
    units: UnitsHandle,
    sheet_visible: bool,
    grid_visible: bool,
    density_mode: ticad_engine::place_auto::density::DensityMode,
    regional_grids: RegionalGridList,
    route_settings: ticad_route::RouteSettings,
    tool_state_sender: Option<ticad_engine::journal_writer::ToolStateSender>,
    last_persisted_tool_state: Option<crate::tool_state::ToolState>,
}

impl Default for EditorState {
    fn default() -> Self {
        Self {
            view: ViewState::default(),
            selection: Selection::default(),
            select_slots: SelectionSlots::default(),
            highlighted_nets: BTreeSet::new(),
            highlight_revision: 0,
            tools: ToolStack::default(),
            snapper: Snapper::default(),
            online_drc: OnlineDrcHandle::default(),
            macro_rec: MacroHandle::default(),
            relative_origin: RelativeOriginHandle::default(),
            ratsnest: RatsnestViewHandle::default(),
            highlight: HighlightHandle::default(),
            select_filter: SelectFilterHandle::default(),
            shared_selection: None,
            last_command: None,
            route_status: None,
            cursor: None,
            point_history: Vec::new(),
            units: UnitsHandle::default(),
            sheet_visible: false,
            grid_visible: crate::view_zoom::DEFAULT_GRID_VISIBLE,
            density_mode: ticad_engine::place_auto::density::DensityMode::Off,
            regional_grids: RegionalGridList::default(),
            route_settings: ticad_route::RouteSettings::default(),
            tool_state_sender: None,
            last_persisted_tool_state: None,
        }
    }
}

impl EditorState {
    pub fn new() -> Self {
        Self::default()
    }

    /// Create editor state with a default base tool (e.g. the selection tool).
    pub fn with_default_tool(default_tool: Box<dyn Tool>) -> Self {
        Self {
            tools: ToolStack::with_default(default_tool),
            ..Self::default()
        }
    }

    /// Push a sub-tool onto the active-tool stack and activate it.
    pub fn push_tool(&mut self, tool: Box<dyn Tool>, snapshot: &Snapshot) -> ToolStep {
        self.point_history.clear();
        let step = self.tools.push(tool, snapshot);
        self.record_commands(&step);
        self.sync_tool_state(false, step.outcome);
        step
    }

    /// Replace any non-default tool with `tool` and activate it.
    pub fn activate_tool(&mut self, tool: Box<dyn Tool>, snapshot: &Snapshot) -> ToolStep {
        self.point_history.clear();
        let step = self.tools.replace_top(tool, snapshot);
        self.record_commands(&step);
        self.sync_tool_state(false, step.outcome);
        step
    }

    /// Pop the top non-default tool, returning it if one was active.
    pub fn pop_tool(&mut self, snapshot: &Snapshot) -> Option<Box<dyn Tool>> {
        self.point_history.clear();
        let popped = self.tools.pop(snapshot);
        if popped.is_some() {
            self.sync_tool_state(false, ToolOutcome::Cancel);
        }
        popped
    }

    /// Capture the active tool's in-progress state, if any.
    pub fn persist_tool_state(&self) -> Option<crate::tool_state::ToolState> {
        self.tools.persist()
    }

    /// Activate `tool` and restore its in-progress `state` against `snapshot` via `Tool::resume`.
    /// If `Tool::resume` fails, `tool` is popped and the error is returned without altering the
    /// default tool.
    pub fn resume_tool(
        &mut self,
        tool: Box<dyn Tool>,
        state: crate::tool_state::ToolState,
        snapshot: &Snapshot,
    ) -> Result<(), String> {
        self.point_history.clear();
        let _ = self.tools.replace_top(tool, snapshot);
        if let Err(err) = self.tools.resume(state.clone(), snapshot) {
            let _ = self.tools.pop(snapshot);
            return Err(err);
        }
        self.last_persisted_tool_state = Some(state);
        Ok(())
    }

    /// Attach a non-blocking journal writer sender for persisting in-progress tool state (T2.581).
    pub fn attach_tool_state_sender(
        &mut self,
        sender: ticad_engine::journal_writer::ToolStateSender,
    ) {
        self.tool_state_sender = Some(sender);
        self.last_persisted_tool_state = None;
    }

    /// Synchronize the journal writer sender, resetting deduplication state whenever the
    /// underlying journal writer channel changes (e.g., on board open, switch, or reload).
    pub fn sync_tool_state_sender(
        &mut self,
        sender: Option<ticad_engine::journal_writer::ToolStateSender>,
    ) {
        let changed = match (&self.tool_state_sender, &sender) {
            (None, None) => false,
            (Some(a), Some(b)) => !a.same_channel(b),
            _ => true,
        };
        if changed {
            self.tool_state_sender = sender;
            self.last_persisted_tool_state = None;
        }
    }

    /// Detach the journal writer sender.
    pub fn detach_tool_state_sender(&mut self) {
        self.tool_state_sender = None;
        self.last_persisted_tool_state = None;
    }

    fn sync_tool_state(&mut self, is_pointer_move: bool, outcome: ToolOutcome) {
        if is_pointer_move && outcome == ToolOutcome::Continue {
            return;
        }
        let current = self.tools.persist();
        match current {
            None => {
                if self.last_persisted_tool_state.take().is_some()
                    && let Some(sender) = &self.tool_state_sender
                {
                    sender.clear();
                }
            }
            Some(state) => {
                if self.last_persisted_tool_state.as_ref() != Some(&state) {
                    self.last_persisted_tool_state = Some(state.clone());
                    if let Some(sender) = &self.tool_state_sender {
                        sender.send_deferred(move || crate::tool_state::encode_tool_state(&state));
                    }
                }
            }
        }
    }

    /// Dispatch an abstract input event to the active tool.
    pub fn on_input(&mut self, input: &Input, snapshot: &Snapshot) -> ToolStep {
        let _ = self.poll();
        if self.macro_rec.is_recording() {
            match input {
                Input::Point(point) => self.macro_rec.record_point(*point),
                Input::PointerDown {
                    point,
                    button: MouseButton::Left,
                    ..
                } => self.macro_rec.record_point(*point),
                _ => {}
            }
        }
        let is_backspace = matches!(
            input,
            Input::Key { key: Key::Backspace, modifiers } if !modifiers.any()
        );
        let prev_sel_rev = self.macro_selection_revision();
        let step = self.tools.on_input(input, snapshot);
        if is_backspace {
            let _ = self.point_history.pop();
        } else if step.outcome != ToolOutcome::Continue {
            self.point_history.clear();
        } else {
            match input {
                Input::Point(point) => self.point_history.push(*point),
                Input::PointerDown {
                    point,
                    button: MouseButton::Left,
                    ..
                } => self.point_history.push(*point),
                _ => {}
            }
        }
        self.record_selection_if_changed(prev_sel_rev);
        self.record_commands(&step);
        self.sync_tool_state(matches!(input, Input::PointerMove { .. }), step.outcome);
        step
    }

    /// Poll active tools for completed background work (e.g. off-thread rectangle selection),
    /// recording any resulting selection change into the active macro.
    /// Returns `true` if tool state or selection changed and a repaint is needed.
    pub fn poll(&mut self) -> bool {
        let prev_sel_rev = self.macro_selection_revision();
        let changed = self.tools.poll();
        self.record_selection_if_changed(prev_sel_rev);
        changed
    }

    /// Whether any tool in the stack currently has background work in flight.
    pub fn has_pending_work(&self) -> bool {
        self.tools.has_pending_work()
    }

    /// Attach a wakeup callback invoked when background tool work completes.
    pub fn attach_wake(&mut self, wake: std::sync::Arc<dyn Fn() + Send + Sync>) {
        self.tools.set_wake(wake);
    }

    /// Attach the shared background job scheduler (`Jobs`) to active and future tools.
    pub fn attach_jobs(&mut self, jobs: std::sync::Arc<ticad_core::jobs::Jobs>) {
        self.tools.set_jobs(jobs);
    }

    /// Refresh interactive routing settings from the engine and forward them to tools.
    pub fn set_route_settings(&mut self, settings: ticad_route::RouteSettings) {
        self.route_settings = settings;
        self.tools.sync_route_settings(&self.route_settings);
    }

    /// Current interactive routing settings cached from the engine.
    pub fn route_settings(&self) -> &ticad_route::RouteSettings {
        &self.route_settings
    }

    /// Notify the active tool of a completed command emitted by a prior step.
    pub fn on_command_result(&mut self, cmd_id: &str, ok: bool, snapshot: Option<&Snapshot>) {
        self.tools.on_command_result(cmd_id, ok, snapshot);
    }

    /// Synchronize the active tool's route session from the engine's authoritative `Route` state.
    pub fn sync_route(&mut self, route: Option<&ticad_route::Route>, snapshot: Option<&Snapshot>) {
        self.tools.sync_route(route, snapshot);
    }

    /// As [`EditorState::sync_route`], for the engine's differential pair route.
    pub fn sync_pair_route(&mut self, pair: Option<&ticad_route::PairRoute>, snapshot: Option<&Snapshot>) {
        self.tools.sync_pair_route(pair, snapshot);
    }

    fn macro_selection_revision(&self) -> Option<u64> {
        if self.macro_rec.is_recording() {
            self.shared_selection
                .as_ref()
                .map(|s| s.with(|sel| sel.revision()))
        } else {
            None
        }
    }

    fn record_selection_if_changed(&mut self, prev_sel_rev: Option<u64>) {
        if let (Some(sel), Some(prev)) = (&self.shared_selection, prev_sel_rev)
            && self.macro_rec.is_recording()
        {
            let (rev, items) = sel.with(|s| (s.revision(), s.items().to_vec()));
            if rev != prev {
                let line = if items.is_empty() {
                    "select.set".to_string()
                } else if items.len() == 1 {
                    format!("select.set {}", crate::tl::quote(&items[0]))
                } else {
                    format!("select.set {}", crate::tl::quote(&items.join(" ")))
                };
                self.macro_rec.record_line(&line);
            }
        }
    }

    /// Cancel the active tool's current operation (or pop it if idle).
    pub fn cancel(&mut self, snapshot: &Snapshot) -> ToolStep {
        let step = self.tools.cancel(snapshot);
        if step.outcome != ToolOutcome::Continue || !self.operation_in_progress() {
            self.point_history.clear();
        }
        self.record_commands(&step);
        self.sync_tool_state(false, step.outcome);
        step
    }

    /// Finish the active tool's current operation and pop it.
    pub fn finish(&mut self, snapshot: &Snapshot) -> ToolStep {
        self.point_history.clear();
        let step = self.tools.finish(snapshot);
        self.record_commands(&step);
        self.sync_tool_state(false, step.outcome);
        step
    }

    /// Remove the last point or segment of the active tool without cancelling it (`tool.back`).
    pub fn step_back(&mut self) -> ToolStep {
        let _ = self.point_history.pop();
        let step = self.tools.step_back();
        self.sync_tool_state(false, step.outcome);
        step
    }

    /// Last confirmed point entered into the active tool, used as the reference for relative
    /// and polar typed coordinates. Prefers the active tool's [`Tool::last_point`] hook and
    /// falls back to the recorded input history.
    pub fn last_point(&self) -> Option<Point> {
        self.tools
            .last_point()
            .or_else(|| self.point_history.last().copied())
    }

    /// Parse a typed coordinate (`X,Y`, `+DX,+DY`, or `R<ANGLE`) in the displayed coordinate
    /// convention and feed the resolved point directly to the active tool as [`Input::Point`],
    /// bypassing snapping (REQ_UI_066, ARCH_UI_007).
    pub fn submit_typed_coord(
        &mut self,
        raw: &str,
        display: &CoordDisplay,
        snapshot: &Snapshot,
    ) -> Result<(Point, ToolStep), String> {
        let coord = crate::coord::parse_coord(raw, self.display_unit())?;
        let point = coord.resolve(display, self.last_point())?;
        let step = self.on_input(&Input::Point(point), snapshot);
        Ok((point, step))
    }

    /// Whether the currently active tool has a confirmed point or segment that [`EditorState::step_back`] can remove.
    pub fn can_step_back(&self) -> bool {
        self.tools.can_step_back()
    }

    /// Current status bar hint line from the active tool (UIG-058).
    pub fn status_hint(&self) -> Option<String> {
        self.tools.status_hint()
    }

    /// Pure-data preview geometry from the currently active tool.
    pub fn preview(&self) -> Overlay {
        self.tools.preview()
    }

    pub fn active_tool(&self) -> Option<&dyn Tool> {
        self.tools.active()
    }

    pub fn active_tool_id(&self) -> Option<&str> {
        self.tools.active_id()
    }

    /// Whether the currently active tool reports an operation in progress.
    pub fn operation_in_progress(&self) -> bool {
        self.tools.operation_in_progress()
    }

    /// Live move context from the active tool, if a move or drag is in progress.
    pub fn move_context(&self) -> Option<MoveContext> {
        self.tools.move_context()
    }

    /// Reconcile editor state (including selection and memory slots) against a newly committed
    /// snapshot. Returns `true` if the selection changed.
    pub fn sync_snapshot(&mut self, snapshot: &Snapshot) -> bool {
        self.select_slots.reconcile_snapshot(snapshot);
        self.selection.reconcile(snapshot)
    }

    /// The most recent command emitted by a tool, for repeat-last-command (REQ_UI_211).
    pub fn repeat_last_command(&self) -> Option<&ToolCommand> {
        self.last_command.as_ref()
    }

    /// Active online DRC enforcement mode (REQ_RUL_172).
    pub fn rule_mode(&self) -> RuleMode {
        self.online_drc.get()
    }

    /// Set the active online DRC enforcement mode (REQ_RUL_172).
    pub fn set_rule_mode(&self, mode: RuleMode) {
        self.online_drc.set(mode);
    }

    /// Attach a shared [`OnlineDrcHandle`] (e.g. from [`crate::Registry::online_drc`]) so
    /// `drc.online_mode` commands and `EditorState::check_step` share one source of truth.
    pub fn attach_online_drc(&mut self, handle: OnlineDrcHandle) {
        self.online_drc = handle;
    }

    /// Shared handle for the active online DRC mode.
    pub fn online_drc(&self) -> OnlineDrcHandle {
        self.online_drc.clone()
    }

    /// Attach a shared [`MacroHandle`] so tool point inputs are recorded when `macro.record` is active.
    pub fn attach_macro(&mut self, handle: MacroHandle) {
        self.macro_rec = handle;
    }

    /// Attach the shared [`SelectionHandle`] so pointer picks in the active tool are recorded as
    /// replayable `select.set` lines when `macro.record` is active.
    pub fn attach_selection(&mut self, handle: SelectionHandle) {
        self.shared_selection = Some(handle);
    }

    /// Return the attached shared [`SelectionHandle`], if any.
    pub fn shared_selection(&self) -> Option<&SelectionHandle> {
        self.shared_selection.as_ref()
    }

    /// Currently highlighted nets on the canvas (ARCH_UI_009).
    pub fn highlighted_nets(&self) -> &BTreeSet<NetId> {
        &self.highlighted_nets
    }

    /// Monotonic revision incremented whenever [`Self::highlighted_nets`] changes.
    pub fn highlight_revision(&self) -> u64 {
        self.highlight_revision
    }

    /// Returns `true` when `net` is currently highlighted on the canvas.
    pub fn is_net_highlighted(&self, net: NetId) -> bool {
        !net.is_none() && self.highlighted_nets.contains(&net)
    }

    /// Replace the set of highlighted nets (ignoring `NetId::NONE`).
    /// Returns `true` if the set changed.
    pub fn set_highlighted_nets(&mut self, nets: impl IntoIterator<Item = NetId>) -> bool {
        let next: BTreeSet<NetId> = nets.into_iter().filter(|n| !n.is_none()).collect();
        if next == self.highlighted_nets {
            return false;
        }
        self.highlighted_nets = next;
        self.highlight_revision += 1;
        true
    }

    /// Clear all highlighted nets. Returns `true` if any net was highlighted.
    pub fn clear_highlighted_nets(&mut self) -> bool {
        if self.highlighted_nets.is_empty() {
            return false;
        }
        self.highlighted_nets.clear();
        self.highlight_revision += 1;
        true
    }

    /// Shared handle for the macro recorder.
    pub fn macro_rec(&self) -> MacroHandle {
        self.macro_rec.clone()
    }

    /// Attach a shared [`RelativeOriginHandle`] so `origin.relative_set` and UI readouts share one origin.
    pub fn attach_relative_origin(&mut self, handle: RelativeOriginHandle) {
        self.relative_origin = handle;
    }

    /// Shared handle for the relative coordinate origin.
    pub fn relative_origin(&self) -> RelativeOriginHandle {
        self.relative_origin.clone()
    }

    /// Current routing heads-up status, if a route is active (REQ_RTE_043).
    pub fn route_status(&self) -> Option<&RouteStatus> {
        self.route_status.as_ref()
    }

    /// Set or update the routing heads-up status (REQ_RTE_043).
    pub fn set_route_status(&mut self, status: RouteStatus) {
        self.route_status = Some(status);
    }

    /// Clear the routing heads-up status when routing ends or is cancelled.
    pub fn clear_route_status(&mut self) {
        self.route_status = None;
    }

    /// Attach a shared [`UnitsHandle`] so readouts follow display unit changes.
    pub fn attach_units(&mut self, handle: UnitsHandle) {
        self.units = handle;
    }

    /// Active display unit for readouts.
    pub fn display_unit(&self) -> LengthUnit {
        self.units.get().unit
    }

    /// Active display units and precision for readouts.
    pub fn display_units(&self) -> crate::units::DisplayUnits {
        self.units.get()
    }

    /// Attach a shared [`RatsnestViewHandle`] so `view.ratsnest*` commands and canvas overlays share one state.
    pub fn attach_ratsnest(&mut self, handle: RatsnestViewHandle) {
        self.ratsnest = handle;
    }

    /// Shared handle for ratsnest display settings.
    pub fn ratsnest(&self) -> RatsnestViewHandle {
        self.ratsnest.clone()
    }

    /// Attach a shared [`HighlightHandle`] so `highlight.*` commands and the renderer share one state.
    pub fn attach_highlight(&mut self, handle: HighlightHandle) {
        self.highlight = handle;
    }

    /// Shared handle for net and item highlight state.
    pub fn highlight(&self) -> HighlightHandle {
        self.highlight.clone()
    }

    /// Attach a shared [`SelectFilterHandle`] so `select.filter*` commands, picking tools, and
    /// the Selection Filter panel share one source of truth (ARCH_UI_008).
    pub fn attach_select_filter(&mut self, handle: SelectFilterHandle) {
        self.select_filter = handle;
    }

    /// Shared handle for the persistent selection filter.
    pub fn select_filter(&self) -> SelectFilterHandle {
        self.select_filter.clone()
    }

    /// Whether the drawing-sheet border overlay is shown (REQ_UI_021).
    pub fn sheet_visible(&self) -> bool {
        self.sheet_visible
    }

    /// Show or hide the drawing-sheet border overlay (REQ_UI_021).
    pub fn set_sheet_visible(&mut self, visible: bool) {
        self.sheet_visible = visible;
    }

    /// Whether the grid overlay is visible (`false` by default in headless state).
    pub fn grid_visible(&self) -> bool {
        self.grid_visible
    }

    /// Set grid overlay visibility.
    pub fn set_grid_visible(&mut self, visible: bool) {
        self.grid_visible = visible;
    }

    /// Active placement density / congestion overlay mode.
    pub fn density_mode(&self) -> ticad_engine::place_auto::density::DensityMode {
        self.density_mode
    }

    /// Set placement density / congestion overlay mode.
    pub fn set_density_mode(&mut self, mode: ticad_engine::place_auto::density::DensityMode) {
        self.density_mode = mode;
    }

    /// Regional and rotated grids attached to the editor state.
    pub fn regional_grids(&self) -> &RegionalGridList {
        &self.regional_grids
    }

    /// Replace the regional and rotated grids attached to the editor state.
    pub fn set_regional_grids(&mut self, grids: RegionalGridList) {
        self.regional_grids = grids;
    }

    /// Snap a raw board point through the editor's [`Snapper`] (ARCH_UI_007).
    pub fn snap(&self, raw: Point, context: &SnapContext, snapshot: &Snapshot) -> SnapResult {
        self.snapper.snap(raw, context, snapshot)
    }

    /// Current canvas pointer and snap state, if the pointer is over the canvas.
    pub fn cursor(&self) -> Option<&CursorState> {
        self.cursor.as_ref()
    }

    /// Set the current canvas pointer and snap state directly.
    pub fn set_cursor(&mut self, cursor: CursorState) {
        self.cursor = Some(cursor);
    }

    /// Clear the current canvas pointer state when the pointer leaves the canvas.
    pub fn clear_cursor(&mut self) {
        self.cursor = None;
    }

    /// Snap `raw` via [`Snapper::snap`], store the resulting [`CursorState`], and return it.
    pub fn update_cursor(
        &mut self,
        raw: Point,
        context: &SnapContext,
        snapshot: &Snapshot,
    ) -> &CursorState {
        let res = self.snapper.snap(raw, context, snapshot);
        let snap_target = res.guides.iter().find_map(|g| g.label.clone());
        self.cursor = Some(CursorState {
            raw,
            snapped: res.point,
            snap_kind: res.kind,
            snap_target,
        });
        self.cursor.as_ref().expect("cursor just set")
    }

    /// Check an interactive edit step against design rules under the active mode (REQ_RUL_172).
    pub fn check_step(
        &self,
        step: &crate::online_drc::EditStep,
        snapshot: &Snapshot,
    ) -> crate::online_drc::StepOutcome {
        crate::online_drc::check_step(self.online_drc.get(), step, snapshot)
    }

    fn record_commands(&mut self, step: &ToolStep) {
        for cmd in &step.commands {
            if !cmd.id.starts_with("select.") {
                self.last_command = Some(cmd.clone());
            }
        }
    }
}
