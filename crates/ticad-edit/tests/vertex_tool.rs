use std::sync::{Arc, Mutex};
use ticad_core::Snapshot;
use ticad_edit::appearance::AppearanceHandle;
use ticad_edit::commands::registry;
use ticad_edit::prefs::PrefsHandle;
use ticad_edit::tools::vertex::{VertexTool, VERTEX_TOOL_ID};
use ticad_edit::{
    EditorState, Input, Key, Modifiers, MouseButton, OverlayPrimitive, SelectTool, Selection,
    ToolStep,
};
use ticad_engine::command::{Dispatch, Params, Value};
use ticad_engine::Engine;
use ticad_model::units::Point;
use ticad_model::{GraphicGeom, LayerId, Shape};
use ticad_testkit::boards::BoardBuilder;
use ticad_testkit::saved_bytes;

fn new_editor_with_vertex_tool(
    selection: Arc<Mutex<Selection>>,
    appearance: AppearanceHandle,
    snap: &Snapshot,
) -> EditorState {
    let mut state = EditorState::with_default_tool(Box::new(SelectTool::new(
        Arc::clone(&selection),
        appearance,
        PrefsHandle::default(),
    )));
    state.push_tool(Box::new(VertexTool::new(selection)), snap);
    state
}

fn dispatch_step_commands(
    reg: &ticad_edit::Registry,
    engine: &mut Engine,
    step: &ToolStep,
) {
    for cmd in &step.commands {
        let reply = reg.dispatch(engine, &cmd.id, cmd.params.clone());
        assert!(
            !reply.is_error,
            "command {} failed: {}",
            cmd.id, reply.text
        );
    }
}

fn drag_handle(
    state: &mut EditorState,
    snap: &Snapshot,
    from_mm: (f64, f64),
    to_mm: (f64, f64),
) -> ToolStep {
    let from = Point::mm(from_mm.0, from_mm.1);
    let to = Point::mm(to_mm.0, to_mm.1);
    let _ = state.on_input(
        &Input::PointerMove {
            point: from,
            modifiers: Modifiers::NONE,
        },
        snap,
    );
    let down = state.on_input(
        &Input::PointerDown {
            point: from,
            button: MouseButton::Left,
            modifiers: Modifiers::NONE,
        },
        snap,
    );
    assert!(down.commands.is_empty());
    assert!(state.operation_in_progress());
    let _ = state.on_input(
        &Input::PointerMove {
            point: to,
            modifiers: Modifiers::NONE,
        },
        snap,
    );
    assert!(!state.preview().is_empty());
    state.on_input(
        &Input::PointerUp {
            point: to,
            button: MouseButton::Left,
            modifiers: Modifiers::NONE,
        },
        snap,
    )
}

fn set_bool_option(state: &mut EditorState, snap: &Snapshot, name: &str, val: bool) {
    let _ = state.on_input(
        &Input::Value {
            name: name.to_string(),
            value: Value::Bool(val),
        },
        snap,
    );
}

fn outline_vertex_count(engine: &Engine) -> usize {
    let board = engine.board().unwrap();
    let edge_cuts: Vec<_> = board
        .graphics
        .iter()
        .filter(|g| g.layer == LayerId::EDGE_CUTS)
        .collect();
    if edge_cuts.len() == 1 {
        match &edge_cuts[0].geom {
            GraphicGeom::Poly(pts) => return pts.len(),
            GraphicGeom::Simple(Shape::Rect { .. }) => return 4,
            _ => {}
        }
    }
    edge_cuts.len()
}

// req: REQ_BRD_004
#[test]
fn req_brd_004_outline_vertices_and_edges_edited_interactively() {
    let mut engine = BoardBuilder::new()
        .layers(2)
        .outline(0.0, 0.0, 20.0, 10.0)
        .build();
    let reg = registry();
    let appearance = AppearanceHandle::default();
    let selection = Arc::new(Mutex::new(Selection::new()));

    // Select an Edge.Cuts outline graphic.
    let outline_uuid = {
        let board = engine.board().unwrap();
        board
            .graphics
            .iter()
            .find(|g| g.layer == LayerId::EDGE_CUTS)
            .expect("outline graphic")
            .uuid
            .clone()
    };
    selection.lock().unwrap().replace([outline_uuid]);

    let snap = engine.snapshot().unwrap();
    let mut state = new_editor_with_vertex_tool(Arc::clone(&selection), appearance, &snap);
    assert_eq!(state.active_tool_id(), Some(VERTEX_TOOL_ID));

    // Preview must show constant-screen-size Marker handles for 4 vertices + 4 edge midpoints = 8 markers.
    let ov = state.preview();
    let marker_count = ov
        .primitives
        .iter()
        .filter(|p| matches!(p, OverlayPrimitive::Marker { .. }))
        .count();
    assert_eq!(marker_count, 8, "expected 4 vertex + 4 edge midpoint markers");

    // 1. Drag vertex (0, 0) to (2, 1) -> vertex.move.
    let step = drag_handle(&mut state, &snap, (0.0, 0.0), (2.0, 1.0));
    assert_eq!(step.commands.len(), 1);
    assert_eq!(step.commands[0].id, "vertex.move");
    dispatch_step_commands(&reg, &mut engine, &step);

    // 2. Drag edge midpoint (11, 0.5) [between (2,1) and (20,0)] down by +2mm -> edge.move.
    let snap = engine.snapshot().unwrap();
    let step = drag_handle(&mut state, &snap, (11.0, 0.5), (11.0, 2.5));
    assert_eq!(step.commands.len(), 1);
    assert_eq!(step.commands[0].id, "edge.move");
    dispatch_step_commands(&reg, &mut engine, &step);

    // 3. Context command: add vertex on edge 1 (20,2 -> 20,10, midpoint (20, 6)) at (22, 6).
    let snap = engine.snapshot().unwrap();
    let _ = state.on_input(
        &Input::PointerMove {
            point: Point::mm(20.0, 6.0),
            modifiers: Modifiers::NONE,
        },
        &snap,
    );
    let add_step = state.on_input(
        &Input::Value {
            name: "context_command".to_string(),
            value: Value::Text("vertex.add".to_string()),
        },
        &snap,
    );
    assert_eq!(add_step.commands.len(), 1);
    assert_eq!(add_step.commands[0].id, "vertex.add");
    dispatch_step_commands(&reg, &mut engine, &add_step);

    // Verify 5 vertices now exist on Edge.Cuts.
    assert_eq!(outline_vertex_count(&engine), 5);

    // 4. Context command (via Delete key): delete the newly added vertex at (20, 6).
    let snap = engine.snapshot().unwrap();
    let _ = state.on_input(
        &Input::PointerMove {
            point: Point::mm(20.0, 6.0),
            modifiers: Modifiers::NONE,
        },
        &snap,
    );
    let del_step = state.on_input(
        &Input::Key {
            key: Key::Delete,
            modifiers: Modifiers::NONE,
        },
        &snap,
    );
    assert_eq!(del_step.commands.len(), 1);
    assert_eq!(del_step.commands[0].id, "vertex.delete");
    dispatch_step_commands(&reg, &mut engine, &del_step);

    assert_eq!(outline_vertex_count(&engine), 4);

    // 5. Drag edge midpoint handle with arc option enabled -> edge.to_arc.
    let snap = engine.snapshot().unwrap();
    set_bool_option(&mut state, &snap, "arc", true);
    let step = drag_handle(&mut state, &snap, (20.0, 6.0), (22.0, 6.0));
    assert_eq!(step.commands.len(), 1);
    assert_eq!(step.commands[0].id, "edge.to_arc");
    dispatch_step_commands(&reg, &mut engine, &step);

    let has_arc = engine.board().unwrap().graphics.iter().any(|g| {
        g.layer == LayerId::EDGE_CUTS && matches!(g.geom, GraphicGeom::Simple(Shape::Arc { .. }))
    });
    assert!(has_arc, "expected Edge.Cuts arc after edge.to_arc drag");
}

// req: REQ_RTE_126
#[test]
fn req_rte_126_zone_vertex_dragged_on_canvas() {
    let mut engine = BoardBuilder::new()
        .layers(2)
        .outline(0.0, 0.0, 40.0, 40.0)
        .smd2("R1", 10.0, 10.0)
        .net("GND", &[("R1", "1")])
        .zone("GND", &["F.Cu"], Some((5.0, 5.0, 25.0, 25.0)))
        .build();
    let reg = registry();
    let appearance = AppearanceHandle::default();
    let selection = Arc::new(Mutex::new(Selection::new()));

    let zone_uuid = engine.board().unwrap().zones[0].uuid.clone();
    selection.lock().unwrap().replace([zone_uuid]);

    let snap = engine.snapshot().unwrap();
    let mut state = new_editor_with_vertex_tool(Arc::clone(&selection), appearance, &snap);

    // Preview shows 4 vertex + 4 edge midpoint handles for the zone.
    let marker_count = state
        .preview()
        .primitives
        .iter()
        .filter(|p| matches!(p, OverlayPrimitive::Marker { .. }))
        .count();
    assert_eq!(marker_count, 8);

    // Drag zone vertex (5, 5) to (8, 7).
    let step = drag_handle(&mut state, &snap, (5.0, 5.0), (8.0, 7.0));
    assert_eq!(step.commands.len(), 1);
    assert_eq!(step.commands[0].id, "vertex.move");
    dispatch_step_commands(&reg, &mut engine, &step);

    let ring = &engine.board().unwrap().zones[0].outline[0];
    assert!(ring.contains(&Point::mm(8.0, 7.0)));
    assert!(!ring.contains(&Point::mm(5.0, 5.0)));
}

#[test]
fn handle_edit_equals_vertex_command() {
    let mut engine_tool = BoardBuilder::new()
        .layers(2)
        .outline(0.0, 0.0, 20.0, 10.0)
        .build();
    let mut engine_cmd = BoardBuilder::new()
        .layers(2)
        .outline(0.0, 0.0, 20.0, 10.0)
        .build();
    let reg = registry();
    let appearance = AppearanceHandle::default();
    let selection = Arc::new(Mutex::new(Selection::new()));

    let outline_uuid = engine_tool
        .board()
        .unwrap()
        .graphics
        .iter()
        .find(|g| g.layer == LayerId::EDGE_CUTS)
        .unwrap()
        .uuid
        .clone();
    selection.lock().unwrap().replace([outline_uuid]);

    let snap = engine_tool.snapshot().unwrap();
    let mut state = new_editor_with_vertex_tool(selection, appearance, &snap);

    // Tool: drag vertex (0, 0) to (3, 2).
    let step = drag_handle(&mut state, &snap, (0.0, 0.0), (3.0, 2.0));
    dispatch_step_commands(&reg, &mut engine_tool, &step);

    // Direct command: vertex.move outline 0 3,2.
    let mut p = Params::new();
    p.0.insert("item".into(), Value::Text("outline".into()));
    p.0.insert("index".into(), Value::Int(0));
    p.0.insert("at".into(), Value::Text("3,2".into()));
    let r = reg.dispatch(&mut engine_cmd, "vertex.move", p);
    assert!(!r.is_error, "{}", r.text);

    // Tool: drag bottom edge midpoint (10, 10) to (10, 12) -> edge.move by 0,2.
    let snap = engine_tool.snapshot().unwrap();
    let step = drag_handle(&mut state, &snap, (10.0, 10.0), (10.0, 12.0));
    dispatch_step_commands(&reg, &mut engine_tool, &step);

    // Direct command: edge.move outline 2 0,2.
    let mut p = Params::new();
    p.0.insert("item".into(), Value::Text("outline".into()));
    p.0.insert("edge".into(), Value::Int(2));
    p.0.insert("delta".into(), Value::Text("0,2".into()));
    let r = reg.dispatch(&mut engine_cmd, "edge.move", p);
    assert!(!r.is_error, "{}", r.text);

    assert_eq!(saved_bytes(&mut engine_tool), saved_bytes(&mut engine_cmd));
}

#[test]
fn vertex_tool_rule_area_polygon_and_keyboard_support() {
    use ticad_edit::{Tool, ToolOutcome};

    let mut engine = BoardBuilder::new()
        .layers(2)
        .outline(0.0, 0.0, 40.0, 40.0)
        .rule_area(
            &["F.Cu"],
            Some((5.0, 5.0, 15.0, 15.0)),
            &["tracks=no"],
        )
        .build();
    let reg = registry();
    let selection = Arc::new(Mutex::new(Selection::new()));
    let rule_area_uuid = engine.board().unwrap().zones[0].uuid.clone();
    selection.lock().unwrap().replace([rule_area_uuid]);

    let snap = engine.snapshot().unwrap();
    let mut tool = VertexTool::new(Arc::clone(&selection));
    let _ = tool.activate(&snap);

    // 4 vertices + 4 edge midpoints = 8 handles for the rule area.
    let marker_count = tool
        .preview()
        .primitives
        .iter()
        .filter(|p| matches!(p, OverlayPrimitive::Marker { .. }))
        .count();
    assert_eq!(marker_count, 8);

    // Hovering an edge midpoint exposes vertex.add in context_commands().
    let _ = tool.on_input(
        &Input::PointerMove {
            point: Point::mm(10.0, 5.0),
            modifiers: Modifiers::NONE,
        },
        &snap,
    );
    let ctx = tool.context_commands();
    assert_eq!(ctx.len(), 1);
    assert_eq!(ctx[0].id, "vertex.add");

    // Hovering a vertex exposes vertex.delete in context_commands().
    let _ = tool.on_input(
        &Input::PointerMove {
            point: Point::mm(5.0, 5.0),
            modifiers: Modifiers::NONE,
        },
        &snap,
    );
    let ctx = tool.context_commands();
    assert_eq!(ctx.len(), 1);
    assert_eq!(ctx[0].id, "vertex.delete");

    // Keyboard-only edit via Input::Point(pt) (UIG-002/UIG-003).
    let step = tool.on_input(&Input::Point(Point::mm(6.0, 6.0)), &snap);
    assert_eq!(step.commands.len(), 1);
    assert_eq!(step.commands[0].id, "vertex.move");
    dispatch_step_commands(&reg, &mut engine, &step);

    // Escape cancels an active drag while staying in the tool; second Escape cancels the tool.
    let snap = engine.snapshot().unwrap();
    let _ = tool.on_input(
        &Input::PointerDown {
            point: Point::mm(6.0, 6.0),
            button: MouseButton::Left,
            modifiers: Modifiers::NONE,
        },
        &snap,
    );
    assert!(tool.operation_in_progress());
    let esc1 = tool.on_input(
        &Input::Key {
            key: Key::Escape,
            modifiers: Modifiers::NONE,
        },
        &snap,
    );
    assert_eq!(esc1.outcome, ToolOutcome::Continue);
    assert!(!tool.operation_in_progress());

    let esc2 = tool.on_input(
        &Input::Key {
            key: Key::Escape,
            modifiers: Modifiers::NONE,
        },
        &snap,
    );
    assert_eq!(esc2.outcome, ToolOutcome::Cancel);
}
