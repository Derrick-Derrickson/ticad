use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use ticad_core::Snapshot;
use ticad_edit::appearance::AppearanceHandle;
use ticad_edit::commands::registry;
use ticad_edit::overlays::route::{build_route_overlay, RouteOverlayState};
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
    let (fi, pi) = snap.board.find_pad(spec).unwrap_or_else(|| panic!("missing pad {spec}"));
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

fn run_commands(reg: &Registry, engine: &mut Engine, cmds: &[ToolCommand]) {
    for cmd in cmds {
        let reply = reg.invoke(engine, &cmd.id, cmd.params.clone());
        assert!(
            !reply.is_error,
            "command {} failed: {}",
            cmd.id, reply.text
        );
    }
}

fn wait_for_route_preview(state: &mut EditorState) {
    // Poll through the active tool until the background preview job completes.
    for _ in 0..200 {
        if !state.tools.active().is_some_and(Tool::has_pending_work) {
            break;
        }
        let _ = state.tools.active_mut().map(Tool::poll);
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    assert!(
        !state.tools.active().is_some_and(Tool::has_pending_work),
        "preview background job did not finish in time"
    );
}

// req: REQ_RTE_001
#[test]
fn req_rte_001_canvas_route_from_pad_shows_rule_checked_live_preview() {
    let engine = BoardBuilder::new()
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
    let snap: Arc<Snapshot> = engine.snapshot().unwrap();

    let mut state = EditorState::with_default_tool(Box::new(SelectTool::default()));
    let route_tool = RouteTool::new(AppearanceHandle::default());
    assert_eq!(route_tool.id(), ROUTE_TOOL_ID);
    state.activate_tool(Box::new(route_tool), &snap);
    assert_eq!(state.tools.active_id(), Some(ROUTE_TOOL_ID));
    assert!(state.tools.status_hint().is_some());

    // Click on pad U1.1 to begin the route session.
    let start_pt = pad_pos(&snap, "U1.1");
    let step = click(&mut state, start_pt, &snap);
    assert_eq!(step.commands.len(), 1);
    assert_eq!(step.commands[0].id, "route.begin");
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
        !preview.primitives.iter().any(|p| matches!(p, OverlayPrimitive::Text { .. })),
        "clear preview should not show rejection reason: {:?}",
        preview.primitives
    );

    // Click to fix the clear corner at (9, 14), then move past the GND obstacle at x = 20 mm.
    let corner_step = click(&mut state, clear_pt, &snap);
    assert!(!corner_step.commands.is_empty());
    let blocked_pt = Point::mm(24.0, 15.0);
    move_to(&mut state, blocked_pt, &snap);
    wait_for_route_preview(&mut state);

    let blocked_preview = state.preview();
    let has_reason = blocked_preview.primitives.iter().any(|p| {
        matches!(p, OverlayPrimitive::Text { text, .. } if !text.is_empty())
    });
    assert!(
        has_reason,
        "blocked preview must name the blocking obstacle reason (UIG-059): {:?}",
        blocked_preview.primitives
    );
    let has_furthest_marker = blocked_preview
        .primitives
        .iter()
        .any(|p| matches!(p, OverlayPrimitive::Marker { .. }));
    assert!(
        has_furthest_marker,
        "blocked preview must mark the furthest legal point"
    );

    // Escape cancels the in-progress route while keeping the route tool active; second Escape pops.
    let esc1 = press_key(&mut state, Key::Escape, &snap);
    assert_eq!(esc1.outcome, ToolOutcome::Continue);
    assert_eq!(esc1.commands.len(), 1);
    assert_eq!(esc1.commands[0].id, "route.abort");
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
    let snap: Arc<Snapshot> = engine.snapshot().unwrap();
    let reg = registry();

    let mut state = EditorState::with_default_tool(Box::new(SelectTool::default()));
    let route_tool = RouteTool::new(AppearanceHandle::default());
    state.activate_tool(Box::new(route_tool), &snap);

    let start_pt = pad_pos(&snap, "U1.1");
    let begin_step = click(&mut state, start_pt, &snap);
    run_commands(&reg, &mut engine, &begin_step.commands);

    // One shortcut ('w') cycles conflict mode via `route.next_mode` while route is in progress.
    let initial_mode = engine.route_settings.conflict_mode;
    let step_w = press_key(&mut state, Key::Char('w'), &snap);
    assert_eq!(step_w.commands.len(), 1);
    assert_eq!(step_w.commands[0].id, "route.next_mode");
    run_commands(&reg, &mut engine, &step_w.commands);
    assert_ne!(
        engine.route_settings.conflict_mode, initial_mode,
        "one shortcut must switch the routing conflict mode"
    );

    // Also verify '/', 'v', 'u' invoke `route.toggle_posture`, `route.via`, `route.undo`.
    let step_posture = press_key(&mut state, Key::Char('/'), &snap);
    assert_eq!(step_posture.commands.len(), 1);
    assert_eq!(step_posture.commands[0].id, "route.toggle_posture");
    run_commands(&reg, &mut engine, &step_posture.commands);

    let step_via = press_key(&mut state, Key::Char('v'), &snap);
    assert_eq!(step_via.commands.len(), 1);
    assert_eq!(step_via.commands[0].id, "route.via");
    run_commands(&reg, &mut engine, &step_via.commands);

    let step_undo = press_key(&mut state, Key::Char('u'), &snap);
    assert_eq!(step_undo.commands.len(), 1);
    assert_eq!(step_undo.commands[0].id, "route.undo");
    run_commands(&reg, &mut engine, &step_undo.commands);

    // Cycle until Ignore mode is active, then route across the GND obstacle and check violation marks.
    for _ in 0..5 {
        if engine.route_settings.conflict_mode == ConflictMode::Ignore {
            break;
        }
        let s = press_key(&mut state, Key::Char('w'), &snap);
        run_commands(&reg, &mut engine, &s.commands);
    }
    assert_eq!(engine.route_settings.conflict_mode, ConflictMode::Ignore);

    let across_pt = Point::mm(24.0, to_mm(start_pt.y));
    let across_step = click(&mut state, across_pt, &snap);
    assert!(!across_step.commands.is_empty());
    run_commands(&reg, &mut engine, &across_step.commands);

    let view = test_view((20.0, 20.0), (40.0, 30.0), (400, 300));
    let mut overlay = OverlayList::new();
    let overlay_state: RouteOverlayState = {
        let rt = state
            .tools
            .active()
            .unwrap()
            .preview();
        assert!(!rt.is_empty());
        // Build via RouteOverlayState from engine's active route to verify violation marks.
        let r = engine.route.as_ref().unwrap();
        RouteOverlayState {
            head: r.head,
            layer: r.layer,
            width_nm: r.width,
            clearance_nm: r.clearance,
            pending_tracks: r.tracks.clone(),
            pending_vias: r.vias.clone(),
            preview_tracks: Vec::new(),
            rejection: None,
            violations: r.violations(),
            head_ratsnest: r.head_ratsnest(),
        }
    };
    assert!(
        !overlay_state.violations.is_empty(),
        "Ignore mode must record clearance violations when crossing obstacle"
    );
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
    assert!(has_violation_glyph, "overlay must draw violation marks in Ignore mode");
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
    let snap: Arc<Snapshot> = engine.snapshot().unwrap();
    let reg = registry();

    let mut state = EditorState::with_default_tool(Box::new(SelectTool::default()));
    state.activate_tool(Box::new(RouteTool::new(AppearanceHandle::default())), &snap);

    let start_pt = pad_pos(&snap, "U1.1");
    let target_pt = pad_pos(&snap, "U2.1");
    let begin_step = click(&mut state, start_pt, &snap);
    run_commands(&reg, &mut engine, &begin_step.commands);

    // Click an intermediate corner so the route head moves away from U1.1.
    let corner_pt = Point::mm(15.0, 22.0);
    let step_corner = click(&mut state, corner_pt, &snap);
    assert!(!step_corner.commands.is_empty());
    run_commands(&reg, &mut engine, &step_corner.commands);

    let r = engine.route.as_ref().unwrap();
    assert_eq!(r.head, corner_pt);
    let head_rat = r.head_ratsnest().expect("remaining ratsnest from head");
    assert_eq!(head_rat.from, corner_pt);
    assert_eq!(head_rat.to, target_pt);

    let overlay_state = RouteOverlayState {
        head: r.head,
        layer: r.layer,
        width_nm: r.width,
        clearance_nm: r.clearance,
        pending_tracks: r.tracks.clone(),
        pending_vias: r.vias.clone(),
        preview_tracks: Vec::new(),
        rejection: None,
        violations: r.violations(),
        head_ratsnest: Some(head_rat),
    };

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
    assert!(has_ratsnest_line, "overlay must include remaining ratsnest line from head");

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

    // 1. Collect commands from RouteTool on EditorState.
    let mut state = EditorState::with_default_tool(Box::new(SelectTool::default()));
    state.activate_tool(Box::new(RouteTool::new(AppearanceHandle::default())), &snap);

    let p_start = pad_pos(&snap, "U1.1");
    let p_mid = Point::mm(18.0, 20.0);
    let p_end = pad_pos(&snap, "U2.1");

    let s1 = click(&mut state, p_start, &snap);
    move_to(&mut state, p_mid, &snap);
    wait_for_route_preview(&mut state);
    let s2 = click(&mut state, p_mid, &snap);
    move_to(&mut state, p_end, &snap);
    wait_for_route_preview(&mut state);
    let s3 = click(&mut state, p_end, &snap);
    let mut all_cmds = Vec::new();
    all_cmds.extend(s1.commands);
    all_cmds.extend(s2.commands);
    all_cmds.extend(s3.commands);
    if state.tools.operation_in_progress() {
        let s4 = press_key(&mut state, Key::Enter, &snap);
        all_cmds.extend(s4.commands);
    }

    ticad_core::set_uuid_sequence(Some((0x5450_u64, 0)));
    run_commands(&reg, &mut engine_canvas, &all_cmds);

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
