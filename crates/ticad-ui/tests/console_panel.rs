use std::path::{Path, PathBuf};

use ticad_edit::console_echo::PREF_CONSOLE_SHORT_NAMES;
use ticad_edit::prefs::PrefValue;
use ticad_engine::command::Params;
use ticad_ui::panels::DockEdge;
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

#[track_caller]
fn wait_for_console_text(kit: &mut UiTestKit, needle: &str) {
    for _ in 0..300 {
        kit.step_frames(2);
        if kit
            .widget_tree()
            .iter()
            .any(|n| n.name.as_deref().is_some_and(|name| name.contains(needle)))
        {
            kit.settle();
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    let names: Vec<_> = kit
        .widget_tree()
        .iter()
        .filter_map(|n| n.name.clone())
        .collect();
    panic!("timed out waiting for console panel text {needle:?}; widget names={names:?}");
}

fn has_console_text(kit: &UiTestKit, needle: &str) -> bool {
    kit.widget_tree()
        .iter()
        .any(|n| n.name.as_deref().is_some_and(|name| name.contains(needle)))
}

// req: REQ_UI_200
#[test]
fn req_ui_200_commands_echoed_with_messages() {
    let mut kit =
        UiTestKit::with_corpus_board(&corpus_board(), [1400, 900]).expect("headless ui starts");
    kit.render_initial();

    // Panel is registered with ID "console" and title "Console" (UIG-021).
    assert!(kit
        .shell()
        .panel_toggles()
        .iter()
        .any(|t| t.id == "console" && t.title == "Console"));
    assert!(kit.shell_mut().show_panel("console"));
    kit.step_frames(2);
    assert_eq!(kit.shell().panel_dock_edge("console"), Some(DockEdge::Bottom));

    // 1. Menu action: View -> Render View (view.render, read-only).
    kit.click_by_name("View").expect("open View menu");
    kit.step_frames(1);
    kit.click_by_name("Render View")
        .expect("click Render View");
    kit.step_frames(3);
    wait_for_console_text(&mut kit, "view.render");

    // 2. Hotkey: 'Q' -> view.toggle_units (read-only, replies with units message).
    kit.feed_event(key_press(egui::Key::Q, egui::Modifiers::NONE));
    kit.step_frames(3);
    wait_for_console_text(&mut kit, "view.toggle_units");

    // 3. Typed tl line: place.move U3 130mm 60mm (mutating command, replies with move message).
    let res = ticad_dsl::exec_line(&mut &kit.shell().state.handle, "place.move U3 130mm 60mm")
        .expect("exec tl line");
    assert!(!res.reply.is_error, "place.move failed: {}", res.reply.text);
    kit.step_frames(3);
    wait_for_console_text(&mut kit, "place.move U3 130 60");
    if !res.reply.text.is_empty() {
        wait_for_console_text(&mut kit, &res.reply.text);
    }

    // Also verify an error command is echoed with its error message.
    let err_reply = kit
        .shell()
        .state
        .handle
        .invoke_wait("place.move", Params::new().text("reference", "NO_SUCH_REF").text("x", "0").text("y", "0"));
    assert!(err_reply.is_error);
    kit.step_frames(3);
    wait_for_console_text(&mut kit, &err_reply.text);

    // Review focus: view-only commands can be hidden by a filter, not dropped.
    kit.click_by_name("Hide view-only")
        .expect("toggle Hide view-only");
    kit.step_frames(3);
    assert!(
        !has_console_text(&kit, "display unit mil"),
        "view-only command should be hidden when filter is active"
    );
    assert!(
        has_console_text(&kit, "place.move U3 130 60"),
        "mutating command should remain visible when view-only filter is active"
    );
    // Uncheck filter: view-only commands reappear (they were not dropped).
    kit.click_by_name("Hide view-only")
        .expect("uncheck Hide view-only");
    kit.step_frames(3);
    wait_for_console_text(&mut kit, "display unit mil");

    // UIG-139: short names by setting in Configure ticad (Preferences).
    if let Some(prefs) = kit.shell().state.prefs_handle().cloned() {
        prefs
            .set(PREF_CONSOLE_SHORT_NAMES, PrefValue::Bool(true))
            .expect("set short names pref");
        let r = ticad_dsl::exec_line(&mut &kit.shell().state.handle, "place.move U3 135mm 60mm")
            .expect("exec second move");
        assert!(!r.reply.is_error);
        kit.step_frames(3);
        wait_for_console_text(&mut kit, "mv U3 135 60");
        prefs
            .set(PREF_CONSOLE_SHORT_NAMES, PrefValue::Bool(false))
            .expect("restore long names pref");
        kit.step_frames(2);
    }

    // Copy log to clipboard.
    kit.click_by_name("Copy").expect("click Copy");
    kit.step_frames(2);
    let copied = kit.copied_text().expect("clipboard text populated");
    assert!(
        copied.contains("place.move U3 130 60"),
        "copied log should contain tl line; got:\n{copied}"
    );

    // Save log to file via inline save bar.
    let tmp_dir = std::env::temp_dir().join(format!("ticad-console-test-{}", std::process::id()));
    let _ = std::fs::create_dir_all(&tmp_dir);
    let save_path = tmp_dir.join("console_log.tl");
    kit.click_by_name("Save").expect("click Save");
    kit.step_frames(2);
    let path_node = kit
        .find_by_name("Save path")
        .expect("save path text field");
    let pos = path_node.bounds.expect("bounds").center();
    kit.click_pos(pos);
    kit.step_frames(1);
    // Select all and replace with our temp path.
    kit.feed_event(key_press(egui::Key::A, egui::Modifiers::COMMAND));
    kit.feed_event(key_press(egui::Key::Backspace, egui::Modifiers::NONE));
    kit.feed_event(egui::Event::Text(save_path.display().to_string()));
    kit.step_frames(2);
    kit.click_by_name("Write file").expect("click Write file");
    kit.step_frames(2);
    let saved = std::fs::read_to_string(&save_path).expect("saved console log file");
    assert!(
        saved.contains("place.move U3 130 60"),
        "saved log should contain tl line; got:\n{saved}"
    );

    let _ = std::fs::remove_dir_all(&tmp_dir);
}
