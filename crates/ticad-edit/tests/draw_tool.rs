use std::sync::{Arc, Mutex};
use ticad_core::Snapshot;
use ticad_edit::appearance::AppearanceHandle;
use ticad_edit::commands::registry;
use ticad_edit::prefs::PrefsHandle;
use ticad_edit::tools::draw::{DrawShape, DrawTarget, DrawTool, DRAW_TOOL_ID};
use ticad_edit::{
    CoordDisplay, EditorState, Input, Key, Modifiers, MouseButton, OverlayPrimitive, SelectTool,
    Selection, ToolOutcome,
};
use ticad_engine::command::{Dispatch, Value};
use ticad_engine::Engine;
use ticad_model::units::Point;
use ticad_model::{GraphicGeom, LayerId, Shape};
use ticad_testkit::boards::BoardBuilder;
use ticad_testkit::saved_bytes;

fn new_editor_with_draw_tool(appearance: AppearanceHandle) -> EditorState {
    let selection = Arc::new(Mutex::new(Selection::new()));
    let mut state = EditorState::with_default_tool(Box::new(SelectTool::new(
        selection,
        appearance.clone(),
        PrefsHandle::default(),
    )));
    state.push_tool(
        Box::new(DrawTool::new(appearance)),
        &Snapshot::new(0, Arc::new(ticad_model::Board::new())),
    );
    state
}

fn dispatch_step_commands(
    reg: &ticad_edit::Registry,
    engine: &mut Engine,
    step: &ticad_edit::ToolStep,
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

fn click(state: &mut EditorState, snap: &Snapshot, x_mm: f64, y_mm: f64) -> ticad_edit::ToolStep {
    let pt = Point::mm(x_mm, y_mm);
    let _ = state.on_input(
        &Input::PointerMove {
            point: pt,
            modifiers: Modifiers::NONE,
        },
        snap,
    );
    state.on_input(
        &Input::PointerDown {
            point: pt,
            button: MouseButton::Left,
            modifiers: Modifiers::NONE,
        },
        snap,
    )
}

fn set_option(state: &mut EditorState, snap: &Snapshot, name: &str, val: &str) {
    state.on_input(
        &Input::Value {
            name: name.to_string(),
            value: Value::Text(val.to_string()),
        },
        snap,
    );
}

// req: REQ_BRD_001
#[test]
fn req_brd_001_outline_drawn_on_canvas_with_each_primitive() {
    let mut engine = BoardBuilder::new().layers(2).build();
    let reg = registry();
    let appearance = AppearanceHandle::default();
    appearance.set_active_layer(LayerId::EDGE_CUTS);
    let mut state = new_editor_with_draw_tool(appearance);
    assert_eq!(state.active_tool_id(), Some(DRAW_TOOL_ID));

    let snap = engine.snapshot().unwrap();

    // 1. Line on Edge.Cuts
    set_option(&mut state, &snap, "shape", "line");
    let s1 = click(&mut state, &snap, 0.0, 0.0);
    assert!(s1.commands.is_empty());
    assert!(state.operation_in_progress());
    state.on_input(
        &Input::PointerMove {
            point: Point::mm(10.0, 0.0),
            modifiers: Modifiers::NONE,
        },
        &snap,
    );
    assert!(
        state
            .preview()
            .primitives
            .iter()
            .any(|p| matches!(p, OverlayPrimitive::Line { .. })),
        "line preview expected"
    );
    let s2 = click(&mut state, &snap, 10.0, 0.0);
    assert_eq!(s2.commands.len(), 1);
    assert_eq!(s2.commands[0].id, "draw.line");
    dispatch_step_commands(&reg, &mut engine, &s2);

    // 2. Arc on Edge.Cuts
    let snap = engine.snapshot().unwrap();
    set_option(&mut state, &snap, "shape", "arc");
    assert!(click(&mut state, &snap, 10.0, 0.0).commands.is_empty());
    assert!(click(&mut state, &snap, 15.0, 5.0).commands.is_empty());
    state.on_input(
        &Input::PointerMove {
            point: Point::mm(20.0, 0.0),
            modifiers: Modifiers::NONE,
        },
        &snap,
    );
    assert!(
        state
            .preview()
            .primitives
            .iter()
            .any(|p| matches!(p, OverlayPrimitive::Arc { .. })),
        "arc preview expected"
    );
    let s_arc = click(&mut state, &snap, 20.0, 0.0);
    assert_eq!(s_arc.commands[0].id, "draw.arc");
    dispatch_step_commands(&reg, &mut engine, &s_arc);

    // 3. Circle on Edge.Cuts
    let snap = engine.snapshot().unwrap();
    set_option(&mut state, &snap, "shape", "circle");
    assert!(click(&mut state, &snap, 30.0, 10.0).commands.is_empty());
    state.on_input(
        &Input::PointerMove {
            point: Point::mm(33.0, 10.0),
            modifiers: Modifiers::NONE,
        },
        &snap,
    );
    assert!(
        state
            .preview()
            .primitives
            .iter()
            .any(|p| matches!(p, OverlayPrimitive::Circle { .. })),
        "circle preview expected"
    );
    let s_circle = click(&mut state, &snap, 33.0, 10.0);
    assert_eq!(s_circle.commands[0].id, "draw.circle");
    dispatch_step_commands(&reg, &mut engine, &s_circle);

    // 4. Rectangle on Edge.Cuts
    let snap = engine.snapshot().unwrap();
    set_option(&mut state, &snap, "shape", "rect");
    assert!(click(&mut state, &snap, 0.0, 10.0).commands.is_empty());
    state.on_input(
        &Input::PointerMove {
            point: Point::mm(10.0, 20.0),
            modifiers: Modifiers::NONE,
        },
        &snap,
    );
    assert!(
        state
            .preview()
            .primitives
            .iter()
            .any(|p| matches!(p, OverlayPrimitive::Rect { .. })),
        "rect preview expected"
    );
    let s_rect = click(&mut state, &snap, 10.0, 20.0);
    assert_eq!(s_rect.commands[0].id, "draw.rect");
    dispatch_step_commands(&reg, &mut engine, &s_rect);

    // 5. Polygon on Edge.Cuts
    let snap = engine.snapshot().unwrap();
    set_option(&mut state, &snap, "shape", "polygon");
    assert!(click(&mut state, &snap, 40.0, 0.0).commands.is_empty());
    assert!(click(&mut state, &snap, 50.0, 0.0).commands.is_empty());
    assert!(click(&mut state, &snap, 50.0, 10.0).commands.is_empty());
    state.on_input(
        &Input::PointerMove {
            point: Point::mm(40.0, 10.0),
            modifiers: Modifiers::NONE,
        },
        &snap,
    );
    assert!(
        state
            .preview()
            .primitives
            .iter()
            .any(|p| matches!(p, OverlayPrimitive::Polyline { .. })),
        "polygon preview expected"
    );
    let s_poly = state.on_input(
        &Input::Key {
            key: Key::Enter,
            modifiers: Modifiers::NONE,
        },
        &snap,
    );
    assert_eq!(s_poly.commands[0].id, "draw.polygon");
    dispatch_step_commands(&reg, &mut engine, &s_poly);

    // 6. Bezier on Edge.Cuts
    let snap = engine.snapshot().unwrap();
    set_option(&mut state, &snap, "shape", "bezier");
    assert!(click(&mut state, &snap, 0.0, 30.0).commands.is_empty());
    assert!(click(&mut state, &snap, 5.0, 40.0).commands.is_empty());
    assert!(click(&mut state, &snap, 15.0, 40.0).commands.is_empty());
    state.on_input(
        &Input::PointerMove {
            point: Point::mm(20.0, 30.0),
            modifiers: Modifiers::NONE,
        },
        &snap,
    );
    assert!(
        state
            .preview()
            .primitives
            .iter()
            .any(|p| matches!(p, OverlayPrimitive::Polyline { .. })),
        "bezier preview expected"
    );
    let s_bez = click(&mut state, &snap, 20.0, 30.0);
    assert_eq!(s_bez.commands[0].id, "draw.bezier");
    dispatch_step_commands(&reg, &mut engine, &s_bez);

    let board = engine.board().unwrap();
    let edge_graphics: Vec<_> = board
        .graphics
        .iter()
        .filter(|g| g.layer == LayerId::EDGE_CUTS)
        .collect();
    assert!(
        edge_graphics
            .iter()
            .filter(|g| matches!(g.geom, GraphicGeom::Simple(Shape::Segment { .. })))
            .count()
            >= 2,
        "expected line segment plus bezier segments on Edge.Cuts"
    );
    assert!(edge_graphics
        .iter()
        .any(|g| matches!(g.geom, GraphicGeom::Simple(Shape::Arc { .. }))));
    assert!(edge_graphics
        .iter()
        .any(|g| matches!(g.geom, GraphicGeom::Simple(Shape::Circle { .. }))));
    assert!(edge_graphics
        .iter()
        .any(|g| matches!(g.geom, GraphicGeom::Simple(Shape::Rect { .. }))));
    assert!(edge_graphics
        .iter()
        .any(|g| matches!(g.geom, GraphicGeom::Poly(_))));
}

// req: REQ_RTE_122
#[test]
fn req_rte_122_zone_polygon_drawn_on_canvas_and_filled() {
    let mut engine = BoardBuilder::new()
        .layers(2)
        .outline(0.0, 0.0, 40.0, 40.0)
        .smd2("R1", 20.0, 20.0)
        .net("GND", &[("R1", "1")])
        .net("SIG", &[("R1", "2")])
        .track("SIG", "F.Cu", 21.0, 20.0, 30.0, 20.0, 0.25)
        .build();
    let reg = registry();
    let appearance = AppearanceHandle::default();
    appearance.set_active_layer(LayerId::F_CU);
    let mut state = new_editor_with_draw_tool(appearance);
    let snap = engine.snapshot().unwrap();

    set_option(&mut state, &snap, "target", "zone");
    set_option(&mut state, &snap, "shape", "polygon");
    set_option(&mut state, &snap, "net", "GND");
    set_option(&mut state, &snap, "settings", "clearance=0.3");

    assert!(click(&mut state, &snap, 5.0, 5.0).commands.is_empty());
    assert!(click(&mut state, &snap, 35.0, 5.0).commands.is_empty());
    assert!(click(&mut state, &snap, 35.0, 35.0).commands.is_empty());
    assert!(click(&mut state, &snap, 5.0, 35.0).commands.is_empty());

    assert!(
        state
            .preview()
            .primitives
            .iter()
            .any(|p| matches!(p, OverlayPrimitive::Polyline { closed: true, .. })),
        "zone polygon preview should show closed polyline"
    );

    let step = state.on_input(
        &Input::Key {
            key: Key::Enter,
            modifiers: Modifiers::NONE,
        },
        &snap,
    );
    assert_eq!(step.commands.len(), 1);
    assert_eq!(step.commands[0].id, "zone.add");
    dispatch_step_commands(&reg, &mut engine, &step);

    let board = engine.board().unwrap();
    assert_eq!(board.zones.len(), 1, "one zone should be created");
    let zone = &board.zones[0];
    assert_eq!(board.nets.get(zone.net.0 as usize).map(|n| n.as_str()), Some("GND"));
    assert!(!zone.fills.is_empty(), "zone should be filled around SIG copper");
}

#[test]
fn canvas_drawing_equals_same_command_by_tl() {
    let reg = registry();
    ticad_core::set_uuid_sequence(Some((0x51C4D, 0)));
    let mut e_canvas = BoardBuilder::new()
        .layers(2)
        .outline(0.0, 0.0, 50.0, 50.0)
        .smd2("R1", 20.0, 20.0)
        .net("GND", &[("R1", "1")])
        .build();
    ticad_core::set_uuid_sequence(Some((0x51C4D, 0)));
    let mut e_tl = BoardBuilder::new()
        .layers(2)
        .outline(0.0, 0.0, 50.0, 50.0)
        .smd2("R1", 20.0, 20.0)
        .net("GND", &[("R1", "1")])
        .build();

    let appearance = AppearanceHandle::default();
    appearance.set_active_layer(LayerId::DWGS_USER);
    let mut state = new_editor_with_draw_tool(appearance);

    ticad_core::set_uuid_sequence(Some((0x51C4D, 100)));
    // 1. Graphic line via typed coordinates (UIG-083)
    let snap = e_canvas.snapshot().unwrap();
    set_option(&mut state, &snap, "target", "graphic");
    set_option(&mut state, &snap, "shape", "line");
    let (_, s1) = state
        .submit_typed_coord("2,2", &CoordDisplay::default(), &snap)
        .unwrap();
    assert!(s1.commands.is_empty());
    let (_, s2) = state
        .submit_typed_coord("+10,+0", &CoordDisplay::default(), &snap)
        .unwrap();
    dispatch_step_commands(&reg, &mut e_canvas, &s2);

    // 2. Zone rectangle on F.Cu
    let snap = e_canvas.snapshot().unwrap();
    state.on_input(&Input::Layer(LayerId::F_CU), &snap);
    set_option(&mut state, &snap, "target", "zone");
    set_option(&mut state, &snap, "shape", "rect");
    set_option(&mut state, &snap, "net", "GND");
    assert!(click(&mut state, &snap, 5.0, 5.0).commands.is_empty());
    let s_zone = click(&mut state, &snap, 25.0, 25.0);
    assert_eq!(s_zone.commands[0].id, "zone.add");
    dispatch_step_commands(&reg, &mut e_canvas, &s_zone);

    // 3. Rule area polygon on F.Cu
    let snap = e_canvas.snapshot().unwrap();
    set_option(&mut state, &snap, "target", "rule_area");
    set_option(&mut state, &snap, "shape", "polygon");
    set_option(&mut state, &snap, "settings", "tracks=no");
    assert!(click(&mut state, &snap, 30.0, 30.0).commands.is_empty());
    assert!(click(&mut state, &snap, 40.0, 30.0).commands.is_empty());
    assert!(click(&mut state, &snap, 40.0, 40.0).commands.is_empty());
    let s_ka = state.on_input(
        &Input::Key {
            key: Key::Enter,
            modifiers: Modifiers::NONE,
        },
        &snap,
    );
    assert_eq!(s_ka.commands[0].id, "zone.keepout");
    dispatch_step_commands(&reg, &mut e_canvas, &s_ka);

    // Equivalent tl commands on e_tl
    ticad_core::set_uuid_sequence(Some((0x51C4D, 100)));
    for line in [
        "draw.line Dwgs.User 2,2 12,2",
        "zone.add GND F.Cu 5,5 25,25",
        "zone.keepout F.Cu tracks=no poly 30,30 40,30 40,40",
    ] {
        let (id, params) = ticad_edit::tl::parse_line(&reg, line)
            .unwrap()
            .expect("tl line should parse");
        let r = reg.dispatch(&mut e_tl, &id, params);
        assert!(!r.is_error, "tl '{line}' failed: {}", r.text);
    }

    let left = String::from_utf8(saved_bytes(&mut e_canvas)).unwrap();
    let right = String::from_utf8(saved_bytes(&mut e_tl)).unwrap();
    for (i, (l, r)) in left.lines().zip(right.lines()).enumerate() {
        assert_eq!(l, r, "line {i} differs");
    }
    assert_eq!(left, right, "canvas drawing must equal identical tl commands");
    ticad_core::set_uuid_sequence(None);
}

#[test]
fn draw_tool_escape_and_step_back_follow_uig() {
    let appearance = AppearanceHandle::default();
    let mut state = new_editor_with_draw_tool(appearance);
    let snap = Snapshot::new(0, Arc::new(ticad_model::Board::new()));

    set_option(&mut state, &snap, "shape", "polygon");
    assert!(state.status_hint().is_some(), "UIG-058 status hint required");

    click(&mut state, &snap, 0.0, 0.0);
    click(&mut state, &snap, 10.0, 0.0);
    assert!(state.can_step_back());
    assert!(state.operation_in_progress());

    // Backspace removes the last point
    state.on_input(
        &Input::Key {
            key: Key::Backspace,
            modifiers: Modifiers::NONE,
        },
        &snap,
    );
    assert_eq!(state.last_point(), Some(Point::mm(0.0, 0.0)));

    // First Escape cancels in-progress drawing while staying in DrawTool (UIG-056)
    let esc1 = state.on_input(
        &Input::Key {
            key: Key::Escape,
            modifiers: Modifiers::NONE,
        },
        &snap,
    );
    assert_eq!(esc1.outcome, ToolOutcome::Continue);
    assert_eq!(state.active_tool_id(), Some(DRAW_TOOL_ID));
    assert!(!state.operation_in_progress());

    // Second Escape when idle returns to SelectTool (UIG-056)
    let esc2 = state.on_input(
        &Input::Key {
            key: Key::Escape,
            modifiers: Modifiers::NONE,
        },
        &snap,
    );
    assert_eq!(esc2.outcome, ToolOutcome::Cancel);
    assert_eq!(state.active_tool_id(), Some("select"));

    // Verify DrawShape / DrawTarget enums and options schema
    assert_eq!(DrawShape::Bezier.as_str(), "bezier");
    assert_eq!(DrawTarget::RuleArea.as_str(), "rule_area");
    let tool = DrawTool::new(AppearanceHandle::default());
    let opts = ticad_edit::Tool::options(&tool);
    assert!(opts.options.iter().any(|p| p.name == "shape"));
    assert!(opts.options.iter().any(|p| p.name == "target"));
}
