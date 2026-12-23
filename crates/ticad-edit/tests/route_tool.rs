use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};
use ticad_core::jobs::Jobs;
use ticad_core::Snapshot;
use ticad_edit::appearance::AppearanceHandle;
use ticad_edit::commands::registry;
use ticad_edit::overlays::route::build_route_overlay;
use ticad_edit::tl;
use ticad_edit::tools::route::{RouteTool, ROUTE_TOOL_ID};
use ticad_edit::{
    EditorState, Input, Key, Modifiers, MouseButton, OverlayPrimitive, Registry, SelectTool,
    Tool, ToolCommand, ToolOutcome, ToolStep,
};
use ticad_engine::{ConflictMode, Engine};
use ticad_model::units::{to_mm, Point};
use ticad_render::overlay::{
    draw_overlays, OverlayColor as RenderOverlayColor, OverlayList, OverlayPalette,
    OverlayPrimitive as RenderOverlayPrimitive, OverlayTheme, OverlayToken,
};
use ticad_render::{Image, View};
use ticad_testkit::boards::BoardBuilder;

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "ticad_route_tool_test_{}_{}_{:?}",
            tag,
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn test_view(center_mm: (f64, f64), size_mm: (f64, f64), px: (u32, u32)) -> View {
    View {
        center_mm,
        size_mm,
        px,
        layers: Vec::new(),
        background: [0.1, 0.1, 0.12],
        nets: Default::default(),
        classes: Default::default(),
        antialiasing: Default::default(),
    }
}

fn blank_image(w: u32, h: u32, rgb: [u8; 3]) -> Image {
    let mut rgba = Vec::with_capacity((w * h * 4) as usize);
    for _ in 0..(w * h) {
        rgba.extend_from_slice(&[rgb[0], rgb[1], rgb[2], 255]);
    }
    Image {
        width: w,
        height: h,
        rgba,
    }
}

fn pad_pos(snap: &Snapshot, spec: &str) -> Point {
    let (fi, pi) = snap
        .board
        .find_pad(spec)
        .unwrap_or_else(|| panic!("missing pad {spec}"));
    snap.board.footprints[fi].pads[pi].pos
}

fn click(state: &mut EditorState, at: Point, snap: &Snapshot) -> ToolStep {
    state.on_input(
        &Input::PointerDown {
            point: at,
            button: MouseButton::Left,
            modifiers: Modifiers::NONE,
        },
        snap,
    )
}

fn move_to(state: &mut EditorState, at: Point, snap: &Snapshot) -> ToolStep {
    state.on_input(
        &Input::PointerMove {
            point: at,
            modifiers: Modifiers::NONE,
        },
        snap,
    )
}

fn press_key(state: &mut EditorState, key: Key, snap: &Snapshot) -> ToolStep {
    state.on_input(
        &Input::Key {
            key,
            modifiers: Modifiers::NONE,
        },
        snap,
    )
}

fn active_route_tool(state: &EditorState) -> &RouteTool {
    state
        .tools
        .active()
        .and_then(|t| t.as_any())
        .and_then(|a| a.downcast_ref::<RouteTool>())
        .expect("active tool must be RouteTool")
}

fn wait_for_route_preview(state: &mut EditorState) {
    if let Some(rt) = state
        .tools
        .active_mut()
        .and_then(|t| t.as_any_mut())
        .and_then(|a| a.downcast_mut::<RouteTool>())
    {
        rt.wait_for_preview();
    }
    let deadline = Instant::now() + Duration::from_secs(10);
    while state.tools.has_pending_work() && Instant::now() < deadline {
        let _ = state.poll();
        std::thread::sleep(Duration::from_millis(2));
    }
    assert!(
        !state.tools.has_pending_work(),
        "preview/step background job did not finish in time"
    );
}

fn run_commands(
    reg: &Registry,
    engine: &mut Engine,
    state: &mut EditorState,
    cmds: &[ToolCommand],
) {
    for cmd in cmds {
        let reply = reg.invoke(engine, &cmd.id, cmd.params.clone());
        state.set_route_settings(engine.route_settings.clone());
        state.on_command_result(&cmd.id, !reply.is_error, engine.snapshot().ok().as_deref());
        assert!(
            !reply.is_error,
            "command {} failed: {}",
            cmd.id, reply.text
        );
    }
    wait_for_route_preview(state);
}

fn setup_editor(engine: &Engine) -> (EditorState, Arc<Snapshot>) {
    let snap: Arc<Snapshot> = engine.snapshot().unwrap();
    let mut state = EditorState::with_default_tool(Box::new(SelectTool::default()));
    state.attach_jobs(Arc::new(Jobs::new(2)));
    state.set_route_settings(engine.route_settings.clone());
    let route_tool = RouteTool::new(AppearanceHandle::default());
    assert_eq!(route_tool.id(), ROUTE_TOOL_ID);
    state.activate_tool(Box::new(route_tool), &snap);
    (state, snap)
}

// req: REQ_RTE_001
#[test]
fn req_rte_001_canvas_route_from_pad_shows_rule_checked_live_preview() {
    let mut engine = BoardBuilder::new()
        .layers(2)
        .outline(0.0, 0.0, 60.0, 40.0)
        .smd2("U1", 10.0, 20.0)
        .smd2("U2", 30.0, 20.0)
        .smd2("U3", 20.0, 20.0)
        .net("SIG", &[("U1", "1"), ("U2", "1")])
        .net("GND", &[("U3", "1"), ("U3", "2")])
        // Vertical GND obstacle track blocking direct path at x = 20 mm
        .track("GND", "F.Cu", 20.0, 14.0, 20.0, 26.0, 0.5)
        .build();
    let reg = registry();
    let (mut state, snap) = setup_editor(&engine);
    assert_eq!(state.tools.active_id(), Some(ROUTE_TOOL_ID));
    assert!(state.tools.status_hint().is_some());

    // Click on pad U1.1 to begin the route session.
    let start_pt = pad_pos(&snap, "U1.1");
    let step = click(&mut state, start_pt, &snap);
    assert_eq!(step.commands.len(), 1);
    assert_eq!(step.commands[0].id, "route.begin");
    run_commands(&reg, &mut engine, &mut state, &step.commands);
    assert!(state.tools.operation_in_progress());

    // Move cursor to a clear point (9, 14): background preview job runs and returns legal segments.
    let clear_pt = Point::mm(to_mm(start_pt.x), 14.0);
    move_to(&mut state, clear_pt, &snap);
    wait_for_route_preview(&mut state);

    let preview = state.preview();
    assert!(
        preview.primitives.iter().any(|p| matches!(
            p,
            OverlayPrimitive::Line { .. } | OverlayPrimitive::Polyline { .. }
        )),
        "expected live preview segment geometry for clear cursor move"
    );
    assert!(
        !preview
            .primitives
            .iter()
            .any(|p| matches!(p, OverlayPrimitive::Text { .. })),
        "clear preview should not show rejection reason: {:?}",
        preview.primitives
    );

    // Click to fix the clear corner at (9, 14), then move past the GND obstacle at x = 20 mm.
    let corner_step = click(&mut state, clear_pt, &snap);
    assert!(!corner_step.commands.is_empty());
    run_commands(&reg, &mut engine, &mut state, &corner_step.commands);

    let blocked_pt = Point::mm(24.0, 15.0);
    move_to(&mut state, blocked_pt, &snap);
    wait_for_route_preview(&mut state);

    let blocked_preview = state.preview();
    let reason_text = blocked_preview.primitives.iter().find_map(|p| match p {
        OverlayPrimitive::Text { text, .. } if !text.is_empty() => Some(text.as_str()),
        _ => None,
    });
    assert!(
        reason_text.is_some_and(|t| t.contains("GND")),
        "blocked preview must name the GND obstacle (UIG-059): {:?}",
        blocked_preview.primitives
    );
    let furthest_marker = blocked_preview.primitives.iter().find_map(|p| match p {
        OverlayPrimitive::Marker {
            at, label: None, ..
        } => Some(*at),
        _ => None,
    });
    assert!(
        furthest_marker.is_some_and(|pt| to_mm(pt.x) < 20.0),
        "blocked preview must mark the furthest legal point before x = 20 mm: {:?}",
        blocked_preview.primitives
    );
    let has_blocker_rect = blocked_preview
        .primitives
        .iter()
        .any(|p| matches!(p, OverlayPrimitive::Rect { .. }));
    assert!(
        has_blocker_rect,
        "blocked preview must draw the blocker outline Rect: {:?}",
        blocked_preview.primitives
    );
    assert!(
        !active_route_tool(&state).preview_tracks().is_empty(),
        "blocked preview must show the legal route segment up to the obstacle"
    );

    // Escape cancels the in-progress route while keeping the route tool active; second Escape pops.
    let esc1 = press_key(&mut state, Key::Escape, &snap);
    assert_eq!(esc1.outcome, ToolOutcome::Continue);
    assert_eq!(esc1.commands.len(), 1);
    assert_eq!(esc1.commands[0].id, "route.abort");
    run_commands(&reg, &mut engine, &mut state, &esc1.commands);
    assert_eq!(state.tools.active_id(), Some(ROUTE_TOOL_ID));
    assert!(!state.tools.operation_in_progress());

    let esc2 = press_key(&mut state, Key::Escape, &snap);
    assert_eq!(esc2.outcome, ToolOutcome::Cancel);
    assert_eq!(state.tools.active_id(), Some("select"));
}

// req: REQ_RTE_008
#[test]
fn req_rte_008_one_shortcut_cycles_conflict_mode_during_route() {
    let mut engine = BoardBuilder::new()
        .layers(2)
        .outline(0.0, 0.0, 60.0, 40.0)
        .smd2("U1", 10.0, 20.0)
        .smd2("U2", 30.0, 20.0)
        .smd2("U3", 20.0, 20.0)
        .net("SIG", &[("U1", "1"), ("U2", "1")])
        .net("GND", &[("U3", "1"), ("U3", "2")])
        .track("GND", "F.Cu", 20.0, 14.0, 20.0, 26.0, 0.5)
        .build();
    let reg = registry();
    let (mut state, snap) = setup_editor(&engine);

    let start_pt = pad_pos(&snap, "U1.1");
    let begin_step = click(&mut state, start_pt, &snap);
    run_commands(&reg, &mut engine, &mut state, &begin_step.commands);

    // One shortcut ('w') cycles conflict mode via `route.next_mode` while route is in progress.
    let initial_mode = engine.route_settings.conflict_mode;
    let step_w = press_key(&mut state, Key::Char('w'), &snap);
    assert_eq!(step_w.commands.len(), 1);
    assert_eq!(step_w.commands[0].id, "route.next_mode");
    run_commands(&reg, &mut engine, &mut state, &step_w.commands);
    assert_ne!(
        engine.route_settings.conflict_mode, initial_mode,
        "one shortcut must switch the routing conflict mode"
    );
    assert_eq!(
        active_route_tool(&state).conflict_mode(),
        engine.route_settings.conflict_mode
    );

    // Also verify '/', 'v', 'u' invoke `route.toggle_posture`, `route.via`, `route.undo`.
    let step_posture = press_key(&mut state, Key::Char('/'), &snap);
    assert_eq!(step_posture.commands.len(), 1);
    assert_eq!(step_posture.commands[0].id, "route.toggle_posture");
    run_commands(&reg, &mut engine, &mut state, &step_posture.commands);

    let step_via = press_key(&mut state, Key::Char('v'), &snap);
    assert_eq!(step_via.commands.len(), 1);
    assert_eq!(step_via.commands[0].id, "route.via");
    run_commands(&reg, &mut engine, &mut state, &step_via.commands);

    let step_undo = press_key(&mut state, Key::Char('u'), &snap);
    assert_eq!(step_undo.commands.len(), 1);
    assert_eq!(step_undo.commands[0].id, "route.undo");
    run_commands(&reg, &mut engine, &mut state, &step_undo.commands);

    // Cycle until Ignore mode is active, then route across the GND obstacle and check violation marks.
    for _ in 0..5 {
        if engine.route_settings.conflict_mode == ConflictMode::Ignore {
            break;
        }
        let s = press_key(&mut state, Key::Char('w'), &snap);
        run_commands(&reg, &mut engine, &mut state, &s.commands);
    }
    assert_eq!(engine.route_settings.conflict_mode, ConflictMode::Ignore);
    assert_eq!(
        active_route_tool(&state).conflict_mode(),
        ConflictMode::Ignore
    );

    let across_pt = Point::mm(24.0, to_mm(start_pt.y));
    let across_step = click(&mut state, across_pt, &snap);
    assert!(!across_step.commands.is_empty());
    run_commands(&reg, &mut engine, &mut state, &across_step.commands);

    // Drive RouteTool directly: check both tool.preview() and tool.overlay_state().
    let tool_preview = state.preview();
    assert!(
        tool_preview
            .primitives
            .iter()
            .any(|p| matches!(p, OverlayPrimitive::Marker { label: Some(_), .. })),
        "RouteTool::preview() must draw violation markers in Ignore mode"
    );

    let overlay_state = active_route_tool(&state)
        .overlay_state()
        .expect("RouteTool must expose overlay_state while routing");
    assert!(
        !overlay_state.violations.is_empty(),
        "Ignore mode must record clearance violations when crossing obstacle"
    );

    let view = test_view((20.0, 20.0), (40.0, 30.0), (400, 300));
    let mut overlay = OverlayList::new();
    build_route_overlay(&snap, &overlay_state, &view, &mut overlay);
    let has_violation_glyph = overlay.primitives.iter().any(|p| {
        matches!(
            p,
            RenderOverlayPrimitive::GlyphMarker {
                color: RenderOverlayColor::Token(OverlayToken::Warning | OverlayToken::Error),
                ..
            }
        )
    });
    assert!(
        has_violation_glyph,
        "overlay must draw violation marks in Ignore mode"
    );
}

// req: REQ_RTE_025
#[test]
fn req_rte_025_remaining_ratsnest_drawn_from_route_head() {
    let mut engine = BoardBuilder::new()
        .layers(2)
        .outline(0.0, 0.0, 40.0, 30.0)
        .smd2("U1", 6.0, 15.0)
        .smd2("U2", 34.0, 15.0)
        .net("SIG", &[("U1", "1"), ("U2", "1")])
        .build();
    let reg = registry();
    let (mut state, snap) = setup_editor(&engine);

    let start_pt = pad_pos(&snap, "U1.1");
    let target_pt = pad_pos(&snap, "U2.1");
    let begin_step = click(&mut state, start_pt, &snap);
    run_commands(&reg, &mut engine, &mut state, &begin_step.commands);

    // Click an intermediate corner so the route head moves away from U1.1.
    let corner_pt = Point::mm(15.0, 22.0);
    let step_corner = click(&mut state, corner_pt, &snap);
    assert!(!step_corner.commands.is_empty());
    run_commands(&reg, &mut engine, &mut state, &step_corner.commands);

    // Verify RouteTool::preview() draws the remaining ratsnest from the route head.
    let tool_preview = state.preview();
    assert!(
        tool_preview.primitives.iter().any(|p| matches!(
            p,
            OverlayPrimitive::Line {
                a,
                b,
                width_nm: 0,
                ..
            } if *a == corner_pt && *b == target_pt
        )),
        "RouteTool::preview() must draw remaining ratsnest from head ({corner_pt:?}) to {target_pt:?}: {:?}",
        tool_preview.primitives
    );

    let overlay_state = active_route_tool(&state)
        .overlay_state()
        .expect("RouteTool must expose overlay_state while routing");
    assert_eq!(overlay_state.head, corner_pt);
    let head_rat = overlay_state
        .head_ratsnest
        .as_ref()
        .expect("remaining ratsnest from head");
    assert_eq!(head_rat.from, corner_pt);
    assert_eq!(head_rat.to, target_pt);

    let view = test_view((20.0, 15.0), (40.0, 30.0), (400, 300));
    let mut list = OverlayList::new();
    build_route_overlay(&snap, &overlay_state, &view, &mut list);

    let has_ratsnest_line = list.primitives.iter().any(|p| {
        matches!(
            p,
            RenderOverlayPrimitive::Line {
                color: RenderOverlayColor::Token(OverlayToken::Ratsnest),
                ..
            }
        )
    });
    assert!(
        has_ratsnest_line,
        "overlay must include remaining ratsnest line from head"
    );

    // Screenshot assertion: draw overlay onto blank image and verify pixels along the ratsnest line.
    let bg = [20, 22, 26];
    let mut img = blank_image(400, 300, bg);
    let palette = OverlayPalette::for_theme(OverlayTheme::Dark);
    draw_overlays(&mut img, &view, &list, &palette);

    let mut list_no_rat = OverlayList::new();
    let mut no_rat_state = overlay_state.clone();
    no_rat_state.head_ratsnest = None;
    build_route_overlay(&snap, &no_rat_state, &view, &mut list_no_rat);
    let mut img_no_rat = blank_image(400, 300, bg);
    draw_overlays(&mut img_no_rat, &view, &list_no_rat, &palette);

    assert_ne!(
        img.rgba, img_no_rat.rgba,
        "rendered screenshot must visibly draw the remaining ratsnest from the route head"
    );
}

#[test]
fn canvas_route_equals_same_route_by_tl() {
    let dir = TempDir::new("parity_tl");
    let path_canvas = dir.0.join("canvas.kicad_pcb");
    let path_tl = dir.0.join("tl.kicad_pcb");

    let mut engine_canvas = BoardBuilder::new()
        .layers(2)
        .outline(0.0, 0.0, 40.0, 30.0)
        .smd2("U1", 8.0, 15.0)
        .smd2("U2", 28.0, 15.0)
        .net("SIG", &[("U1", "1"), ("U2", "1")])
        .build();
    let snap: Arc<Snapshot> = engine_canvas.snapshot().unwrap();
    engine_canvas.save(Some(&path_canvas)).unwrap();

    let mut engine_tl = Engine::new();
    engine_tl.open(&path_canvas).unwrap();
    let reg = registry();

    let (mut state, _) = setup_editor(&engine_canvas);

    let p_start = pad_pos(&snap, "U1.1");
    // Step vertically clear of U1.2 first, then take a multi-segment (diagonal + straight) click.
    let p_mid = Point::mm(to_mm(p_start.x), 20.0);
    let p_mid2 = Point::mm(18.0, 23.0);
    let p_end = pad_pos(&snap, "U2.1");

    let mut all_cmds = Vec::new();
    ticad_core::set_uuid_sequence(Some((0x5450_u64, 0)));

    let s1 = click(&mut state, p_start, &snap);
    all_cmds.extend(s1.commands.clone());
    run_commands(&reg, &mut engine_canvas, &mut state, &s1.commands);

    move_to(&mut state, p_mid, &snap);
    wait_for_route_preview(&mut state);
    let s2 = click(&mut state, p_mid, &snap);
    all_cmds.extend(s2.commands.clone());
    run_commands(&reg, &mut engine_canvas, &mut state, &s2.commands);

    move_to(&mut state, p_mid2, &snap);
    wait_for_route_preview(&mut state);
    let s2b = click(&mut state, p_mid2, &snap);
    all_cmds.extend(s2b.commands.clone());
    run_commands(&reg, &mut engine_canvas, &mut state, &s2b.commands);

    move_to(&mut state, p_end, &snap);
    wait_for_route_preview(&mut state);
    let s3 = click(&mut state, p_end, &snap);
    all_cmds.extend(s3.commands.clone());
    run_commands(&reg, &mut engine_canvas, &mut state, &s3.commands);

    if state.tools.operation_in_progress() {
        let s4 = press_key(&mut state, Key::Enter, &snap);
        all_cmds.extend(s4.commands.clone());
        run_commands(&reg, &mut engine_canvas, &mut state, &s4.commands);
    }

    // 2. Execute the exact same route using `tl` script lines with the same UUID seed.
    ticad_core::set_uuid_sequence(Some((0x5450_u64, 0)));
    let tl_lines: Vec<String> = all_cmds
        .iter()
        .map(|cmd| tl::format_line(&reg, &cmd.id, &cmd.params).unwrap())
        .collect();
    for line in &tl_lines {
        let (id, params) = tl::parse_line(&reg, line).unwrap().unwrap();
        let reply = reg.invoke(&mut engine_tl, &id, params);
        assert!(!reply.is_error, "tl line '{line}' failed: {}", reply.text);
    }
    ticad_core::set_uuid_sequence(None);

    engine_canvas.save(Some(&path_canvas)).unwrap();
    engine_tl.save(Some(&path_tl)).unwrap();

    let bytes_canvas = fs::read(&path_canvas).unwrap();
    let bytes_tl = fs::read(&path_tl).unwrap();
    assert_eq!(
        bytes_canvas, bytes_tl,
        "canvas route and tl route must produce byte-identical boards"
    );
}

#[test]
fn route_tool_syncs_engine_settings_and_ignores_rejected_step() {
    let mut engine = BoardBuilder::new()
        .layers(2)
        .outline(0.0, 0.0, 60.0, 40.0)
        .smd2("U1", 10.0, 20.0)
        .smd2("U2", 30.0, 20.0)
        .smd2("U3", 20.0, 20.0)
        .net("SIG", &[("U1", "1"), ("U2", "1")])
        .net("GND", &[("U3", "1"), ("U3", "2")])
        .track("GND", "F.Cu", 20.0, 14.0, 20.0, 26.0, 0.5)
        .build();
    let reg = registry();

    // Change engine mode & width before activating the tool: tool must inherit engine settings.
    let mode_reply = reg.invoke(
        &mut engine,
        "route.mode",
        ticad_engine::command::Params::new().text("mode", "walkaround"),
    );
    assert!(!mode_reply.is_error, "{}", mode_reply.text);
    let width_reply = reg.invoke(
        &mut engine,
        "route.width",
        ticad_engine::command::Params::new().text("value", "0.4mm"),
    );
    assert!(!width_reply.is_error, "{}", width_reply.text);

    let (mut state, snap) = setup_editor(&engine);
    assert_eq!(
        active_route_tool(&state).conflict_mode(),
        ConflictMode::Walkaround
    );

    let start_pt = pad_pos(&snap, "U1.1");
    let begin_step = click(&mut state, start_pt, &snap);
    run_commands(&reg, &mut engine, &mut state, &begin_step.commands);
    assert_eq!(
        active_route_tool(&state).route().unwrap().width,
        ticad_model::mm_f64(0.4)
    );

    // Pressing 'w' must NOT mutate the tool's mode before the command result arrives.
    let step_w = press_key(&mut state, Key::Char('w'), &snap);
    assert_eq!(step_w.commands[0].id, "route.next_mode");
    assert_eq!(
        active_route_tool(&state).conflict_mode(),
        ConflictMode::Walkaround,
        "tool mode must not change before engine command result"
    );
    run_commands(&reg, &mut engine, &mut state, &step_w.commands);
    assert_eq!(
        active_route_tool(&state).conflict_mode(),
        engine.route_settings.conflict_mode
    );

    // If an emitted `route.to` is rejected by the engine, the tool must not keep phantom tracks.
    let tracks_before = active_route_tool(&state).route().unwrap().tracks.len();
    let blocked_pt = Point::mm(24.0, 20.0);
    let step_blocked = click(&mut state, blocked_pt, &snap);
    assert_eq!(step_blocked.commands.len(), 1);
    assert_eq!(step_blocked.commands[0].id, "route.to");
    // Simulate engine rejection:
    state.on_command_result("route.to", false, Some(&snap));
    wait_for_route_preview(&mut state);
    assert_eq!(
        active_route_tool(&state).route().unwrap().tracks.len(),
        tracks_before,
        "rejected route.to must not leave phantom segments in RouteTool"
    );
}

#[test]
fn route_tool_serializes_back_to_back_steps_via_and_undo_without_polling() {
    let mut engine = BoardBuilder::new()
        .layers(2)
        .outline(0.0, 0.0, 50.0, 40.0)
        .smd2("U1", 10.0, 20.0)
        .smd2("U2", 35.0, 20.0)
        .net("SIG", &[("U1", "1"), ("U2", "1")])
        .build();
    let reg = registry();
    let (mut state, snap) = setup_editor(&engine);

    let start_pt = pad_pos(&snap, "U1.1");
    let begin_step = click(&mut state, start_pt, &snap);
    run_commands(&reg, &mut engine, &mut state, &begin_step.commands);

    // 1. Two `route.to` command results back to back without polling in between.
    let pt_a = Point::mm(to_mm(start_pt.x), 25.0);
    let pt_b = Point::mm(25.0, 25.0);
    let step_a = click(&mut state, pt_a, &snap);
    let step_b = click(&mut state, pt_b, &snap);
    for cmd in step_a.commands.iter().chain(step_b.commands.iter()) {
        let reply = reg.invoke(&mut engine, &cmd.id, cmd.params.clone());
        assert!(!reply.is_error, "{} failed: {}", cmd.id, reply.text);
        state.set_route_settings(engine.route_settings.clone());
        state.on_command_result(&cmd.id, !reply.is_error, engine.snapshot().ok().as_deref());
    }
    wait_for_route_preview(&mut state);

    let track_sig = |r: &ticad_route::Route| {
        r.tracks
            .iter()
            .map(|t| (t.geom.clone(), t.width, t.layer, t.net))
            .collect::<Vec<_>>()
    };
    let via_sig = |r: &ticad_route::Route| {
        r.vias
            .iter()
            .map(|v| (v.pos, v.drill, v.size, v.layers, v.net))
            .collect::<Vec<_>>()
    };

    let tool_route = active_route_tool(&state).route().expect("active route");
    let eng_route = engine.route.as_ref().expect("engine route");
    assert_eq!(tool_route.head, eng_route.head);
    assert_eq!(track_sig(tool_route), track_sig(eng_route));

    // 2. `route.to` followed by `route.via` without polling in between.
    let pt_c = Point::mm(28.0, 25.0);
    let step_c = click(&mut state, pt_c, &snap);
    let step_via = press_key(&mut state, Key::Char('v'), &snap);
    for cmd in step_c.commands.iter().chain(step_via.commands.iter()) {
        let reply = reg.invoke(&mut engine, &cmd.id, cmd.params.clone());
        assert!(!reply.is_error, "{} failed: {}", cmd.id, reply.text);
        state.set_route_settings(engine.route_settings.clone());
        state.on_command_result(&cmd.id, !reply.is_error, engine.snapshot().ok().as_deref());
    }
    wait_for_route_preview(&mut state);

    let tool_route = active_route_tool(&state).route().expect("active route");
    let eng_route = engine.route.as_ref().expect("engine route");
    assert_eq!(tool_route.head, eng_route.head);
    assert_eq!(tool_route.layer, eng_route.layer);
    assert_eq!(track_sig(tool_route), track_sig(eng_route));
    assert_eq!(via_sig(tool_route), via_sig(eng_route));

    // 3. `route.to` followed by `route.undo` without polling in between.
    let pt_d = Point::mm(30.0, 22.0);
    let step_d = click(&mut state, pt_d, &snap);
    let step_undo = press_key(&mut state, Key::Char('u'), &snap);
    for cmd in step_d.commands.iter().chain(step_undo.commands.iter()) {
        let reply = reg.invoke(&mut engine, &cmd.id, cmd.params.clone());
        assert!(!reply.is_error, "{} failed: {}", cmd.id, reply.text);
        state.set_route_settings(engine.route_settings.clone());
        state.on_command_result(&cmd.id, !reply.is_error, engine.snapshot().ok().as_deref());
    }
    wait_for_route_preview(&mut state);

    let tool_route = active_route_tool(&state).route().expect("active route");
    let eng_route = engine.route.as_ref().expect("engine route");
    assert_eq!(tool_route.head, eng_route.head);
    assert_eq!(tool_route.layer, eng_route.layer);
    assert_eq!(track_sig(tool_route), track_sig(eng_route));
    assert_eq!(via_sig(tool_route), via_sig(eng_route));

    // 4. `finish()` preserves session if `route.commit` fails and clears it when it succeeds.
    let rt = state
        .tools
        .active_mut()
        .and_then(|t| t.as_any_mut())
        .and_then(|a| a.downcast_mut::<RouteTool>())
        .unwrap();
    let finish_step = rt.finish(&snap);
    assert_eq!(finish_step.commands.len(), 1);
    assert_eq!(finish_step.commands[0].id, "route.commit");
    rt.on_command_result("route.commit", false, Some(&snap));
    assert!(
        rt.route().is_some(),
        "failed route.commit must not drop the tool session"
    );
    rt.on_command_result("route.commit", true, Some(&snap));
    assert!(
        rt.route().is_none(),
        "succeeded route.commit must clear the tool session"
    );
}

#[test]
fn route_tool_back_falls_through_to_engine_and_resyncs() {
    let mut engine = BoardBuilder::new()
        .layers(2)
        .outline(0.0, 0.0, 50.0, 40.0)
        .smd2("U1", 10.0, 20.0)
        .smd2("U2", 35.0, 20.0)
        .net("SIG", &[("U1", "1"), ("U2", "1")])
        .build();
    let reg = registry();
    let (mut state, snap) = setup_editor(&engine);

    let start_pt = pad_pos(&snap, "U1.1");
    let begin_step = click(&mut state, start_pt, &snap);
    run_commands(&reg, &mut engine, &mut state, &begin_step.commands);

    let pt_a = Point::mm(to_mm(start_pt.x), 25.0);
    let step_a = click(&mut state, pt_a, &snap);
    run_commands(&reg, &mut engine, &mut state, &step_a.commands);

    let pt_b = Point::mm(25.0, 25.0);
    let step_b = click(&mut state, pt_b, &snap);
    run_commands(&reg, &mut engine, &mut state, &step_b.commands);
    state.sync_route(engine.route.as_ref(), engine.snapshot().ok().as_deref());

    // RouteTool must not claim can_step_back() so `tool.back` falls through to `engine.route_undo`.
    assert!(!state.can_step_back());
    let back_reply = reg.invoke(&mut engine, "tool.back", ticad_engine::command::Params::new());
    assert!(!back_reply.is_error, "tool.back failed: {}", back_reply.text);
    state.sync_route(engine.route.as_ref(), engine.snapshot().ok().as_deref());
    state.on_command_result("tool.back", !back_reply.is_error, engine.snapshot().ok().as_deref());
    wait_for_route_preview(&mut state);

    let tool_route = active_route_tool(&state).route().expect("active route");
    let eng_route = engine.route.as_ref().expect("engine route");
    assert_eq!(tool_route.head, eng_route.head);
    assert_eq!(tool_route.head, pt_a);
    assert_eq!(tool_route.tracks.len(), eng_route.tracks.len());
    assert_eq!(tool_route.tracks.len(), 1);

    // Committing commits only the remaining segment.
    let enter_step = press_key(&mut state, Key::Enter, &snap);
    run_commands(&reg, &mut engine, &mut state, &enter_step.commands);
    state.sync_route(engine.route.as_ref(), engine.snapshot().ok().as_deref());
    assert!(active_route_tool(&state).route().is_none());
    assert_eq!(engine.board().unwrap().tracks.len(), 1);
}

#[test]
fn route_tool_resyncs_on_external_route_commands() {
    let mut engine = BoardBuilder::new()
        .layers(2)
        .outline(0.0, 0.0, 50.0, 40.0)
        .smd2("U1", 10.0, 20.0)
        .smd2("U2", 35.0, 20.0)
        .net("SIG", &[("U1", "1"), ("U2", "1")])
        .build();
    let reg = registry();
    let (mut state, snap) = setup_editor(&engine);

    let start_pt = pad_pos(&snap, "U1.1");
    let begin_step = click(&mut state, start_pt, &snap);
    run_commands(&reg, &mut engine, &mut state, &begin_step.commands);
    state.sync_route(engine.route.as_ref(), engine.snapshot().ok().as_deref());

    // External `route.to` (e.g. from CLI / MCP / menu) while RouteTool is active.
    let pt_a = Point::mm(to_mm(start_pt.x), 25.0);
    let r_to = reg.invoke(
        &mut engine,
        "route.to",
        ticad_engine::command::Params::new()
            .with("x", ticad_engine::command::Value::Length(pt_a.x))
            .with("y", ticad_engine::command::Value::Length(pt_a.y)),
    );
    assert!(!r_to.is_error, "{}", r_to.text);
    state.sync_route(engine.route.as_ref(), engine.snapshot().ok().as_deref());
    state.on_command_result("route.to", true, engine.snapshot().ok().as_deref());
    assert_eq!(active_route_tool(&state).route().unwrap().head, pt_a);

    // External `route.via` (e.g. from canvas V keymap binding) must update layer and vias on the tool.
    let r_via = reg.invoke(
        &mut engine,
        "route.via",
        ticad_engine::command::Params::new().text("layer", "B.Cu"),
    );
    assert!(!r_via.is_error, "{}", r_via.text);
    state.sync_route(engine.route.as_ref(), engine.snapshot().ok().as_deref());
    state.on_command_result("route.via", true, engine.snapshot().ok().as_deref());
    let tool_route = active_route_tool(&state).route().unwrap();
    let eng_route = engine.route.as_ref().unwrap();
    assert_eq!(tool_route.layer, eng_route.layer);
    assert_eq!(tool_route.vias.len(), eng_route.vias.len());
    assert_eq!(tool_route.vias.len(), 1);

    // External `route.undo` must resync head, layer, and vias.
    let r_undo = reg.invoke(&mut engine, "route.undo", ticad_engine::command::Params::new());
    assert!(!r_undo.is_error, "{}", r_undo.text);
    state.sync_route(engine.route.as_ref(), engine.snapshot().ok().as_deref());
    state.on_command_result("route.undo", true, engine.snapshot().ok().as_deref());
    let tool_route = active_route_tool(&state).route().unwrap();
    let eng_route = engine.route.as_ref().unwrap();
    assert_eq!(tool_route.layer, eng_route.layer);
    assert_eq!(tool_route.vias.len(), 0);
    assert_eq!(tool_route.head, eng_route.head);

    // External `route.commit` must clear the tool session.
    let r_commit = reg.invoke(&mut engine, "route.commit", ticad_engine::command::Params::new());
    assert!(!r_commit.is_error, "{}", r_commit.text);
    state.sync_route(engine.route.as_ref(), engine.snapshot().ok().as_deref());
    state.on_command_result("route.commit", true, engine.snapshot().ok().as_deref());
    assert!(active_route_tool(&state).route().is_none());
}

#[test]
fn click_segment_always_emits_single_route_to_even_after_preview() {
    let mut engine = BoardBuilder::new()
        .layers(2)
        .outline(0.0, 0.0, 50.0, 40.0)
        .smd2("U1", 10.0, 20.0)
        .smd2("U2", 35.0, 20.0)
        .net("SIG", &[("U1", "1"), ("U2", "1")])
        .build();
    let reg = registry();
    let (mut state, snap) = setup_editor(&engine);

    let start_pt = pad_pos(&snap, "U1.1");
    let begin_step = click(&mut state, start_pt, &snap);
    run_commands(&reg, &mut engine, &mut state, &begin_step.commands);

    // Move to a point that produces a 2-segment (diagonal + straight) preview.
    let target_pt = Point::mm(22.0, 25.0);
    move_to(&mut state, target_pt, &snap);
    wait_for_route_preview(&mut state);
    assert!(
        active_route_tool(&state).preview_tracks().len() >= 2,
        "expected multi-segment preview for diagonal+straight corner"
    );

    // Clicking the exact previewed cursor must still emit a single `route.to` command.
    let click_step = click(&mut state, target_pt, &snap);
    assert_eq!(click_step.commands.len(), 1);
    assert_eq!(click_step.commands[0].id, "route.to");
    assert_eq!(
        click_step.commands[0].params.length("x"),
        Some(target_pt.x)
    );
    assert_eq!(
        click_step.commands[0].params.length("y"),
        Some(target_pt.y)
    );
}

#[test]
fn route_width_mid_route_resyncs_tool_route_width() {
    let mut engine = BoardBuilder::new()
        .layers(2)
        .outline(0.0, 0.0, 50.0, 40.0)
        .smd2("U1", 10.0, 20.0)
        .smd2("U2", 35.0, 20.0)
        .net("SIG", &[("U1", "1"), ("U2", "1")])
        .build();
    let reg = registry();
    let (mut state, snap) = setup_editor(&engine);

    let start_pt = pad_pos(&snap, "U1.1");
    let begin_step = click(&mut state, start_pt, &snap);
    run_commands(&reg, &mut engine, &mut state, &begin_step.commands);

    let old_width = active_route_tool(&state).route().unwrap().width;
    let r_width = reg.invoke(
        &mut engine,
        "route.width",
        ticad_engine::command::Params::new().text("value", "0.5mm"),
    );
    assert!(!r_width.is_error, "route.width failed: {}", r_width.text);

    state.set_route_settings(engine.route_settings.clone());
    state.sync_route(engine.route.as_ref(), engine.snapshot().ok().as_deref());
    state.on_command_result("route.width", true, engine.snapshot().ok().as_deref());

    let eng_route = engine.route.as_ref().expect("engine route");
    let tool_route = active_route_tool(&state).route().expect("tool route");
    assert_ne!(eng_route.width, old_width, "route.width must change engine route width");
    assert_eq!(
        tool_route.width, eng_route.width,
        "tool route().width must resync to engine route width"
    );
}

#[test]
fn route_tool_snaps_to_active_grid_and_origin_and_respects_suspend_modifier() {
    let mut engine = BoardBuilder::new()
        .layers(2)
        .outline(0.0, 0.0, 50.0, 40.0)
        .smd2("U1", 10.0, 20.0)
        .smd2("U2", 35.0, 20.0)
        .net("SIG", &[("U1", "1"), ("U2", "1")])
        .build();
    let reg = registry();
    let add_grid = reg.invoke(
        &mut engine,
        "grid.add",
        ticad_engine::command::Params::new()
            .text("name", "fine_offset")
            .with("x", ticad_engine::command::Value::Length(50_000))
            .with("origin_x", ticad_engine::command::Value::Length(10_000))
            .with("origin_y", ticad_engine::command::Value::Length(20_000)),
    );
    assert!(!add_grid.is_error, "grid.add failed: {}", add_grid.text);
    let set_grid = reg.invoke(
        &mut engine,
        "grid.set",
        ticad_engine::command::Params::new().text("name", "fine_offset"),
    );
    assert!(!set_grid.is_error, "grid.set failed: {}", set_grid.text);

    let snap: Arc<Snapshot> = engine.snapshot().unwrap();
    let mut state = EditorState::with_default_tool(Box::new(SelectTool::default()));
    state.attach_jobs(Arc::new(Jobs::new(2)));
    state.set_route_settings(engine.route_settings.clone());
    let snapper = Arc::new(ticad_edit::snap::Snapper::new());
    let route_tool = RouteTool::new(AppearanceHandle::default()).with_snapper(snapper);
    state.activate_tool(Box::new(route_tool), &snap);

    let start_pt = pad_pos(&snap, "U1.1");
    let begin_step = click(&mut state, start_pt, &snap);
    run_commands(&reg, &mut engine, &mut state, &begin_step.commands);

    // Click near (9.07 mm, 15.03 mm): on a 0.05 mm grid with origin (0.01, 0.02) mm,
    // nearest grid point is (9.06 mm, 15.02 mm), NOT hardcoded 0.1 mm (9.10, 15.00).
    let raw_pt = Point::new(9_070_000, 15_030_000);
    let step = click(&mut state, raw_pt, &snap);
    assert_eq!(step.commands.len(), 1);
    assert_eq!(step.commands[0].id, "route.to");
    assert_eq!(step.commands[0].params.length("x"), Some(9_060_000));
    assert_eq!(step.commands[0].params.length("y"), Some(15_020_000));
    run_commands(&reg, &mut engine, &mut state, &step.commands);

    // Holding Alt suspends grid snapping, keeping the raw point.
    let unsnapped_pt = Point::new(15_037_000, 15_041_000);
    let alt_step = state.on_input(
        &Input::PointerDown {
            point: unsnapped_pt,
            button: MouseButton::Left,
            modifiers: Modifiers {
                alt: true,
                ..Modifiers::NONE
            },
        },
        &snap,
    );
    assert_eq!(alt_step.commands.len(), 1);
    assert_eq!(alt_step.commands[0].id, "route.to");
    assert_eq!(alt_step.commands[0].params.length("x"), Some(15_037_000));
    assert_eq!(alt_step.commands[0].params.length("y"), Some(15_041_000));
}

#[test]
fn route_tool_snaps_to_pad_hotspot_via_snapper() {
    let mut engine = BoardBuilder::new()
        .layers(2)
        .outline(0.0, 0.0, 50.0, 40.0)
        .smd2("U1", 10.0, 20.0)
        .smd2("U2", 35.0, 20.0)
        .net("SIG", &[("U1", "1"), ("U2", "1")])
        .build();
    let reg = registry();
    let snap: Arc<Snapshot> = engine.snapshot().unwrap();
    let mut state = EditorState::with_default_tool(Box::new(SelectTool::default()));
    state.attach_jobs(Arc::new(Jobs::new(2)));
    state.set_route_settings(engine.route_settings.clone());

    let appearance = AppearanceHandle::default();
    let mut snapper = ticad_edit::snap::Snapper::new();
    snapper.add_source(Box::new(
        ticad_edit::snap_objects::ObjectHotspotSource::new().with_appearance(appearance.clone()),
    ));
    let route_tool = RouteTool::new(appearance).with_snapper(Arc::new(snapper));
    state.activate_tool(Box::new(route_tool), &snap);

    let start_pt = pad_pos(&snap, "U1.1");
    let begin_step = click(&mut state, start_pt, &snap);
    run_commands(&reg, &mut engine, &mut state, &begin_step.commands);

    // Target pad U2.1 is off the 1 mm grid; clicking within 0.2 mm snaps to exact pad center.
    let target_pad = pad_pos(&snap, "U2.1");
    let near_pad = Point::new(target_pad.x + 120_000, target_pad.y - 80_000);
    let step = click(&mut state, near_pad, &snap);
    assert_eq!(step.commands.len(), 1);
    assert_eq!(step.commands[0].id, "route.to");
    assert_eq!(step.commands[0].params.length("x"), Some(target_pad.x));
    assert_eq!(step.commands[0].params.length("y"), Some(target_pad.y));
}

#[test]
fn route_tool_via_toggles_active_layer_pair_without_transient_mismatch() {
    let mut engine = BoardBuilder::new()
        .layers(4)
        .outline(0.0, 0.0, 50.0, 40.0)
        .smd2("U1", 10.0, 20.0)
        .smd2("U2", 35.0, 20.0)
        .net("SIG", &[("U1", "1"), ("U2", "1")])
        .build();
    let reg = registry();
    let r_pair = reg.invoke(
        &mut engine,
        "route.layer_pair",
        ticad_engine::command::Params::new()
            .text("name", "sig")
            .text("a", "F.Cu")
            .text("b", "B.Cu"),
    );
    assert!(!r_pair.is_error, "route.layer_pair failed: {}", r_pair.text);
    let r_use = reg.invoke(
        &mut engine,
        "route.use_pair",
        ticad_engine::command::Params::new().text("name", "sig"),
    );
    assert!(!r_use.is_error, "route.use_pair failed: {}", r_use.text);

    let (mut state, snap) = setup_editor(&engine);
    let start_pt = pad_pos(&snap, "U1.1");
    let begin_step = click(&mut state, start_pt, &snap);
    run_commands(&reg, &mut engine, &mut state, &begin_step.commands);

    let seg_step = click(&mut state, Point::mm(to_mm(start_pt.x), 15.0), &snap);
    run_commands(&reg, &mut engine, &mut state, &seg_step.commands);

    let via_step = press_key(&mut state, Key::Char('v'), &snap);
    assert_eq!(via_step.commands.len(), 1);
    assert_eq!(via_step.commands[0].id, "route.via");
    assert!(
        via_step.commands[0].params.str("layer").is_none(),
        "active layer pair must omit explicit layer param"
    );

    // Run commands WITHOUT calling sync_route so we verify the tool's own local session
    // switches directly to B.Cu (not In1.Cu) from the active pair.
    run_commands(&reg, &mut engine, &mut state, &via_step.commands);
    assert_eq!(
        active_route_tool(&state).route().unwrap().layer,
        ticad_model::LayerId::B_CU
    );
}

#[test]
fn route_tool_begin_from_tht_pad_matches_engine_shared_layer() {
    let mut engine = BoardBuilder::new()
        .layers(2)
        .outline(0.0, 0.0, 50.0, 40.0)
        .header("J1", 2, 10.0, 20.0)
        .smd2("U2", 30.0, 20.0)
        .net("SIG", &[("J1", "1"), ("U2", "1")])
        .build();
    let reg = registry();
    let u2_uuid = engine.board().unwrap().footprints[1].uuid.clone();
    let flip = reg.invoke(
        &mut engine,
        "edit.flip",
        ticad_engine::command::Params::new().text("items", &u2_uuid),
    );
    assert!(!flip.is_error, "edit.flip failed: {}", flip.text);
    let _ = engine.connectivity();

    let (mut state, snap) = setup_editor(&engine);
    let start_pt = pad_pos(&snap, "J1.1");
    let begin_step = click(&mut state, start_pt, &snap);
    assert_eq!(begin_step.commands.len(), 1);
    assert_eq!(begin_step.commands[0].id, "route.begin");

    // Run route.begin WITHOUT sync_route so we verify the tool's local session picks B.Cu
    // (shared with the nearest target pad U2.1 on B.Cu) just like the engine.
    run_commands(&reg, &mut engine, &mut state, &begin_step.commands);
    assert_eq!(
        active_route_tool(&state).route().unwrap().layer,
        ticad_model::LayerId::B_CU
    );
}

#[test]
fn route_tool_options_match_command_and_apply_input_value() {
    let mut engine = BoardBuilder::new()
        .layers(2)
        .outline(0.0, 0.0, 50.0, 40.0)
        .smd2("U1", 10.0, 20.0)
        .build();
    let reg = registry();
    let (mut state, snap) = setup_editor(&engine);

    let schema = state.active_tool().unwrap().options();
    let names: Vec<&str> = schema.options.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(
        names,
        vec![
            "width",
            "via_size",
            "layer_pair",
            "mode",
            "corner",
            "posture",
            "shove_vias"
        ]
    );
    for opt in &schema.options {
        if opt.name != "shove_vias" {
            assert!(
                opt.doc.contains('"'),
                "option {} doc must keep quoted choices: {:?}",
                opt.name,
                opt.doc
            );
        }
    }
    let mode_spec = schema.options.iter().find(|s| s.name == "mode").unwrap();
    assert!(
        mode_spec.choices.iter().any(|c| c == "hug"),
        "route mode choices must include 'hug': {:?}",
        mode_spec.choices
    );

    for (name, value) in [
        ("width", ticad_engine::command::Value::Text("0.3mm".into())),
        ("via_size", ticad_engine::command::Value::Text("0.8/0.4".into())),
        ("mode", ticad_engine::command::Value::Text("hug".into())),
        ("corner", ticad_engine::command::Value::Text("90".into())),
        ("posture", ticad_engine::command::Value::Text("straight_first".into())),
        ("shove_vias", ticad_engine::command::Value::Bool(false)),
    ] {
        let step = state.on_input(
            &ticad_edit::tool::Input::Value {
                name: name.into(),
                value,
            },
            &snap,
        );
        assert_eq!(step.commands.len(), 1, "expected route.options for {name}");
        assert_eq!(step.commands[0].id, "route.options");
        run_commands(&reg, &mut engine, &mut state, &step.commands);
    }

    assert_eq!(
        engine.route_settings.width_choice,
        ticad_route::WidthChoice::Fixed(300_000)
    );
    assert_eq!(
        engine.route_settings.via_choice,
        ticad_route::ViaChoice::Fixed {
            size: 800_000,
            drill: 400_000,
        }
    );

    assert_eq!(
        engine.route_settings.conflict_mode,
        ticad_route::ConflictMode::HugAndPush
    );
    let updated_schema = state.active_tool().unwrap().options();
    let width_default = updated_schema
        .options
        .iter()
        .find(|s| s.name == "width")
        .and_then(|s| s.default.as_ref());
    assert_eq!(
        width_default,
        Some(&ticad_engine::command::Value::Text("0.3mm".into()))
    );
    let via_default = updated_schema
        .options
        .iter()
        .find(|s| s.name == "via_size")
        .and_then(|s| s.default.as_ref());
    assert_eq!(
        via_default,
        Some(&ticad_engine::command::Value::Text("0.8/0.4mm".into()))
    );
    assert_eq!(engine.route_settings.corner_style.as_str(), "90");
    assert_eq!(
        engine.route_settings.posture,
        ticad_route::Posture::StraightFirst
    );
    assert!(!engine.route_settings.shove_vias);
}

/// Two 2-pin headers joined by the pair D_P / D_N, with the pair's dimensions on its net class.
fn pair_board(reg: &Registry) -> Engine {
    with_pair_class(reg, pair_builder().build())
}

/// [`pair_board`] with the net OTHER between two pins well clear of the pair.
fn pair_board_with_third_net(reg: &Registry) -> Engine {
    let builder = pair_builder()
        .header("J3", 1, 26.0, 60.0)
        .header("J4", 1, 42.0, 60.0)
        .net("OTHER", &[("J3", "1"), ("J4", "1")]);
    with_pair_class(reg, builder.build())
}

fn pair_builder() -> BoardBuilder {
    BoardBuilder::new()
        .header("J1", 2, 20.0, 40.0)
        .header("J2", 2, 55.0, 40.0)
        .net("D_P", &[("J1", "1"), ("J2", "1")])
        .net("D_N", &[("J1", "2"), ("J2", "2")])
}

fn with_pair_class(reg: &Registry, mut engine: Engine) -> Engine {
    let settings = "clearance=0.15 width=0.3 via=0.6/0.3 diffwidth=0.2 diffgap=0.25 viagap=0.3 nets=D_P,D_N";
    let reply = reg.invoke(
        &mut engine,
        "netclass.set",
        ticad_engine::command::Params::new()
            .text("name", "DP")
            .text("settings", settings),
    );
    assert!(!reply.is_error, "netclass.set: {}", reply.text);
    engine
}

/// The end of a tool command in the app: the reply, then the engine's routes.
fn run_and_sync(reg: &Registry, engine: &mut Engine, state: &mut EditorState, step: &ToolStep) {
    run_commands(reg, engine, state, &step.commands);
    sync_routes(engine, state);
}

fn sync_routes(engine: &mut Engine, state: &mut EditorState) {
    let snap = engine.snapshot().ok();
    state.sync_route(engine.route.as_ref(), snap.as_deref());
    state.sync_pair_route(engine.pair_route.as_ref(), snap.as_deref());
    wait_for_route_preview(state);
}

/// The tool draws the same pair session as the engine holds.
fn assert_same_pair(engine: &Engine, state: &EditorState) {
    let tool = active_route_tool(state).pair_route().expect("tool pair route");
    let eng = engine.pair_route.as_ref().expect("engine pair route");
    assert_eq!(tool.head(), eng.head());
    assert_eq!(tool.layer(), eng.layer());
    assert_eq!(tool.pending_len(), eng.pending_len());
    for (t, e) in tool.routes().iter().zip(eng.routes()) {
        let geom = |r: &ticad_route::Route| {
            r.tracks
                .iter()
                .map(|t| (t.geom.clone(), t.width, t.layer, t.net))
                .collect::<Vec<_>>()
        };
        assert_eq!(geom(t), geom(e));
        let vias = |r: &ticad_route::Route| r.vias.iter().map(|v| (v.pos, v.size, v.net)).collect::<Vec<_>>();
        assert_eq!(vias(t), vias(e));
    }
}

fn nets_drawn(state: &EditorState, engine: &Engine, at: Point) -> usize {
    // Preview lines of pair width ending right of `at`: one or more per leg, above and below it.
    let width = engine.pair_route.as_ref().expect("pair").dims().width;
    let mut sides = std::collections::BTreeSet::new();
    for p in state.preview().primitives {
        if let OverlayPrimitive::Line { a, b, width_nm, .. } = p
            && width_nm == width
        {
            for q in [a, b] {
                if q.x > at.x - 1_000_000 {
                    sides.insert(q.y > at.y);
                }
            }
        }
    }
    sides.len()
}

// req: REQ_RTE_047
#[test]
fn route_tool_pair_mode_draws_and_commits_both_legs_from_the_canvas() {
    let reg = registry();
    let mut engine = pair_board(&reg);
    let (mut state, snap) = setup_editor(&engine);

    let names = |state: &EditorState| {
        let schema = state.active_tool().unwrap().options();
        schema.options.iter().map(|s| s.name.clone()).collect::<Vec<_>>()
    };
    assert_eq!(names(&state)[0], "pair", "a board with a pair offers pair mode");
    let step = state.on_input(
        &Input::Value {
            name: "pair".into(),
            value: ticad_engine::command::Value::Bool(true),
        },
        &snap,
    );
    assert!(step.commands.is_empty());
    assert!(active_route_tool(&state).pair_mode());

    // A click on a pad of the pair starts both nets.
    let step = click(&mut state, pad_pos(&snap, "J1.2"), &snap);
    assert_eq!(step.commands.len(), 1);
    assert_eq!(step.commands[0].id, "route.pair");
    assert_eq!(step.commands[0].params.str("from"), Some("J1.2"));
    run_commands(&reg, &mut engine, &mut state, &step.commands);
    assert_same_pair(&engine, &state);
    assert!(active_route_tool(&state).route().is_none());
    sync_routes(&mut engine, &mut state);
    assert!(state.tools.operation_in_progress());

    // The preview draws both legs.
    let corner = Point::mm(30.0, 40.0);
    move_to(&mut state, corner, &snap);
    wait_for_route_preview(&mut state);
    assert_eq!(nets_drawn(&state, &engine, corner), 2, "{:?}", state.preview().primitives);

    let step = click(&mut state, corner, &snap);
    assert_eq!(step.commands[0].id, "route.to");
    run_commands(&reg, &mut engine, &mut state, &step.commands);
    assert_eq!(engine.pair_route.as_ref().unwrap().head(), corner);
    assert_same_pair(&engine, &state);
    sync_routes(&mut engine, &mut state);

    // The via key places a coupled via pair; undo takes it back.
    let step = press_key(&mut state, Key::Char('v'), &snap);
    assert_eq!(step.commands[0].id, "route.via");
    run_commands(&reg, &mut engine, &mut state, &step.commands);
    assert_same_pair(&engine, &state);
    assert_eq!(active_route_tool(&state).pair_route().unwrap().layer(), ticad_model::LayerId::B_CU);
    assert!(active_route_tool(&state).pair_route().unwrap().routes().iter().all(|r| r.vias.len() == 1));
    let step = press_key(&mut state, Key::Char('u'), &snap);
    run_and_sync(&reg, &mut engine, &mut state, &step);
    assert_same_pair(&engine, &state);
    assert!(active_route_tool(&state).pair_route().unwrap().routes().iter().all(|r| r.vias.is_empty()));

    // A click on a pad of the pair runs it into that pad and its partner; Enter commits.
    let target = pad_pos(&snap, "J2.1");
    move_to(&mut state, target, &snap);
    wait_for_route_preview(&mut state);
    assert!(active_route_tool(&state).rejection().is_none(), "{:?}", active_route_tool(&state).rejection());
    let step = click(&mut state, target, &snap);
    assert_eq!(step.commands[0].params.str("pad"), Some("J2.1"));
    run_and_sync(&reg, &mut engine, &mut state, &step);
    assert!(engine.pair_route.as_ref().unwrap().is_finished());
    assert_same_pair(&engine, &state);
    let step = press_key(&mut state, Key::Enter, &snap);
    assert_eq!(step.commands[0].id, "route.commit");
    run_and_sync(&reg, &mut engine, &mut state, &step);
    assert!(active_route_tool(&state).pair_route().is_none());
    assert!(!state.tools.operation_in_progress());
    let board = engine.board().unwrap();
    assert_eq!(ticad_engine::unrouted_count(board), 0);
    for name in ["D_P", "D_N"] {
        let net = board.net(name).unwrap();
        assert!(board.tracks.iter().any(|t| t.net == net), "{name} has tracks");
    }
}

// req: REQ_RTE_047
#[test]
fn route_tool_pair_canvas_copy_steps_on_the_current_board() {
    let reg = registry();
    let corner = Point::mm(30.0, 40.0);
    // A track of a third net across the pair's way, added after the pair started.
    let add_crossing = |engine: &mut Engine, layer: ticad_model::LayerId, x: f64| {
        let net = engine.board().unwrap().net("OTHER").expect("net OTHER");
        let geom = ticad_model::TrackGeom::Segment { a: Point::mm(x, 37.0), b: Point::mm(x, 43.0) };
        let track = ticad_model::Track { geom, width: 250_000, layer, net, locked: false, uuid: ticad_core::new_uuid() };
        engine.apply(vec![ticad_core::Op::AddTrack(track)]).expect("add track");
    };
    for (verb, layer, x) in [("route.to", ticad_model::LayerId::F_CU, 35.0), ("route.via", ticad_model::LayerId::B_CU, 30.25)] {
        let mut engine = pair_board_with_third_net(&reg);
        let (mut state, snap) = setup_editor(&engine);
        let reply = reg.invoke(&mut engine, "route.pair", ticad_engine::command::Params::new().text("from", "J1.1"));
        assert!(!reply.is_error, "{}", reply.text);
        state.on_command_result("route.pair", true, engine.snapshot().ok().as_deref());
        sync_routes(&mut engine, &mut state);
        let step = click(&mut state, corner, &snap);
        run_and_sync(&reg, &mut engine, &mut state, &step);
        assert_eq!(active_route_tool(&state).pair_route().unwrap().pending_len(), 1);

        add_crossing(&mut engine, layer, x);
        let step = if verb == "route.to" {
            click(&mut state, Point::mm(45.0, 40.0), &snap)
        } else {
            press_key(&mut state, Key::Char('v'), &snap)
        };
        assert_eq!(step.commands[0].id, verb);
        // Only the tool's copy takes the step: it has the new board from the command result.
        state.on_command_result(verb, true, engine.snapshot().ok().as_deref());
        wait_for_route_preview(&mut state);
        let pair = active_route_tool(&state).pair_route().expect("tool pair route");
        assert_eq!((pair.pending_len(), pair.head()), (1, corner), "{verb} must be refused");
        assert_eq!(pair.layer(), ticad_model::LayerId::F_CU);
    }
}

#[test]
fn route_tool_adopts_a_pair_route_started_outside_the_canvas() {
    let reg = registry();
    let mut engine = pair_board(&reg);
    let (mut state, snap) = setup_editor(&engine);

    // `route.pair` from the menu, `tl` or MCP while the route tool is active.
    let reply = reg.invoke(
        &mut engine,
        "route.pair",
        ticad_engine::command::Params::new().text("from", "J1.1"),
    );
    assert!(!reply.is_error, "{}", reply.text);
    state.on_command_result("route.pair", true, engine.snapshot().ok().as_deref());
    sync_routes(&mut engine, &mut state);
    assert_same_pair(&engine, &state);

    // Canvas clicks and the Backspace command then act on the pair.
    let step = click(&mut state, Point::mm(30.0, 40.0), &snap);
    assert_eq!(step.commands[0].id, "route.to");
    run_and_sync(&reg, &mut engine, &mut state, &step);
    let step = click(&mut state, Point::mm(40.0, 40.0), &snap);
    run_and_sync(&reg, &mut engine, &mut state, &step);
    assert_same_pair(&engine, &state);
    let back = reg.invoke(&mut engine, "tool.back", ticad_engine::command::Params::new());
    assert!(!back.is_error, "{}", back.text);
    state.on_command_result("tool.back", true, engine.snapshot().ok().as_deref());
    sync_routes(&mut engine, &mut state);
    assert_same_pair(&engine, &state);
    assert_eq!(engine.pair_route.as_ref().unwrap().head(), Point::mm(30.0, 40.0));

    // Esc aborts it.
    let step = state.on_input(
        &Input::Key {
            key: Key::Escape,
            modifiers: Modifiers::NONE,
        },
        &snap,
    );
    assert_eq!(step.commands[0].id, "route.abort");
    run_and_sync(&reg, &mut engine, &mut state, &step);
    assert!(engine.pair_route.is_none());
    assert!(active_route_tool(&state).pair_route().is_none());
}
