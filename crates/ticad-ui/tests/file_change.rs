use std::path::PathBuf;
use std::time::{Duration, Instant};
use ticad_engine::command::Params;
use ticad_ui::app::HeadlessShell;
use ticad_ui::Live;

fn temp_board_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("ticad-file-change-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn create_saved_board(dir: &std::path::Path, filename: &str) -> PathBuf {
    let pcb = dir.join(filename);
    let mut engine = ticad_dsl::front_end_engine();
    engine.new_board(&pcb, 2, &[], None).unwrap();
    engine.save(None).unwrap();
    pcb
}

fn click_at(shell: &mut HeadlessShell, pos: egui::Pos2, t_ms: &mut u64) {
    *t_ms += 20;
    shell.step_input(egui::Event::PointerMoved(pos), Duration::from_millis(*t_ms));
    *t_ms += 16;
    shell.step_input(
        egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: egui::Modifiers::NONE,
        },
        Duration::from_millis(*t_ms),
    );
    *t_ms += 16;
    shell.step_input(
        egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        },
        Duration::from_millis(*t_ms),
    );
}

fn wait_for_text(shell: &mut HeadlessShell, needle: &str, timeout: Duration, t_ms: &mut u64) -> String {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        shell.shell.state.poll_changes();
        *t_ms += 50;
        shell.step_input(
            egui::Event::PointerMoved(egui::pos2(10.0, 10.0)),
            Duration::from_millis(*t_ms),
        );
        let texts = shell.visible_strings().join("\n");
        if texts.contains(needle) {
            return texts;
        }
        std::thread::sleep(Duration::from_millis(40));
    }
    shell.visible_strings().join("\n")
}

fn pump_for(shell: &mut HeadlessShell, duration: Duration, t_ms: &mut u64) {
    let deadline = Instant::now() + duration;
    while Instant::now() < deadline {
        shell.shell.state.poll_changes();
        *t_ms += 50;
        shell.step_input(
            egui::Event::PointerMoved(egui::pos2(10.0, 10.0)),
            Duration::from_millis(*t_ms),
        );
        std::thread::sleep(Duration::from_millis(40));
    }
}

fn wait_until_disk_contains(path: &std::path::Path, needle: &str, timeout: Duration) -> String {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if let Ok(text) = std::fs::read_to_string(path)
            && text.contains(needle)
        {
            return text;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    std::fs::read_to_string(path).unwrap_or_default()
}

// req: REQ_UI_213
#[test]
fn req_ui_213_reload_offered_when_board_file_changes_on_disk() {
    let dir = temp_board_dir("reload-offered");
    let pcb = create_saved_board(&dir, "demo.kicad_pcb");

    let mut shell = HeadlessShell::new_with_live(
        Some(pcb.clone()),
        [1280, 720],
        Live {
            watch: true,
            ..Default::default()
        },
    )
    .expect("headless shell starts");
    shell.render_initial();
    let mut t_ms = 100u64;

    // Watch-mode status bar indicator (UIG-024) names the mode and file.
    let initial_texts = shell.visible_strings().join("\n");
    assert!(
        initial_texts.contains("Watching") && initial_texts.contains("demo.kicad_pcb"),
        "watch-mode indicator missing from status bar: {initial_texts}"
    );

    // 1. Clean board: external change on disk offers Reload and Keep My Version.
    let ext_pcb = dir.join("ext.kicad_pcb");
    let mut ext_engine = ticad_dsl::front_end_engine();
    ext_engine.new_board(&ext_pcb, 2, &[], None).unwrap();
    let ext_handle = ticad_engine::handle::EngineHandle::spawn(ext_engine);
    let r = ticad_dsl::exec_line(&mut &ext_handle, "outline 0,0 40,40").unwrap();
    assert!(!r.reply.is_error, "ext outline failed: {}", r.reply.text);
    let external_text = ext_handle
        .query(|e| e.session.as_ref().unwrap().to_kicad_string())
        .unwrap();
    std::fs::write(&pcb, &external_text).unwrap();

    let texts = wait_for_text(&mut shell, "Keep My Version", Duration::from_secs(3), &mut t_ms);
    assert!(texts.contains("Reload"), "Reload button missing: {texts}");
    assert!(texts.contains("Keep My Version"), "Keep My Version button missing: {texts}");

    // Clicking Reload goes through file.revert and can be undone.
    let reload_rect = shell.find_text_rect("Reload").expect("Reload button rect");
    click_at(&mut shell, reload_rect.center(), &mut t_ms);
    pump_for(&mut shell, Duration::from_millis(300), &mut t_ms);

    assert!(
        no_messages_but_gpu_notice(&shell.shell.state.messages),
        "message bar should dismiss after Reload"
    );
    let board_after_reload = shell
        .shell
        .state
        .handle
        .query(|e| e.session.as_ref().map(|s| s.to_kicad_string()).unwrap_or_default())
        .unwrap_or_default();
    assert!(
        board_after_reload.contains("40"),
        "board should have reloaded external outline: {board_after_reload}"
    );

    // Undo restores the previous board state because reload used file.revert.
    let undo_reply = shell.shell.state.handle.invoke_wait("edit.undo", Params::default());
    assert!(!undo_reply.is_error, "undo failed: {}", undo_reply.text);
    let board_after_undo = shell
        .shell
        .state
        .handle
        .query(|e| e.session.as_ref().map(|s| s.to_kicad_string()).unwrap_or_default())
        .unwrap_or_default();
    assert!(
        !board_after_undo.contains("40"),
        "undo should restore pre-reload board: {board_after_undo}"
    );

    // 2. Unsaved local edits: external change warns that reloading discards unsaved edits.
    let r = ticad_dsl::exec_line(&mut &shell.shell.state.handle, "outline 0,0 20,20").unwrap();
    assert!(!r.reply.is_error, "outline failed: {}", r.reply.text);

    let r2 = ticad_dsl::exec_line(&mut &ext_handle, "outline 0,0 60,60").unwrap();
    assert!(!r2.reply.is_error, "ext outline 2 failed: {}", r2.reply.text);
    let external_text_2 = ext_handle
        .query(|e| e.session.as_ref().unwrap().to_kicad_string())
        .unwrap();
    std::fs::write(&pcb, &external_text_2).unwrap();

    let texts_dirty = wait_for_text(&mut shell, "Keep My Version", Duration::from_secs(3), &mut t_ms);
    assert!(texts_dirty.contains("Reload"), "Reload button missing: {texts_dirty}");
    assert!(
        texts_dirty.to_lowercase().contains("discard") && texts_dirty.to_lowercase().contains("unsaved"),
        "unsaved edits discard warning missing: {texts_dirty}"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

// On a slow runner a pipeline job from opening the board is still listed at the first frame.
#[test]
fn watch_indicator_stays_while_a_background_job_is_listed() {
    let dir = temp_board_dir("job-indicator");
    let pcb = create_saved_board(&dir, "demo.kicad_pcb");

    let mut shell = HeadlessShell::new_with_live_and_private_jobs(
        Some(pcb),
        [1280, 720],
        Live {
            watch: true,
            ..Default::default()
        },
    )
    .expect("headless shell starts");

    // Hold a job live across the frame instead of relying on the machine being slow.
    let (started_tx, started_rx) = std::sync::mpsc::channel();
    let (release_tx, release_rx) = std::sync::mpsc::channel::<()>();
    let job = shell.shell.state.jobs().spawn_titled(
        ticad_core::jobs::JobClass::Foreground,
        "test.held",
        "zones.stale",
        move |_| {
            let _ = started_tx.send(());
            let _ = release_rx.recv_timeout(Duration::from_secs(20));
        },
    );
    started_rx.recv_timeout(Duration::from_secs(10)).expect("job starts");
    shell.render_initial();

    let texts = shell.visible_strings().join("\n");
    let _ = release_tx.send(());
    let _ = job.recv_timeout(Duration::from_secs(10));
    assert!(texts.contains("zones.stale"), "job progress missing from status bar: {texts}");
    assert!(
        texts.contains("Watching") && texts.contains("demo.kicad_pcb"),
        "watch-mode indicator missing from status bar: {texts}"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn own_save_does_not_trigger_offer() {
    let dir = temp_board_dir("own-save");
    let pcb = create_saved_board(&dir, "own.kicad_pcb");

    let mut shell = HeadlessShell::new_with_live(
        Some(pcb.clone()),
        [1280, 720],
        Live {
            watch: true,
            ..Default::default()
        },
    )
    .expect("headless shell starts");
    shell.render_initial();
    let mut t_ms = 100u64;

    // Make a local edit and save it via ticad's own board.save command.
    let r = ticad_dsl::exec_line(&mut &shell.shell.state.handle, "outline 0,0 15,15").unwrap();
    assert!(!r.reply.is_error, "outline failed: {}", r.reply.text);

    shell.shell.state.send_command("board.save", Params::default());
    pump_for(&mut shell, Duration::from_millis(700), &mut t_ms);

    let texts = shell.visible_strings().join("\n");
    assert!(
        no_messages_but_gpu_notice(&shell.shell.state.messages),
        "own save must not trigger reload offer, messages: {:?}, texts: {texts}",
        shell.shell.state.messages.messages()
    );
    assert!(!texts.contains("Keep My Version"), "own save triggered offer: {texts}");

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn keep_my_version_then_save_warns_before_overwriting() {
    let dir = temp_board_dir("keep-save");
    let pcb = create_saved_board(&dir, "keep.kicad_pcb");

    let mut shell = HeadlessShell::new_with_live(
        Some(pcb.clone()),
        [1280, 720],
        Live {
            watch: true,
            ..Default::default()
        },
    )
    .expect("headless shell starts");
    shell.render_initial();
    let mut t_ms = 100u64;

    // Make a local edit.
    let r = ticad_dsl::exec_line(&mut &shell.shell.state.handle, "outline 0,0 25,25").unwrap();
    assert!(!r.reply.is_error, "outline failed: {}", r.reply.text);

    // External change on disk.
    let orig_text = std::fs::read_to_string(&pcb).unwrap();
    let external_text = orig_text.replacen("(kicad_pcb", "(kicad_pcb\n  (title_block (title \"EXTERNAL_KEEP\"))", 1);
    std::fs::write(&pcb, &external_text).unwrap();

    wait_for_text(&mut shell, "Keep My Version", Duration::from_secs(3), &mut t_ms);
    let keep_rect = shell.find_text_rect("Keep My Version").expect("Keep My Version rect");
    click_at(&mut shell, keep_rect.center(), &mut t_ms);
    pump_for(&mut shell, Duration::from_millis(150), &mut t_ms);
    assert!(
        no_messages_but_gpu_notice(&shell.shell.state.messages),
        "Keep My Version should dismiss the offer"
    );

    // Attempting to save now must warn before overwriting the external file.
    shell.shell.state.send_command("board.save", Params::default());
    let warn_texts = wait_for_text(&mut shell, "Overwrite", Duration::from_secs(2), &mut t_ms);
    assert!(warn_texts.contains("Overwrite"), "Overwrite button missing: {warn_texts}");
    assert!(
        std::fs::read_to_string(&pcb).unwrap().contains("EXTERNAL_KEEP"),
        "disk file must not be overwritten before user confirms"
    );

    // Confirming Overwrite writes our local version to disk.
    let overwrite_rect = shell.find_text_rect("Overwrite").expect("Overwrite button rect");
    click_at(&mut shell, overwrite_rect.center(), &mut t_ms);
    pump_for(&mut shell, Duration::from_millis(300), &mut t_ms);

    let disk_after = wait_until_disk_contains(&pcb, "25", Duration::from_secs(2));
    assert!(
        !disk_after.contains("EXTERNAL_KEEP"),
        "disk file should be overwritten after confirming: {disk_after}"
    );
    assert!(
        no_messages_but_gpu_notice(&shell.shell.state.messages),
        "overwrite warning should dismiss after confirming"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn failed_reload_shows_warning_and_keeps_overwrite_guard() {
    let dir = temp_board_dir("failed-reload");
    let pcb = create_saved_board(&dir, "broken.kicad_pcb");

    let mut shell = HeadlessShell::new_with_live(
        Some(pcb.clone()),
        [1280, 720],
        Live {
            watch: true,
            ..Default::default()
        },
    )
    .expect("headless shell starts");
    shell.render_initial();
    let mut t_ms = 100u64;

    // External writer leaves an unparseable file on disk.
    std::fs::write(&pcb, "(not_a_valid_kicad_pcb").unwrap();

    wait_for_text(&mut shell, "Reload", Duration::from_secs(3), &mut t_ms);
    let reload_rect = shell.find_text_rect("Reload").expect("Reload button rect");
    click_at(&mut shell, reload_rect.center(), &mut t_ms);

    let err_texts = wait_for_text(&mut shell, "failed", Duration::from_secs(3), &mut t_ms);
    assert!(err_texts.contains("broken.kicad_pcb"), "file name missing: {err_texts}");
    assert!(err_texts.contains("Reload"), "Reload retry button missing: {err_texts}");

    // Next save must still warn before overwriting the externally changed file.
    shell.shell.state.send_command("board.save", Params::default());
    let warn_texts = wait_for_text(&mut shell, "Overwrite", Duration::from_secs(2), &mut t_ms);
    assert!(warn_texts.contains("Overwrite"), "Overwrite warning missing after failed reload: {warn_texts}");

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn dismissing_file_change_bar_still_guards_save() {
    let dir = temp_board_dir("dismiss-guard");
    let pcb = create_saved_board(&dir, "dismiss.kicad_pcb");

    let mut shell = HeadlessShell::new_with_live(
        Some(pcb.clone()),
        [1280, 720],
        Live {
            watch: true,
            ..Default::default()
        },
    )
    .expect("headless shell starts");
    shell.render_initial();
    // Without a GPU (CI's lavapipe) the software-renderer notice is showing; it has its own Dismiss button, so clear it first.
    shell
        .shell
        .state
        .messages
        .dismiss_key(ticad_ui::sw_notice::KEY_SOFTWARE_RENDERER);
    let mut t_ms = 100u64;

    let orig_text = std::fs::read_to_string(&pcb).unwrap();
    let external_text = orig_text.replacen("(kicad_pcb", "(kicad_pcb\n  (title_block (title \"EXTERNAL_DISMISS\"))", 1);
    std::fs::write(&pcb, &external_text).unwrap();

    wait_for_text(&mut shell, "Dismiss", Duration::from_secs(3), &mut t_ms);
    let dismiss_rect = shell.find_text_rect("Dismiss").expect("Dismiss button rect");
    click_at(&mut shell, dismiss_rect.center(), &mut t_ms);
    pump_for(&mut shell, Duration::from_millis(150), &mut t_ms);
    assert!(
        no_messages_but_gpu_notice(&shell.shell.state.messages),
        "Dismiss should close the bar"
    );

    shell.shell.state.send_command("board.save", Params::default());
    let warn_texts = wait_for_text(&mut shell, "Overwrite", Duration::from_secs(2), &mut t_ms);
    assert!(warn_texts.contains("Overwrite"), "Overwrite warning missing after dismiss: {warn_texts}");

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn open_second_board_and_save_does_not_show_overwrite_warning() {
    let dir = temp_board_dir("open-second-save");
    let pcb_a = create_saved_board(&dir, "board_a.kicad_pcb");
    let pcb_b = dir.join("board_b.kicad_pcb");
    {
        let mut engine_b = ticad_dsl::front_end_engine();
        engine_b.new_board(&pcb_b, 2, &[], None).unwrap();
        let handle_b = ticad_engine::handle::EngineHandle::spawn(engine_b);
        let r = ticad_dsl::exec_line(&mut &handle_b, "outline 0,0 30,30").unwrap();
        assert!(!r.reply.is_error, "board_b outline failed: {}", r.reply.text);
        let save_r = handle_b.invoke_wait("board.save", Params::default());
        assert!(!save_r.is_error, "board_b save failed: {}", save_r.text);
    }

    let mut shell = HeadlessShell::new_with_live(
        Some(pcb_a.clone()),
        [1280, 720],
        Live {
            watch: true,
            ..Default::default()
        },
    )
    .expect("headless shell starts");
    shell.render_initial();
    let mut t_ms = 100u64;

    // Edit and save board A so last_saved_hash is populated for board A.
    let r = ticad_dsl::exec_line(&mut &shell.shell.state.handle, "outline 0,0 15,15").unwrap();
    assert!(!r.reply.is_error, "board_a outline failed: {}", r.reply.text);
    shell.shell.state.send_command("board.save", Params::default());
    pump_for(&mut shell, Duration::from_millis(500), &mut t_ms);

    // Open board B via board.open.
    shell.shell.state.send_command(
        "board.open",
        Params::new().text("path", &pcb_b.to_string_lossy()),
    );
    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline {
        pump_for(&mut shell, Duration::from_millis(50), &mut t_ms);
        if shell.shell.state.board_path.as_deref() == Some(pcb_b.as_path()) {
            break;
        }
    }
    assert_eq!(
        shell.shell.state.board_path.as_deref(),
        Some(pcb_b.as_path()),
        "board_b should be the active board after board.open"
    );

    // Edit and save board B: must not trigger a false Overwrite warning.
    let r2 = ticad_dsl::exec_line(&mut &shell.shell.state.handle, "outline 0,0 45,45").unwrap();
    assert!(!r2.reply.is_error, "board_b edit failed: {}", r2.reply.text);
    shell.shell.state.send_command("board.save", Params::default());
    pump_for(&mut shell, Duration::from_millis(700), &mut t_ms);

    let texts = shell.visible_strings().join("\n");
    assert!(
        no_messages_but_gpu_notice(&shell.shell.state.messages),
        "saving second board must not trigger overwrite/change warning, messages: {:?}, texts: {texts}",
        shell.shell.state.messages.messages()
    );
    assert!(!texts.contains("Overwrite"), "false Overwrite warning appeared: {texts}");
    let disk_b = wait_until_disk_contains(&pcb_b, "45", Duration::from_secs(2));
    assert!(
        disk_b.contains("45"),
        "board_b should have been saved to disk: {disk_b}"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

/// True when the message bar holds nothing but the software-renderer notice, which headless
/// runs without a GPU (CI's lavapipe) always show.
fn no_messages_but_gpu_notice(bar: &ticad_ui::status::MessageBar) -> bool {
    bar.messages()
        .iter()
        .all(|m| m.key.as_deref() == Some(ticad_ui::sw_notice::KEY_SOFTWARE_RENDERER))
}
