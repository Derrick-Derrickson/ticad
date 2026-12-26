use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use std::time::Duration;
use ticad_core::jobs::JobClass;
use ticad_core::Snapshot;
use ticad_edit::tool::{Input, Overlay, Tool, ToolStep};
use ticad_model::numeric::LengthUnit;
use ticad_model::units::{mm_f64, Point};
use ticad_ui::app::HeadlessShell;
use ticad_ui::status::{JobProgress, Message, MessageBarEvent, MessageSeverity, StatusBarEvent};

static LOCALE_LOCK: std::sync::RwLock<()> = std::sync::RwLock::new(());

struct StubRouteTool;

impl Tool for StubRouteTool {
    fn id(&self) -> &str {
        "route.stub"
    }

    fn title(&self) -> &str {
        "Route"
    }

    fn on_input(&mut self, _input: &Input, _snapshot: &Snapshot) -> ToolStep {
        ToolStep::default()
    }

    fn preview(&self) -> Overlay {
        Overlay::default()
    }
}

// Infrastructure test, no requirement (T2.006: message bar shows info/warning/error with actions and dismisses non-modally).
#[test]
fn message_bar_shows_and_dismisses() {
    let _locale_guard = LOCALE_LOCK.read().unwrap_or_else(|e| e.into_inner());
    let mut shell = HeadlessShell::new(None, [1024, 640]).expect("headless shell starts");
    shell.render_initial();
    // Without a GPU (CI's lavapipe) the software-renderer notice is showing; this test is about the bar itself, so start from an empty one.
    shell
        .shell
        .state
        .messages
        .dismiss_key(ticad_ui::sw_notice::KEY_SOFTWARE_RENDERER);
    assert!(shell.shell.state.messages.is_empty());

    let info_id = shell.shell.state.notify(
        Message::info("Zone fills are out of date.")
            .with_key("zones-outdated")
            .with_action("fill_zones", "Fill All Zones"),
    );
    let warn_id = shell.shell.state.notify(
        Message::warning("Board file changed on disk.")
            .with_action("reload_board", "Reload"),
    );
    let err_id = shell.shell.state.notify(
        Message::error("Could not open DRC rules: file not found."),
    );

    assert_eq!(shell.shell.state.messages.len(), 3);
    assert_eq!(
        shell.shell.state.messages.messages()[0].severity,
        MessageSeverity::Info
    );
    assert_eq!(
        shell.shell.state.messages.messages()[1].severity,
        MessageSeverity::Warning
    );
    assert_eq!(
        shell.shell.state.messages.messages()[2].severity,
        MessageSeverity::Error
    );

    // Render a frame and verify the message bar text and action button appear without modal dialogs.
    shell.step_input(
        egui::Event::PointerMoved(egui::pos2(10.0, 10.0)),
        Duration::from_millis(100),
    );
    let texts = shell.visible_strings().join("\n");
    assert!(
        texts.contains("Zone fills are out of date."),
        "info message missing from visible strings: {texts}"
    );
    assert!(
        texts.contains("Fill All Zones"),
        "action button missing from visible strings: {texts}"
    );
    assert!(
        texts.contains("Board file changed on disk."),
        "warning message missing from visible strings: {texts}"
    );
    assert!(
        texts.contains("Could not open DRC rules: file not found."),
        "error message missing from visible strings: {texts}"
    );

    // Dismissing by key or id removes the message and updates the next rendered frame.
    assert!(shell.shell.state.messages.dismiss_key("zones-outdated"));
    assert_eq!(shell.shell.state.messages.len(), 2);
    assert!(shell.shell.state.messages.dismiss(warn_id));
    assert!(shell.shell.state.messages.dismiss(err_id));
    assert!(!shell.shell.state.messages.dismiss(info_id));
    assert!(shell.shell.state.messages.is_empty());

    shell.step_input(
        egui::Event::PointerMoved(egui::pos2(12.0, 12.0)),
        Duration::from_millis(120),
    );
    let after_dismiss = shell.visible_strings().join("\n");
    assert!(!after_dismiss.contains("Zone fills are out of date."));
    assert!(!after_dismiss.contains("Board file changed on disk."));
    assert!(!after_dismiss.contains("Could not open DRC rules: file not found."));
}

// Infrastructure test, no requirement (T2.006: status bar fields update from editor state and background jobs).
#[test]
fn status_fields_update_from_editor_state() {
    let _locale_guard = LOCALE_LOCK.read().unwrap_or_else(|e| e.into_inner());
    let mut shell =
        HeadlessShell::new_with_private_jobs(None, [1280, 720]).expect("headless shell starts");
    shell.render_initial();

    // Activate a tool in EditorState and update status fields from it.
    let snap = Snapshot::new(0, std::sync::Arc::new(ticad_model::Board::default()));
    shell
        .shell
        .state
        .editor
        .activate_tool(Box::new(StubRouteTool), &snap);
    shell.shell.state.status.update_from_editor(
        &shell.shell.state.editor,
        Some(Point::new(mm_f64(12.0), mm_f64(-4.0))),
        Some(mm_f64(1.0)),
        Some(150.0),
        Some("F.Cu"),
        LengthUnit::Mm,
    );
    shell.shell.state.status.set_jobs(vec![JobProgress {
        key: "drc".to_owned(),
        title: "Running DRC".to_owned(),
        progress: Some((3, 10)),
        cancelled: false,
    }]);

    shell.step_input(
        egui::Event::PointerMoved(egui::pos2(20.0, 20.0)),
        Duration::from_millis(100),
    );
    let texts = shell.visible_strings().join("\n");
    assert!(texts.contains("12.0000 mm"), "cursor X missing: {texts}");
    assert!(texts.contains("-4.0000 mm"), "cursor Y missing: {texts}");
    assert!(texts.contains("F.Cu"), "active layer missing: {texts}");
    assert!(texts.contains("1.0000 mm"), "grid missing: {texts}");
    assert!(
        shell.visible_strings().iter().any(|s| s == "mm"),
        "units cell missing: {texts}"
    );
    assert!(texts.contains("Route"), "active tool/mode missing: {texts}");
    assert!(texts.contains("Running DRC"), "job progress missing: {texts}");

    // Switching units to mil and popping the tool updates the status bar on the next frame.
    shell.shell.state.editor.pop_tool(&snap);
    shell.shell.state.status.update_from_editor(
        &shell.shell.state.editor,
        Some(Point::new(mm_f64(25.4), mm_f64(0.0))),
        Some(mm_f64(1.0)),
        Some(100.0),
        Some("B.Cu"),
        LengthUnit::Mil,
    );
    shell.shell.state.status.set_jobs(Vec::new());

    shell.step_input(
        egui::Event::PointerMoved(egui::pos2(22.0, 22.0)),
        Duration::from_millis(120),
    );
    let updated = shell.visible_strings().join("\n");
    assert!(
        shell.visible_strings().iter().any(|s| s == "mil"),
        "updated units cell missing: {updated}"
    );
    assert!(updated.contains("B.Cu"), "updated layer missing: {updated}");
    assert!(updated.contains("Select"), "default mode missing: {updated}");
    assert!(!updated.contains("Running DRC"), "cleared job still shown: {updated}");
}

fn click_at(shell: &mut HeadlessShell, pos: egui::Pos2, t_ms: u64) {
    shell.step_input(egui::Event::PointerMoved(pos), Duration::from_millis(t_ms));
    shell.step_input(
        egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: egui::Modifiers::NONE,
        },
        Duration::from_millis(t_ms + 16),
    );
    shell.step_input(
        egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        },
        Duration::from_millis(t_ms + 32),
    );
}

// Infrastructure test, no requirement (T2.006: clicking message bar action and status bar Cancel delivers events and cancels job).
#[test]
fn message_action_and_job_cancel_deliver_events() {
    let _locale_guard = LOCALE_LOCK.read().unwrap_or_else(|e| e.into_inner());
    let mut shell =
        HeadlessShell::new_with_private_jobs(None, [1280, 720]).expect("headless shell starts");
    shell.render_initial();

    // 1. Post a message with an action button and click it in HeadlessShell.
    let msg_id = shell.shell.state.notify(
        Message::info("Zone fills are out of date.")
            .with_action("fill_zones", "Fill All Zones"),
    );

    // 2. Spawn a real background job on the engine's Jobs scheduler and sync the status bar.
    let observed_cancel = Arc::new(AtomicBool::new(false));
    let observed_cancel_bg = observed_cancel.clone();
    let (started_tx, started_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel::<()>();
    let job_handle = shell.shell.state.jobs().spawn_titled(
        JobClass::Foreground,
        "drc.test",
        "Running DRC",
        move |ctx| {
            let _ = started_tx.send(());
            let _ = release_rx.recv_timeout(Duration::from_secs(5));
            observed_cancel_bg.store(ctx.cancelled(), Ordering::Release);
        },
    );
    started_rx
        .recv_timeout(Duration::from_secs(2))
        .expect("background job started");
    shell
        .shell
        .state
        .status
        .sync_from_jobs(&shell.shell.state.jobs().list());

    // Render one frame so both buttons are laid out and visible.
    shell.step_input(
        egui::Event::PointerMoved(egui::pos2(10.0, 10.0)),
        Duration::from_millis(100),
    );

    let action_rect = shell
        .find_text_rect("Fill All Zones")
        .expect("action button rect present");
    click_at(&mut shell, action_rect.center(), 120);

    let msg_events = shell.shell.state.drain_message_events();
    assert_eq!(
        msg_events,
        vec![MessageBarEvent::Action {
            id: msg_id,
            action_id: "fill_zones".to_owned(),
        }]
    );
    assert!(shell.shell.state.drain_message_events().is_empty());

    let cancel_rect = shell
        .find_text_rect("Cancel")
        .expect("Cancel button rect present");
    click_at(&mut shell, cancel_rect.center(), 200);

    let status_events = shell.shell.state.drain_status_events();
    assert_eq!(
        status_events,
        vec![StatusBarEvent::CancelJob {
            key: "drc.test".to_owned(),
        }]
    );

    let _ = release_tx.send(());
    let _ = job_handle.recv_timeout(Duration::from_secs(2));
    assert!(
        observed_cancel.load(Ordering::Acquire),
        "Jobs::cancel was not propagated to the running job"
    );
}

// Infrastructure test, no requirement (T2.006 / UIG-015: status bar fields do not shift when delta appears).
#[test]
fn status_fields_do_not_shift_when_delta_appears() {
    let _locale_guard = LOCALE_LOCK.read().unwrap_or_else(|e| e.into_inner());
    let mut shell = HeadlessShell::new(None, [1280, 720]).expect("headless shell starts");
    shell.render_initial();

    shell.shell.state.status.delta = None;
    shell.step_input(
        egui::Event::PointerMoved(egui::pos2(10.0, 10.0)),
        Duration::from_millis(100),
    );
    let grid_before = shell
        .find_text_rect("Grid: Off")
        .expect("grid label without delta");

    shell.shell.state.status.delta = Some(Point::new(mm_f64(1.5), mm_f64(-2.0)));
    shell.step_input(
        egui::Event::PointerMoved(egui::pos2(12.0, 12.0)),
        Duration::from_millis(120),
    );
    let grid_after = shell
        .find_text_rect("Grid: Off")
        .expect("grid label with delta");

    assert!(
        (grid_before.min.x - grid_after.min.x).abs() < 0.5,
        "grid cell shifted when delta appeared: before={} after={}",
        grid_before.min.x,
        grid_after.min.x
    );

    // Transient message must not drop the delta reservation or shift cells either (UIG-015).
    shell.shell.state.status.delta = None;
    shell.shell.state.status.set_transient("Transient status message");
    shell.step_input(
        egui::Event::PointerMoved(egui::pos2(14.0, 14.0)),
        Duration::from_millis(140),
    );
    let grid_transient = shell
        .find_text_rect("Grid: Off")
        .expect("grid label with transient and no delta");
    assert!(
        (grid_before.min.x - grid_transient.min.x).abs() < 0.5,
        "grid cell shifted when transient message appeared: before={} transient={}",
        grid_before.min.x,
        grid_transient.min.x
    );
}

// Infrastructure test, no requirement (T2.006: transient message schedules wake and clears without input).
#[test]
fn transient_message_clears_without_input_when_ttl_expires() {
    let _locale_guard = LOCALE_LOCK.read().unwrap_or_else(|e| e.into_inner());
    let mut shell =
        HeadlessShell::new_with_private_jobs(None, [1280, 720]).expect("headless shell starts");
    shell.render_initial();

    shell
        .shell
        .state
        .status
        .set_transient_for("DRC complete", Duration::from_secs(2));
    shell.step_input(
        egui::Event::PointerMoved(egui::pos2(10.0, 10.0)),
        Duration::from_millis(100),
    );
    // Drain any immediate egui layout/hover settle frames before entering idle wait.
    let mut t_ms = 116;
    while shell.next_repaint().is_none() && t_ms < 200 {
        if !shell.step_idle(Duration::from_millis(t_ms)) {
            break;
        }
        t_ms += 16;
    }
    assert!(
        shell.visible_strings().iter().any(|s| s == "DRC complete"),
        "transient message missing after input frame: {:?}",
        shell.visible_strings()
    );
    assert!(
        shell.next_repaint().is_some(),
        "shell did not schedule a repaint for transient message expiry"
    );
    assert!(
        !shell.step_idle(Duration::from_millis(t_ms + 5)),
        "idle shell should not redraw before transient expiry"
    );

    std::thread::sleep(Duration::from_millis(2050));
    assert!(
        shell.step_idle(Duration::from_millis(t_ms + 2060)),
        "idle shell should redraw once transient expiry deadline arrives"
    );
    assert!(
        !shell.visible_strings().iter().any(|s| s == "DRC complete"),
        "transient message should clear without input after TTL: {:?}",
        shell.visible_strings()
    );
    assert!(
        shell.next_repaint().is_none(),
        "no further repaint should be scheduled after transient clears"
    );
}

// Infrastructure test, no requirement (T2.006 / UIG-110: default status bar auto-syncs background jobs).
#[test]
fn status_bar_auto_syncs_background_jobs() {
    let _locale_guard = LOCALE_LOCK.read().unwrap_or_else(|e| e.into_inner());
    let mut shell =
        HeadlessShell::new_with_private_jobs(None, [1280, 720]).expect("headless shell starts");
    shell.render_initial();

    let (started_tx, started_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel::<()>();
    let job_handle = shell.shell.state.jobs().spawn_titled(
        JobClass::Foreground,
        "fill.auto",
        "Filling Zones",
        move |_ctx| {
            let _ = started_tx.send(());
            let _ = release_rx.recv_timeout(Duration::from_secs(5));
        },
    );
    started_rx
        .recv_timeout(Duration::from_secs(2))
        .expect("background job started");

    // Without calling sync_from_jobs manually, the default status bar shows the job and Cancel button.
    shell.step_input(
        egui::Event::PointerMoved(egui::pos2(10.0, 10.0)),
        Duration::from_millis(100),
    );
    // Drain any immediate egui layout/hover settle frames before checking the 250 ms poll schedule.
    let mut t_ms = 116;
    while shell.next_repaint().is_none() && t_ms < 200 {
        if !shell.step_idle(Duration::from_millis(t_ms)) {
            break;
        }
        t_ms += 16;
    }
    let texts = shell.visible_strings().join("\n");
    assert!(
        texts.contains("Filling Zones"),
        "auto-synced job missing from status bar: {texts}"
    );
    assert!(
        shell.find_text_rect("Cancel").is_some(),
        "Cancel button missing for auto-synced job: {texts}"
    );
    assert!(
        shell.next_repaint().is_some(),
        "shell should schedule a repaint while background jobs are listed"
    );

    let _ = release_tx.send(());
    let _ = job_handle.recv_timeout(Duration::from_secs(2));

    // Wait past the 250 ms job-poll interval and verify an idle frame clears the finished job without input.
    std::thread::sleep(Duration::from_millis(270));
    assert!(
        shell.step_idle(Duration::from_millis(t_ms + 280)),
        "idle shell should redraw to poll and clear finished jobs"
    );
    let after = shell.visible_strings().join("\n");
    assert!(
        !after.contains("Filling Zones"),
        "finished job should clear automatically without input: {after}"
    );
    assert!(
        shell.next_repaint().is_none(),
        "no further job-poll repaint should be scheduled after all jobs finish"
    );
}

// Infrastructure test, no requirement (T2.454: status bar displays formatted recovery journal size).
#[test]
fn status_bar_shows_journal_size_when_set() {
    let _locale_guard = LOCALE_LOCK.read().unwrap_or_else(|e| e.into_inner());
    let mut shell = HeadlessShell::new(None, [1024, 640]).expect("headless shell starts");
    shell.render_initial();

    shell.shell.state.status.journal_bytes = Some(1536);
    shell.step_input(
        egui::Event::PointerMoved(egui::pos2(20.0, 20.0)),
        Duration::from_millis(50),
    );
    let texts = shell.visible_strings().join("\n");
    assert!(
        texts.contains("Journal: 1.5 KB"),
        "expected formatted journal size in status bar: {texts}"
    );
}

// REQ_RUL_172: status bar displays the active online DRC mode set via `drc.online_mode`.
#[test]
fn status_bar_reflects_drc_online_mode_command() {
    let _locale_guard = LOCALE_LOCK.read().unwrap_or_else(|e| e.into_inner());
    let mut shell = HeadlessShell::new(None, [1280, 720]).expect("headless shell starts");
    shell.render_initial();

    let initial = shell.visible_strings().join("\n");
    assert!(
        initial.contains("DRC: Highlight"),
        "expected default DRC: Highlight in status bar: {initial}"
    );

    shell.shell.state.send_command(
        "drc.online_mode",
        ticad_engine::command::Params::new().text("mode", "block"),
    );
    let mut t_ms = 50;
    for _ in 0..10 {
        shell.step_input(
            egui::Event::PointerMoved(egui::pos2(20.0, 20.0)),
            Duration::from_millis(t_ms),
        );
        t_ms += 20;
        if shell
            .visible_strings()
            .iter()
            .any(|s| s.contains("DRC: Block"))
        {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    let after_block = shell.visible_strings().join("\n");
    assert!(
        after_block.contains("DRC: Block"),
        "expected DRC: Block in status bar after drc.online_mode block: {after_block}"
    );

    shell.shell.state.send_command(
        "drc.online_mode",
        ticad_engine::command::Params::new().text("mode", "ignore"),
    );
    for _ in 0..10 {
        shell.step_input(
            egui::Event::PointerMoved(egui::pos2(22.0, 20.0)),
            Duration::from_millis(t_ms),
        );
        t_ms += 20;
        if shell
            .visible_strings()
            .iter()
            .any(|s| s.contains("DRC: Ignore"))
        {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    let after_ignore = shell.visible_strings().join("\n");
    assert!(
        after_ignore.contains("DRC: Ignore"),
        "expected DRC: Ignore in status bar after drc.online_mode ignore: {after_ignore}"
    );
}

#[test]
fn status_bar_grid_updates_in_same_frame() {
    let _locale_guard = LOCALE_LOCK.read().unwrap_or_else(|e| e.into_inner());
    let dir = std::env::temp_dir().join(format!("ticad_status_grid_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let board_path = dir.join("board.kicad_pcb");
    std::fs::write(
        &board_path,
        "(kicad_pcb (version 20240108) (generator \"pcbnew\") (general (thickness 1.6)) (layers (0 \"F.Cu\" signal)) (setup (pad_to_mask_clearance 0)) (net 0 \"\"))",
    )
    .unwrap();

    let mut shell = HeadlessShell::new(Some(board_path), [1280, 720]).expect("headless shell starts");
    shell.render_initial();

    let initial = shell.visible_strings().join("\n");
    assert!(
        initial.contains("1.0000 mm"),
        "expected default 1.0000 mm grid in status bar: {initial}"
    );

    shell.shell.state.send_command(
        "grid.add",
        ticad_engine::command::Params::new()
            .text("name", "fine")
            .with("x", ticad_engine::command::Value::Length(250_000))
            .with("y", ticad_engine::command::Value::Length(250_000)),
    );
    shell.shell.state.send_command("grid.next", ticad_engine::command::Params::new());

    let mut t_ms = 50;
    for _ in 0..20 {
        shell.step_input(
            egui::Event::PointerMoved(egui::pos2(20.0, 20.0)),
            Duration::from_millis(t_ms),
        );
        t_ms += 20;
        if shell.visible_strings().iter().any(|s| s.contains("0.2500 mm")) {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    let updated = shell.visible_strings().join("\n");
    drop(shell);
    let _ = std::fs::remove_dir_all(&dir);
    assert!(
        updated.contains("0.2500 mm"),
        "expected 0.2500 mm grid in status bar after grid.next: {updated}"
    );
}

// Infrastructure test, no requirement (UIG-015: background job progress gives way before a field).
// On a slow runner a superseded pipeline job from opening the board is still winding down
// beside the one that replaced it.
#[test]
fn status_bar_fields_stay_while_a_job_is_listed_at_large_font() {
    let _locale_guard = LOCALE_LOCK.read().unwrap_or_else(|e| e.into_inner());
    let dir = std::env::temp_dir().join(format!("ticad_status_job_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let board_path = dir.join("board.kicad_pcb");
    std::fs::write(
        &board_path,
        "(kicad_pcb (version 20240108) (generator \"pcbnew\") (general (thickness 1.6)) (layers (0 \"F.Cu\" signal) (44 \"Edge.Cuts\" user)) (setup (pad_to_mask_clearance 0)) (net 0 \"\") (gr_rect (start 0 0) (end 60 40) (stroke (width 0.1)) (layer \"Edge.Cuts\") (uuid \"edge-1\")))",
    )
    .unwrap();

    let mut shell = HeadlessShell::new_with_private_jobs(Some(board_path), [1280, 720])
        .expect("headless shell starts");
    shell.render_initial();

    // Hold both jobs across the frames instead of relying on the machine being slow.
    let (started_tx, started_rx) = std::sync::mpsc::channel();
    let (release_tx, release_rx) = std::sync::mpsc::channel::<()>();
    let superseded = shell.shell.state.jobs().spawn_titled(
        JobClass::Pipeline,
        "test.held",
        "zones.stale",
        move |_| {
            let _ = started_tx.send(());
            let _ = release_rx.recv_timeout(Duration::from_secs(20));
        },
    );
    started_rx.recv_timeout(Duration::from_secs(10)).expect("job starts");
    let (finish_tx, finish_rx) = std::sync::mpsc::channel::<()>();
    let replacement = shell.shell.state.jobs().spawn_titled(
        JobClass::Pipeline,
        "test.held",
        "zones.stale",
        move |_| {
            let _ = finish_rx.recv_timeout(Duration::from_secs(20));
        },
    );

    let mode = shell.shell.state.ui_tokens.mode;
    shell.shell.state.ui_tokens = ticad_ui::tokens::Tokens::for_theme(mode).with_font_scale(1.5);
    shell
        .shell
        .state
        .send_command("view.zoom", ticad_engine::command::Params::new().text("level", "3200%"));
    shell.step_input(
        egui::Event::PointerMoved(egui::pos2(20.0, 20.0)),
        Duration::from_millis(50),
    );
    // Hiding the grid gives the grid field its longest label.
    shell
        .shell
        .state
        .send_command("view.grid", ticad_engine::command::Params::new().text("state", "off"));
    shell.step_input(
        egui::Event::PointerMoved(egui::pos2(22.0, 22.0)),
        Duration::from_millis(70),
    );

    let texts: Vec<String> = shell.visible_strings().iter().map(ToString::to_string).collect();
    let cancel = shell.find_text_rect("Cancel");
    let _ = release_tx.send(());
    let _ = finish_tx.send(());
    // A superseded job delivers nothing: its handle closes once it has ended.
    let _ = superseded.recv_timeout(Duration::from_secs(10));
    let _ = replacement.recv_timeout(Duration::from_secs(10));
    drop(shell);
    let _ = std::fs::remove_dir_all(&dir);

    assert!(cancel.is_some(), "job progress lost its Cancel button: {texts:?}");
    for field in ["X:", "Grid: 1.0000 mm (hidden)", "3200 %", "F.Cu", "mm", "Select"] {
        assert!(
            texts.iter().any(|s| s.contains(field)),
            "expected {field:?} in status bar: {texts:?}"
        );
    }
}

// Infrastructure test, no requirement (T2.588: grid and zoom cells are sized from their longest formatted value at the current scale and never truncate).
#[test]
fn status_bar_fields_not_truncated() {
    let _locale_guard = LOCALE_LOCK.read().unwrap_or_else(|e| e.into_inner());
    let dir = std::env::temp_dir().join(format!("ticad_status_trunc_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let board_path = dir.join("board.kicad_pcb");
    std::fs::write(
        &board_path,
        "(kicad_pcb (version 20240108) (generator \"pcbnew\") (general (thickness 1.6)) (layers (0 \"F.Cu\" signal) (44 \"Edge.Cuts\" user)) (setup (pad_to_mask_clearance 0)) (net 0 \"\") (gr_rect (start 0 0) (end 60 40) (stroke (width 0.1)) (layer \"Edge.Cuts\") (uuid \"edge-1\")))",
    )
    .unwrap();

    let mut shell = HeadlessShell::new(Some(board_path), [1280, 720]).expect("headless shell starts");
    shell.render_initial();

    let assert_not_truncated = |shell: &HeadlessShell, text: &str| {
        let tokens = &shell.shell.state.ui_tokens;
        let status_mono = egui::FontId::new(tokens.text_small.size, egui::FontFamily::Monospace);
        let needed_w = shell.egui_ctx().fonts_mut(|f| {
            f.layout_no_wrap(text.to_owned(), status_mono, tokens.fg_text)
                .size()
                .x
        });
        let rect = shell
            .find_text_rect(text)
            .unwrap_or_else(|| panic!("expected '{text}' in status bar: {:?}", shell.visible_strings()));
        assert!(
            rect.width() + 5.0 >= needed_w,
            "status bar cell for '{text}' truncated: rect_w={:.2} < needed_w={needed_w:.2}",
            rect.width()
        );
    };

    assert_not_truncated(&shell, "Grid: 1.0000 mm");
    let zoom_initial = format!(
        "{:.0} %",
        ticad_edit::view_zoom::zoom_percent(&shell.shell.state.editor.view)
    );
    assert_not_truncated(&shell, &zoom_initial);

    // Also test at a larger font scale and with large zoom.
    let mode = shell.shell.state.ui_tokens.mode;
    let scaled_tokens = ticad_ui::tokens::Tokens::for_theme(mode).with_font_scale(1.5);
    let scaled_mono_size = scaled_tokens.text_mono.size;
    shell.shell.state.ui_tokens = scaled_tokens;
    shell
        .shell
        .state
        .send_command("view.zoom", ticad_engine::command::Params::new().text("level", "3200%"));
    shell.step_input(
        egui::Event::PointerMoved(egui::pos2(20.0, 20.0)),
        Duration::from_millis(50),
    );
    assert!(
        (shell.shell.state.ui_tokens.text_mono.size - scaled_mono_size).abs() < 1e-4,
        "ShellState rebuilt ui_tokens from prefs on the next frame: got {}, expected {scaled_mono_size}",
        shell.shell.state.ui_tokens.text_mono.size
    );

    assert_not_truncated(&shell, "Grid: 1.0000 mm");
    assert_not_truncated(&shell, "3200 %");

    // Hide the grid ("(hidden)") and verify that label also fits without truncation.
    shell
        .shell
        .state
        .send_command("view.grid", ticad_engine::command::Params::new().text("state", "off"));
    shell.step_input(
        egui::Event::PointerMoved(egui::pos2(22.0, 22.0)),
        Duration::from_millis(70),
    );
    assert_not_truncated(&shell, "Grid: 1.0000 mm (hidden)");
    assert_not_truncated(&shell, "3200 %");

    drop(shell);
    let _ = std::fs::remove_dir_all(&dir);
}

// Infrastructure test, no requirement (T2.588: status bar zoom cell matches zoom_percent(&view) in full).
#[test]
fn status_zoom_matches_view() {
    let _locale_guard = LOCALE_LOCK.read().unwrap_or_else(|e| e.into_inner());
    let dir = std::env::temp_dir().join(format!("ticad_status_zoom_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let board_path = dir.join("board.kicad_pcb");
    std::fs::write(
        &board_path,
        "(kicad_pcb (version 20240108) (generator \"pcbnew\") (general (thickness 1.6)) (layers (0 \"F.Cu\" signal)) (setup (pad_to_mask_clearance 0)) (net 0 \"\"))",
    )
    .unwrap();

    let mut shell = HeadlessShell::new(Some(board_path), [1280, 720]).expect("headless shell starts");
    shell.render_initial();

    let expected_initial = format!(
        "{:.0} %",
        ticad_edit::view_zoom::zoom_percent(&shell.shell.state.editor.view)
    );
    let initial = shell.visible_strings();
    assert!(
        initial.iter().any(|s| s == &expected_initial),
        "expected initial zoom '{expected_initial}' in status bar: {initial:?}"
    );

    shell
        .shell
        .state
        .send_command("view.zoom", ticad_engine::command::Params::new().text("level", "200%"));
    shell.step_input(
        egui::Event::PointerMoved(egui::pos2(20.0, 20.0)),
        Duration::from_millis(50),
    );
    let expected_after = format!(
        "{:.0} %",
        ticad_edit::view_zoom::zoom_percent(&shell.shell.state.editor.view)
    );
    assert_eq!(expected_after, "200 %");
    let after = shell.visible_strings().to_vec();
    drop(shell);
    let _ = std::fs::remove_dir_all(&dir);

    assert!(
        after.iter().any(|s| s == &expected_after),
        "expected updated zoom '{expected_after}' in status bar: {after:?}"
    );
}

// Infrastructure test, no requirement (T2.588: with no board open, zoom_pct is None and zoom cell is blank).
#[test]
fn status_zoom_blank_without_board() {
    let _locale_guard = LOCALE_LOCK.read().unwrap_or_else(|e| e.into_inner());
    let mut shell = HeadlessShell::new(None, [1280, 720]).expect("headless shell starts");
    shell.render_initial();
    shell.step_input(
        egui::Event::PointerMoved(egui::pos2(20.0, 20.0)),
        Duration::from_millis(50),
    );

    assert_eq!(
        shell.shell.state.status.zoom_pct, None,
        "zoom_pct must be None when no board is open"
    );
    let status_bar = shell
        .regions()
        .status_bar
        .expect("status_bar region present");
    let has_percent_in_status = shell
        .visible_strings()
        .iter()
        .filter(|s| s.trim_end().ends_with('%'))
        .any(|s| {
            shell
                .find_all_text_rects(s)
                .into_iter()
                .any(|r| status_bar.intersects(r))
        });
    assert!(
        !has_percent_in_status,
        "zoom cell must be blank when no board is open, got: {:?}",
        shell.visible_strings()
    );
}

// Infrastructure test, no requirement (T2.592: status bar lengths use fixed-precision formatter with space before unit).
#[test]
fn status_lengths_use_fixed_precision() {
    let _locale_guard = LOCALE_LOCK.read().unwrap_or_else(|e| e.into_inner());
    use ticad_ui::status_fields::{format_cursor_readout, format_relative_readout};

    // Unit-level checks across all four length units (UIG-124, UIG-126).
    let pt = Point::new(mm_f64(24.0), mm_f64(-1.5));
    let mm_cursor = format_cursor_readout(Some(pt), LengthUnit::Mm);
    assert!(mm_cursor.contains("24.0000 mm"), "expected 4 decimals + space: {mm_cursor}");
    assert!(mm_cursor.contains("-1.5000 mm"), "expected 4 decimals + space: {mm_cursor}");

    let mil_cursor = format_cursor_readout(Some(Point::new(203_200, 0)), LengthUnit::Mil);
    assert!(mil_cursor.contains("8.00 mil"), "expected 2 decimals + space: {mil_cursor}");

    let in_cursor = format_cursor_readout(Some(Point::new(25_400_000, 0)), LengthUnit::In);
    assert!(in_cursor.contains("1.00000 in"), "expected 5 decimals + space: {in_cursor}");

    let um_cursor = format_cursor_readout(Some(Point::new(35_000, 0)), LengthUnit::Um);
    assert!(um_cursor.contains("35.0 µm"), "expected 1 decimal + space: {um_cursor}");

    let delta = format_relative_readout(Some(Point::new(mm_f64(3.0), mm_f64(4.0))), LengthUnit::Mm, false);
    assert!(delta.contains("3.0000 mm") && delta.contains("4.0000 mm") && delta.contains("5.0000 mm"), "{delta}");

    // Live status bar check.
    let mut shell =
        HeadlessShell::new_with_private_jobs(None, [1280, 800]).expect("headless shell starts");
    shell.render_initial();
    shell.shell.state.status.update_from_editor(
        &shell.shell.state.editor,
        Some(Point::new(mm_f64(24.0), mm_f64(10.0))),
        Some(mm_f64(1.0)),
        Some(100.0),
        Some("F.Cu"),
        LengthUnit::Mm,
    );
    shell.step_input(
        egui::Event::PointerMoved(egui::pos2(20.0, 20.0)),
        Duration::from_millis(50),
    );
    let texts = shell.visible_strings().join("\n");
    assert!(texts.contains("X: 24.0000 mm"), "status cursor missing fixed precision: {texts}");
    assert!(texts.contains("Grid: 1.0000 mm"), "status grid missing fixed precision: {texts}");
}

// Infrastructure test, no requirement (T2.592: status bar cells never overlap or clip across all catalogue tools, en/qps, 100%/200%).
#[test]
fn status_bar_cells_never_overlap() {
    let _locale_guard = LOCALE_LOCK.write().unwrap_or_else(|e| e.into_inner());
    struct LocaleReset;
    impl Drop for LocaleReset {
        fn drop(&mut self) {
            ticad_ui::i18n::set_locale("en");
        }
    }
    let _locale_reset = LocaleReset;

    let dir = std::env::temp_dir().join(format!("ticad_status_overlap_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let board_path = dir.join("board.kicad_pcb");
    std::fs::write(
        &board_path,
        "(kicad_pcb (version 20240108) (generator \"pcbnew\") (general (thickness 1.6)) (layers (0 \"F.Cu\" signal) (31 \"B.Cu\" signal) (44 \"Edge.Cuts\" user)) (setup (pad_to_mask_clearance 0)) (net 0 \"\") (net 1 \"SIG\") (gr_rect (start 0 0) (end 60 40) (stroke (width 0.1)) (layer \"Edge.Cuts\") (uuid \"edge-1\")) (footprint \"R_0603\" (layer \"F.Cu\") (at 20 20) (property \"Reference\" \"R1\" (at 0 0)) (pad \"1\" smd rect (at -1 0) (size 1 1) (layers \"F.Cu\") (net 1 \"SIG\")) (pad \"2\" smd rect (at 1 0) (size 1 1) (layers \"F.Cu\") (net 1 \"SIG\"))))",
    )
    .unwrap();

    for (scale, phys) in [(1.0_f32, [1280_u32, 800]), (2.0_f32, [2560, 1600])] {
        let mut shell = HeadlessShell::new_with_adapter(Some(board_path.clone()), phys, Some("software"))
            .expect("headless shell starts");
        shell.set_scale_factor(scale);
        shell.render_initial();
        let mut first_status_h: Option<f32> = None;
        let max_single_row_h = shell.shell.state.ui_tokens.row + 16.0;
        let mut t_ms = 50u64;

        // Collect every tool from the UI tool catalogue plus interactive-only tools.
        let mut tool_ids: Vec<String> = shell
            .shell
            .menus
            .tools()
            .iter()
            .map(|t| t.id.clone())
            .collect();
        for extra in ["drag", "vertex"] {
            if !tool_ids.iter().any(|id| id == extra) {
                tool_ids.push(extra.to_owned());
            }
        }

        for lang in ["en", "qps"] {
            let mut params = ticad_engine::command::Params::default();
            params.0.insert("language".into(), ticad_engine::command::Value::Text(lang.into()));
            let reply = shell
                .shell
                .state
                .handle
                .invoke_tl("ui.language", params)
                .recv()
                .expect("ui.language reply");
            assert!(!reply.is_error, "ui.language {lang} failed: {}", reply.text);

            for tool_id in &tool_ids {
                assert!(
                    shell.shell.state.activate_interactive_tool(tool_id),
                    "failed to activate tool {tool_id}"
                );

                // Populate realistic status fields: cursor, delta, unrouted count, software renderer, journal.
                let canvas = shell.regions().canvas.expect("canvas region");
                t_ms += 16;
                shell.step_input(
                    egui::Event::PointerMoved(canvas.center()),
                    Duration::from_millis(t_ms),
                );
                shell.shell.state.status.cursor = Some(Point::new(mm_f64(24.0), mm_f64(27.0)));
                shell.shell.state.status.delta = Some(Point::new(mm_f64(12.5), mm_f64(-36.1)));
                shell.shell.state.status.unrouted_count = Some(2);
                shell.shell.state.status.software_renderer = true;
                shell.shell.state.status.journal_bytes = Some(1234);
                t_ms += 16;
                shell.render_frame(Duration::from_millis(t_ms));

                let status_bar = shell
                    .regions()
                    .status_bar
                    .expect("status_bar region must be present");
                let expected_h = *first_status_h.get_or_insert_with(|| status_bar.height());
                assert!(
                    (status_bar.height() - expected_h).abs() <= 4.0
                        && status_bar.height() <= max_single_row_h,
                    "status bar must stay one row high (got {}, expected {expected_h}, max {max_single_row_h}) for tool={tool_id} lang={lang} scale={scale}",
                    status_bar.height()
                );

                let hint_text = shell.shell.state.status.tool_hint.clone().unwrap_or_default();
                let cells: Vec<&(String, egui::Rect, egui::Rect)> = shell
                    .last_frame_clipped_texts()
                    .iter()
                    .filter(|(text, rect, _)| !text.is_empty() && status_bar.intersects(*rect))
                    .collect();

                assert!(
                    !cells.is_empty(),
                    "expected status bar cells for tool={tool_id} lang={lang} scale={scale}"
                );

                let expected_mode = shell.shell.state.status.mode.clone().unwrap_or_else(|| {
                    ticad_ui::tr!(
                        "status-mode-select",
                        context: "Default active tool or mode label in the status bar when no tool is active"
                    )
                });
                let expected_layer = shell
                    .shell
                    .state
                    .status
                    .layer
                    .clone()
                    .unwrap_or_else(|| "--".to_owned());
                let expected_units = shell.shell.state.status.units.suffix().to_owned();
                let expected_drc = match shell.shell.state.status.rule_mode {
                    ticad_edit::state::RuleMode::Block => ticad_ui::tr!(
                        "status-drc-block",
                        context: "Online DRC mode indicator in the status bar when violations block the edit"
                    ),
                    ticad_edit::state::RuleMode::Highlight => ticad_ui::tr!(
                        "status-drc-highlight",
                        context: "Online DRC mode indicator in the status bar when violations are highlighted"
                    ),
                    ticad_edit::state::RuleMode::Ignore => ticad_ui::tr!(
                        "status-drc-ignore",
                        context: "Online DRC mode indicator in the status bar when violations are ignored"
                    ),
                };
                let first_hint_shown_whole = !hint_text.is_empty() && {
                    let parts = ticad_ui::status_fields::split_hint_parts(&hint_text);
                    let first = parts[0];
                    cells.iter().any(|(text, rect, clip)| {
                        rect.right() <= clip.right() + 0.5
                            && (text == first || text.starts_with(&format!("{first} · ")))
                    })
                };
                for (field_name, expected) in [
                    ("mode", &expected_mode),
                    ("layer", &expected_layer),
                    ("units", &expected_units),
                ] {
                    assert!(
                        cells.iter().any(|(text, _, _)| text == expected),
                        "expected {field_name} cell '{expected}' in status bar for tool={tool_id} lang={lang} scale={scale}; got {:?}",
                        cells.iter().map(|(t, _, _)| t.as_str()).collect::<Vec<_>>()
                    );
                }
                // In qps at 1280 px, the non-UIG-015 DRC indicator (priority 3) may yield
                // only when doing so makes the active tool hint's first part fit whole.
                if !(lang == "qps" && first_hint_shown_whole) {
                    assert!(
                        cells.iter().any(|(text, _, _)| text == &expected_drc),
                        "expected drc cell '{expected_drc}' in status bar for tool={tool_id} lang={lang} scale={scale}; got {:?}",
                        cells.iter().map(|(t, _, _)| t.as_str()).collect::<Vec<_>>()
                    );
                }

                for (text, rect, clip) in &cells {
                    assert!(
                        rect.left() >= status_bar.left() - 0.5
                            && rect.right() <= status_bar.right() + 0.5,
                        "status cell '{text}' out of status_bar bounds ({:?} vs {:?}) for tool={tool_id} lang={lang} scale={scale}",
                        rect,
                        status_bar
                    );
                    assert!(
                        rect.right() <= clip.right() + 0.5,
                        "status cell '{text}' clipped ({:?} vs {:?}) for tool={tool_id} lang={lang} scale={scale}",
                        rect,
                        clip
                    );
                    let is_hint = !hint_text.is_empty()
                        && (text == &hint_text
                            || (text.ends_with('…')
                                && hint_text.starts_with(text.trim_end_matches('…'))));
                    if !is_hint {
                        assert!(
                            !text.ends_with('…'),
                            "fixed status cell '{text}' truncated for tool={tool_id} lang={lang} scale={scale}"
                        );
                    }
                }

                for i in 0..cells.len() {
                    for j in (i + 1)..cells.len() {
                        let (t1, r1, _) = cells[i];
                        let (t2, r2, _) = cells[j];
                        let inter = r1.intersect(*r2);
                        assert!(
                            inter.width() <= 0.5 || inter.height() <= 0.5,
                            "status cells '{t1}' ({r1:?}) and '{t2}' ({r2:?}) overlap ({inter:?}) for tool={tool_id} lang={lang} scale={scale}"
                        );
                    }
                }
            }
        }
    }

    let _ = std::fs::remove_dir_all(&dir);
}

fn all_catalogue_tool_ids(shell: &HeadlessShell) -> Vec<String> {
    let mut tool_ids: Vec<String> = shell
        .shell
        .menus
        .tools()
        .iter()
        .map(|t| t.id.clone())
        .collect();
    for extra in ["drag", "vertex"] {
        if !tool_ids.iter().any(|id| id == extra) {
            tool_ids.push(extra.to_owned());
        }
    }
    tool_ids
}

fn status_bar_cells(shell: &HeadlessShell) -> Vec<(String, egui::Rect, egui::Rect)> {
    let status_bar = shell
        .regions()
        .status_bar
        .expect("status_bar region must be present");
    shell
        .last_frame_clipped_texts()
        .iter()
        .filter(|(text, rect, _)| !text.is_empty() && status_bar.intersects(*rect))
        .cloned()
        .collect()
}

fn split_hint_parts(hint: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut depth = 0usize;
    let mut start = 0usize;
    let bytes = hint.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        match bytes[i] {
            b'[' => {
                depth += 1;
                i += 1;
            }
            b']' => {
                depth = depth.saturating_sub(1);
                i += 1;
            }
            _ if depth == 0 && hint[i..].starts_with(" · ") => {
                let part = hint[start..i].trim();
                if !part.is_empty() {
                    parts.push(part);
                }
                i += " · ".len();
                start = i;
            }
            _ => {
                i += hint[i..].chars().next().map_or(1, char::len_utf8);
            }
        }
    }
    let tail = hint[start..].trim();
    if !tail.is_empty() {
        parts.push(tail);
    }
    parts
}

fn assert_hint_not_truncated(
    shell: &HeadlessShell,
    cells: &[(String, egui::Rect, egui::Rect)],
    expected_prefix: &str,
    exact: bool,
    context: &str,
) {
    let tokens = &shell.shell.state.ui_tokens;
    let needed_w = shell.egui_ctx().fonts_mut(|f| {
        f.layout_no_wrap(
            expected_prefix.to_owned(),
            tokens.text_small.clone(),
            tokens.fg_text,
        )
        .size()
        .x
    });
    let matching = cells.iter().find(|(text, _, _)| {
        if exact {
            text == expected_prefix
        } else {
            text.starts_with(expected_prefix)
        }
    });
    let (drawn_text, rect, clip_rect) = matching.unwrap_or_else(|| {
        panic!(
            "expected hint '{expected_prefix}' ({context}); got {:?}",
            cells
                .iter()
                .map(|(t, r, _)| format!("{t} ({:.1})", r.width()))
                .collect::<Vec<_>>()
        )
    });
    assert!(
        !drawn_text.ends_with('…'),
        "expected unelided hint '{expected_prefix}' ({context}), got '{drawn_text}'"
    );
    let drawn_w = rect.intersect(*clip_rect).width();
    assert!(
        drawn_w + 5.0 >= needed_w,
        "hint '{expected_prefix}' truncated ({context}): drawn_w={drawn_w:.2} (rect_w={:.2}) < needed_w={needed_w:.2}; cells={:?}",
        rect.width(),
        cells.iter().map(|(t, r, _)| format!("{t} ({:.1})", r.width())).collect::<Vec<_>>()
    );
}

// Infrastructure test, no requirement (T2.600: every catalogue tool shows its whole hint at 1500x950, 100%, en).
#[test]
fn tool_hint_whole_at_default_size() {
    let _locale_guard = LOCALE_LOCK.read().unwrap_or_else(|e| e.into_inner());
    let dir = std::env::temp_dir().join(format!("ticad_tool_hint_whole_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let board_path = dir.join("board.kicad_pcb");
    std::fs::write(
        &board_path,
        "(kicad_pcb (version 20240108) (generator \"pcbnew\") (general (thickness 1.6)) (layers (0 \"F.Cu\" signal) (31 \"B.Cu\" signal) (44 \"Edge.Cuts\" user)) (setup (pad_to_mask_clearance 0)) (net 0 \"\") (net 1 \"SIG\") (gr_rect (start 0 0) (end 60 40) (stroke (width 0.1)) (layer \"Edge.Cuts\") (uuid \"edge-1\")) (footprint \"R_0603\" (layer \"F.Cu\") (at 20 20) (property \"Reference\" \"R1\" (at 0 0)) (pad \"1\" smd rect (at -1 0) (size 1 1) (layers \"F.Cu\") (net 1 \"SIG\")) (pad \"2\" smd rect (at 1 0) (size 1 1) (layers \"F.Cu\") (net 1 \"SIG\"))))",
    )
    .unwrap();

    let mut shell =
        HeadlessShell::new(Some(board_path), [1500, 950])
            .expect("headless shell starts");
    shell.set_scale_factor(1.0);
    shell.render_initial();

    let tool_ids = all_catalogue_tool_ids(&shell);
    let mut t_ms = 50u64;

    for sw_mode in [false, true] {
        for tool_id in &tool_ids {
            assert!(
                shell.shell.state.activate_interactive_tool(tool_id),
                "failed to activate tool {tool_id}"
            );
            let canvas = shell.regions().canvas.expect("canvas region");
            t_ms += 16;
            shell.step_input(
                egui::Event::PointerMoved(canvas.center()),
                Duration::from_millis(t_ms),
            );
            shell.shell.state.status.cursor = Some(Point::new(mm_f64(24.0), mm_f64(27.0)));
            shell.shell.state.status.delta = Some(Point::new(mm_f64(12.5), mm_f64(-36.1)));
            shell.shell.state.status.unrouted_count = Some(2);
            shell.shell.state.status.software_renderer = sw_mode;
            shell.shell.state.status.journal_bytes = if sw_mode { Some(1536) } else { None };
            t_ms += 16;
            shell.render_frame(Duration::from_millis(t_ms));

            let sw_label = ticad_ui::tr!(
                "status-software-renderer",
                context: "Status bar indicator when running with a software GPU renderer"
            );
            let hint = shell.shell.state.status.tool_hint.clone().unwrap_or_default();
            let cells = status_bar_cells(&shell);
            if sw_mode {
                assert!(
                    cells.iter().any(|(text, _, _)| text == &sw_label),
                    "expected software renderer cell '{sw_label}' for tool={tool_id} at 1500x950; got {:?}",
                    cells.iter().map(|(t, _, _)| t.as_str()).collect::<Vec<_>>()
                );
            }
            if hint.is_empty() {
                continue;
            }
            if sw_mode {
                let first_part = split_hint_parts(&hint).into_iter().next().unwrap_or("");
                assert_hint_not_truncated(
                    &shell,
                    &cells,
                    first_part,
                    false,
                    &format!("tool={tool_id} sw_mode=true at 1500x950"),
                );
            } else {
                assert_hint_not_truncated(
                    &shell,
                    &cells,
                    &hint,
                    true,
                    &format!("tool={tool_id} sw_mode=false at 1500x950"),
                );
            }
        }

        // Mid-operation state: active route after route.begin has a longer hint.
        assert!(shell.shell.state.activate_interactive_tool("route"));
        let begin_reply = shell.shell.state.handle.invoke_wait(
            "route.begin",
            ticad_engine::command::Params::new().text("from", "R1.1"),
        );
        assert!(!begin_reply.is_error, "route.begin failed: {}", begin_reply.text);
        let canvas = shell.regions().canvas.expect("canvas region");
        for _ in 0..3 {
            t_ms += 16;
            shell.step_input(
                egui::Event::PointerMoved(canvas.center()),
                Duration::from_millis(t_ms),
            );
        }
        shell.shell.state.status.cursor = Some(Point::new(mm_f64(24.0), mm_f64(27.0)));
        shell.shell.state.status.delta = Some(Point::new(mm_f64(12.5), mm_f64(-36.1)));
        shell.shell.state.status.unrouted_count = Some(2);
        shell.shell.state.status.software_renderer = sw_mode;
        shell.shell.state.status.journal_bytes = if sw_mode { Some(1536) } else { None };
        t_ms += 16;
        shell.render_frame(Duration::from_millis(t_ms));
        let active_hint = shell.shell.state.status.tool_hint.clone().unwrap_or_default();
        assert!(
            active_hint.contains("Click to add a corner"),
            "expected active route hint after route.begin, got '{active_hint}'"
        );
        let sw_label = ticad_ui::tr!(
            "status-software-renderer",
            context: "Status bar indicator when running with a software GPU renderer"
        );
        let cells = status_bar_cells(&shell);
        if sw_mode {
            assert!(
                cells.iter().any(|(text, _, _)| text == &sw_label),
                "expected software renderer cell '{sw_label}' for active route at 1500x950; got {:?}",
                cells.iter().map(|(t, _, _)| t.as_str()).collect::<Vec<_>>()
            );
            let first_part = split_hint_parts(&active_hint).into_iter().next().unwrap_or("");
            assert_hint_not_truncated(
                &shell,
                &cells,
                first_part,
                false,
                "active route sw_mode=true at 1500x950",
            );
        } else {
            assert_hint_not_truncated(
                &shell,
                &cells,
                &active_hint,
                true,
                "active route sw_mode=false at 1500x950",
            );
        }
        let _ = shell
            .shell
            .state
            .handle
            .invoke_wait("route.abort", ticad_engine::command::Params::new());
    }

    drop(shell);
    let _ = std::fs::remove_dir_all(&dir);
}

// Infrastructure test, no requirement (T2.600: at 1280x800 in en and qps, at least the first hint part shows unelided).
#[test]
fn tool_hint_first_part_whole_at_1280() {
    let _locale_guard = LOCALE_LOCK.write().unwrap_or_else(|e| e.into_inner());
    struct LocaleReset;
    impl Drop for LocaleReset {
        fn drop(&mut self) {
            ticad_ui::i18n::set_locale("en");
        }
    }
    let _locale_reset = LocaleReset;

    let dir = std::env::temp_dir().join(format!("ticad_tool_hint_1280_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let board_path = dir.join("board.kicad_pcb");
    std::fs::write(
        &board_path,
        "(kicad_pcb (version 20240108) (generator \"pcbnew\") (general (thickness 1.6)) (layers (0 \"F.Cu\" signal) (31 \"B.Cu\" signal) (44 \"Edge.Cuts\" user)) (setup (pad_to_mask_clearance 0)) (net 0 \"\") (net 1 \"SIG\") (gr_rect (start 0 0) (end 60 40) (stroke (width 0.1)) (layer \"Edge.Cuts\") (uuid \"edge-1\")) (footprint \"R_0603\" (layer \"F.Cu\") (at 20 20) (property \"Reference\" \"R1\" (at 0 0)) (pad \"1\" smd rect (at -1 0) (size 1 1) (layers \"F.Cu\") (net 1 \"SIG\")) (pad \"2\" smd rect (at 1 0) (size 1 1) (layers \"F.Cu\") (net 1 \"SIG\"))))",
    )
    .unwrap();

    let mut shell =
        HeadlessShell::new(Some(board_path), [1280, 800])
            .expect("headless shell starts");
    shell.set_scale_factor(1.0);
    shell.render_initial();

    let tool_ids = all_catalogue_tool_ids(&shell);
    let mut t_ms = 50u64;

    for lang in ["en", "qps"] {
        let mut params = ticad_engine::command::Params::default();
        params.0.insert("language".into(), ticad_engine::command::Value::Text(lang.into()));
        let reply = shell
            .shell
            .state
            .handle
            .invoke_tl("ui.language", params)
            .recv()
            .expect("ui.language reply");
        assert!(!reply.is_error, "ui.language {lang} failed: {}", reply.text);

        for tool_id in &tool_ids {
            assert!(
                shell.shell.state.activate_interactive_tool(tool_id),
                "failed to activate tool {tool_id}"
            );
            let canvas = shell.regions().canvas.expect("canvas region");
            t_ms += 16;
            shell.step_input(
                egui::Event::PointerMoved(canvas.center()),
                Duration::from_millis(t_ms),
            );
            shell.shell.state.status.cursor = Some(Point::new(mm_f64(24.0), mm_f64(27.0)));
            shell.shell.state.status.delta = Some(Point::new(mm_f64(12.5), mm_f64(-36.1)));
            shell.shell.state.status.unrouted_count = Some(2);
            shell.shell.state.status.software_renderer = true;
            shell.shell.state.status.journal_bytes = Some(1536);
            t_ms += 16;
            shell.render_frame(Duration::from_millis(t_ms));

            let hint = shell.shell.state.status.tool_hint.clone().unwrap_or_default();
            let cells = status_bar_cells(&shell);
            if hint.is_empty() {
                continue;
            }
            let first_part = split_hint_parts(&hint).into_iter().next().unwrap_or("");
            if lang == "qps" && (tool_id == "route" || tool_id == "drag") {
                // T2.608: with an active dX/dY/D cell (332 px in qps) on a 1280 px bar,
                // non-UIG-015 indicators are dropped first; the hint is elided only when
                // no non-UIG-015 cell is left to drop that would make first_part fit.
                let sw_label = ticad_ui::tr!(
                    "status-software-renderer",
                    context: "Status bar indicator when running with a software GPU renderer"
                );
                let unrouted_label = ticad_ui::tr!(
                    "status-unrouted",
                    context: "Number of unrouted nets shown in the status bar",
                    count = 2
                );
                assert!(
                    !cells.iter().any(|(t, _, _)| t == &sw_label),
                    "expected software renderer cell to be dropped for tool={tool_id} lang={lang} at 1280x800"
                );
                assert!(
                    !cells.iter().any(|(t, _, _)| t == &unrouted_label),
                    "expected unrouted cell to be dropped for tool={tool_id} lang={lang} at 1280x800"
                );
                let prefix_head: String = first_part.chars().take(12).collect();
                assert!(
                    cells.iter().any(|(t, _, _)| t.starts_with(&prefix_head)),
                    "expected qps hint starting with '{prefix_head}' for tool={tool_id} at 1280x800; got {:?}",
                    cells.iter().map(|(t, _, _)| t.as_str()).collect::<Vec<_>>()
                );
            } else {
                assert_hint_not_truncated(
                    &shell,
                    &cells,
                    first_part,
                    false,
                    &format!("tool={tool_id} lang={lang} at 1280x800"),
                );
            }
        }

        // Mid-operation state: active route after route.begin.
        assert!(shell.shell.state.activate_interactive_tool("route"));
        let begin_reply = shell.shell.state.handle.invoke_wait(
            "route.begin",
            ticad_engine::command::Params::new().text("from", "R1.1"),
        );
        assert!(!begin_reply.is_error, "route.begin failed: {}", begin_reply.text);
        let canvas = shell.regions().canvas.expect("canvas region");
        for _ in 0..3 {
            t_ms += 16;
            shell.step_input(
                egui::Event::PointerMoved(canvas.center()),
                Duration::from_millis(t_ms),
            );
        }
        shell.shell.state.status.cursor = Some(Point::new(mm_f64(24.0), mm_f64(27.0)));
        shell.shell.state.status.delta = Some(Point::new(mm_f64(12.5), mm_f64(-36.1)));
        shell.shell.state.status.unrouted_count = Some(2);
        shell.shell.state.status.software_renderer = true;
        shell.shell.state.status.journal_bytes = Some(1536);
        t_ms += 16;
        shell.render_frame(Duration::from_millis(t_ms));
        let active_hint = shell.shell.state.status.tool_hint.clone().unwrap_or_default();
        assert!(
            !active_hint.is_empty(),
            "expected active route hint after route.begin for lang={lang}"
        );
        let first_part = split_hint_parts(&active_hint).into_iter().next().unwrap_or("");
        let cells = status_bar_cells(&shell);
        assert_hint_not_truncated(
            &shell,
            &cells,
            first_part,
            false,
            &format!("active route lang={lang} at 1280x800"),
        );
        let _ = shell
            .shell
            .state
            .handle
            .invoke_wait("route.abort", ticad_engine::command::Params::new());
    }

    drop(shell);
    let _ = std::fs::remove_dir_all(&dir);
}

// Infrastructure test, no requirement (T2.600: dX/dY/D cell is kept in qps at 1280x800).
#[test]
fn delta_cell_kept_in_qps() {
    let _locale_guard = LOCALE_LOCK.write().unwrap_or_else(|e| e.into_inner());
    struct LocaleReset;
    impl Drop for LocaleReset {
        fn drop(&mut self) {
            ticad_ui::i18n::set_locale("en");
        }
    }
    let _locale_reset = LocaleReset;

    let dir = std::env::temp_dir().join(format!("ticad_delta_qps_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let board_path = dir.join("board.kicad_pcb");
    std::fs::write(
        &board_path,
        "(kicad_pcb (version 20240108) (generator \"pcbnew\") (general (thickness 1.6)) (layers (0 \"F.Cu\" signal) (31 \"B.Cu\" signal) (44 \"Edge.Cuts\" user)) (setup (pad_to_mask_clearance 0)) (net 0 \"\") (net 1 \"SIG\") (gr_rect (start 0 0) (end 60 40) (stroke (width 0.1)) (layer \"Edge.Cuts\") (uuid \"edge-1\")) (footprint \"R_0603\" (layer \"F.Cu\") (at 20 20) (property \"Reference\" \"R1\" (at 0 0)) (pad \"1\" smd rect (at -1 0) (size 1 1) (layers \"F.Cu\") (net 1 \"SIG\")) (pad \"2\" smd rect (at 1 0) (size 1 1) (layers \"F.Cu\") (net 1 \"SIG\"))))",
    )
    .unwrap();

    let mut shell =
        HeadlessShell::new(Some(board_path), [1280, 800])
            .expect("headless shell starts");
    shell.set_scale_factor(1.0);
    shell.render_initial();

    let mut params = ticad_engine::command::Params::default();
    params.0.insert("language".into(), ticad_engine::command::Value::Text("qps".into()));
    let reply = shell
        .shell
        .state
        .handle
        .invoke_tl("ui.language", params)
        .recv()
        .expect("ui.language reply");
    assert!(!reply.is_error, "ui.language qps failed: {}", reply.text);

    assert!(shell.shell.state.activate_interactive_tool("select"));
    shell.shell.state.status.cursor = Some(Point::new(mm_f64(24.0), mm_f64(27.0)));
    shell.shell.state.status.delta = Some(Point::new(mm_f64(12.5), mm_f64(-36.1)));
    shell.shell.state.status.unrouted_count = Some(2);
    shell.render_frame(Duration::from_millis(66));

    let cells = status_bar_cells(&shell);
    assert!(
        cells.iter().any(|(text, _, _)| text.contains("đX:")),
        "expected delta cell to be kept in qps at 1280x800; got {:?}",
        cells.iter().map(|(t, _, _)| t.as_str()).collect::<Vec<_>>()
    );

    drop(shell);
    let _ = std::fs::remove_dir_all(&dir);
}

// Infrastructure test, no requirement (T2.600: adjacent status bar cells have a visible separator gap).
#[test]
fn status_cells_separated() {
    let _locale_guard = LOCALE_LOCK.read().unwrap_or_else(|e| e.into_inner());
    let dir = std::env::temp_dir().join(format!("ticad_cells_sep_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let board_path = dir.join("board.kicad_pcb");
    std::fs::write(
        &board_path,
        "(kicad_pcb (version 20240108) (generator \"pcbnew\") (general (thickness 1.6)) (layers (0 \"F.Cu\" signal) (31 \"B.Cu\" signal) (44 \"Edge.Cuts\" user)) (setup (pad_to_mask_clearance 0)) (net 0 \"\") (net 1 \"SIG\") (gr_rect (start 0 0) (end 60 40) (stroke (width 0.1)) (layer \"Edge.Cuts\") (uuid \"edge-1\")) (footprint \"R_0603\" (layer \"F.Cu\") (at 20 20) (property \"Reference\" \"R1\" (at 0 0)) (pad \"1\" smd rect (at -1 0) (size 1 1) (layers \"F.Cu\") (net 1 \"SIG\")) (pad \"2\" smd rect (at 1 0) (size 1 1) (layers \"F.Cu\") (net 1 \"SIG\"))))",
    )
    .unwrap();

    let mut shell =
        HeadlessShell::new(Some(board_path), [1280, 800])
            .expect("headless shell starts");
    shell.set_scale_factor(1.0);
    shell.render_initial();

    assert!(shell.shell.state.activate_interactive_tool("route"));
    shell.shell.state.status.cursor = Some(Point::new(mm_f64(24.0), mm_f64(27.0)));
    shell.shell.state.status.delta = Some(Point::new(mm_f64(12.5), mm_f64(-36.1)));
    shell.shell.state.status.unrouted_count = Some(4);
    shell.render_frame(Duration::from_millis(66));

    let mut cells = status_bar_cells(&shell);
    cells.sort_by(|a, b| a.1.left().total_cmp(&b.1.left()));
    let min_gap = shell.shell.state.ui_tokens.space_s - 1.5;
    for pair in cells.windows(2) {
        let (t1, r1, _) = &pair[0];
        let (t2, r2, _) = &pair[1];
        let gap = r2.left() - r1.right();
        assert!(
            gap >= min_gap,
            "adjacent status cells '{t1}' ({r1:?}) and '{t2}' ({r2:?}) lack separator gap (gap={gap:.2} < {min_gap:.2})"
        );
    }

    drop(shell);
    let _ = std::fs::remove_dir_all(&dir);
}

// Infrastructure test, no requirement (T2.608: never drop a UIG-015 fixed cell when the hint stays elided anyway).
#[test]
fn no_cell_dropped_for_an_elided_hint() {
    let _locale_guard = LOCALE_LOCK.write().unwrap_or_else(|e| e.into_inner());
    struct LocaleReset;
    impl Drop for LocaleReset {
        fn drop(&mut self) {
            ticad_ui::i18n::set_locale("en");
        }
    }
    let _locale_reset = LocaleReset;

    let dir = std::env::temp_dir().join(format!("ticad_status_elided_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let board_path = dir.join("board.kicad_pcb");
    std::fs::write(
        &board_path,
        "(kicad_pcb (version 20240108) (generator \"pcbnew\") (general (thickness 1.6)) (layers (0 \"F.Cu\" signal) (31 \"B.Cu\" signal) (44 \"Edge.Cuts\" user)) (setup (pad_to_mask_clearance 0)) (net 0 \"\") (net 1 \"SIG\") (gr_rect (start 0 0) (end 60 40) (stroke (width 0.1)) (layer \"Edge.Cuts\") (uuid \"edge-1\")))",
    )
    .unwrap();

    let mut shell = HeadlessShell::new_with_adapter(Some(board_path), [1280, 800], Some("software"))
        .expect("headless shell starts");
    shell.render_initial();

    for lang in ["en", "qps"] {
        let mut params = ticad_engine::command::Params::default();
        params
            .0
            .insert("language".into(), ticad_engine::command::Value::Text(lang.into()));
        let reply = shell
            .shell
            .state
            .handle
            .invoke_tl("ui.language", params)
            .recv()
            .expect("ui.language reply");
        assert!(!reply.is_error, "ui.language {lang} failed: {}", reply.text);

        let long_unbreakable_hint = "Drag would break a required connection or layer clearance rule on this net and cannot proceed at this cursor position without violating design rules in this board layout";
        shell.shell.state.status.cursor = Some(Point::new(mm_f64(24.0), mm_f64(27.0)));
        shell.shell.state.status.delta = Some(Point::new(mm_f64(12.5), mm_f64(-36.1)));
        shell.shell.state.status.grid = Some(mm_f64(1.0));
        shell.shell.state.status.software_renderer = true;
        shell.shell.state.status.journal_bytes = Some(1234);
        shell.shell.state.status.tool_hint = Some(long_unbreakable_hint.to_owned());
        shell.render_frame(Duration::from_millis(100));

        let status_bar = shell
            .regions()
            .status_bar
            .expect("status_bar region must be present");
        let cells: Vec<&(String, egui::Rect, egui::Rect)> = shell
            .last_frame_clipped_texts()
            .iter()
            .filter(|(text, rect, _)| !text.is_empty() && status_bar.intersects(*rect))
            .collect();

        let expected_grid = ticad_ui::tr!(
            "status-grid",
            context: "Active snap grid spacing in the status bar",
            grid = ticad_ui::widgets::fields::format_length_readout(
                mm_f64(1.0),
                shell.shell.state.status.units
            )
        );
        assert!(
            cells.iter().any(|(text, _, _)| text == &expected_grid),
            "Grid cell '{expected_grid}' must not be dropped for an elided hint ({lang}); got {:?}",
            cells.iter().map(|(t, _, _)| t.as_str()).collect::<Vec<_>>()
        );
        let expected_delta = ticad_ui::status_fields::format_relative_readout(
            shell.shell.state.status.delta,
            shell.shell.state.status.units,
            shell.shell.state.status.polar_coords,
        );
        assert!(
            cells.iter().any(|(text, _, _)| text == &expected_delta),
            "Delta cell '{expected_delta}' must not be dropped for an elided hint ({lang}); got {:?}",
            cells.iter().map(|(t, _, _)| t.as_str()).collect::<Vec<_>>()
        );
    }

    drop(shell);
    let _ = std::fs::remove_dir_all(&dir);
}
// Infrastructure test, no requirement (T2.600: zoom cell has a space before '%', e.g. '351 %').
#[test]
fn zoom_cell_has_space_before_percent() {
    let _locale_guard = LOCALE_LOCK.read().unwrap_or_else(|e| e.into_inner());
    let dir = std::env::temp_dir().join(format!("ticad_zoom_space_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let board_path = dir.join("board.kicad_pcb");
    std::fs::write(
        &board_path,
        "(kicad_pcb (version 20240108) (generator \"pcbnew\") (general (thickness 1.6)) (layers (0 \"F.Cu\" signal)) (setup (pad_to_mask_clearance 0)) (net 0 \"\"))",
    )
    .unwrap();

    let mut shell = HeadlessShell::new(Some(board_path), [1280, 800]).expect("headless shell starts");
    shell.render_initial();
    shell
        .shell
        .state
        .send_command("view.zoom", ticad_engine::command::Params::new().text("level", "351%"));
    shell.step_input(
        egui::Event::PointerMoved(egui::pos2(20.0, 20.0)),
        Duration::from_millis(50),
    );

    let cells = status_bar_cells(&shell);
    assert!(
        cells.iter().any(|(text, _, _)| text == "351 %"),
        "expected zoom cell '351 %' with space before '%'; got {:?}",
        cells.iter().map(|(t, _, _)| t.as_str()).collect::<Vec<_>>()
    );

    drop(shell);
    let _ = std::fs::remove_dir_all(&dir);
}
