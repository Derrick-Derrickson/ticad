use std::sync::Arc;
use ticad_core::Snapshot;
use ticad_edit::tool::{
    Input, Key, Modifiers, Overlay, OverlayColor, OverlayPrimitive, Schema, Tool, ToolCommand,
    ToolOutcome, ToolStep,
};
use ticad_edit::{EditorState, ParamSpec, ParamType};
use ticad_engine::command::{Params, Value};
use ticad_model::Board;
use ticad_model::units::Point;

struct SelectStub;

impl Tool for SelectStub {
    fn id(&self) -> &str {
        "select"
    }

    fn on_input(&mut self, _input: &Input, _snapshot: &Snapshot) -> ToolStep {
        ToolStep::cont()
    }
}

struct PolylineTool {
    points: Vec<Point>,
    cursor: Option<Point>,
    activated: bool,
}

impl PolylineTool {
    fn new() -> Self {
        Self { points: Vec::new(), cursor: None, activated: false }
    }
}

impl Tool for PolylineTool {
    fn id(&self) -> &str {
        "draw.line"
    }

    fn activate(&mut self, _snapshot: &Snapshot) -> ToolStep {
        self.activated = true;
        ToolStep::cont().with_command(ToolCommand::new("tool.activated", Params::new().text("id", "draw.line")))
    }

    fn on_input(&mut self, input: &Input, _snapshot: &Snapshot) -> ToolStep {
        match input {
            Input::PointerMove { point, .. } => {
                self.cursor = Some(*point);
                ToolStep::cont()
            }
            Input::Point(p) => {
                self.points.push(*p);
                ToolStep::emit(ToolCommand::new(
                    "draw.vertex",
                    Params::new().with("x", Value::Length(p.x)).with("y", Value::Length(p.y)),
                ))
            }
            Input::Key { key: Key::Enter, .. } => self.finish(_snapshot),
            _ => ToolStep::cont(),
        }
    }

    fn preview(&self) -> Overlay {
        let mut ov = Overlay::new();
        let mut pts = self.points.clone();
        if let Some(c) = self.cursor {
            pts.push(c);
        }
        if pts.len() >= 2 {
            ov.push(OverlayPrimitive::Polyline {
                points: pts,
                closed: false,
                width_nm: 200_000,
                color: OverlayColor::rgb(255, 200, 0),
            });
        }
        ov
    }

    fn options(&self) -> Schema {
        Schema {
            options: vec![ParamSpec::optional("width", ParamType::Length, Value::Length(200_000))],
        }
    }

    fn step_back(&mut self) -> bool {
        self.points.pop().is_some()
    }

    fn cancel(&mut self) -> ToolStep {
        if !self.points.is_empty() {
            self.points.clear();
            self.cursor = None;
            ToolStep::cont().with_command(ToolCommand::new("draw.cleared", Params::new()))
        } else {
            ToolStep::cancel()
        }
    }

    fn finish(&mut self, _snapshot: &Snapshot) -> ToolStep {
        if self.points.len() < 2 {
            return ToolStep::finish(Vec::new());
        }
        let count = self.points.len() as i64;
        self.points.clear();
        ToolStep::finish(vec![ToolCommand::new(
            "draw.commit",
            Params::new().with("count", Value::Int(count)),
        )])
    }
}

fn empty_snapshot() -> Snapshot {
    Snapshot::new(0, Arc::new(Board::new()))
}

#[test]
fn tool_lifecycle() {
    let snap = empty_snapshot();
    let mut state = EditorState::with_default_tool(Box::new(SelectStub));
    assert_eq!(state.active_tool_id(), Some("select"));

    // Activate pushes the tool and runs activate().
    let step = state.activate_tool(Box::new(PolylineTool::new()), &snap);
    assert_eq!(state.active_tool_id(), Some("draw.line"));
    assert_eq!(step.commands.len(), 1);
    assert_eq!(step.commands[0].id, "tool.activated");
    assert_eq!(state.active_tool().unwrap().options().options.len(), 1);

    // Input builds preview data and emits step commands.
    let s1 = state.on_input(&Input::Point(Point::mm(1.0, 2.0)), &snap);
    assert_eq!(s1.outcome, ToolOutcome::Continue);
    assert_eq!(s1.commands[0].id, "draw.vertex");
    let _ = state.on_input(
        &Input::PointerMove { point: Point::mm(5.0, 2.0), modifiers: Modifiers::NONE },
        &snap,
    );
    assert_eq!(state.preview().primitives.len(), 1);

    // First cancel clears the in-progress operation without leaving the tool.
    let c1 = state.cancel(&snap);
    assert_eq!(c1.outcome, ToolOutcome::Continue);
    assert_eq!(c1.commands[0].id, "draw.cleared");
    assert_eq!(state.active_tool_id(), Some("draw.line"));
    assert!(state.preview().is_empty());

    // Second cancel (via Escape) leaves the tool and returns to the selection tool.
    let c2 = state.on_input(&Input::Key { key: Key::Escape, modifiers: Modifiers::NONE }, &snap);
    assert_eq!(c2.outcome, ToolOutcome::Cancel);
    assert_eq!(state.active_tool_id(), Some("select"));

    // Re-activate, add two points, and finish to a command.
    state.activate_tool(Box::new(PolylineTool::new()), &snap);
    state.on_input(&Input::Point(Point::mm(0.0, 0.0)), &snap);
    state.on_input(&Input::Point(Point::mm(10.0, 0.0)), &snap);
    let fin = state.finish(&snap);
    assert_eq!(fin.outcome, ToolOutcome::Finish);
    assert_eq!(fin.commands.len(), 1);
    assert_eq!(fin.commands[0].id, "draw.commit");
    assert_eq!(fin.commands[0].params.int("count"), Some(2));
    assert_eq!(state.active_tool_id(), Some("select"));
    assert_eq!(state.repeat_last_command().map(|c| c.id.as_str()), Some("draw.commit"));
}

#[test]
fn editor_state_is_headless() {
    // Verify ticad-edit has no dependency on ticad-ui or egui.
    let cargo_toml = include_str!("../Cargo.toml");
    assert!(!cargo_toml.contains("ticad-ui"), "ticad-edit must not depend on ticad-ui");
    assert!(!cargo_toml.contains("egui"), "ticad-edit must not depend on egui");

    let snap = empty_snapshot();
    let mut state = EditorState::new();
    state.view.center = Point::mm(25.0, 15.0);
    state.view.nm_per_px = 50_000.0;
    state.selection.add("item-1".into());
    state.selection.add("item-2".into());
    assert_eq!(state.selection.len(), 2);

    let step = state.on_input(&Input::Point(Point::mm(1.0, 1.0)), &snap);
    assert_eq!(step.outcome, ToolOutcome::Continue);
    assert!(step.commands.is_empty());
}
