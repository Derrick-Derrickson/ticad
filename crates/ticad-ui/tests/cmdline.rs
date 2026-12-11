use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use ticad_core::Snapshot;
use ticad_edit::tool::{Input, Tool, ToolStep};
use ticad_model::units::Point;
use ticad_ui::testkit::UiTestKit;

fn corpus_board() -> PathBuf {
    let root = std::env::var_os("TICAD_CORPUS")
        .map(PathBuf::from)
        .unwrap_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus"));
    root.join("boards/pic_programmer/pic_programmer.kicad_pcb")
}

fn key_press(key: egui::Key, modifiers: egui::Modifiers) -> egui::Event {
    egui::Event::Key {
        key,
        physical_key: Some(key),
        pressed: true,
        repeat: false,
        modifiers,
    }
}

fn type_text(kit: &mut UiTestKit, text: &str) {
    kit.feed_event(egui::Event::Text(text.to_owned()));
}

fn focus_cmdline(kit: &mut UiTestKit) {
    kit.click_by_name("Command line")
        .expect("focus command line input");
    kit.step_frames(2);
}

#[track_caller]
fn wait_for_rev_gt(kit: &mut UiTestKit, prev_rev: u64) -> u64 {
    for _ in 0..300 {
        kit.step_frames(2);
        if let Some(rev) = kit.shell().state.snapshot.as_ref().map(|s| s.rev)
            && rev > prev_rev
        {
            kit.settle();
            return rev;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    panic!("timed out waiting for board rev > {prev_rev}");
}

#[track_caller]
fn wait_for_console_widget_text(kit: &mut UiTestKit, needle: &str) {
    let bottom_dock = kit
        .regions()
        .bottom_dock
        .expect("bottom_dock region present");
    for _ in 0..300 {
        kit.step_frames(2);
        if kit.widget_tree().iter().any(|n| {
            n.name.as_deref().is_some_and(|name| name.contains(needle))
                && n.bounds.is_some_and(|b| bottom_dock.intersects(b))
        }) {
            kit.settle();
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    let names: Vec<_> = kit
        .widget_tree()
        .iter()
        .filter(|n| n.bounds.is_some_and(|b| bottom_dock.intersects(b)))
        .filter_map(|n| n.name.clone())
        .collect();
    panic!("timed out waiting for Console widget text {needle:?}; bottom_dock names={names:?}");
}

struct RecordingTool {
    points: Arc<Mutex<Vec<Point>>>,
}

impl Tool for RecordingTool {
    fn id(&self) -> &str {
        "test.record_points"
    }

    fn title(&self) -> &str {
        "Record Points"
    }

    fn on_input(&mut self, input: &Input, _snapshot: &Snapshot) -> ToolStep {
        if let Input::Point(pt) = input {
            self.points.lock().unwrap().push(*pt);
        }
        ToolStep::cont()
    }

    fn cancel(&mut self) -> ToolStep {
        ToolStep::cancel()
    }

    fn last_point(&self) -> Option<Point> {
        self.points.lock().unwrap().last().copied()
    }
}

// req: REQ_UI_199
#[test]
fn req_ui_199_command_line_accepts_commands_and_coordinates() {
    let mut kit =
        UiTestKit::with_corpus_board(&corpus_board(), [1400, 900]).expect("headless ui starts");
    kit.render_initial();

    // Command line region sits below bottom dock and above status bar (UIG-014).
    let regions = kit.shell().regions.clone();
    let cmd_rect = regions.command_line.expect("command_line region present");
    let status_rect = regions.status_bar.expect("status_bar region present");
    assert!(
        cmd_rect.bottom() <= status_rect.top() + 0.5,
        "command_line {cmd_rect:?} must sit above status_bar {status_rect:?}"
    );

    // 1. Tab completion of command names, layer names, net names, and reference names (UIG-082).
    focus_cmdline(&mut kit);
    type_text(&mut kit, "view.toggle_u");
    kit.feed_event(key_press(egui::Key::Tab, egui::Modifiers::NONE));
    kit.step_frames(2);
    assert_eq!(kit.shell().state.cmdline.buffer(), "view.toggle_units");

    // Enter runs the completed command; units toggle from Mm to Mil.
    let initial_units = kit.shell().state.status.units;
    kit.feed_event(key_press(egui::Key::Enter, egui::Modifiers::NONE));
    kit.step_frames(4);
    assert_ne!(
        kit.shell().state.status.units,
        initial_units,
        "Enter should execute view.toggle_units (buf={:?}, err={:?}, log={:?})",
        kit.shell().state.cmdline.buffer(),
        kit.shell().state.cmdline.inline_error(),
        kit.shell().state.log,
    );
    assert_eq!(kit.shell().state.cmdline.buffer(), "");

    // Layer completion (e.g. Edge.Cuts).
    type_text(&mut kit, "view.layer Edge");
    kit.feed_event(key_press(egui::Key::Tab, egui::Modifiers::NONE));
    kit.step_frames(2);
    assert_eq!(kit.shell().state.cmdline.buffer(), "view.layer Edge.Cuts");

    // Clear buffer via Escape and re-focus, then test reference completion (U3).
    kit.feed_event(key_press(egui::Key::Escape, egui::Modifiers::NONE));
    kit.step_frames(2);
    focus_cmdline(&mut kit);
    kit.shell_mut().state.cmdline.set_buffer("place.move U3");
    // Ensure a partial ref like "U" completes to a board footprint reference.
    kit.shell_mut().state.cmdline.set_buffer("place.move U");
    kit.feed_event(key_press(egui::Key::Tab, egui::Modifiers::NONE));
    kit.step_frames(2);
    let completed_ref = kit.shell().state.cmdline.buffer().to_owned();
    assert!(
        completed_ref.starts_with("place.move U") && completed_ref.len() > "place.move U".len(),
        "expected footprint reference completion, got {completed_ref:?}"
    );

    // Net name completion (e.g. GND).
    kit.shell_mut().state.cmdline.set_buffer("select.net GN");
    kit.feed_event(key_press(egui::Key::Tab, egui::Modifiers::NONE));
    kit.step_frames(2);
    assert_eq!(kit.shell().state.cmdline.buffer(), "select.net GND");

    // 2. History navigation with Up and Down (UIG-082).
    kit.shell_mut().state.cmdline.set_buffer("view.fit");
    kit.feed_event(key_press(egui::Key::Enter, egui::Modifiers::NONE));
    kit.step_frames(3);
    kit.feed_event(key_press(egui::Key::ArrowUp, egui::Modifiers::NONE));
    kit.step_frames(2);
    assert_eq!(kit.shell().state.cmdline.buffer(), "view.fit");
    kit.feed_event(key_press(egui::Key::ArrowUp, egui::Modifiers::NONE));
    kit.step_frames(2);
    assert_eq!(kit.shell().state.cmdline.buffer(), "view.toggle_units");
    kit.feed_event(key_press(egui::Key::ArrowDown, egui::Modifiers::NONE));
    kit.step_frames(2);
    assert_eq!(kit.shell().state.cmdline.buffer(), "view.fit");
    kit.feed_event(key_press(egui::Key::ArrowDown, egui::Modifiers::NONE));
    kit.step_frames(2);
    assert_eq!(kit.shell().state.cmdline.buffer(), "");

    // 3. Invalid command shows inline error below field and echoes to Console (UIG-082).
    assert!(kit.shell_mut().show_panel("console"));
    kit.step_frames(2);
    focus_cmdline(&mut kit);
    type_text(&mut kit, "no.such.command");
    kit.feed_event(key_press(egui::Key::Enter, egui::Modifiers::NONE));
    kit.step_frames(3);
    assert!(
        kit.shell().state.cmdline.inline_error().is_some(),
        "expected inline error for unknown command"
    );
    let disp = kit
        .shell()
        .state
        .handle
        .dispatcher()
        .expect("dispatcher");
    let echo = disp
        .as_any()
        .downcast_ref::<ticad_edit::Registry>()
        .expect("Registry")
        .console_echo();
    assert!(
        echo.entries()
            .iter()
            .any(|e| e.is_error && e.long_line == "no.such.command" && e.reply_text.contains("unknown command")),
        "expected unknown command error in console_echo: {:?}",
        echo.entries()
    );
    wait_for_console_widget_text(&mut kit, "unknown command");

    // Empty command line must not trap Tab focus (UIG-130).
    focus_cmdline(&mut kit);
    assert_eq!(
        kit.focused_node().and_then(|n| n.name),
        Some("Command line".to_owned())
    );
    kit.feed_event(key_press(egui::Key::Tab, egui::Modifiers::NONE));
    kit.step_frames(2);
    assert_ne!(
        kit.focused_node().and_then(|n| n.name).as_deref(),
        Some("Command line"),
        "Tab on empty command line must move focus out"
    );

    // 4. While a tool is active, typed coordinates (absolute, relative, polar) feed the tool (UIG-083).
    // Relative coordinate before any point is picked fails and echoes both inline and to Console.
    let recorded = Arc::new(Mutex::new(Vec::new()));
    let snap = kit.shell().state.snapshot.clone().expect("board snapshot");
    kit.shell_mut().state.editor.activate_tool(
        Box::new(RecordingTool {
            points: Arc::clone(&recorded),
        }),
        &snap,
    );
    focus_cmdline(&mut kit);
    type_text(&mut kit, "+5mm,-2mm");
    kit.feed_event(key_press(egui::Key::Enter, egui::Modifiers::NONE));
    kit.step_frames(2);
    let coord_err = kit
        .shell()
        .state
        .cmdline
        .inline_error()
        .expect("expected inline error for relative coord without prior point")
        .to_owned();
    assert!(
        echo.entries()
            .iter()
            .any(|e| e.is_error && e.long_line == "+5mm,-2mm" && e.reply_text == coord_err),
        "expected typed coordinate error in console_echo: {:?}",
        echo.entries()
    );

    // Clear buffer and enter absolute, relative, and polar coordinates.
    kit.shell_mut().state.cmdline.set_buffer("");
    focus_cmdline(&mut kit);
    type_text(&mut kit, "10mm,20mm");
    kit.feed_event(key_press(egui::Key::Enter, egui::Modifiers::NONE));
    kit.step_frames(2);
    type_text(&mut kit, "+5mm,-2mm");
    kit.feed_event(key_press(egui::Key::Enter, egui::Modifiers::NONE));
    kit.step_frames(2);
    type_text(&mut kit, "10mm<0deg");
    kit.feed_event(key_press(egui::Key::Enter, egui::Modifiers::NONE));
    kit.step_frames(2);

    let pts = recorded.lock().unwrap().clone();
    assert_eq!(pts.len(), 3, "expected 3 points delivered to active tool");
    assert_eq!(pts[1].x - pts[0].x, 5_000_000, "relative dx should be +5mm");
    assert_eq!(
        (pts[1].y - pts[0].y).abs(),
        2_000_000,
        "relative |dy| should be 2mm"
    );
    assert_eq!(pts[2].x - pts[1].x, 10_000_000, "polar dx at 0deg should be +10mm");
    assert_eq!(pts[2].y - pts[1].y, 0, "polar dy at 0deg should be 0");
}

// req: REQ_UI_279
#[test]
fn req_ui_279_tl_line_runs_on_enter() {
    let mut kit =
        UiTestKit::with_corpus_board(&corpus_board(), [1400, 900]).expect("headless ui starts");
    kit.render_initial();
    assert!(kit.shell_mut().show_panel("console"));
    kit.step_frames(2);

    let prev_rev = kit
        .shell()
        .state
        .snapshot
        .as_ref()
        .expect("board snapshot")
        .rev;

    // Run a mutating tl short-form line via Enter in the command line.
    focus_cmdline(&mut kit);
    type_text(&mut kit, "mv U3 130,60");
    kit.feed_event(key_press(egui::Key::Enter, egui::Modifiers::NONE));
    wait_for_rev_gt(&mut kit, prev_rev);

    let ui_board_text = kit
        .shell()
        .state
        .handle
        .query(|e| e.session.as_ref().map(|s| s.to_kicad_string()))
        .flatten()
        .expect("board text from UI engine");

    // Run the exact same tl line via ticad_dsl::exec_line (same engine path as `ticad exec`).
    let mut ref_engine = ticad_dsl::front_end_engine();
    let dir = std::env::temp_dir().join(format!("ticad-cmdline-ref-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temp dir");
    let ref_pcb = dir.join("board.kicad_pcb");
    std::fs::copy(corpus_board(), &ref_pcb).expect("copy corpus board");
    let open_cmd = format!("board.open path=\"{}\"", ref_pcb.display());
    let open_res = ticad_dsl::exec_line(&mut ref_engine, &open_cmd).expect("open ref board");
    assert!(!open_res.reply.is_error, "open failed: {}", open_res.reply.text);

    let exec_res = ticad_dsl::exec_line(&mut ref_engine, "mv U3 130,60").expect("exec tl line");
    assert!(!exec_res.reply.is_error, "exec failed: {}", exec_res.reply.text);
    let ref_board_text = ref_engine
        .session
        .as_ref()
        .map(|s| s.to_kicad_string())
        .expect("ref board text");
    let _ = std::fs::remove_dir_all(&dir);

    assert_eq!(
        ui_board_text, ref_board_text,
        "command line tl execution must match ticad exec identically"
    );
    wait_for_console_widget_text(&mut kit, "place.move U3 130 60");
}
