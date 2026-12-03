use std::path::Path;
use std::sync::{Arc, Mutex};
use ticad_core::Snapshot;
use ticad_edit::commands::registry;
use ticad_edit::tool::{
    Input, Key, Modifiers, Overlay, OverlayColor, Tool, ToolCommand, ToolOutcome, ToolStep,
};
use ticad_edit::tools::steps::{Segment, StepList};
use ticad_edit::EditorState;
use ticad_engine::command::{Params, Value};
use ticad_engine::Engine;
use ticad_model::units::Point;
use ticad_model::Board;

struct SelectStub;

impl Tool for SelectStub {
    fn id(&self) -> &str {
        "select"
    }

    fn on_input(&mut self, _input: &Input, _snapshot: &Snapshot) -> ToolStep {
        ToolStep::cont()
    }
}

struct MultiPointTool {
    steps: StepList,
    committed: Arc<Mutex<Vec<Vec<Point>>>>,
}

impl MultiPointTool {
    fn new(committed: Arc<Mutex<Vec<Vec<Point>>>>) -> Self {
        Self {
            steps: StepList::with_prompts("Click to start polyline", "Click to add corner"),
            committed,
        }
    }
}

impl Tool for MultiPointTool {
    fn id(&self) -> &str {
        "draw.polyline"
    }

    fn activate(&mut self, _snapshot: &Snapshot) -> ToolStep {
        ToolStep::cont().with_hint(self.steps.hint())
    }

    fn on_input(&mut self, input: &Input, snapshot: &Snapshot) -> ToolStep {
        match input {
            Input::PointerMove { point, .. } => {
                self.steps.set_cursor(Some(*point));
                ToolStep::cont().with_hint(self.steps.hint())
            }
            Input::Point(p) => {
                self.steps.push(*p);
                ToolStep::cont().with_hint(self.steps.hint())
            }
            Input::Key { key: Key::Enter, .. } => self.finish(snapshot),
            _ => ToolStep::cont(),
        }
    }

    fn preview(&self) -> Overlay {
        self.steps
            .preview_overlay(200_000, OverlayColor::rgb(255, 200, 0))
    }

    fn step_back(&mut self) -> bool {
        self.steps.back()
    }

    fn status_hint(&self) -> Option<String> {
        Some(self.steps.hint())
    }

    fn operation_in_progress(&self) -> bool {
        !self.steps.is_empty()
    }

    fn cancel(&mut self) -> ToolStep {
        if !self.steps.is_empty() {
            self.steps.clear();
            ToolStep::cont().with_hint(self.steps.hint())
        } else {
            ToolStep::cancel()
        }
    }

    fn finish(&mut self, _snapshot: &Snapshot) -> ToolStep {
        let pts = self.steps.points().to_vec();
        self.committed.lock().unwrap().push(pts.clone());
        self.steps.clear();
        let count = pts.len() as i64;
        ToolStep::finish(vec![ToolCommand::new(
            "draw.commit",
            Params::new().with("count", Value::Int(count)),
        )])
    }
}

fn empty_snapshot() -> Snapshot {
    Snapshot::new(0, Arc::new(Board::new()))
}

// req: REQ_UI_179
#[test]
fn req_ui_179_remove_last_point_keeps_operation() {
    let snap = empty_snapshot();
    let p1 = Point::mm(0.0, 0.0);
    let p2 = Point::mm(10.0, 0.0);
    let p3_removed = Point::mm(10.0, 5.0);
    let p4 = Point::mm(20.0, 10.0);

    // Run 1: three points, Backspace (tool.back), continue with p4, finish.
    let committed_with_back = Arc::new(Mutex::new(Vec::new()));
    let mut state = EditorState::with_default_tool(Box::new(SelectStub));
    state.activate_tool(Box::new(MultiPointTool::new(committed_with_back.clone())), &snap);

    state.on_input(&Input::Point(p1), &snap);
    state.on_input(&Input::Point(p2), &snap);
    state.on_input(&Input::Point(p3_removed), &snap);
    assert!(state.operation_in_progress());

    let back_step = state.on_input(
        &Input::Key { key: Key::Backspace, modifiers: Modifiers::NONE },
        &snap,
    );
    assert_eq!(back_step.outcome, ToolOutcome::Continue);
    assert_eq!(state.active_tool_id(), Some("draw.polyline"));
    assert!(state.operation_in_progress());
    assert!(back_step.status_hint.is_some());

    state.on_input(&Input::Point(p4), &snap);
    let fin1 = state.finish(&snap);
    assert_eq!(fin1.outcome, ToolOutcome::Finish);
    assert_eq!(state.active_tool_id(), Some("select"));

    // Run 2: never placed p3_removed (only p1, p2, p4).
    let committed_direct = Arc::new(Mutex::new(Vec::new()));
    let mut state2 = EditorState::with_default_tool(Box::new(SelectStub));
    state2.activate_tool(Box::new(MultiPointTool::new(committed_direct.clone())), &snap);
    state2.on_input(&Input::Point(p1), &snap);
    state2.on_input(&Input::Point(p2), &snap);
    state2.on_input(&Input::Point(p4), &snap);
    let fin2 = state2.finish(&snap);
    assert_eq!(fin2.outcome, ToolOutcome::Finish);

    let res1 = committed_with_back.lock().unwrap();
    let res2 = committed_direct.lock().unwrap();
    assert_eq!(*res1, *res2);
    assert_eq!(res1[0], vec![p1, p2, p4]);
}

#[test]
fn step_list_segments_and_hints_follow_uig_058() {
    let mut steps = StepList::new();
    assert!(steps.is_empty());
    assert!(steps.segments().is_empty());
    let h0 = steps.hint();
    assert!(!h0.contains('\n'));
    assert!(h0.contains("Esc"));

    let p1 = Point::mm(1.0, 2.0);
    let p2 = Point::mm(3.0, 4.0);
    let p3 = Point::mm(5.0, 6.0);
    steps.push(p1);
    assert_eq!(steps.len(), 1);
    assert!(steps.segments().is_empty());
    let h1 = steps.hint();
    assert!(!h1.contains('\n'));
    assert!(h1.contains("Backspace"));

    steps.push(p2);
    assert_eq!(steps.segments(), vec![Segment { start: p1, end: p2 }]);
    let h2 = steps.hint();
    assert!(!h2.contains('\n'));
    assert!(h2.contains("Backspace"));
    assert!(h2.contains("Enter"));

    steps.push(p3);
    assert_eq!(
        steps.segments(),
        vec![Segment { start: p1, end: p2 }, Segment { start: p2, end: p3 }]
    );

    assert!(steps.back());
    assert_eq!(steps.points(), &[p1, p2]);
    assert!(steps.back());
    assert_eq!(steps.points(), &[p1]);
    assert!(steps.back());
    assert!(steps.is_empty());
    assert!(!steps.back());
}

struct TempBoardDir(std::path::PathBuf);

impl TempBoardDir {
    fn copy_corpus_board(name: &str) -> (Self, std::path::PathBuf) {
        static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let id = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "ticad-tool-steps-{name}-{}-{id}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let src = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../corpus/boards/pic_programmer/pic_programmer.kicad_pcb");
        let dst = dir.join("pic_programmer.kicad_pcb");
        std::fs::copy(&src, &dst).unwrap();
        (Self(dir), dst)
    }
}

impl Drop for TempBoardDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn tool_back_command_steps_back_active_tool_and_route() {
    let reg = registry();
    let spec = reg.get("tool.back").expect("tool.back registered");
    assert!(!spec.read_only);
    assert_eq!(spec.bindings, vec!["Backspace".to_string()]);

    let snap = empty_snapshot();
    let committed = Arc::new(Mutex::new(Vec::new()));
    let state = Arc::new(Mutex::new(EditorState::with_default_tool(Box::new(SelectStub))));
    {
        let mut s = state.lock().unwrap();
        s.activate_tool(Box::new(MultiPointTool::new(committed.clone())), &snap);
        s.on_input(&Input::Point(Point::mm(0.0, 0.0)), &snap);
        s.on_input(&Input::Point(Point::mm(5.0, 0.0)), &snap);
    }

    let state_cb = state.clone();
    reg.tool_back().set_handler(move || state_cb.lock().unwrap().step_back().status_hint.is_some());

    let mut engine = Engine::new();
    let r = reg.invoke(&mut engine, "tool.back", Params::new());
    assert!(!r.is_error, "{}", r.text);

    {
        let mut s = state.lock().unwrap();
        assert_eq!(s.active_tool_id(), Some("draw.polyline"));
        assert!(s.operation_in_progress());
        s.finish(&snap);
    }
    assert_eq!(committed.lock().unwrap()[0], vec![Point::mm(0.0, 0.0)]);

    // Without a custom tool handler, tool.back maps onto the active route's undo-step.
    reg.tool_back().clear_handler();
    let (_tmp, dst) = TempBoardDir::copy_corpus_board("cmd");
    let mut e = Engine::new();
    e.route_image.enabled = false;
    e.open(&dst).unwrap();
    let begin = reg.invoke(
        &mut e,
        "route.begin",
        Params::new().text("from", "U1.5").text("layer", "F.Cu"),
    );
    assert!(!begin.is_error, "{}", begin.text);
    let step = reg.invoke(
        &mut e,
        "route.to",
        Params::new().text("x", "188.73").text("y", "118"),
    );
    assert!(!step.is_error, "{}", step.text);
    let back = reg.invoke(&mut e, "tool.back", Params::new());
    assert!(!back.is_error, "{}", back.text);
    assert!(back.text.contains("undid 1 step"), "got: {}", back.text);
}

#[test]
fn tool_back_runs_through_handle_with_active_route() {
    let reg = Arc::new(registry());
    let (_tmp, dst) = TempBoardDir::copy_corpus_board("handle");
    let mut e = Engine::new();
    e.route_image.enabled = false;
    e.set_dispatch(reg.clone());
    e.open(&dst).unwrap();

    let handle = ticad_engine::handle::EngineHandle::spawn(e);
    let begin = handle.invoke_wait(
        "route.begin",
        Params::new().text("from", "U1.5").text("layer", "F.Cu"),
    );
    assert!(!begin.is_error, "{}", begin.text);
    let step = handle.invoke_wait(
        "route.to",
        Params::new().text("x", "188.73").text("y", "118"),
    );
    assert!(!step.is_error, "{}", step.text);

    // Must route through the commit thread (invoke_wait), not the snapshot reader (invoke_read),
    // so the live engine's active route is stepped back.
    let res = ticad_mcp::generated::call(&reg, &handle, "tool_back", None)
        .expect("tool_back registered in MCP");
    assert_ne!(res.is_error, Some(true), "{res:?}");
    let json = serde_json::to_string(&res).unwrap();
    assert!(json.contains("undid 1 step"), "got: {json}");
    let _ = handle.close_clean();
}
