use std::sync::{Arc, Mutex};
use std::time::Duration;
use ticad_core::Snapshot;
use ticad_edit::tool::{
    Input, Key, Modifiers, MouseButton, Overlay, OverlayColor, OverlayPrimitive, Tool, ToolStep,
};
use ticad_edit::view::{ScreenPoint, ViewportSize};
use ticad_model::units::{Point, mm_f64};
use ticad_ui::app::HeadlessShell;

fn make_temp_board(name: &str) -> (std::path::PathBuf, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!("ticad-ui-canvas-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let pcb = dir.join("board.kicad_pcb");
    (dir, pcb)
}

fn setup_board_via_tl(shell: &mut HeadlessShell, pcb: &std::path::Path) {
    let cmds = [
        format!("board.new path=\"{}\"", pcb.display()),
        "outline 0,0 40,30".to_string(),
        "track F.Cu 0.5 5,5 35,25".to_string(),
    ];
    for line in &cmds {
        let r = ticad_dsl::exec_line(&mut &shell.shell.state.handle, line).expect("exec tl");
        assert!(!r.reply.is_error, "tl '{line}' failed: {}", r.reply.text);
    }
    shell.shell.state.poll_changes();
}

fn sample_rgba(rgba: &[u8], width: u32, height: u32, pos: egui::Pos2) -> [u8; 4] {
    let x = (pos.x.round() as u32).min(width.saturating_sub(1));
    let y = (pos.y.round() as u32).min(height.saturating_sub(1));
    let idx = ((y * width + x) * 4) as usize;
    [rgba[idx], rgba[idx + 1], rgba[idx + 2], rgba[idx + 3]]
}

fn non_bg_bounds(
    rgba: &[u8],
    width: u32,
    height: u32,
    rect: egui::Rect,
    bg: [u8; 4],
) -> Option<(u32, u32, u32, u32)> {
    let x0 = (rect.min.x.ceil() as u32).saturating_add(4);
    let y0 = (rect.min.y.ceil() as u32).saturating_add(4);
    let x1 = (rect.max.x.floor() as u32).saturating_sub(4).min(width);
    let y1 = (rect.max.y.floor() as u32).saturating_sub(4).min(height);
    let mut min_x = u32::MAX;
    let mut min_y = u32::MAX;
    let mut max_x = 0u32;
    let mut max_y = 0u32;
    for y in y0..y1 {
        for x in x0..x1 {
            let idx = ((y * width + x) * 4) as usize;
            let px = [rgba[idx], rgba[idx + 1], rgba[idx + 2], rgba[idx + 3]];
            let diff = (px[0] as i32 - bg[0] as i32).abs()
                + (px[1] as i32 - bg[1] as i32).abs()
                + (px[2] as i32 - bg[2] as i32).abs();
            if diff > 12 {
                min_x = min_x.min(x);
                min_y = min_y.min(y);
                max_x = max_x.max(x);
                max_y = max_y.max(y);
            }
        }
    }
    if min_x <= max_x && min_y <= max_y {
        Some((min_x, min_y, max_x, max_y))
    } else {
        None
    }
}

struct OverlayPreviewTool {
    overlay: Overlay,
    inputs: Arc<Mutex<Vec<Input>>>,
}

impl Tool for OverlayPreviewTool {
    fn id(&self) -> &str {
        "test.overlay"
    }

    fn on_input(&mut self, input: &Input, _snapshot: &Snapshot) -> ToolStep {
        self.inputs.lock().unwrap().push(input.clone());
        ToolStep::cont()
    }

    fn cancel(&mut self) -> ToolStep {
        self.inputs.lock().unwrap().push(Input::Key {
            key: Key::Escape,
            modifiers: Modifiers::default(),
        });
        ToolStep::cont()
    }

    fn preview(&self) -> Overlay {
        self.overlay.clone()
    }
}

// Infrastructure test, no requirement (T2.037: canvas draws composited board image and overlay pass).
#[test]
fn canvas_shows_board_and_overlay() {
    let size = [960u32, 640u32];
    let mut shell = HeadlessShell::new(None, size).expect("headless shell starts");
    let (dir, pcb) = make_temp_board("board-overlay");
    setup_board_via_tl(&mut shell, &pcb);

    let mut overlay = Overlay::new();
    let overlay_color = OverlayColor::rgb(0, 255, 128);
    overlay.push(OverlayPrimitive::Line {
        a: Point::mm(5.0, 25.0),
        b: Point::mm(35.0, 5.0),
        width_nm: mm_f64(1.0),
        color: overlay_color,
    });
    let inputs = Arc::new(Mutex::new(Vec::new()));
    let snap = shell.shell.state.snapshot.clone().expect("snapshot");
    shell
        .shell
        .state
        .editor
        .activate_tool(Box::new(OverlayPreviewTool { overlay, inputs }), &snap);

    shell.render_initial();

    let canvas_rect = shell.regions().canvas.expect("canvas region present");
    let rgba = shell.screenshot_rgba();
    let bg = shell.shell.state.ui_tokens.bg_view.to_array();

    // Board geometry must be visible inside the canvas.
    let bounds = non_bg_bounds(&rgba, size[0], size[1], canvas_rect, bg);
    assert!(
        bounds.is_some(),
        "board geometry should be visible on canvas"
    );

    // Layer cache must have been used to composite the board.
    assert!(
        shell.cached_layer_count() >= 1,
        "canvas must render through LayerCache"
    );
    assert!(
        shell.last_canvas_stats().composite_passes >= 1,
        "canvas must composite cached layers"
    );

    // The tool overlay line passes through (20mm, 15mm) — verify green overlay pixel there.
    let viewport = ViewportSize::new(canvas_rect.width() as f64, canvas_rect.height() as f64);
    let sp = shell
        .shell
        .state
        .editor
        .view
        .board_to_screen(Point::mm(20.0, 15.0), viewport);
    let overlay_px = sample_rgba(
        &rgba,
        size[0],
        size[1],
        egui::pos2(
            canvas_rect.min.x + sp.x as f32,
            canvas_rect.min.y + sp.y as f32,
        ),
    );
    assert!(
        overlay_px[1] > 200 && overlay_px[0] < 80,
        "expected green overlay pixel at midpoint, got {overlay_px:?}"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

// Infrastructure test, no requirement (T2.037 / UIG-108: pan presents shifted previous image without geometry pass).
#[test]
fn canvas_pan_presents_shifted_previous_image() {
    let size = [960u32, 640u32];
    let mut shell = HeadlessShell::new(None, size).expect("headless shell starts");
    let (dir, pcb) = make_temp_board("pan-pending");
    setup_board_via_tl(&mut shell, &pcb);
    // The grid overlay spans the whole canvas; hide it so the board bounds are measured.
    ticad_dsl::exec_line(&mut &shell.shell.state.handle, "view.grid off").expect("grid off");
    shell.render_initial();

    let canvas_rect = shell.regions().canvas.expect("canvas region");
    let before_rgba = shell.screenshot_rgba();
    let bg = sample_rgba(
        &before_rgba,
        size[0],
        size[1],
        egui::pos2(canvas_rect.min.x + 8.0, canvas_rect.min.y + 8.0),
    );
    let before_bounds = non_bg_bounds(&before_rgba, size[0], size[1], canvas_rect, bg)
        .expect("board visible before pan");

    let start = canvas_rect.center();
    let drag_dx = 40.0f32;
    let drag_dy = 20.0f32;
    let end = egui::pos2(start.x + drag_dx, start.y + drag_dy);

    shell.step_input(egui::Event::PointerMoved(start), Duration::from_millis(100));
    shell.step_input(
        egui::Event::PointerButton {
            pos: start,
            button: egui::PointerButton::Middle,
            pressed: true,
            modifiers: egui::Modifiers::NONE,
        },
        Duration::from_millis(116),
    );
    shell.step_input(egui::Event::PointerMoved(end), Duration::from_millis(132));

    // Panning must present the shifted previous image immediately with 0 geometry passes.
    let stats = shell.last_canvas_stats();
    assert_eq!(
        stats.geometry_passes, 0,
        "pan frame must not run geometry passes"
    );
    assert_eq!(
        stats.composite_passes, 1,
        "pan frame must composite cached layers"
    );
    assert!(
        shell.is_canvas_rerender_pending(),
        "pan frame must mark layer re-render as pending"
    );

    let after_rgba = shell.screenshot_rgba();
    let after_bounds = non_bg_bounds(&after_rgba, size[0], size[1], canvas_rect, bg)
        .expect("board visible after pan");

    let shift_x = after_bounds.0 as i32 - before_bounds.0 as i32;
    let shift_y = after_bounds.1 as i32 - before_bounds.1 as i32;
    assert!(
        (shift_x - drag_dx as i32).abs() <= 3 && (shift_y - drag_dy as i32).abs() <= 3,
        "expected board image shifted by ({drag_dx}, {drag_dy}), got ({shift_x}, {shift_y}) (before={before_bounds:?}, after={after_bounds:?})"
    );

    // Release middle button and let pending re-render complete on idle.
    shell.step_input(
        egui::Event::PointerButton {
            pos: end,
            button: egui::PointerButton::Middle,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        },
        Duration::from_millis(148),
    );
    for i in 0..8 {
        shell.step_idle(Duration::from_millis(164 + i * 16));
    }
    assert!(
        !shell.is_canvas_rerender_pending(),
        "pending re-render should complete on idle"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

// Infrastructure test, no requirement (T2.037: pointer positions pass through view transform to active tool).
#[test]
fn canvas_tool_receives_board_coordinates() {
    let size = [960u32, 640u32];
    let mut shell = HeadlessShell::new(None, size).expect("headless shell starts");
    let (dir, pcb) = make_temp_board("tool-coords");
    setup_board_via_tl(&mut shell, &pcb);

    let inputs = Arc::new(Mutex::new(Vec::new()));
    let snap = shell.shell.state.snapshot.clone().expect("snapshot");
    shell.shell.state.editor.activate_tool(
        Box::new(OverlayPreviewTool {
            overlay: Overlay::new(),
            inputs: inputs.clone(),
        }),
        &snap,
    );
    shell.render_initial();

    let canvas_rect = shell.regions().canvas.expect("canvas region");
    let target_pos = egui::pos2(canvas_rect.center().x + 50.0, canvas_rect.center().y - 30.0);
    let viewport = ViewportSize::new(canvas_rect.width() as f64, canvas_rect.height() as f64);
    let expected = shell.shell.state.editor.view.screen_to_board(
        ScreenPoint::new(
            (target_pos.x - canvas_rect.min.x) as f64,
            (target_pos.y - canvas_rect.min.y) as f64,
        ),
        viewport,
    );

    shell.step_input(
        egui::Event::PointerMoved(target_pos),
        Duration::from_millis(100),
    );
    shell.step_input(
        egui::Event::PointerButton {
            pos: target_pos,
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: egui::Modifiers::NONE,
        },
        Duration::from_millis(116),
    );
    shell.step_input(
        egui::Event::PointerButton {
            pos: target_pos,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        },
        Duration::from_millis(132),
    );

    let recorded = inputs.lock().unwrap();
    let has_move = recorded
        .iter()
        .any(|i| matches!(i, Input::PointerMove { point, .. } if *point == expected));
    let has_down = recorded.iter().any(|i| matches!(i, Input::PointerDown { point, button: MouseButton::Left, .. } if *point == expected));
    let has_up = recorded.iter().any(|i| matches!(i, Input::PointerUp { point, button: MouseButton::Left, .. } if *point == expected));

    assert!(
        has_move,
        "tool did not receive PointerMove at {expected:?}; got {recorded:?}"
    );
    assert!(
        has_down,
        "tool did not receive PointerDown at {expected:?}; got {recorded:?}"
    );
    assert!(
        has_up,
        "tool did not receive PointerUp at {expected:?}; got {recorded:?}"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

// Infrastructure test, no requirement (T2.037 / UIG-041: 2px focus frame inside canvas edge).
#[test]
fn canvas_shows_focus_frame_when_focused() {
    let size = [800u32, 600u32];
    let mut shell = HeadlessShell::new(None, size).expect("headless shell starts");
    let (dir, pcb) = make_temp_board("focus-frame");
    setup_board_via_tl(&mut shell, &pcb);
    shell.render_initial();

    let canvas_rect = shell.regions().canvas.expect("canvas region");
    let click = canvas_rect.center();
    shell.step_input(egui::Event::PointerMoved(click), Duration::from_millis(100));
    shell.step_input(
        egui::Event::PointerButton {
            pos: click,
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: egui::Modifiers::NONE,
        },
        Duration::from_millis(116),
    );
    shell.step_input(
        egui::Event::PointerButton {
            pos: click,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        },
        Duration::from_millis(132),
    );

    let rgba = shell.screenshot_rgba();
    let edge_px = sample_rgba(
        &rgba,
        size[0],
        size[1],
        egui::pos2(canvas_rect.min.x + 1.0, canvas_rect.min.y + 12.0),
    );
    let focus = shell.shell.state.ui_tokens.focus.to_array();
    assert_eq!(
        edge_px, focus,
        "focused canvas must show 2px focus frame inside its edge"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

// Infrastructure test, no requirement (T2.037: mouse wheel zoom acts on View only).
#[test]
fn canvas_wheel_zoom_acts_on_view_only() {
    let size = [800u32, 600u32];
    let mut shell = HeadlessShell::new(None, size).expect("headless shell starts");
    let (dir, pcb) = make_temp_board("wheel-zoom");
    setup_board_via_tl(&mut shell, &pcb);
    shell.render_initial();

    let canvas_rect = shell.regions().canvas.expect("canvas region");
    let anchor_pos = egui::pos2(canvas_rect.center().x + 60.0, canvas_rect.center().y - 40.0);
    let viewport = ViewportSize::new(canvas_rect.width() as f64, canvas_rect.height() as f64);
    let screen_anchor = ScreenPoint::new(
        (anchor_pos.x - canvas_rect.min.x) as f64,
        (anchor_pos.y - canvas_rect.min.y) as f64,
    );

    let before_scale = shell.shell.state.editor.view.nm_per_px;
    let before_rev = shell.shell.state.snapshot.as_ref().unwrap().rev;
    let before_board = shell
        .shell
        .state
        .editor
        .view
        .screen_to_board(screen_anchor, viewport);

    shell.step_input(
        egui::Event::PointerMoved(anchor_pos),
        Duration::from_millis(100),
    );
    shell.step_input(
        egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: egui::vec2(0.0, 120.0),
            modifiers: egui::Modifiers::NONE,
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Wheel,
        },
        Duration::from_millis(116),
    );

    let after_scale = shell.shell.state.editor.view.nm_per_px;
    let after_rev = shell.shell.state.snapshot.as_ref().unwrap().rev;
    let after_board = shell
        .shell
        .state
        .editor
        .view
        .screen_to_board(screen_anchor, viewport);

    assert!(
        after_scale < before_scale,
        "scroll up must zoom in (smaller nm_per_px)"
    );
    assert_eq!(
        after_rev, before_rev,
        "zoom must act on View only without committing"
    );
    assert!(
        (after_board.x - before_board.x).abs() <= after_scale.ceil() as i64
            && (after_board.y - before_board.y).abs() <= after_scale.ceil() as i64,
        "board point under cursor should stay anchored: before={before_board:?}, after={after_board:?}"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

// Infrastructure test, no requirement (T2.037: Escape reaches focused canvas tool and preserves focus).
#[test]
fn canvas_escape_reaches_tool_and_keeps_focus() {
    let size = [800u32, 600u32];
    let mut shell = HeadlessShell::new(None, size).expect("headless shell starts");
    let (dir, pcb) = make_temp_board("escape-focus");
    setup_board_via_tl(&mut shell, &pcb);

    let inputs = Arc::new(Mutex::new(Vec::new()));
    let snap = shell.shell.state.snapshot.clone().expect("snapshot");
    shell.shell.state.editor.activate_tool(
        Box::new(OverlayPreviewTool {
            overlay: Overlay::new(),
            inputs: inputs.clone(),
        }),
        &snap,
    );
    shell.render_initial();

    let canvas_rect = shell.regions().canvas.expect("canvas region");
    let click = canvas_rect.center();
    shell.step_input(egui::Event::PointerMoved(click), Duration::from_millis(100));
    shell.step_input(
        egui::Event::PointerButton {
            pos: click,
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: egui::Modifiers::NONE,
        },
        Duration::from_millis(116),
    );
    shell.step_input(
        egui::Event::PointerButton {
            pos: click,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        },
        Duration::from_millis(132),
    );
    shell.step_idle(Duration::from_millis(140));

    shell.step_input(
        egui::Event::Key {
            key: egui::Key::Escape,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        },
        Duration::from_millis(148),
    );

    let recorded = inputs.lock().unwrap();
    let has_escape = recorded.iter().any(|i| {
        matches!(
            i,
            Input::Key {
                key: Key::Escape,
                modifiers: Modifiers {
                    shift: false,
                    ctrl: false,
                    alt: false,
                }
            }
        )
    });
    assert!(
        has_escape,
        "tool did not receive Input::Key{{Escape}}; got {recorded:?}"
    );

    let rgba = shell.screenshot_rgba();
    let edge_px = sample_rgba(
        &rgba,
        size[0],
        size[1],
        egui::pos2(canvas_rect.min.x + 1.0, canvas_rect.min.y + 12.0),
    );
    let focus = shell.shell.state.ui_tokens.focus.to_array();
    assert_eq!(
        edge_px, focus,
        "canvas must keep focus (2px focus frame) after Escape"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

// Infrastructure test, no requirement (T2.037 / UIG-130: Tab moves focus off the canvas).
#[test]
fn canvas_tab_moves_focus_off_canvas() {
    let size = [800u32, 600u32];
    let mut shell = HeadlessShell::new(None, size).expect("headless shell starts");
    let (dir, pcb) = make_temp_board("tab-off");
    setup_board_via_tl(&mut shell, &pcb);
    shell.render_initial();

    let canvas_rect = shell.regions().canvas.expect("canvas region");
    let click = canvas_rect.center();
    shell.step_input(egui::Event::PointerMoved(click), Duration::from_millis(100));
    shell.step_input(
        egui::Event::PointerButton {
            pos: click,
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: egui::Modifiers::NONE,
        },
        Duration::from_millis(116),
    );
    shell.step_input(
        egui::Event::PointerButton {
            pos: click,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        },
        Duration::from_millis(132),
    );
    shell.step_idle(Duration::from_millis(140));

    let focus = shell.shell.state.ui_tokens.focus.to_array();
    let before_rgba = shell.screenshot_rgba();
    let before_edge_px = sample_rgba(
        &before_rgba,
        size[0],
        size[1],
        egui::pos2(canvas_rect.min.x + 1.0, canvas_rect.min.y + 12.0),
    );
    assert_eq!(
        before_edge_px, focus,
        "canvas must be focused before pressing Tab"
    );

    shell.step_input(
        egui::Event::Key {
            key: egui::Key::Tab,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        },
        Duration::from_millis(148),
    );
    // Focus transfer happens at end_pass, so step one idle frame to render the unfocused state.
    shell.step_idle(Duration::from_millis(164));

    let after_rgba = shell.screenshot_rgba();
    let after_edge_px = sample_rgba(
        &after_rgba,
        size[0],
        size[1],
        egui::pos2(canvas_rect.min.x + 1.0, canvas_rect.min.y + 12.0),
    );
    assert_ne!(
        after_edge_px, focus,
        "Tab must move focus off the canvas (no keyboard trap)"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

// arch: ARCH_UI_005
#[test]
fn arch_ui_005_view_zoom_in_bypasses_blocked_commit_thread() {
    use std::sync::mpsc;
    use ticad_edit::CommandSpec;
    use ticad_engine::command::Params;
    use ticad_engine::handle::EngineHandle;
    use ticad_engine::{Engine, Reply};
    use ticad_ui::Live;
    use ticad_ui::app::ShellState;

    let (started_tx, started_rx) = mpsc::channel::<()>();
    let (release_tx, release_rx) = mpsc::channel::<()>();
    let release_rx = Arc::new(Mutex::new(Some(release_rx)));

    let mut reg = ticad_edit::commands::registry();
    let mut block_spec = CommandSpec::new("test.block", "Block commit thread");
    block_spec.description = "Blocks the commit thread for testing.".into();
    block_spec.keywords = vec!["test".into(), "block".into()];
    block_spec.menu = Some("Test/Block".into());
    block_spec.example = Some("test.block".into());
    reg.register(
        block_spec,
        Box::new(move |_, _| {
            let _ = started_tx.send(());
            if let Some(rx) = release_rx.lock().unwrap().take() {
                let _ = rx.recv_timeout(Duration::from_secs(10));
            }
            Reply::text("released")
        }),
    )
    .expect("register test.block");

    let (dir, pcb) = make_temp_board("arch-ui-005");
    let mut engine = Engine::new();
    engine.new_board(&pcb, 2, &[], None).expect("new_board");
    engine.set_dispatch(Arc::new(reg));
    let handle = EngineHandle::spawn(engine);

    let mut state = ShellState::new(handle.clone(), Live::default());

    // Block the commit thread so any queued command cannot run until released.
    let held = handle.invoke("test.block", Params::new());
    started_rx
        .recv_timeout(Duration::from_secs(5))
        .expect("commit thread enters test.block");

    let before = state.editor.view.clone();
    let zoom_before = state.status.zoom_pct;
    state.send_command("view.zoom_in", Params::new());

    // View must update synchronously in the same frame while the commit thread is blocked.
    assert!(
        state.editor.view.nm_per_px < before.nm_per_px,
        "expected view.zoom_in to zoom in immediately while commit thread is blocked: before={} after={}",
        before.nm_per_px,
        state.editor.view.nm_per_px
    );
    assert!(state.status.zoom_pct.is_some());
    assert!(
        state.status.zoom_pct > zoom_before,
        "expected zoom_pct to increase in the same frame: before={zoom_before:?} after={:?}",
        state.status.zoom_pct
    );

    let _ = release_tx.send(());
    let reply = held
        .recv_timeout(Duration::from_secs(5))
        .expect("test.block completes after release");
    assert_eq!(reply.text, "released");

    drop(state);
    drop(handle);
    let _ = std::fs::remove_dir_all(&dir);
}

// Infrastructure test, no requirement (T2.040: canvas wheel burst & middle-drag pan record one history entry).
#[test]
fn canvas_wheel_zoom_and_middle_pan_record_single_history_entry_each() {
    let size = [800u32, 600u32];
    let mut shell = HeadlessShell::new(None, size).expect("headless shell starts");
    let (dir, pcb) = make_temp_board("view-history-canvas");
    setup_board_via_tl(&mut shell, &pcb);
    shell.render_initial();

    let canvas_rect = shell.regions().canvas.expect("canvas region");
    let anchor_pos = canvas_rect.center();
    let vh = shell
        .shell
        .state
        .view_handle()
        .cloned()
        .expect("view handle wired");
    let initial_view = shell.shell.state.editor.view.clone();

    shell.step_input(
        egui::Event::PointerMoved(anchor_pos),
        Duration::from_millis(100),
    );
    // Burst of 5 wheel notches within the settle window.
    for i in 1..=5 {
        shell.step_input(
            egui::Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: egui::vec2(0.0, 24.0),
                modifiers: egui::Modifiers::NONE,
                phase: egui::TouchPhase::Move,
                source: egui::MouseWheelSource::Wheel,
            },
            Duration::from_millis(100 + i * 16),
        );
    }

    let zoomed_view = shell.shell.state.editor.view.clone();
    assert_ne!(zoomed_view, initial_view);
    assert_eq!(
        vh.history_len(),
        1,
        "wheel burst must remain pending until settled"
    );
    assert!(vh.can_back());

    // view.back settles the wheel burst into ONE entry and returns to initial_view.
    shell
        .shell
        .state
        .send_command("view.back", ticad_engine::command::Params::default());
    assert_eq!(vh.history_len(), 2);
    assert_eq!(shell.shell.state.editor.view, initial_view);

    // view.forward returns to the final zoomed view of the burst.
    shell
        .shell
        .state
        .send_command("view.forward", ticad_engine::command::Params::default());
    assert_eq!(shell.shell.state.editor.view, zoomed_view);

    // Middle-drag pan across multiple frames settles into ONE entry on drag release.
    shell.step_input(
        egui::Event::PointerButton {
            pos: anchor_pos,
            button: egui::PointerButton::Middle,
            pressed: true,
            modifiers: egui::Modifiers::NONE,
        },
        Duration::from_millis(300),
    );
    shell.step_input(
        egui::Event::PointerMoved(anchor_pos + egui::vec2(20.0, 10.0)),
        Duration::from_millis(316),
    );
    shell.step_input(
        egui::Event::PointerMoved(anchor_pos + egui::vec2(45.0, 25.0)),
        Duration::from_millis(332),
    );
    assert_eq!(
        vh.history_len(),
        2,
        "in-progress middle drag must not commit intermediate entries"
    );
    shell.step_input(
        egui::Event::PointerButton {
            pos: anchor_pos + egui::vec2(45.0, 25.0),
            button: egui::PointerButton::Middle,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        },
        Duration::from_millis(348),
    );
    assert_eq!(
        vh.history_len(),
        3,
        "middle-drag release must settle the pan into one history entry"
    );
    let panned_view = shell.shell.state.editor.view.clone();
    assert_ne!(panned_view, zoomed_view);

    shell
        .shell
        .state
        .send_command("view.back", ticad_engine::command::Params::default());
    assert_eq!(shell.shell.state.editor.view, zoomed_view);

    let _ = std::fs::remove_dir_all(&dir);
}

// Infrastructure test, no requirement (T2.041: left-drag pan excludes pan button from tool dispatch).
#[test]
fn canvas_left_drag_pan_does_not_dispatch_to_tool() {
    let size = [800u32, 600u32];
    let mut shell = HeadlessShell::new(None, size).expect("headless shell starts");
    let (dir, pcb) = make_temp_board("left-drag-pan");
    setup_board_via_tl(&mut shell, &pcb);

    let reply = shell
        .shell
        .state
        .handle
        .invoke(
            "prefs.set",
            ticad_engine::command::Params::new()
                .text("path", ticad_edit::view_pan::PREF_PAN_DRAG_BUTTON)
                .text("value", "left"),
        )
        .recv()
        .expect("prefs.set reply");
    assert!(!reply.is_error, "prefs.set failed: {}", reply.text);

    let inputs = Arc::new(Mutex::new(Vec::new()));
    let snap = shell.shell.state.snapshot.clone().expect("snapshot");
    shell.shell.state.editor.activate_tool(
        Box::new(OverlayPreviewTool {
            overlay: Overlay::new(),
            inputs: inputs.clone(),
        }),
        &snap,
    );
    shell.render_initial();

    let canvas_rect = shell.regions().canvas.expect("canvas region");
    let start = canvas_rect.center();
    let end = start + egui::vec2(50.0, 30.0);
    let initial_view = shell.shell.state.editor.view.clone();
    let initial_board = shell
        .shell
        .state
        .snapshot
        .as_ref()
        .expect("snapshot")
        .board
        .clone();
    let initial_selection = shell.shell.state.editor.selection.clone();

    shell.step_input(egui::Event::PointerMoved(start), Duration::from_millis(100));
    inputs.lock().unwrap().clear();

    shell.step_input(
        egui::Event::PointerButton {
            pos: start,
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: egui::Modifiers::NONE,
        },
        Duration::from_millis(116),
    );
    shell.step_input(egui::Event::PointerMoved(end), Duration::from_millis(132));
    shell.step_input(
        egui::Event::PointerButton {
            pos: end,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        },
        Duration::from_millis(148),
    );

    let panned_view = &shell.shell.state.editor.view;
    assert_ne!(
        panned_view.center, initial_view.center,
        "left drag should pan the view when view.pan_drag_button = left"
    );

    let recorded = inputs.lock().unwrap();
    assert!(
        recorded.is_empty(),
        "tool must receive no PointerDown/PointerMove/PointerUp during left-drag pan, got: {recorded:?}"
    );
    assert_eq!(
        shell.shell.state.editor.selection, initial_selection,
        "selection must remain unchanged"
    );
    assert_eq!(
        shell
            .shell
            .state
            .snapshot
            .as_ref()
            .unwrap()
            .board
            .tracks
            .len(),
        initial_board.tracks.len(),
        "board must remain unchanged"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

// Infrastructure test, no requirement (T2.041: Shift+wheel pans vertically and records one history entry).
#[test]
fn canvas_shift_wheel_pan_records_single_history_entry() {
    let size = [800u32, 600u32];
    let mut shell = HeadlessShell::new(None, size).expect("headless shell starts");
    let (dir, pcb) = make_temp_board("shift-wheel-pan");
    setup_board_via_tl(&mut shell, &pcb);
    shell.render_initial();

    let canvas_rect = shell.regions().canvas.expect("canvas region");
    let anchor_pos = canvas_rect.center();
    let vh = shell
        .shell
        .state
        .view_handle()
        .cloned()
        .expect("view handle wired");
    let initial_view = shell.shell.state.editor.view.clone();

    shell.step_input(
        egui::Event::PointerMoved(anchor_pos),
        Duration::from_millis(100),
    );
    for i in 1..=3 {
        shell.step_input(
            egui::Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: egui::vec2(0.0, 24.0),
                modifiers: egui::Modifiers::SHIFT,
                phase: egui::TouchPhase::Move,
                source: egui::MouseWheelSource::Wheel,
            },
            Duration::from_millis(100 + i * 16),
        );
    }

    let panned_view = shell.shell.state.editor.view.clone();
    assert_ne!(
        panned_view.center, initial_view.center,
        "Shift+wheel must pan the view"
    );
    assert_eq!(
        panned_view.nm_per_px, initial_view.nm_per_px,
        "Shift+wheel pan must not change zoom"
    );
    assert_eq!(
        vh.history_len(),
        1,
        "Shift+wheel pan burst must remain pending until settled"
    );
    assert!(vh.can_back());

    shell
        .shell
        .state
        .send_command("view.back", ticad_engine::command::Params::default());
    assert_eq!(
        vh.history_len(),
        2,
        "view.back must settle the Shift+wheel burst into one history entry"
    );
    assert_eq!(shell.shell.state.editor.view, initial_view);

    shell
        .shell
        .state
        .send_command("view.forward", ticad_engine::command::Params::default());
    assert_eq!(shell.shell.state.editor.view, panned_view);

    let _ = std::fs::remove_dir_all(&dir);
}

// Infrastructure test, no requirement (T3.195: edits after render_initial must appear on canvas after SceneWorker wake).
#[test]
fn edit_after_render_initial_updates_pixels_after_worker_wake() {
    let dir = std::env::temp_dir().join(format!("ticad-ui-edit-wake-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let pcb = dir.join("board.kicad_pcb");
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .find(|p| p.join("corpus/boards").exists())
        .expect("workspace root with corpus/boards");
    std::fs::copy(
        root.join("corpus/boards/pic_programmer/pic_programmer.kicad_pcb"),
        &pcb,
    )
    .expect("copy corpus board");

    let mut shell = HeadlessShell::new(Some(pcb), [960, 640]).expect("headless shell starts");
    shell.render_initial();
    for i in 0..8 {
        shell.step_idle(Duration::from_millis(100 + i * 16));
    }

    let before_rgba = shell.screenshot_rgba();

    // Edit the board via DSL command (moves a component or replaces with a new empty board).
    let empty_pcb = dir.join("empty.kicad_pcb");
    let handle = shell.shell.state.handle.clone();
    let r = ticad_dsl::exec_line(
        &mut &handle,
        &format!("board.new path=\"{}\"", empty_pcb.display()),
    )
    .expect("exec board.new");
    assert!(!r.reply.is_error, "board.new failed: {}", r.reply.text);

    // First frame after edit: SceneWorker starts in background while previous scene is shown.
    let _ = shell.step_if_woken(Duration::from_millis(200));

    // Wait for SceneWorker to finish and wake the UI loop.
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    let mut t = 220u64;
    while std::time::Instant::now() < deadline {
        if shell.is_woken() {
            shell.step_if_woken(Duration::from_millis(t));
            t += 16;
        }
        if !shell.is_canvas_rerender_pending() {
            let after_rgba = shell.screenshot_rgba();
            if after_rgba != before_rgba {
                let _ = std::fs::remove_dir_all(&dir);
                return;
            }
        }
        shell.step_idle(Duration::from_millis(t));
        t += 16;
        std::thread::sleep(Duration::from_millis(5));
    }

    let after_rgba = shell.screenshot_rgba();
    let _ = std::fs::remove_dir_all(&dir);
    assert_ne!(
        after_rgba, before_rgba,
        "canvas pixels must update after SceneWorker finishes and wakes UI"
    );
}
