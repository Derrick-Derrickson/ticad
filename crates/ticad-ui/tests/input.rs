//! Input dispatch tests: keymap resolution, pending sequences, text-field focus,
//! press-time state stamping (UIG-140), and unit-toggle hotkey (REQ_UI_071).

mod common;

use std::sync::{Arc, Mutex};
use std::time::Duration;
use ticad_core::Snapshot;
use ticad_edit::keymap::{Context, KeySequence};
use ticad_edit::tool::{Input, Overlay, Tool, ToolStep};
use ticad_model::numeric::LengthUnit;
use ticad_ui::app::HeadlessShell;
use ticad_ui::panels::{DefaultPlacement, DockEdge, Panel};

fn key_event(key: egui::Key, modifiers: egui::Modifiers) -> egui::Event {
    egui::Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers,
    }
}

fn make_temp_board(name: &str) -> (std::path::PathBuf, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!("ticad-ui-input-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let pcb = dir.join("board.kicad_pcb");
    (dir, pcb)
}

fn setup_board(shell: &mut HeadlessShell, pcb: &std::path::Path) {
    for line in [
        format!("board.new path=\"{}\"", pcb.display()),
        "outline 0,0 40,30".to_string(),
        "track F.Cu 0.5 5,5 35,25".to_string(),
    ] {
        let r = ticad_dsl::exec_line(&mut &shell.shell.state.handle, &line).expect("exec tl");
        assert!(!r.reply.is_error, "tl '{line}' failed: {}", r.reply.text);
    }
    shell.shell.state.poll_changes();
}

struct TextFieldPanel {
    text: String,
    focus_requested: bool,
}

impl Panel for TextFieldPanel {
    fn id(&self) -> &'static str {
        "test.text_field"
    }

    fn title(&self) -> String {
        "Text Field".to_owned()
    }

    fn ui(&mut self, ui: &mut egui::Ui, _state: &mut ticad_ui::app::ShellState) {
        let resp = ui.text_edit_singleline(&mut self.text);
        if !self.focus_requested {
            resp.request_focus();
            self.focus_requested = true;
        }
    }
}

struct RecordingTool {
    events: Arc<Mutex<Vec<(Input, u64)>>>,
}

impl Tool for RecordingTool {
    fn id(&self) -> &str {
        "test.recording"
    }

    fn on_input(&mut self, input: &Input, snapshot: &Snapshot) -> ToolStep {
        self.events.lock().unwrap().push((input.clone(), snapshot.rev));
        ToolStep::cont()
    }

    fn cancel(&mut self) -> ToolStep {
        ToolStep::cont()
    }

    fn preview(&self) -> Overlay {
        Overlay::new()
    }
}

#[test]
fn key_sequence_shows_pending_then_runs() {
    let mut shell = HeadlessShell::new(None, [800, 600]).expect("headless shell starts");
    let (dir, pcb) = make_temp_board("pending-seq");
    setup_board(&mut shell, &pcb);

    // Bind a two-key sequence J, U -> view.toggle_units in Canvas context.
    {
        let km_handle = shell
            .shell
            .state
            .keymap_handle()
            .expect("keymap handle");
        let mut km = km_handle.lock();
        km.bind(
            Context::Canvas,
            KeySequence::parse("J, U").unwrap(),
            "view.toggle_units",
        )
        .expect("bind J, U");
    }

    shell.render_initial();
    let canvas_rect = shell.regions().canvas.expect("canvas region");
    // Focus the canvas.
    let center = canvas_rect.center();
    shell.step_input(
        egui::Event::PointerButton {
            pos: center,
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: egui::Modifiers::NONE,
        },
        Duration::from_millis(16),
    );
    shell.step_input(
        egui::Event::PointerButton {
            pos: center,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        },
        Duration::from_millis(32),
    );

    assert_eq!(shell.shell.state.status.units, LengthUnit::Mm);
    assert!(shell.shell.state.status.pending_keys.is_none());

    // First key 'G' -> pending sequence and next keys shown in the status bar in the same frame.
    shell.step_input(
        key_event(egui::Key::J, egui::Modifiers::NONE),
        Duration::from_millis(48),
    );
    let pending = shell
        .shell
        .state
        .status
        .pending_keys
        .as_deref()
        .expect("pending_keys must be set after first key of sequence");
    assert!(
        pending.contains('J') && pending.contains("U") && pending.contains("view.toggle_units"),
        "pending status must show prefix and next keys with command, got: {pending}"
    );
    assert_eq!(
        shell.shell.state.status.units,
        LengthUnit::Mm,
        "command must not run before sequence completes"
    );

    // Second key 'U' -> runs view.toggle_units and clears pending_keys in the same frame.
    shell.step_input(
        key_event(egui::Key::U, egui::Modifiers::NONE),
        Duration::from_millis(64),
    );
    assert!(
        shell.shell.state.status.pending_keys.is_none(),
        "pending_keys must clear once sequence completes"
    );
    assert_eq!(
        shell.shell.state.status.units,
        LengthUnit::Mil,
        "completed key sequence must run view.toggle_units"
    );

    // Pressing 'J' then Escape cancels the pending sequence without running the command.
    shell.step_input(
        key_event(egui::Key::J, egui::Modifiers::NONE),
        Duration::from_millis(80),
    );
    assert!(shell.shell.state.status.pending_keys.is_some());
    shell.step_input(
        key_event(egui::Key::Escape, egui::Modifiers::NONE),
        Duration::from_millis(96),
    );
    assert!(
        shell.shell.state.status.pending_keys.is_none(),
        "Escape must cancel pending sequence"
    );
    assert_eq!(shell.shell.state.status.units, LengthUnit::Mil);

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn bare_keys_type_in_text_fields() {
    let mut shell = HeadlessShell::new(None, [800, 600]).expect("headless shell starts");
    let (dir, pcb) = make_temp_board("text-field");
    setup_board(&mut shell, &pcb);

    shell.shell.add_panel_with_default(
        Box::new(TextFieldPanel {
            text: String::new(),
            focus_requested: false,
        }),
        DefaultPlacement::docked(DockEdge::Leading),
    );
    shell.render_initial();
    shell.step_idle(Duration::from_millis(16));

    assert_eq!(shell.shell.state.status.units, LengthUnit::Mm);

    // Press 'q' while the TextEdit has focus: it must type 'q' and NOT run view.toggle_units.
    shell.step_inputs(
        vec![
            key_event(egui::Key::Q, egui::Modifiers::NONE),
            egui::Event::Text("q".to_string()),
        ],
        Duration::from_millis(32),
    );

    assert_eq!(
        shell.shell.state.status.units,
        LengthUnit::Mm,
        "bare key Q must not trigger view.toggle_units while a text field is focused"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn click_lands_on_state_at_press_time() {
    let mut shell = HeadlessShell::new(None, [800, 600]).expect("headless shell starts");
    let (dir, pcb) = make_temp_board("press-time");
    setup_board(&mut shell, &pcb);

    let recorded = Arc::new(Mutex::new(Vec::new()));
    let snap1 = shell.shell.state.snapshot.clone().expect("snapshot");
    let rev1 = snap1.rev;
    shell.shell.state.editor.activate_tool(
        Box::new(RecordingTool {
            events: recorded.clone(),
        }),
        &snap1,
    );
    shell.render_initial();

    let canvas_rect = shell.regions().canvas.expect("canvas region");
    let click = canvas_rect.center();

    // Queue the pointer press through the raw-input path against the current state (rev1) and view.
    shell.queue_input(egui::Event::PointerButton {
        pos: click,
        button: egui::PointerButton::Primary,
        pressed: true,
        modifiers: egui::Modifiers::NONE,
    });

    // A commit arrives between press and frame, advancing the snapshot and panning the view.
    let r = ticad_dsl::exec_line(&mut &shell.shell.state.handle, "outline 0,0 50,40")
        .expect("commit arrives");
    assert!(!r.reply.is_error, "commit failed: {}", r.reply.text);
    let mut rev2 = rev1;
    for _ in 0..50 {
        shell.shell.state.poll_changes();
        rev2 = shell
            .shell
            .state
            .snapshot
            .as_ref()
            .expect("snapshot after commit")
            .rev;
        if rev2 > rev1 {
            break;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    assert!(
        rev2 > rev1,
        "commit must advance board revision (rev1={rev1}, rev2={rev2}, reply={})",
        r.reply.text
    );

    let expected_point = shell.shell.state.editor.view.screen_to_board(
        ticad_edit::view::ScreenPoint::new(
            (click.x - canvas_rect.min.x) as f64,
            (click.y - canvas_rect.min.y) as f64,
        ),
        ticad_edit::view::ViewportSize::new(
            canvas_rect.width() as f64,
            canvas_rect.height() as f64,
        ),
    );
    // Pan the view after press time; the stamped click must still target expected_point.
    shell.shell.state.editor.view.center.x += 5_000_000;

    // Now the frame runs and dispatches the stamped click.
    shell.step_idle(Duration::from_millis(32));

    let events = recorded.lock().unwrap();
    let down = events
        .iter()
        .find(|(inp, _)| matches!(inp, Input::PointerDown { .. }))
        .expect("tool must receive PointerDown");
    assert_eq!(
        down.1, rev1,
        "click must be dispatched against snapshot at press time ({rev1}), not later commit ({rev2})"
    );
    if let Input::PointerDown { point, .. } = down.0 {
        assert_eq!(
            point, expected_point,
            "click coordinates must use view at press time"
        );
    }

    let _ = std::fs::remove_dir_all(&dir);
}

// req: REQ_UI_071
#[test]
fn req_ui_071_single_hotkey_switches_unit_system() {
    let mut shell = HeadlessShell::new(None, [800, 600]).expect("headless shell starts");
    let (dir, pcb) = make_temp_board("req-ui-071");
    setup_board(&mut shell, &pcb);
    shell.render_initial();

    let canvas_rect = shell.regions().canvas.expect("canvas region");
    let center = canvas_rect.center();

    // Move pointer over canvas and click to focus canvas and populate cursor readout.
    shell.step_input(egui::Event::PointerMoved(center), Duration::from_millis(16));
    shell.step_input(
        egui::Event::PointerButton {
            pos: center,
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: egui::Modifiers::NONE,
        },
        Duration::from_millis(32),
    );
    shell.step_input(
        egui::Event::PointerButton {
            pos: center,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        },
        Duration::from_millis(48),
    );

    let rev0 = shell
        .shell
        .state
        .snapshot
        .as_ref()
        .expect("board snapshot")
        .rev;
    assert_eq!(shell.shell.state.status.units, LengthUnit::Mm);
    let cursor_pt = shell
        .shell
        .state
        .status
        .cursor
        .expect("cursor readout must be populated over the canvas");

    let initial_text = shell.visible_strings().join("\n");
    assert!(
        shell.visible_strings().iter().any(|s| s == "mm"),
        "initial status bar must show mm: {initial_text}"
    );

    // 1st press of Q -> mil in the same frame, board rev unchanged.
    shell.step_input(
        key_event(egui::Key::Q, egui::Modifiers::NONE),
        Duration::from_millis(64),
    );
    assert_eq!(shell.shell.state.status.units, LengthUnit::Mil);
    assert_eq!(
        shell.shell.state.snapshot.as_ref().unwrap().rev,
        rev0,
        "unit toggle must not change board revision"
    );
    let mil_text = shell.visible_strings().join("\n");
    let expected_mil_x = ticad_ui::widgets::fields::format_length_readout(cursor_pt.x, LengthUnit::Mil);
    assert!(
        shell.visible_strings().iter().any(|s| s == "mil") && mil_text.contains(&expected_mil_x),
        "status bar and cursor readout must switch to mil in the same frame: {mil_text}"
    );

    // 2nd press of Q -> inch in the same frame, board rev unchanged.
    shell.step_input(
        key_event(egui::Key::Q, egui::Modifiers::NONE),
        Duration::from_millis(80),
    );
    assert_eq!(shell.shell.state.status.units, LengthUnit::In);
    assert_eq!(shell.shell.state.snapshot.as_ref().unwrap().rev, rev0);
    let in_text = shell.visible_strings().join("\n");
    let expected_in_x = ticad_ui::widgets::fields::format_length_readout(cursor_pt.x, LengthUnit::In);
    assert!(
        shell.visible_strings().iter().any(|s| s == "in") && in_text.contains(&expected_in_x),
        "status bar and cursor readout must switch to inch in the same frame: {in_text}"
    );

    // 3rd press of Q -> back to mm in the same frame, board rev unchanged.
    shell.step_input(
        key_event(egui::Key::Q, egui::Modifiers::NONE),
        Duration::from_millis(96),
    );
    assert_eq!(shell.shell.state.status.units, LengthUnit::Mm);
    assert_eq!(shell.shell.state.snapshot.as_ref().unwrap().rev, rev0);
    let mm_text = shell.visible_strings().join("\n");
    let expected_mm_x = ticad_ui::widgets::fields::format_length_readout(cursor_pt.x, LengthUnit::Mm);
    assert!(
        shell.visible_strings().iter().any(|s| s == "mm") && mm_text.contains(&expected_mm_x),
        "status bar and cursor readout must cycle back to mm in the same frame: {mm_text}"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn pre_stamped_and_frame_events_merge_in_order() {
    let mut shell = HeadlessShell::new(None, [800, 600]).expect("headless shell starts");
    let (dir, pcb) = make_temp_board("merge-order");
    setup_board(&mut shell, &pcb);

    let recorded = Arc::new(Mutex::new(Vec::new()));
    let snap1 = shell.shell.state.snapshot.clone().expect("snapshot");
    let rev1 = snap1.rev;
    shell.shell.state.editor.activate_tool(
        Box::new(RecordingTool {
            events: recorded.clone(),
        }),
        &snap1,
    );
    shell.render_initial();

    let canvas_rect = shell.regions().canvas.expect("canvas region");
    let click = canvas_rect.center();

    // Queue a press at rev1 before a commit lands.
    shell.queue_input(egui::Event::PointerButton {
        pos: click,
        button: egui::PointerButton::Primary,
        pressed: true,
        modifiers: egui::Modifiers::NONE,
    });

    // Commit advances snapshot to rev2.
    let r = ticad_dsl::exec_line(&mut &shell.shell.state.handle, "outline 0,0 50,40")
        .expect("commit arrives");
    assert!(!r.reply.is_error, "commit failed: {}", r.reply.text);
    let mut rev2 = rev1;
    for _ in 0..50 {
        shell.shell.state.poll_changes();
        rev2 = shell.shell.state.snapshot.as_ref().unwrap().rev;
        if rev2 > rev1 {
            break;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    assert!(rev2 > rev1);

    // Now deliver a frame release event in the same frame that dispatches the queued press.
    shell.step_input(
        egui::Event::PointerButton {
            pos: click,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        },
        Duration::from_millis(32),
    );

    let events = recorded.lock().unwrap();
    let down_idx = events
        .iter()
        .position(|(inp, _)| matches!(inp, Input::PointerDown { .. }))
        .expect("pre-stamped PointerDown must not be dropped");
    let up_idx = events
        .iter()
        .position(|(inp, _)| matches!(inp, Input::PointerUp { .. }))
        .expect("frame PointerUp must not be dropped when pre-stamped events exist");
    assert!(
        down_idx < up_idx,
        "pre-stamped press ({down_idx}) must precede frame release ({up_idx})"
    );
    assert_eq!(events[down_idx].1, rev1);
    assert_eq!(events[up_idx].1, rev2);

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn default_bindings_are_presets_not_user_overrides() {
    let shell = HeadlessShell::new(None, [800, 600]).expect("headless shell starts");
    let km_handle = shell
        .shell
        .state
        .keymap_handle()
        .expect("keymap handle");
    let km = km_handle.lock();
    assert_eq!(
        km.override_bindings().count(),
        0,
        "seeded defaults must not be recorded as user overrides"
    );
    assert!(
        km.get_effective(Context::Canvas, KeySequence::parse("Q").unwrap())
            .is_some(),
        "default binding Q must still be active in effective keymap"
    );
}

#[test]
fn overlay_blocks_pre_stamped_canvas_clicks_and_wheel() {
    let mut shell = HeadlessShell::new(None, [800, 600]).expect("headless shell starts");
    let (dir, pcb) = make_temp_board("overlay-blocks");
    setup_board(&mut shell, &pcb);

    let recorded = Arc::new(Mutex::new(Vec::new()));
    let snap = shell.shell.state.snapshot.clone().expect("snapshot");
    shell.shell.state.editor.activate_tool(
        Box::new(RecordingTool {
            events: recorded.clone(),
        }),
        &snap,
    );
    shell.render_initial();

    let canvas_rect = shell.regions().canvas.expect("canvas region");
    let menu_pos = canvas_rect.center();
    shell
        .shell
        .menus
        .open_canvas_context_menu(menu_pos, canvas_rect, &shell.shell.state);
    // Two frames so egui completes the Area's initial sizing pass and marks it interactable.
    shell.render_frame(Duration::from_millis(16));
    shell.render_frame(Duration::from_millis(24));

    let menu_rect = shell
        .shell
        .menus
        .context_menu_rect()
        .expect("context menu must have a rect");
    assert!(
        canvas_rect.intersects(menu_rect),
        "context menu {menu_rect:?} must lie over canvas {canvas_rect:?}"
    );
    let click_pos = menu_rect.center();

    // Pre-stamped click over the popup must NOT reach the canvas tool.
    shell.queue_input(egui::Event::PointerMoved(click_pos));
    shell.queue_input(egui::Event::PointerButton {
        pos: click_pos,
        button: egui::PointerButton::Primary,
        pressed: true,
        modifiers: egui::Modifiers::NONE,
    });
    shell.step_input(
        egui::Event::PointerButton {
            pos: click_pos,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        },
        Duration::from_millis(32),
    );

    {
        let events = recorded.lock().unwrap();
        assert!(
            !events.iter().any(|(inp, _)| matches!(
                inp,
                Input::PointerDown { .. } | Input::PointerUp { .. }
            )),
            "click on popup over canvas must not reach canvas tool: {events:?}"
        );
    }

    // Re-open the context menu and verify wheel over the popup does not zoom/pan canvas.
    shell
        .shell
        .menus
        .open_canvas_context_menu(menu_pos, canvas_rect, &shell.shell.state);
    shell.render_frame(Duration::from_millis(48));
    shell.render_frame(Duration::from_millis(56));
    let menu_rect = shell
        .shell
        .menus
        .context_menu_rect()
        .expect("context menu rect");
    let wheel_pos = menu_rect.center();
    let view_before = shell.shell.state.editor.view.clone();

    shell.queue_input(egui::Event::PointerMoved(wheel_pos));
    shell.step_input(
        egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Line,
            delta: egui::vec2(0.0, 5.0),
            modifiers: egui::Modifiers::NONE,
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Wheel,
        },
        Duration::from_millis(64),
    );
    assert_eq!(
        shell.shell.state.editor.view, view_before,
        "mouse wheel over popup must not zoom or pan the canvas"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn unmatched_pre_stamped_events_are_dropped() {
    let mut shell = HeadlessShell::new(None, [800, 600]).expect("headless shell starts");
    let (dir, pcb) = make_temp_board("drop-unmatched");
    setup_board(&mut shell, &pcb);

    let recorded = Arc::new(Mutex::new(Vec::new()));
    let snap = shell.shell.state.snapshot.clone().expect("snapshot");
    shell.shell.state.editor.activate_tool(
        Box::new(RecordingTool {
            events: recorded.clone(),
        }),
        &snap,
    );
    shell.render_initial();

    let canvas_rect = shell.regions().canvas.expect("canvas region");
    let click = canvas_rect.center();

    // Stamp an event directly into InputRouter without a matching egui::Event in the next frame.
    let stale = egui::Event::PointerButton {
        pos: click,
        button: egui::PointerButton::Primary,
        pressed: true,
        modifiers: egui::Modifiers::NONE,
    };
    shell.shell.state.input.stamp_event(
        &stale,
        shell.shell.state.snapshot.clone(),
        shell.shell.state.editor.view.clone(),
        Some(canvas_rect),
        None,
    );
    assert!(shell.shell.state.input.has_stamped_events());

    // Next frame delivers only PointerMoved; the unmatched stale click must be dropped.
    shell.step_input(
        egui::Event::PointerMoved(click),
        Duration::from_millis(32),
    );

    assert!(
        !shell.shell.state.input.has_stamped_events(),
        "InputRouter must be empty after frame"
    );
    let events = recorded.lock().unwrap();
    assert!(
        !events
            .iter()
            .any(|(inp, _)| matches!(inp, Input::PointerDown { .. })),
        "unmatched pre-stamped click must not be replayed: {events:?}"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn keyboard_cursor_commands_reach_active_tool_and_clear_on_drop() {
    let (dir, pcb) = make_temp_board("kbd_cursor_wire");
    let mut shell = HeadlessShell::new(None, [800, 600]).unwrap();
    setup_board(&mut shell, &pcb);

    let recorded = Arc::new(Mutex::new(Vec::new()));
    let snap = shell.shell.state.snapshot.clone().unwrap();
    shell.shell.state.editor.activate_tool(
        Box::new(RecordingTool {
            events: recorded.clone(),
        }),
        &snap,
    );
    shell.render_initial();

    let dispatcher = shell.shell.state.handle.dispatcher().unwrap();
    let reg = dispatcher
        .as_any()
        .downcast_ref::<ticad_edit::registry::Registry>()
        .unwrap();
    let cursor_click = reg.cursor_click();
    let cursor_move = reg.cursor_move();
    assert!(cursor_click.has_handler());
    assert!(cursor_move.has_handler());

    let start_center = shell.shell.state.editor.view.center;
    let (step_x, _) = ticad_edit::kbd_cursor::grid_step_for_board(&snap.board);

    // First step right (pointer off-canvas) -> 1 grid step from center.
    shell
        .shell
        .state
        .send_command("cursor.right", ticad_engine::command::Params::new());
    let step1_pt = shell
        .shell
        .state
        .editor
        .cursor()
        .expect("editor cursor updated after first cursor.right")
        .snapped;
    assert_eq!(step1_pt.x, start_center.x + step_x);

    // Render a frame between steps (pointer off-canvas): cursor must survive and not reset.
    shell.render_frame(Duration::from_millis(16));
    assert_eq!(
        shell.shell.state.editor.cursor().map(|c| c.snapped),
        Some(step1_pt),
        "editor cursor must survive frame when pointer is off-canvas"
    );

    // Second step right -> must reach 2 grid steps from center.
    shell
        .shell
        .state
        .send_command("cursor.right", ticad_engine::command::Params::new());
    let step2_pt = shell
        .shell
        .state
        .editor
        .cursor()
        .expect("editor cursor updated after second cursor.right")
        .snapped;
    assert_eq!(
        step2_pt.x,
        start_center.x + 2 * step_x,
        "second cursor.right must build on first step across frames"
    );

    // Fast step right -> must pass shift=true to tool and step 10x.
    shell.render_frame(Duration::from_millis(32));
    shell.shell.state.send_command(
        "cursor.right",
        ticad_engine::command::Params::new().with("fast", ticad_engine::command::Value::Bool(true)),
    );
    let step_fast_pt = shell
        .shell
        .state
        .editor
        .cursor()
        .expect("editor cursor updated after fast cursor.right")
        .snapped;
    assert_eq!(
        step_fast_pt.x,
        start_center.x + (2 + ticad_edit::kbd_cursor::FAST_STEP_MULTIPLIER) * step_x
    );

    // Render a frame before cursor.click (pointer off-canvas): click must land at step_fast_pt,
    // not fall back to view.center.
    shell.render_frame(Duration::from_millis(48));
    shell
        .shell
        .state
        .send_command("cursor.click", ticad_engine::command::Params::new());

    let events = recorded.lock().unwrap();
    assert!(
        events.iter().any(|(inp, _)| matches!(
            inp,
            Input::PointerMove { point, modifiers } if *point == step_fast_pt && modifiers.shift
        )),
        "expected fast PointerMove at {step_fast_pt:?} with shift=true, got {events:?}"
    );
    assert!(
        events.iter().any(|(inp, _)| matches!(inp, Input::PointerDown { point, .. } if *point == step_fast_pt)),
        "expected PointerDown at {step_fast_pt:?}, got {events:?}"
    );
    assert!(
        events.iter().any(|(inp, _)| matches!(inp, Input::PointerUp { point, .. } if *point == step_fast_pt)),
        "expected PointerUp at {step_fast_pt:?}, got {events:?}"
    );
    drop(events);
    drop(dispatcher);

    drop(shell);
    assert!(
        !cursor_click.has_handler(),
        "cursor_click handler must be cleared when ShellState drops"
    );
    assert!(
        !cursor_move.has_handler(),
        "cursor_move handler must be cleared when ShellState drops"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn keyboard_cursor_steps_build_across_frames_with_resting_pointer() {
    let (dir, pcb) = make_temp_board("kbd_cursor_resting_ptr");
    let mut shell = HeadlessShell::new(None, [800, 600]).unwrap();
    setup_board(&mut shell, &pcb);

    let snap = shell.shell.state.snapshot.clone().unwrap();
    let (step_x, _) = ticad_edit::kbd_cursor::grid_step_for_board(&snap.board);
    shell.render_initial();

    // Move the pointer onto the canvas and let it rest there across frames.
    let hover = egui::pos2(300.0, 250.0);
    shell.step_inputs(
        vec![egui::Event::PointerMoved(hover)],
        Duration::from_millis(16),
    );
    let mouse_pt = shell
        .shell
        .state
        .editor
        .cursor()
        .expect("cursor set after PointerMoved on canvas")
        .snapped;

    // First keyboard step starts from the resting mouse position.
    shell
        .shell
        .state
        .send_command("cursor.right", ticad_engine::command::Params::new());
    let step1_pt = shell.shell.state.editor.cursor().unwrap().snapped;
    assert!(step1_pt.x > mouse_pt.x);

    // Render a frame with the pointer still resting on the canvas (no PointerMoved).
    shell.render_frame(Duration::from_millis(32));

    // Second keyboard step must build on step 1, not restart from the resting mouse position.
    shell
        .shell
        .state
        .send_command("cursor.right", ticad_engine::command::Params::new());
    let step2_pt = shell.shell.state.editor.cursor().unwrap().snapped;
    assert_eq!(step2_pt.x, step1_pt.x + step_x);

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn stroke_gesture_draws_in_progress_and_updates_status_bar() {
    let (dir, pcb) = make_temp_board("stroke_gesture_ui");
    let mut shell = HeadlessShell::new(None, [800, 600]).unwrap();
    setup_board(&mut shell, &pcb);

    // Bind "E-S" stroke in Canvas context to view.toggle_units.
    let pat = ticad_edit::gesture::StrokePattern::parse("E-S").unwrap();
    {
        let reg = shell
            .shell
            .state
            .handle
            .dispatcher()
            .and_then(|d| {
                d.as_any()
                    .downcast_ref::<ticad_edit::Registry>()
                    .map(|r| r.keymap())
            })
            .expect("keymap");
        reg.lock()
            .bind_gesture(Context::Canvas, pat, "view.toggle_units")
            .unwrap();
    }

    shell.render_initial();
    let canvas_rect = shell.shell.regions.canvas.expect("canvas rect");
    let p0 = canvas_rect.center() - egui::vec2(60.0, 40.0);
    let p1 = p0 + egui::vec2(90.0, 0.0);
    let p2 = p1 + egui::vec2(0.0, 80.0);

    let initial_units = shell.shell.state.status.units;

    // Press right button and drag along E: stroke is active and drawn in progress.
    shell.step_inputs(
        vec![
            egui::Event::PointerButton {
                pos: p0,
                button: egui::PointerButton::Secondary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            },
            egui::Event::PointerMoved(p1),
        ],
        Duration::from_millis(16),
    );
    assert!(shell.shell.state.gesture_recorder.is_active());
    assert!(shell.shell.state.gesture_recorder.points().len() >= 2);

    // Continue down along S and release: matched command runs and is named in status bar.
    shell.step_inputs(
        vec![
            egui::Event::PointerMoved(p2),
            egui::Event::PointerButton {
                pos: p2,
                button: egui::PointerButton::Secondary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            },
        ],
        Duration::from_millis(16),
    );
    assert!(!shell.shell.state.gesture_recorder.is_active());
    assert_ne!(shell.shell.state.status.units, initial_units);
    let msg = shell
        .shell
        .state
        .status
        .transient
        .as_ref()
        .map(|t| t.text.clone())
        .unwrap_or_default();
    assert!(
        msg.contains("E-S"),
        "status bar should name the matched pattern, got: {msg:?}"
    );

    // Unknown stroke ("W"): does nothing and says so in the status bar.
    let units_after_match = shell.shell.state.status.units;
    let q0 = canvas_rect.center() + egui::vec2(40.0, 0.0);
    let q1 = q0 - egui::vec2(90.0, 0.0);
    shell.step_inputs(
        vec![
            egui::Event::PointerButton {
                pos: q0,
                button: egui::PointerButton::Secondary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            },
            egui::Event::PointerMoved(q1),
            egui::Event::PointerButton {
                pos: q1,
                button: egui::PointerButton::Secondary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            },
        ],
        Duration::from_millis(16),
    );
    assert_eq!(shell.shell.state.status.units, units_after_match);
    let unknown_msg = shell
        .shell
        .state
        .status
        .transient
        .as_ref()
        .map(|t| t.text.clone())
        .unwrap_or_default();
    assert!(
        unknown_msg.contains("W"),
        "status bar should name the unknown gesture, got: {unknown_msg:?}"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn stroke_gesture_released_outside_canvas_finishes_and_pointer_gone_cancels() {
    let (dir, pcb) = make_temp_board("stroke_gesture_outside_release");
    let mut shell = HeadlessShell::new(None, [800, 600]).unwrap();
    setup_board(&mut shell, &pcb);

    // Bind "E" stroke in Canvas context to view.toggle_units.
    let pat = ticad_edit::gesture::StrokePattern::parse("E").unwrap();
    {
        let reg = shell
            .shell
            .state
            .handle
            .dispatcher()
            .and_then(|d| {
                d.as_any()
                    .downcast_ref::<ticad_edit::Registry>()
                    .map(|r| r.keymap())
            })
            .expect("keymap");
        reg.lock()
            .bind_gesture(Context::Canvas, pat, "view.toggle_units")
            .unwrap();
    }

    shell.render_initial();
    let canvas_rect = shell.shell.regions.canvas.expect("canvas rect");
    let start = canvas_rect.center();
    let outside = egui::pos2(canvas_rect.max.x + 80.0, start.y);
    assert!(!canvas_rect.contains(outside));

    let initial_units = shell.shell.state.status.units;

    // Frame 1: press right button on canvas and drag east.
    let mid = start + egui::vec2(60.0, 0.0);
    shell.step_inputs(
        vec![
            egui::Event::PointerButton {
                pos: start,
                button: egui::PointerButton::Secondary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            },
            egui::Event::PointerMoved(mid),
        ],
        Duration::from_millis(16),
    );
    assert!(shell.shell.state.gesture_recorder.is_active());

    // Frame 2: drag outside the canvas rect and release outside.
    shell.step_inputs(
        vec![
            egui::Event::PointerMoved(outside),
            egui::Event::PointerButton {
                pos: outside,
                button: egui::PointerButton::Secondary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            },
        ],
        Duration::from_millis(16),
    );
    assert!(
        !shell.shell.state.gesture_recorder.is_active(),
        "gesture recorder must not stay stuck after releasing outside canvas"
    );
    assert_ne!(shell.shell.state.status.units, initial_units);
    let msg = shell
        .shell
        .state
        .status
        .transient
        .as_ref()
        .map(|t| t.text.clone())
        .unwrap_or_default();
    assert!(
        msg.contains("E"),
        "status bar should report the finished gesture on outside release, got: {msg:?}"
    );

    // Press right button on canvas, drag, then emit PointerGone in the next frame: stroke cancels and says so.
    let p1 = start + egui::vec2(60.0, 0.0);
    shell.step_inputs(
        vec![
            egui::Event::PointerButton {
                pos: start,
                button: egui::PointerButton::Secondary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            },
            egui::Event::PointerMoved(p1),
        ],
        Duration::from_millis(16),
    );
    assert!(shell.shell.state.gesture_recorder.is_active());
    shell.step_inputs(vec![egui::Event::PointerGone], Duration::from_millis(16));
    assert!(
        !shell.shell.state.gesture_recorder.is_active(),
        "gesture recorder must cancel on PointerGone"
    );
    let cancel_msg = shell
        .shell
        .state
        .status
        .transient
        .as_ref()
        .map(|t| t.text.clone())
        .unwrap_or_default();
    assert!(
        !cancel_msg.is_empty(),
        "status bar should report gesture cancellation on PointerGone"
    );

    let _ = std::fs::remove_dir_all(&dir);
}
