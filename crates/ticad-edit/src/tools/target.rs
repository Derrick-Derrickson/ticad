//! Selection-first and command-first target acquisition (`Targets`, `TargetPickTool`)
//! (REQ_UI_123, REQ_UI_124, ARCH_UI_008, ARCH_UI_006, UIG-057).

use crate::appearance::AppearanceHandle;
use crate::pick::{pick, Filter};
use crate::selection::{Selection, SelectionFilter};
use crate::tool::{
    Input, Key, MouseButton, Overlay, OverlayColor, OverlayPrimitive, Tool, ToolCommand, ToolStep,
};
use ticad_core::Snapshot;
use ticad_engine::command::{Params, Value};
use ticad_model::units::{Nm, Point};

const DEFAULT_PICK_RADIUS_NM: Nm = 500_000;
const CURSOR_MARKER_COLOR: OverlayColor = OverlayColor::rgba(80, 170, 255, 220);

/// Acquisition phase for [`Targets`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TargetPhase {
    /// Waiting for the user to pick one or more objects and confirm.
    Picking,
    /// Target objects have been resolved (from selection, explicit parameter, or confirmation).
    Ready,
}

/// Outcome of feeding an [`Input`] event to [`Targets::on_input`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TargetEvent {
    /// Still waiting for picks/confirmation (or already ready).
    Picking,
    /// User confirmed the picked objects; [`Targets`] is now [`TargetPhase::Ready`].
    Confirmed,
    /// User cancelled the pick phase (Escape).
    Cancelled,
}

/// Target object resolver for tools and commands that act on objects (REQ_UI_123, REQ_UI_124).
///
/// Takes the current [`Selection`] (or explicit command parameters) if non-empty, otherwise
/// enters a pick phase respecting the spatial [`Filter`] and [`SelectionFilter`] until confirmed.
#[derive(Clone)]
pub struct Targets {
    phase: TargetPhase,
    objects: Vec<String>,
    cursor: Option<Point>,
    filter: Filter,
    selection_filter: Option<SelectionFilter>,
    appearance: AppearanceHandle,
    pick_radius: Nm,
    prompt: String,
}

impl Default for Targets {
    fn default() -> Self {
        Self::picking()
    }
}

impl Targets {
    /// Start in the pick phase with no objects selected yet.
    pub fn picking() -> Self {
        Self {
            phase: TargetPhase::Picking,
            objects: Vec::new(),
            cursor: None,
            filter: Filter::all(),
            selection_filter: None,
            appearance: AppearanceHandle::default(),
            pick_radius: DEFAULT_PICK_RADIUS_NM,
            prompt: "Click objects to select".into(),
        }
    }

    /// Initialize from an existing [`Selection`]: [`TargetPhase::Ready`] if non-empty,
    /// otherwise [`TargetPhase::Picking`]. Inherits the selection's filter hook if any.
    pub fn from_selection(selection: &Selection) -> Self {
        let mut t = Self::picking();
        t.selection_filter = selection.filter_hook();
        if !selection.is_empty() {
            t.phase = TargetPhase::Ready;
            t.objects = selection.items().to_vec();
        }
        t
    }

    /// Initialize from explicit command parameters (`"items"` or `"objects"`) if provided
    /// and non-empty, otherwise fall back to [`Targets::from_selection`].
    pub fn from_params_or_selection(params: &Params, selection: &Selection) -> Self {
        if let Some(explicit) = parse_param_objects_for(params, "items") {
            let mut t = Self::with_objects(explicit);
            t.selection_filter = selection.filter_hook();
            return t;
        }
        Self::from_selection(selection)
    }

    /// Initialize with explicit target object IDs/references.
    pub fn with_objects(objects: impl IntoIterator<Item = String>) -> Self {
        let collected: Vec<String> = objects.into_iter().filter(|s| !s.is_empty()).collect();
        let mut t = Self::picking();
        if !collected.is_empty() {
            t.phase = TargetPhase::Ready;
            t.objects = collected;
        }
        t
    }

    /// Set the spatial pick [`Filter`] used during the pick phase.
    pub fn with_filter(mut self, filter: Filter) -> Self {
        self.filter = filter;
        self
    }

    /// Set an additional UUID-level [`SelectionFilter`] predicate for the pick phase.
    pub fn with_selection_filter(mut self, filter: SelectionFilter) -> Self {
        self.selection_filter = Some(filter);
        self
    }

    /// Set the [`AppearanceHandle`] used by [`pick`] during the pick phase.
    pub fn with_appearance(mut self, appearance: AppearanceHandle) -> Self {
        self.appearance = appearance;
        self
    }

    /// Set the pick radius in nanometres.
    pub fn with_pick_radius(mut self, radius: Nm) -> Self {
        self.pick_radius = radius.max(0);
        self
    }

    /// Set the action prompt shown in the status bar during the pick phase (UIG-058).
    pub fn with_prompt(mut self, prompt: impl Into<String>) -> Self {
        self.prompt = prompt.into();
        self
    }

    /// Current acquisition phase.
    pub fn phase(&self) -> TargetPhase {
        self.phase
    }

    /// Whether target objects are ready to act on.
    pub fn is_ready(&self) -> bool {
        self.phase == TargetPhase::Ready
    }

    /// Whether [`Targets`] is currently in the interactive pick phase.
    pub fn is_picking(&self) -> bool {
        self.phase == TargetPhase::Picking
    }

    /// Resolved target objects when [`TargetPhase::Ready`], or currently picked objects
    /// when [`TargetPhase::Picking`].
    pub fn objects(&self) -> &[String] {
        &self.objects
    }

    /// Consume `self` and return the target objects.
    pub fn into_objects(self) -> Vec<String> {
        self.objects
    }

    /// Number of objects currently picked/resolved.
    pub fn picked_count(&self) -> usize {
        self.objects.len()
    }

    /// Status-bar hint line while in [`TargetPhase::Picking`] (UIG-058).
    pub fn status_hint(&self) -> Option<String> {
        if self.phase != TargetPhase::Picking {
            return None;
        }
        if self.objects.is_empty() {
            Some(format!("{} · Enter confirm · Esc cancel", self.prompt))
        } else {
            Some(format!(
                "{} ({} selected) · Backspace undo · Enter confirm · Esc cancel",
                self.prompt,
                self.objects.len()
            ))
        }
    }

    /// Pure-data overlay preview while in [`TargetPhase::Picking`].
    pub fn preview(&self) -> Overlay {
        let mut ov = Overlay::new();
        if self.phase == TargetPhase::Picking
            && let Some(pt) = self.cursor
        {
            ov.push(OverlayPrimitive::Marker {
                at: pt,
                label: if self.objects.is_empty() {
                    None
                } else {
                    Some(self.objects.len().to_string())
                },
                color: CURSOR_MARKER_COLOR,
            });
        }
        ov
    }

    /// Remove the last picked object during [`TargetPhase::Picking`].
    pub fn step_back(&mut self) -> bool {
        if self.phase != TargetPhase::Picking {
            return false;
        }
        self.objects.pop().is_some()
    }

    /// Whether there is at least one picked object that [`Targets::step_back`] can remove.
    pub fn can_step_back(&self) -> bool {
        self.phase == TargetPhase::Picking && !self.objects.is_empty()
    }

    /// Confirm the currently picked objects and transition to [`TargetPhase::Ready`].
    /// Returns `false` if no objects have been picked yet.
    pub fn confirm(&mut self) -> bool {
        if self.phase == TargetPhase::Ready {
            return true;
        }
        if self.objects.is_empty() {
            return false;
        }
        self.phase = TargetPhase::Ready;
        true
    }

    /// Clear any picked objects during [`TargetPhase::Picking`].
    pub fn cancel(&mut self) {
        if self.phase == TargetPhase::Picking {
            self.objects.clear();
            self.cursor = None;
        }
    }

    /// Process an abstract [`Input`] event during the pick phase.
    pub fn on_input(&mut self, input: &Input, snapshot: &Snapshot) -> TargetEvent {
        if self.phase == TargetPhase::Ready {
            return TargetEvent::Confirmed;
        }
        match input {
            Input::PointerMove { point, .. } => {
                self.cursor = Some(*point);
                TargetEvent::Picking
            }
            Input::PointerDown {
                point,
                button: MouseButton::Left,
                ..
            }
            | Input::Point(point) => {
                self.cursor = Some(*point);
                self.toggle_pick_at(*point, snapshot);
                TargetEvent::Picking
            }
            Input::Key {
                key: Key::Backspace,
                modifiers,
            } if !modifiers.any() => {
                self.step_back();
                TargetEvent::Picking
            }
            Input::Key {
                key: Key::Enter,
                modifiers,
            } if !modifiers.any() => {
                if self.confirm() {
                    TargetEvent::Confirmed
                } else {
                    TargetEvent::Picking
                }
            }
            Input::Key {
                key: Key::Escape,
                modifiers,
            } if !modifiers.any() => {
                self.cancel();
                TargetEvent::Cancelled
            }
            _ => TargetEvent::Picking,
        }
    }

    fn set_explicit_objects(&mut self, objects: Vec<String>) {
        if !objects.is_empty() {
            self.phase = TargetPhase::Ready;
            self.objects = objects;
            self.cursor = None;
        }
    }

    fn allows_uuid(&self, uuid: &str) -> bool {
        self.selection_filter.as_ref().is_none_or(|f| f(uuid))
    }

    fn toggle_pick_at(&mut self, point: Point, snapshot: &Snapshot) {
        let appearance = self.appearance.get();
        let candidates = pick(point, self.pick_radius, &self.filter, &appearance, snapshot);
        let Some(hit) = candidates.into_iter().find(|c| self.allows_uuid(&c.uuid)) else {
            return;
        };
        if let Some(pos) = self.objects.iter().position(|id| id == &hit.uuid) {
            self.objects.remove(pos);
        } else {
            self.objects.push(hit.uuid);
        }
    }
}

/// Headless [`Tool`] that resolves target objects for a selection-acting command
/// (selection-first or command-then-pick) and emits the [`ToolCommand`] once ready.
pub struct TargetPickTool {
    command_id: String,
    params: Params,
    param_name: String,
    targets: Targets,
}

impl TargetPickTool {
    /// Create a target-picking tool for `command_id` using `params` (if explicit objects are
    /// supplied) or `selection` (acting immediately if non-empty, else entering pick phase).
    pub fn new(command_id: impl Into<String>, params: Params, selection: &Selection) -> Self {
        let targets = Targets::from_params_or_selection(&params, selection);
        Self {
            command_id: command_id.into(),
            params,
            param_name: "items".into(),
            targets,
        }
    }

    /// Override the parameter name populated with the space-separated target UUIDs (default `"items"`).
    /// Also re-checks `params` under this parameter name so explicit agent arguments skip picking.
    pub fn with_param_name(mut self, name: impl Into<String>) -> Self {
        self.param_name = name.into();
        if let Some(explicit) = parse_param_objects_for(&self.params, &self.param_name) {
            self.targets.set_explicit_objects(explicit);
        }
        self
    }

    /// Set the spatial pick [`Filter`] used during the pick phase.
    pub fn with_filter(mut self, filter: Filter) -> Self {
        self.targets = self.targets.with_filter(filter);
        self
    }

    /// Set an additional UUID-level [`SelectionFilter`] predicate for the pick phase.
    pub fn with_selection_filter(mut self, filter: SelectionFilter) -> Self {
        self.targets = self.targets.with_selection_filter(filter);
        self
    }

    /// Set the [`AppearanceHandle`] used during the pick phase.
    pub fn with_appearance(mut self, appearance: AppearanceHandle) -> Self {
        self.targets = self.targets.with_appearance(appearance);
        self
    }

    /// Set the pick radius in nanometres.
    pub fn with_pick_radius(mut self, radius: Nm) -> Self {
        self.targets = self.targets.with_pick_radius(radius);
        self
    }

    /// Set the status-bar prompt shown during the pick phase.
    pub fn with_prompt(mut self, prompt: impl Into<String>) -> Self {
        self.targets = self.targets.with_prompt(prompt);
        self
    }

    fn build_command(&self) -> ToolCommand {
        let mut params = self.params.clone();
        if parse_param_objects_for(&params, &self.param_name).is_none() {
            params.0.insert(
                self.param_name.clone(),
                Value::Text(self.targets.objects().join(" ")),
            );
        }
        ToolCommand::new(self.command_id.clone(), params)
    }

    fn step_with_hint(&self) -> ToolStep {
        let mut step = ToolStep::cont();
        if let Some(hint) = self.targets.status_hint() {
            step = step.with_hint(hint);
        }
        step
    }
}

impl Tool for TargetPickTool {
    fn id(&self) -> &str {
        "pick_targets"
    }

    fn title(&self) -> &str {
        "Pick targets"
    }

    fn activate(&mut self, _snapshot: &Snapshot) -> ToolStep {
        if self.targets.is_ready() {
            ToolStep::finish(vec![self.build_command()])
        } else {
            self.step_with_hint()
        }
    }

    fn on_input(&mut self, input: &Input, snapshot: &Snapshot) -> ToolStep {
        if self.targets.is_ready() {
            return ToolStep::finish(vec![self.build_command()]);
        }
        match self.targets.on_input(input, snapshot) {
            TargetEvent::Picking => self.step_with_hint(),
            TargetEvent::Confirmed => ToolStep::finish(vec![self.build_command()]),
            TargetEvent::Cancelled => ToolStep::cancel(),
        }
    }

    fn preview(&self) -> Overlay {
        self.targets.preview()
    }

    fn step_back(&mut self) -> bool {
        self.targets.step_back()
    }

    fn can_step_back(&self) -> bool {
        self.targets.can_step_back()
    }

    fn status_hint(&self) -> Option<String> {
        self.targets.status_hint()
    }

    fn cancel(&mut self) -> ToolStep {
        self.targets.cancel();
        ToolStep::cancel()
    }

    fn finish(&mut self, _snapshot: &Snapshot) -> ToolStep {
        if self.targets.is_ready() || self.targets.confirm() {
            ToolStep::finish(vec![self.build_command()])
        } else {
            self.step_with_hint()
        }
    }

    fn operation_in_progress(&self) -> bool {
        self.targets.is_picking()
    }
}

fn parse_param_objects_for(params: &Params, param_name: &str) -> Option<Vec<String>> {
    for key in [param_name, "items", "objects"] {
        if let Some(raw) = params.str(key) {
            let items: Vec<String> = raw
                .split(|c: char| c.is_whitespace() || c == ',')
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
                .collect();
            if !items.is_empty() {
                return Some(items);
            }
        }
    }
    None
}
