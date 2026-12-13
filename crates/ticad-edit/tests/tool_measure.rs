use std::sync::{Arc, Mutex};
use ticad_core::Snapshot;
use ticad_edit::appearance::AppearanceHandle;
use ticad_edit::prefs::PrefsHandle;
use ticad_edit::tools::measure::{MeasureMode, MeasureTool, MEASURE_TOOL_ID};
use ticad_edit::{
    DisplayUnits, EditorState, Input, Key, Modifiers, MouseButton, OverlayPrimitive, SelectTool,
    Selection, SnapKind, Tool, ToolOutcome, UnitsHandle,
};
use ticad_engine::command::Value;
use ticad_model::numeric::LengthUnit;
use ticad_model::units::Point;
use ticad_testkit::boards::BoardBuilder;
use ticad_testkit::saved_bytes;

fn new_editor_with_measure(
    appearance: AppearanceHandle,
    units: UnitsHandle,
) -> EditorState {
    let selection = Arc::new(Mutex::new(Selection::new()));
    let mut state = EditorState::with_default_tool(Box::new(SelectTool::new(
        selection,
        appearance.clone(),
        PrefsHandle::default(),
    )));
    state.push_tool(
        Box::new(MeasureTool::new(appearance).with_units(units)),
        &Snapshot::new(0, Arc::new(ticad_model::Board::new())),
    );
    state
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

// req: REQ_UI_139
#[test]
fn req_ui_139_two_point_distance_dx_dy_angle() {
    let mut engine = BoardBuilder::new().layers(2).build();
    let before = saved_bytes(&mut engine);
    let snap = engine.snapshot().unwrap();

    let appearance = AppearanceHandle::default();
    let units = UnitsHandle::default();
    units.set(DisplayUnits::new(LengthUnit::Mm, 4));
    let mut state = new_editor_with_measure(appearance, units.clone());
    assert_eq!(state.active_tool_id(), Some(MEASURE_TOOL_ID));

    // Pick first point at (1.0, 2.0) mm and second at (4.0, 6.0) mm -> 3-4-5 triangle:
    // dx = 3.0000 mm, dy = 4.0000 mm, distance = 5.0000 mm, angle = atan2(-4, 3) = -53.1°
    let s1 = state.on_input(&Input::Point(Point::mm(1.0, 2.0)), &snap);
    assert!(s1.commands.is_empty());
    assert_eq!(s1.outcome, ToolOutcome::Continue);
    assert!(state.operation_in_progress());

    // Live rubber-band preview while moving cursor before picking second point.
    state.on_input(
        &Input::PointerMove {
            point: Point::mm(4.0, 6.0),
            modifiers: Modifiers::NONE,
        },
        &snap,
    );
    let live_ov = state.preview();
    assert!(
        live_ov
            .primitives
            .iter()
            .any(|p| matches!(p, OverlayPrimitive::Line { .. })),
        "live measurement line expected"
    );

    let s2 = state.on_input(&Input::Point(Point::mm(4.0, 6.0)), &snap);
    assert!(s2.commands.is_empty(), "measure must not emit board commands");
    assert_eq!(s2.outcome, ToolOutcome::Continue);

    // Measurement stays on canvas and in status bar after picking both points (UIG-124 & UIG-126).
    let ov = state.preview();
    let texts: Vec<&str> = ov
        .primitives
        .iter()
        .filter_map(|p| match p {
            OverlayPrimitive::Text { text, .. } => Some(text.as_str()),
            _ => None,
        })
        .collect();
    assert!(
        texts.iter().any(|t| t.contains("5.0000 mm")
            && t.contains("3.0000 mm")
            && t.contains("4.0000 mm")
            && t.contains("-53.1°")),
        "canvas readout must show distance, dx, dy, angle per UIG-124/126, got {texts:?}"
    );

    let hint = state.status_hint().expect("status bar readout expected");
    assert!(
        hint.contains("5.0000 mm")
            && hint.contains("3.0000 mm")
            && hint.contains("4.0000 mm")
            && hint.contains("-53.1°"),
        "status bar readout must show distance, dx, dy, angle per UIG-124/126, got {hint}"
    );

    // Check mil unit formatting (UIG-126: 2 decimals, UIG-124: space before unit).
    units.set(DisplayUnits::new(LengthUnit::Mil, 2));
    let hint_mil = state.status_hint().expect("mil status readout expected");
    assert!(
        hint_mil.contains("196.85 mil"),
        "5 mm = 196.85 mil expected per UIG-124/126, got {hint_mil}"
    );

    // First Escape clears the measurement while staying in the Measure tool.
    let esc1 = state.on_input(
        &Input::Key {
            key: Key::Escape,
            modifiers: Modifiers::NONE,
        },
        &snap,
    );
    assert_eq!(esc1.outcome, ToolOutcome::Continue);
    assert_eq!(state.active_tool_id(), Some(MEASURE_TOOL_ID));
    assert!(!state.operation_in_progress());
    assert!(state.preview().is_empty());

    // Second Escape exits the Measure tool back to Select.
    let esc2 = state.on_input(
        &Input::Key {
            key: Key::Escape,
            modifiers: Modifiers::NONE,
        },
        &snap,
    );
    assert_eq!(esc2.outcome, ToolOutcome::Cancel);
    assert_ne!(state.active_tool_id(), Some(MEASURE_TOOL_ID));

    // Board must be completely unchanged.
    assert_eq!(before, saved_bytes(&mut engine));
}

// req: REQ_UI_140
#[test]
fn req_ui_140_measure_snaps_to_hotspots() {
    // Place two tracks whose endpoints are at exact integer coordinates, and click slightly off
    // them (within hotspot snap radius 0.5 mm) to verify MeasureTool snaps to object hotspots.
    let engine = BoardBuilder::new()
        .layers(2)
        .track("N1", "F.Cu", 10.0, 10.0, 20.0, 10.0, 0.25)
        .track("N2", "F.Cu", 10.0, 14.0, 20.0, 14.0, 0.25)
        .build();
    let snap = engine.snapshot().unwrap();

    let appearance = AppearanceHandle::default();
    let units = UnitsHandle::default();
    let mut tool = MeasureTool::new(appearance).with_units(units);

    // Click near track 1 start (10.0, 10.0) at (10.12, 10.08) -> snaps to (10.0, 10.0).
    let _ = tool.on_input(
        &Input::PointerMove {
            point: Point::mm(10.12, 10.08),
            modifiers: Modifiers::NONE,
        },
        &snap,
    );
    assert_eq!(
        tool.last_snap().map(|s| (s.kind, s.point)),
        Some((SnapKind::ObjectHotspot, Point::mm(10.0, 10.0)))
    );
    let _ = tool.on_input(
        &Input::PointerDown {
            point: Point::mm(10.12, 10.08),
            button: MouseButton::Left,
            modifiers: Modifiers::NONE,
        },
        &snap,
    );

    // Click near track 2 end (20.0, 14.0) at (19.90, 13.91) -> snaps to (20.0, 14.0).
    let _ = tool.on_input(
        &Input::PointerDown {
            point: Point::mm(19.90, 13.91),
            button: MouseButton::Left,
            modifiers: Modifiers::NONE,
        },
        &snap,
    );

    let m = tool
        .point_measurement()
        .expect("measurement between snapped hotspots expected");
    assert_eq!(m.a, Point::mm(10.0, 10.0));
    assert_eq!(m.b, Point::mm(20.0, 14.0));
    assert_eq!(m.dx_nm, 10_000_000);
    assert_eq!(m.dy_nm, 4_000_000);
}

// req: REQ_RUL_184
#[test]
fn req_rul_184_point_object_and_track_gap_measurement() {
    // Board with two parallel tracks (width 0.5 mm, centres 2.0 mm apart -> 1.5 mm gap)
    // and two pads (smd2 at (0, 0) and smd2 at (5, 0)).
    let mut engine = BoardBuilder::new()
        .layers(2)
        .track("N1", "F.Cu", 0.0, 10.0, 10.0, 10.0, 0.5)
        .track("N2", "F.Cu", 0.0, 12.0, 10.0, 12.0, 0.5)
        .smd2("R1", 0.0, 0.0)
        .smd2("R2", 5.0, 0.0)
        .build();
    let before = saved_bytes(&mut engine);
    let snap = engine.snapshot().unwrap();

    let appearance = AppearanceHandle::default();
    let units = UnitsHandle::default();
    let mut state = new_editor_with_measure(appearance, units);

    // 1. Point-to-point mode: verify exact integer coordinates.
    let _ = state.on_input(&Input::Point(Point::mm(0.0, 0.0)), &snap);
    let _ = state.on_input(&Input::Point(Point::mm(3.0, 0.0)), &snap);
    assert!(
        state
            .status_hint()
            .as_deref()
            .unwrap_or("")
            .contains("3.0000 mm")
    );

    // 2. Switch to object mode and measure track-to-track gap.
    let _ = state.on_input(
        &Input::Value {
            name: "mode".into(),
            value: Value::Text(MeasureMode::Object.as_str().into()),
        },
        &snap,
    );
    let _ = click(&mut state, &snap, 5.0, 10.0);
    let s_obj = click(&mut state, &snap, 5.0, 12.0);
    assert_eq!(s_obj.commands.len(), 1);
    let cmd = &s_obj.commands[0];
    assert_eq!(cmd.id, "inspect.distance");
    assert_eq!(
        cmd.params.str("a"),
        Some(snap.board.tracks[0].uuid.as_str())
    );
    assert_eq!(
        cmd.params.str("b"),
        Some(snap.board.tracks[1].uuid.as_str())
    );

    let hint = state.status_hint().expect("track gap status expected");
    assert!(
        hint.contains("Track gap:") && hint.contains("1.5000 mm"),
        "expected track-to-track gap of 1.5000 mm, got {hint}"
    );
    let ov = state.preview();
    assert!(
        ov.primitives
            .iter()
            .any(|p| matches!(p, OverlayPrimitive::Text { text, .. } if text.contains("1.5000 mm"))),
        "canvas overlay must report track-to-track gap"
    );

    // Escape clears the object measurement.
    let _ = state.on_input(
        &Input::Key {
            key: Key::Escape,
            modifiers: Modifiers::NONE,
        },
        &snap,
    );
    assert!(state.preview().is_empty());

    // 3. Measure two non-track objects (pads of R1 and R2).
    // R1 is at (0, 0) and R2 is at (5, 0); pick their nearest pads.
    let _ = click(&mut state, &snap, 0.5, 0.0);
    let _ = click(&mut state, &snap, 4.5, 0.0);
    let obj_hint = state.status_hint().expect("object gap status expected");
    assert!(
        obj_hint.contains("Min gap:") && obj_hint.contains("2.0000 mm"),
        "expected object-to-object minimum gap of 2.0000 mm, got {obj_hint}"
    );

    // Board remains unmodified.
    assert_eq!(before, saved_bytes(&mut engine));
}
