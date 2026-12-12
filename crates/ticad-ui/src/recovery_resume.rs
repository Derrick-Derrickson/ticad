//! Resume an in-progress edit from the recovery journal after commits are replayed
//! (T2.582, REQ_UI_181, ARCH_IO_006, ARCH_UI_006).

use std::sync::{Arc, Mutex};

use ticad_core::Snapshot;
use ticad_edit::appearance::AppearanceHandle;
use ticad_edit::tool_state::{decode_tool_state, RouteSegmentGeom, ToolState};
use ticad_edit::tools::{DragTool, DrawTool, MoveTool};
use ticad_edit::{
    Input, Key, MouseButton, Overlay, OverlayColor, OverlayPrimitive, Registry, Selection, Tool,
    ToolCommand, ToolStep, UnitsHandle,
};
use ticad_engine::command::{Params, Value};
use ticad_engine::handle::EngineHandle;
use ticad_engine::RecoveryStatus;
use ticad_model::{Nm, Point};

use crate::app::ShellState;
use crate::status::Message;

pub const KEY_RECOVERY_RESUMED: &str = "recovery.resumed_tool";
pub const KEY_RECOVERY_DROPPED: &str = "recovery.dropped_tool";

/// Interactive route tool wrapper activated on the editor stack when a partly routed track is
/// recovered from the journal (REQ_UI_181).
///
/// The underlying `Route` session is resumed on `Engine`; this tool keeps `"route"` active on the
/// editor stack so canvas clicks issue `route.to`, Enter issues `route.commit`, and Escape cancels
/// via `route.abort`.
#[derive(Default)]
struct ResumedRouteTool {
    net_name: String,
    layer: String,
    handle: Option<EngineHandle>,
    fallback_segments: Vec<(Point, Point, Nm)>,
}

impl ResumedRouteTool {
    fn with_handle(handle: EngineHandle) -> Self {
        Self {
            handle: Some(handle),
            ..Default::default()
        }
    }

    fn current_segments(&self) -> Vec<(Point, Point, Nm)> {
        if let Some(h) = &self.handle {
            h.active_route_segments().as_ref().clone()
        } else {
            self.fallback_segments.clone()
        }
    }
}

impl Tool for ResumedRouteTool {
    fn id(&self) -> &str {
        "route"
    }

    fn title(&self) -> &str {
        "Route"
    }

    fn operation_in_progress(&self) -> bool {
        true
    }

    fn status_hint(&self) -> Option<String> {
        let count = self.current_segments().len();
        Some(format!(
            "Routing {} on {} ({} segment(s)) — click to add segment, Enter to commit, Esc to cancel",
            self.net_name, self.layer, count
        ))
    }

    fn on_input(&mut self, input: &Input, _snapshot: &Snapshot) -> ToolStep {
        match input {
            Input::Point(pt)
            | Input::PointerDown {
                point: pt,
                button: MouseButton::Left,
                ..
            } => ToolStep::cont().with_command(ToolCommand::new(
                "route.to",
                Params::new()
                    .with("x", Value::Length(pt.x))
                    .with("y", Value::Length(pt.y)),
            )),
            Input::Key {
                key: Key::Enter,
                modifiers,
            } if !modifiers.any() => ToolStep::finish(vec![ToolCommand::new(
                "route.commit",
                Params::new(),
            )]),
            Input::Key {
                key: Key::Backspace,
                modifiers,
            } if !modifiers.any() => {
                ToolStep::cont().with_command(ToolCommand::new("route.undo", Params::new()))
            }
            _ => ToolStep::cont(),
        }
    }

    fn cancel(&mut self) -> ToolStep {
        ToolStep::cancel().with_command(ToolCommand::new("route.abort", Params::new()))
    }

    fn finish(&mut self, _snapshot: &Snapshot) -> ToolStep {
        ToolStep::finish(vec![ToolCommand::new("route.commit", Params::new())])
    }

    fn preview(&self) -> Overlay {
        let mut overlay = Overlay::new();
        let color = OverlayColor::rgb(220, 60, 60);
        for (a, b, width_nm) in self.current_segments() {
            overlay.push(OverlayPrimitive::Line {
                a,
                b,
                width_nm,
                color,
            });
        }
        overlay
    }

    fn resume(&mut self, state: ToolState, _snapshot: &Snapshot) -> Result<(), String> {
        let ToolState::Route(rs) = state else {
            return Err("expected Route tool state".to_owned());
        };
        self.net_name = rs.net_name;
        self.layer = rs.layer;
        self.fallback_segments = rs
            .segments
            .into_iter()
            .map(|s| {
                let (a, b) = match s.geom {
                    RouteSegmentGeom::Segment { a, b } => {
                        (Point::new(a[0], a[1]), Point::new(b[0], b[1]))
                    }
                    RouteSegmentGeom::Arc { start, end, .. } => {
                        (Point::new(start[0], start[1]), Point::new(end[0], end[1]))
                    }
                };
                (a, b, s.width)
            })
            .collect();
        Ok(())
    }
}

fn tool_handles(state: &ShellState) -> (Arc<Mutex<Selection>>, AppearanceHandle, UnitsHandle) {
    if let Some(d) = state.handle.dispatcher()
        && let Some(reg) = d.as_any().downcast_ref::<Registry>()
    {
        return (
            reg.selection().inner().clone(),
            reg.appearance(),
            reg.units(),
        );
    }
    (
        Arc::new(Mutex::new(Selection::default())),
        AppearanceHandle::default(),
        UnitsHandle::default(),
    )
}

fn tool_label(tool: &str) -> String {
    match tool {
        "route" => crate::tr!(
            "recovery-tool-route",
            context: "Tool name for an active route in the recovery message bar"
        ),
        "draw" => crate::tr!(
            "recovery-tool-draw",
            context: "Tool name for an active drawing in the recovery message bar"
        ),
        "move" => crate::tr!(
            "recovery-tool-move",
            context: "Tool name for an active move in the recovery message bar"
        ),
        "drag" => crate::tr!(
            "recovery-tool-drag",
            context: "Tool name for an active drag in the recovery message bar"
        ),
        other => other.to_owned(),
    }
}

fn post_resumed(state: &mut ShellState, tool: &str) {
    let label = tool_label(tool);
    let text = crate::tr!(
        "recovery-resumed-tool-msg",
        context: "Inline message bar shown when an in-progress edit is resumed after crash recovery",
        tool = label
    );
    state.notify(
        Message::info(text)
            .with_key(KEY_RECOVERY_RESUMED)
            .dismissible(true),
    );
}

fn post_dropped(state: &mut ShellState, tool: &str, reason: &str) {
    let label = tool_label(tool);
    let text = crate::tr!(
        "recovery-dropped-tool-msg",
        context: "Inline warning bar shown when a recovered in-progress edit no longer applies to the board",
        tool = label,
        reason = reason
    );
    state.notify(
        Message::warning(text)
            .with_key(KEY_RECOVERY_DROPPED)
            .dismissible(true),
    );
}

/// Resume the last in-progress tool state from `status` onto `state.editor`, or drop it with a
/// message if it no longer applies to the restored board (REQ_UI_181).
pub fn resume_after_recovery(state: &mut ShellState, status: &RecoveryStatus) {
    let RecoveryStatus::Recovered {
        last_tool_state: Some((tool, steps)),
        ..
    } = status
    else {
        return;
    };
    let Some(snap) = state.snapshot.clone() else {
        return;
    };
    let decoded = match decode_tool_state(tool, steps) {
        Ok(Some(ts)) => ts,
        Ok(None) => return,
        Err(reason) => {
            post_dropped(state, tool, &reason);
            return;
        }
    };

    let (selection, appearance, units) = tool_handles(state);
    match &decoded {
        ToolState::Route(_) => {
            if !state.handle.has_active_route() {
                post_dropped(state, "route", "route objects no longer exist on the board");
                return;
            }
            let route_tool = Box::new(ResumedRouteTool::with_handle(state.handle.clone()));
            match state.editor.resume_tool(route_tool, decoded, &snap) {
                Ok(()) => post_resumed(state, "route"),
                Err(reason) => post_dropped(state, "route", &reason),
            }
        }
        ToolState::Draw(_) => {
            let draw_tool = Box::new(DrawTool::new(appearance));
            match state.editor.resume_tool(draw_tool, decoded, &snap) {
                Ok(()) => post_resumed(state, "draw"),
                Err(reason) => post_dropped(state, "draw", &reason),
            }
        }
        ToolState::Move(_) => {
            let move_tool = Box::new(MoveTool::new(selection, appearance, units));
            match state.editor.resume_tool(move_tool, decoded, &snap) {
                Ok(()) => post_resumed(state, "move"),
                Err(reason) => post_dropped(state, "move", &reason),
            }
        }
        ToolState::Drag(_) => {
            let drag_tool = Box::new(DragTool::new(selection, appearance));
            match state.editor.resume_tool(drag_tool, decoded, &snap) {
                Ok(()) => post_resumed(state, "drag"),
                Err(reason) => post_dropped(state, "drag", &reason),
            }
        }
    }
}
