use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use ticad_edit::commands::check::PREF_DRC_ALWAYS_REFILL;
use ticad_edit::prefs::PrefValue;
use ticad_engine::command::Params;
use ticad_ui::app::HeadlessShell;
use ticad_ui::notifications::stale_zone_count;
use ticad_ui::Live;

fn temp_board_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("ticad-drc-prefill-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn create_filled_zone_board(dir: &Path, filename: &str) -> PathBuf {
    let pcb = dir.join(filename);
    let src = r#"(kicad_pcb (version 20240108) (generator "pcbnew")
  (general (thickness 1.6))
  (paper "A4")
  (layers (0 "F.Cu" signal) (31 "B.Cu" signal) (44 "Edge.Cuts" user))
  (net 0 "")
  (net 1 "GND")
  (net 2 "VCC")
  (gr_rect (start 0 0) (end 40 40) (stroke (width 0.1)) (layer "Edge.Cuts") (uuid "edge-1"))
  (via (at 10 10) (size 0.8) (drill 0.4) (layers "F.Cu" "B.Cu") (net 1) (uuid "via-1"))
  (zone (net 1) (net_name "GND") (layer "F.Cu") (uuid "z-1") (name "Z_GND")
    (connect_pads (clearance 0.2))
    (min_thickness 0.2)
    (fill yes (thermal_gap 0.3) (thermal_bridge_width 0.4))
    (polygon (pts (xy 2 2) (xy 38 2) (xy 38 38) (xy 2 38))))
)
"#;
    std::fs::write(&pcb, src).unwrap();
    let mut engine = ticad_dsl::front_end_engine();
    engine.open(&pcb).unwrap();
    let handle = ticad_engine::handle::EngineHandle::spawn(engine);
    for line in ["zone.fill_all", "board.save"] {
        let r = ticad_dsl::exec_line(&mut &handle, line).unwrap();
        assert!(!r.reply.is_error, "{line} failed: {}", r.reply.text);
    }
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

fn step_frame(shell: &mut HeadlessShell, t_ms: &mut u64) {
    shell.shell.state.poll_changes();
    *t_ms += 50;
    shell.step_input(
        egui::Event::PointerMoved(egui::pos2(10.0, 10.0)),
        Duration::from_millis(*t_ms),
    );
}

fn wait_for_text(
    shell: &mut HeadlessShell,
    needle: &str,
    timeout: Duration,
    t_ms: &mut u64,
) -> String {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        step_frame(shell, t_ms);
        let texts = shell.visible_strings().join("\n");
        if texts.contains(needle) {
            return texts;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    shell.visible_strings().join("\n")
}

fn wait_until_stale(shell: &mut HeadlessShell, expected_stale: bool, timeout: Duration, t_ms: &mut u64) {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        step_frame(shell, t_ms);
        let count = shell
            .shell
            .state
            .snapshot
            .as_deref()
            .map_or(0, stale_zone_count);
        if (count > 0) == expected_stale {
            return;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    let count = shell
        .shell
        .state
        .snapshot
        .as_deref()
        .map_or(0, stale_zone_count);
    panic!("timed out waiting for stale={expected_stale}, got count={count}");
}

fn wait_for_log_growth(shell: &mut HeadlessShell, prev_len: usize, timeout: Duration, t_ms: &mut u64) {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        step_frame(shell, t_ms);
        if shell.shell.state.log.len() > prev_len {
            return;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    panic!("timed out waiting for DRC log entry (len stayed {prev_len})");
}

// req: REQ_RUL_102
#[test]
fn req_rul_102_prompt_to_refill_before_drc() {
    let dir = temp_board_dir("prompt");
    let pcb = create_filled_zone_board(&dir, "demo.kicad_pcb");

    let mut shell = HeadlessShell::new_with_live(Some(pcb), [1280, 720], Live::default())
        .expect("headless shell starts");
    shell.render_initial();
    let mut t_ms = 100u64;

    // 1. Not stale: no prompt, DRC runs directly.
    wait_until_stale(&mut shell, false, Duration::from_secs(5), &mut t_ms);
    let log_before = shell.shell.state.log.len();
    shell.shell.state.send_command("check.drc", Params::new());
    step_frame(&mut shell, &mut t_ms);
    let visible = shell.visible_strings().join("\n");
    assert!(
        !visible.contains("Refill and Run"),
        "prompt must not appear when zones are not stale: {visible}"
    );
    wait_for_log_growth(&mut shell, log_before, Duration::from_secs(10), &mut t_ms);

    // Make the zone stale by placing a VCC via inside the filled GND zone.
    shell.shell.state.send_command(
        "via.place",
        Params::new().text("at", "20,20").text("net", "VCC"),
    );
    wait_until_stale(&mut shell, true, Duration::from_secs(5), &mut t_ms);

    // 2a. Stale -> Cancel: dialog closes, DRC does not run, zone stays stale.
    let log_before_cancel = shell.shell.state.log.len();
    shell.shell.state.send_command("check.drc", Params::new());
    let prompt_texts = wait_for_text(&mut shell, "Refill and Run", Duration::from_secs(2), &mut t_ms);
    assert!(prompt_texts.contains("Run Anyway"), "missing Run Anyway: {prompt_texts}");
    assert!(prompt_texts.contains("Cancel"), "missing Cancel: {prompt_texts}");

    let cancel_rect = shell.find_text_rect("Cancel").expect("Cancel button rect");
    click_at(&mut shell, cancel_rect.center(), &mut t_ms);
    step_frame(&mut shell, &mut t_ms);
    let after_cancel = shell.visible_strings().join("\n");
    assert!(!after_cancel.contains("Refill and Run"), "dialog should close on Cancel: {after_cancel}");
    assert_eq!(shell.shell.state.log.len(), log_before_cancel, "Cancel must not run DRC");
    assert!(
        shell.shell.state.snapshot.as_deref().map_or(0, stale_zone_count) > 0,
        "Cancel must leave zone stale"
    );

    // 2b. Stale -> Run Anyway: dialog closes, DRC runs without refilling, zone stays stale.
    let log_before_anyway = shell.shell.state.log.len();
    shell.shell.state.send_command("check.drc", Params::new());
    wait_for_text(&mut shell, "Run Anyway", Duration::from_secs(2), &mut t_ms);
    let anyway_rect = shell.find_text_rect("Run Anyway").expect("Run Anyway button rect");
    click_at(&mut shell, anyway_rect.center(), &mut t_ms);
    wait_for_log_growth(&mut shell, log_before_anyway, Duration::from_secs(10), &mut t_ms);
    assert!(
        shell.shell.state.snapshot.as_deref().map_or(0, stale_zone_count) > 0,
        "Run Anyway must leave zone stale"
    );

    // 2c. Stale -> Refill and Run: dialog closes, zones refill, DRC runs.
    let log_before_refill = shell.shell.state.log.len();
    shell.shell.state.send_command("check.drc", Params::new());
    wait_for_text(&mut shell, "Refill and Run", Duration::from_secs(2), &mut t_ms);
    let refill_rect = shell.find_text_rect("Refill and Run").expect("Refill and Run button rect");
    click_at(&mut shell, refill_rect.center(), &mut t_ms);
    wait_until_stale(&mut shell, false, Duration::from_secs(10), &mut t_ms);
    wait_for_log_growth(&mut shell, log_before_refill, Duration::from_secs(10), &mut t_ms);

    // 3. Setting to always refill: stale zone refills automatically with no prompt.
    shell.shell.state.send_command(
        "via.place",
        Params::new().text("at", "25,25").text("net", "VCC"),
    );
    wait_until_stale(&mut shell, true, Duration::from_secs(5), &mut t_ms);
    shell
        .shell
        .state
        .prefs_handle()
        .expect("prefs handle")
        .set(PREF_DRC_ALWAYS_REFILL, PrefValue::Bool(true))
        .expect("set always refill pref");

    let log_before_auto = shell.shell.state.log.len();
    shell.shell.state.send_command("check.drc", Params::new());
    step_frame(&mut shell, &mut t_ms);
    let auto_visible = shell.visible_strings().join("\n");
    assert!(
        !auto_visible.contains("Refill and Run"),
        "prompt must not appear when always-refill setting is enabled: {auto_visible}"
    );
    wait_until_stale(&mut shell, false, Duration::from_secs(10), &mut t_ms);
    wait_for_log_growth(&mut shell, log_before_auto, Duration::from_secs(10), &mut t_ms);

    drop(shell);
    let _ = std::fs::remove_dir_all(&dir);
}
