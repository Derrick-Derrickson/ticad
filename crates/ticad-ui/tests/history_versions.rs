use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use ticad_engine::command::Params;
use ticad_project::{History, HistoryKind};
use ticad_ui::panels::history_versions::{VersionRow, VersionsPanel};
use ticad_ui::panels::{DefaultPlacement, DockEdge};
use ticad_ui::testkit::UiTestKit;
use ticad_ui::widgets::item_table::TableModelSlot;

fn corpus_board() -> PathBuf {
    let root = std::env::var_os("TICAD_CORPUS")
        .map(PathBuf::from)
        .unwrap_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus"));
    root.join("boards/pic_programmer/pic_programmer.kicad_pcb")
}

fn board_text_with_u3_at(src_board: &Path, x: &str, y: &str) -> String {
    let tmp = src_board.with_file_name("tmp_gen.kicad_pcb");
    std::fs::copy(src_board, &tmp).unwrap();
    let mut engine = ticad_engine::Engine::new();
    engine.open(&tmp).unwrap();
    let reg = ticad_edit::commands::registry();
    let r = reg.invoke(
        &mut engine,
        "place.move",
        Params::new().text("reference", "U3").text("x", x).text("y", y),
    );
    assert!(!r.is_error, "{}", r.text);
    let r = reg.invoke(&mut engine, "board.save", Params::new());
    assert!(!r.is_error, "{}", r.text);
    let text = std::fs::read_to_string(&tmp).unwrap();
    let _ = std::fs::remove_file(&tmp);
    let _ = std::fs::remove_dir_all(History::dir_for_board(&tmp));
    text
}

fn wait_for_rows(kit: &mut UiTestKit, rows_handle: &Arc<Mutex<Vec<VersionRow>>>, expected: usize) {
    for _ in 0..50 {
        kit.step_frames(2);
        if rows_handle.lock().unwrap().len() == expected {
            kit.settle();
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    panic!(
        "timed out waiting for {expected} history rows (got {})",
        rows_handle.lock().unwrap().len()
    );
}

fn wait_for_model_version(kit: &mut UiTestKit, slot: &TableModelSlot, min_version: u64) {
    for _ in 0..50 {
        kit.step_frames(2);
        if slot.snapshot().version >= min_version {
            kit.step_frames(2);
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    panic!("timed out waiting for table model version >= {min_version}");
}

fn find_filter_input_pos(kit: &UiTestKit) -> egui::Pos2 {
    kit.widget_tree()
        .into_iter()
        .find(|n| {
            n.role == egui::accesskit::Role::TextInput
                && n.name.as_deref() != Some("Command line")
        })
        .and_then(|n| n.bounds)
        .map(|b| b.center())
        .expect("table filter TextInput should exist")
}

fn find_row_pos(kit: &UiTestKit, needle: &str) -> egui::Pos2 {
    let tree = kit.widget_tree();
    tree.iter()
        .find(|n| {
            n.name
                .as_deref()
                .is_some_and(|name| name.contains(needle) && name.contains(" | "))
        })
        .and_then(|n| n.bounds)
        .map(|b| egui::pos2(b.left() + 24.0, b.center().y))
        .unwrap_or_else(|| {
            let names: Vec<_> = tree.iter().filter_map(|n| n.name.as_deref()).collect();
            panic!("table row containing {needle:?} should exist in widget tree; names={names:?}")
        })
}

// req: REQ_UI_184
#[test]
fn req_ui_184_history_browsed_by_timestamp_in_panel() {
    let mut kit =
        UiTestKit::with_corpus_board(&corpus_board(), [1400, 900]).expect("headless ui starts");
    let board_path = kit
        .shell()
        .state
        .board_path
        .clone()
        .expect("board path set");
    let board_text_1 = std::fs::read_to_string(&board_path).expect("read board_text_1");
    let board_text_2 = board_text_with_u3_at(&board_path, "140", "60");
    let board_text_3 = board_text_with_u3_at(&board_path, "150", "70");

    // Record three saves at distinct timestamps (different dates) using an injected clock.
    let ts_old = 1_768_046_400_000_u64;
    let ts_mid = 1_771_156_800_000_u64;
    let ts_new = 1_774_008_000_000_u64;
    let clock_ms = Arc::new(AtomicU64::new(ts_old));
    let clock_ref = Arc::clone(&clock_ms);
    let history = History::open_with_clock(&board_path, move || {
        clock_ref.load(Ordering::Relaxed)
    })
    .expect("open history");

    history
        .record(&board_text_1, HistoryKind::Save)
        .expect("record oldest save");

    clock_ms.store(ts_mid, Ordering::Relaxed);
    history
        .record(&board_text_2, HistoryKind::Save)
        .expect("record middle save");

    clock_ms.store(ts_new, Ordering::Relaxed);
    history
        .record(&board_text_3, HistoryKind::Save)
        .expect("record newest save");

    let panel = VersionsPanel::new();
    let shared_rows = panel.rows_handle();
    let visible_rows = panel.visible_rows_handle();
    kit.shell_mut().add_panel_with_default(
        Box::new(panel),
        DefaultPlacement::docked(DockEdge::Trailing),
    );
    kit.render_initial();

    // UIG-021: panel title, toggle, and palette command.
    assert!(kit
        .shell()
        .panel_toggles()
        .iter()
        .any(|t| t.id == "versions" && t.title == "Versions"));

    wait_for_rows(&mut kit, &shared_rows, 3);

    let t_new = ticad_platform::format_local_timestamp(ts_new);
    let t_mid = ticad_platform::format_local_timestamp(ts_mid);
    let t_old = ticad_platform::format_local_timestamp(ts_old);

    // Verify newest-first ordering in the loaded rows and visible table projection.
    let rows = shared_rows.lock().unwrap().clone();
    assert_eq!(rows.len(), 3);
    assert_eq!(rows[0].timestamp_ms, ts_new);
    assert_eq!(rows[0].formatted_time, t_new);
    assert_eq!(rows[1].timestamp_ms, ts_mid);
    assert_eq!(rows[1].formatted_time, t_mid);
    assert_eq!(rows[2].timestamp_ms, ts_old);
    assert_eq!(rows[2].formatted_time, t_old);
    assert_eq!(*visible_rows.lock().unwrap(), vec![0, 1, 2]);

    // Filter by date (take the date part of the middle timestamp).
    let date_token = t_mid.split_whitespace().next().unwrap_or(&t_mid).to_owned();
    let filter_pos = find_filter_input_pos(&kit);
    kit.click_pos(filter_pos);
    kit.feed_event(egui::Event::Text(date_token));
    kit.settle();

    let filtered = visible_rows.lock().unwrap().clone();
    assert_eq!(
        filtered,
        vec![1],
        "filtering by middle save date should keep only row 1 ({t_mid:?})"
    );
}

#[test]
fn restore_button_invokes_command() {
    let mut kit =
        UiTestKit::with_corpus_board(&corpus_board(), [1400, 900]).expect("headless ui starts");
    let board_path = kit
        .shell()
        .state
        .board_path
        .clone()
        .expect("board path set");
    let orig_x = kit
        .shell()
        .state
        .snapshot
        .as_ref()
        .unwrap()
        .board
        .footprint("U3")
        .unwrap()
        .pos
        .x;
    let board_text_orig = std::fs::read_to_string(&board_path).expect("read orig");
    let board_text_moved = board_text_with_u3_at(&board_path, "140", "60");

    let ts_old = 1_768_046_400_000_u64;
    let ts_new = 1_771_156_800_000_u64;
    let clock_ms = Arc::new(AtomicU64::new(ts_old));
    let clock_ref = Arc::clone(&clock_ms);
    let history = History::open_with_clock(&board_path, move || {
        clock_ref.load(Ordering::Relaxed)
    })
    .expect("open history");
    history
        .record(&board_text_orig, HistoryKind::Save)
        .expect("record original");

    // Move U3 on the live board and record the moved version in history.
    kit.shell_mut().state.send_command(
        "place.move",
        Params::new()
            .text("reference", "U3")
            .text("x", "140")
            .text("y", "60"),
    );
    for _ in 0..30 {
        kit.step_frame();
        if kit
            .shell()
            .state
            .snapshot
            .as_ref()
            .unwrap()
            .board
            .footprint("U3")
            .unwrap()
            .pos
            .x
            == 140_000_000
        {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    clock_ms.store(ts_new, Ordering::Relaxed);
    history
        .record(&board_text_moved, HistoryKind::Save)
        .expect("record moved");

    let panel = VersionsPanel::new();
    let shared_rows = panel.rows_handle();
    kit.shell_mut().add_panel_with_default(
        Box::new(panel),
        DefaultPlacement::docked(DockEdge::Trailing),
    );
    kit.render_initial();
    wait_for_rows(&mut kit, &shared_rows, 2);

    // Click row 0 (newest, which moved U3) via widget tree and click Show Differences.
    let rows_snapshot = shared_rows.lock().unwrap().clone();
    let newest_pos = find_row_pos(&kit, &rows_snapshot[0].formatted_time);
    kit.click_pos(newest_pos);
    kit.settle();
    let diff_btn = kit
        .find_by_name("Show Differences")
        .expect("Show Differences button should exist");
    assert!(
        !diff_btn.disabled,
        "Show Differences button should be enabled after selecting row 0"
    );
    kit.click_by_name("Show Differences")
        .expect("Show Differences button should be clickable");
    let labels: Vec<String> = kit
        .widget_tree()
        .into_iter()
        .filter_map(|n| n.name)
        .collect();
    assert!(
        labels.iter().any(|s| s.contains("Footprint U3")),
        "Show Differences should list changed footprint U3; rows={:?}; labels={labels:?}",
        rows_snapshot[0]
    );
    kit.click_by_name("Hide Differences")
        .expect("Hide Differences button should be clickable");

    // Click row 1 (oldest) via widget tree.
    let oldest_id = rows_snapshot[1].id.clone();
    let oldest_pos = find_row_pos(&kit, &rows_snapshot[1].formatted_time);
    kit.click_pos(oldest_pos);
    kit.settle();

    let restore_btn = kit
        .find_by_name("Restore Version")
        .expect("Restore Version button should exist");
    assert!(
        !restore_btn.disabled,
        "Restore Version button should be enabled after selecting a row"
    );
    kit.click_by_name("Restore Version")
        .expect("Restore Version button should be clickable");

    let mut restored = false;
    for _ in 0..40 {
        kit.step_frames(2);
        if kit
            .shell()
            .state
            .snapshot
            .as_ref()
            .and_then(|s| s.board.footprint("U3"))
            .is_some_and(|fp| fp.pos.x == orig_x)
        {
            restored = true;
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(
        restored,
        "Restore Version should invoke file.history_restore for {oldest_id} and restore U3"
    );
    assert!(
        kit.shell()
            .state
            .log
            .iter()
            .any(|line| line.contains(&oldest_id) && line.contains("restored")),
        "shell log should record restore of selected version {oldest_id}; log={:?}",
        kit.shell().state.log
    );
}

#[test]
fn selection_preserved_when_new_entry_recorded() {
    let mut kit =
        UiTestKit::with_corpus_board(&corpus_board(), [1400, 900]).expect("headless ui starts");
    let board_path = kit
        .shell()
        .state
        .board_path
        .clone()
        .expect("board path set");
    let orig_x = kit
        .shell()
        .state
        .snapshot
        .as_ref()
        .unwrap()
        .board
        .footprint("U3")
        .unwrap()
        .pos
        .x;
    let board_text_orig = std::fs::read_to_string(&board_path).expect("read orig");
    let board_text_mid = board_text_with_u3_at(&board_path, "140", "60");
    let board_text_new = board_text_with_u3_at(&board_path, "150", "70");

    let ts_old = 1_768_046_400_000_u64;
    let ts_mid = 1_771_156_800_000_u64;
    let ts_new = 1_774_008_000_000_u64;
    let clock_ms = Arc::new(AtomicU64::new(ts_old));
    let clock_ref = Arc::clone(&clock_ms);
    let history = History::open_with_clock(&board_path, move || {
        clock_ref.load(Ordering::Relaxed)
    })
    .expect("open history");
    history
        .record(&board_text_orig, HistoryKind::Save)
        .expect("record orig");
    clock_ms.store(ts_mid, Ordering::Relaxed);
    history
        .record(&board_text_mid, HistoryKind::Save)
        .expect("record mid");

    // Move U3 on the live board away from orig_x.
    kit.shell_mut().state.send_command(
        "place.move",
        Params::new()
            .text("reference", "U3")
            .text("x", "150")
            .text("y", "70"),
    );
    for _ in 0..30 {
        kit.step_frame();
        if kit
            .shell()
            .state
            .snapshot
            .as_ref()
            .unwrap()
            .board
            .footprint("U3")
            .unwrap()
            .pos
            .x
            == 150_000_000
        {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }

    let panel = VersionsPanel::new();
    let shared_rows = panel.rows_handle();
    kit.shell_mut().add_panel_with_default(
        Box::new(panel),
        DefaultPlacement::docked(DockEdge::Trailing),
    );
    kit.render_initial();
    wait_for_rows(&mut kit, &shared_rows, 2);

    // Select the older (orig) version at row 1.
    let rows_before = shared_rows.lock().unwrap().clone();
    assert_eq!(rows_before[1].timestamp_ms, ts_old);
    let orig_pos = find_row_pos(&kit, &rows_before[1].formatted_time);
    kit.click_pos(orig_pos);
    kit.settle();

    // Record a new entry so every index shifts down by 1 (orig moves from index 1 to index 2).
    clock_ms.store(ts_new, Ordering::Relaxed);
    history
        .record(&board_text_new, HistoryKind::Save)
        .expect("record newest");
    kit.feed_event(egui::Event::PointerMoved(orig_pos));
    wait_for_rows(&mut kit, &shared_rows, 3);

    // Clicking Restore Version without re-selecting must still restore orig (ts_old), not mid.
    kit.click_by_name("Restore Version")
        .expect("Restore Version button should be clickable");

    let mut restored_orig = false;
    for _ in 0..40 {
        kit.step_frames(2);
        if kit
            .shell()
            .state
            .snapshot
            .as_ref()
            .and_then(|s| s.board.footprint("U3"))
            .is_some_and(|fp| fp.pos.x == orig_x)
        {
            restored_orig = true;
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(
        restored_orig,
        "selection must stay bound to the chosen version (ts_old) after a new entry shifts indices"
    );
}

#[test]
fn empty_history_shows_placeholder() {
    let mut kit =
        UiTestKit::with_corpus_board(&corpus_board(), [1400, 900]).expect("headless ui starts");
    let panel = VersionsPanel::new();
    let slot = panel.slot_handle();
    kit.shell_mut().add_panel_with_default(
        Box::new(panel),
        DefaultPlacement::docked(DockEdge::Trailing),
    );
    kit.render_initial();
    wait_for_model_version(&mut kit, &slot, 1);

    let snap = slot.snapshot();
    assert!(snap.rows.is_empty());
    assert_eq!(
        snap.empty_message,
        "No local history versions yet. Save the board to record a version."
    );
}
