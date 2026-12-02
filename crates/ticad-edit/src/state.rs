//! Headless editor state holding view, selection, and the active-tool stack (ARCH_UI_006).
//! Independent of egui/winit so agents and tests drive it directly.

use crate::tool::{Input, Overlay, Tool, ToolCommand, ToolStack, ToolStep};
use ticad_core::Snapshot;
use ticad_model::units::Point;

/// Viewport state in board coordinates.
#[derive(Clone, Debug, PartialEq)]
pub struct ViewState {
    /// View centre in board nanometres.
    pub center: Point,
    /// Scale in nanometres per pixel.
    pub nm_per_px: f64,
    /// View rotation in degrees.
    pub rotation_deg: f64,
    /// True when viewed from the bottom (mirrored).
    pub mirrored: bool,
}

impl Default for ViewState {
    fn default() -> Self {
        Self { center: Point::ZERO, nm_per_px: 100_000.0, rotation_deg: 0.0, mirrored: false }
    }
}

/// Ordered set of selected item UUIDs.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Selection {
    pub items: Vec<String>,
}

impl Selection {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    pub fn contains(&self, id: &str) -> bool {
        self.items.iter().any(|item| item == id)
    }

    pub fn add(&mut self, id: String) -> bool {
        if self.contains(&id) {
            return false;
        }
        self.items.push(id);
        true
    }

    pub fn remove(&mut self, id: &str) -> bool {
        let Some(pos) = self.items.iter().position(|item| item == id) else {
            return false;
        };
        self.items.remove(pos);
        true
    }

    pub fn clear(&mut self) {
        self.items.clear();
    }

    pub fn replace(&mut self, items: Vec<String>) {
        self.items.clear();
        for id in items {
            self.add(id);
        }
    }
}

/// Interactive rule-enforcement mode during routing, moving, and placement (REQ_RUL_172).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RuleMode {
    Block,
    #[default]
    Highlight,
    Ignore,
}

/// Headless editor state: view, selection, active tool stack, and rule mode.
#[derive(Default)]
pub struct EditorState {
    pub view: ViewState,
    pub selection: Selection,
    pub tools: ToolStack,
    pub rule_mode: RuleMode,
    last_command: Option<ToolCommand>,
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
        let step = self.tools.push(tool, snapshot);
        self.record_commands(&step);
        step
    }

    /// Replace any non-default tool with `tool` and activate it.
    pub fn activate_tool(&mut self, tool: Box<dyn Tool>, snapshot: &Snapshot) -> ToolStep {
        let step = self.tools.replace_top(tool, snapshot);
        self.record_commands(&step);
        step
    }

    /// Pop the top non-default tool, returning it if one was active.
    pub fn pop_tool(&mut self, snapshot: &Snapshot) -> Option<Box<dyn Tool>> {
        self.tools.pop(snapshot)
    }

    /// Dispatch an abstract input event to the active tool.
    pub fn on_input(&mut self, input: &Input, snapshot: &Snapshot) -> ToolStep {
        let step = self.tools.on_input(input, snapshot);
        self.record_commands(&step);
        step
    }

    /// Cancel the active tool's current operation (or pop it if idle).
    pub fn cancel(&mut self, snapshot: &Snapshot) -> ToolStep {
        let step = self.tools.cancel(snapshot);
        self.record_commands(&step);
        step
    }

    /// Finish the active tool's current operation and pop it.
    pub fn finish(&mut self, snapshot: &Snapshot) -> ToolStep {
        let step = self.tools.finish(snapshot);
        self.record_commands(&step);
        step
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

    /// The most recent command emitted by a tool, for repeat-last-command (REQ_UI_211).
    pub fn repeat_last_command(&self) -> Option<&ToolCommand> {
        self.last_command.as_ref()
    }

    fn record_commands(&mut self, step: &ToolStep) {
        if let Some(cmd) = step.commands.last() {
            self.last_command = Some(cmd.clone());
        }
    }
}
