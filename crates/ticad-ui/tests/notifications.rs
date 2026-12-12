use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use ticad_engine::command::Params;
use ticad_ui::app::HeadlessShell;
use ticad_ui::notifications::KEY_STALE_ZONES;
use ticad_ui::Live;

fn temp_board_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("ticad-notifications-{name}-{}", std::process::id()));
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

fn wait_for_text(
    shell: &mut HeadlessShell,
    needle: &str,
    timeout: Duration,
    t_ms: &mut u64,
) -> String {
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
        std::thread::sleep(Duration::from_millis(30));
    }
    shell.visible_strings().join("\n")
}

fn wait_until_absent(
    shell: &mut HeadlessShell,
    needle: &str,
    timeout: Duration,
    t_ms: &mut u64,
) -> String {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        shell.shell.state.poll_changes();
        *t_ms += 50;
        shell.step_input(
            egui::Event::PointerMoved(egui::pos2(10.0, 10.0)),
            Duration::from_millis(*t_ms),
        );
        let texts = shell.visible_strings().join("\n");
        if !texts.contains(needle) {
            return texts;
        }
        std::thread::sleep(Duration::from_millis(30));
    }
    shell.visible_strings().join("\n")
}

// req: REQ_UI_212
#[test]
fn req_ui_212_non_modal_bars_for_stale_fill_and_changed_file() {
    let dir = temp_board_dir("stale-and-file");
    let pcb = create_filled_zone_board(&dir, "demo.kicad_pcb");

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

    assert!(
        no_messages_but_gpu_notice(&shell.shell.state.messages),
        "no notification bars on fresh filled board"
    );

    // 1. Stale zone fill condition: place a VCC via inside the filled GND zone.
    shell.shell.state.send_command(
        "via.place",
        Params::new().text("at", "20,20").text("net", "VCC"),
    );

    let texts = wait_for_text(&mut shell, "out of date", Duration::from_secs(5), &mut t_ms);
    assert!(texts.contains("Refill"), "Refill action missing: {texts}");
    let stale_bars = shell
        .shell
        .state
        .messages
        .messages()
        .iter()
        .filter(|m| m.key.as_deref() == Some(KEY_STALE_ZONES))
        .count();
    assert_eq!(stale_bars, 1, "expected exactly one stale-zone bar");

    // Non-modal: editing continues while the stale-zone bar is shown.
    let rev_before_edit = shell.shell.state.snapshot.as_ref().unwrap().rev;
    shell.shell.state.send_command(
        "via.place",
        Params::new().text("at", "15,15"),
    );
    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline {
        shell.shell.state.poll_changes();
        if shell
            .shell
            .state
            .snapshot
            .as_ref()
            .is_some_and(|s| s.rev > rev_before_edit)
        {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(
        shell.shell.state.snapshot.as_ref().unwrap().rev > rev_before_edit,
        "editing must continue while stale-zone bar is visible"
    );
    // Still only one stale-zone bar after another edit.
    let stale_bars_after = shell
        .shell
        .state
        .messages
        .messages()
        .iter()
        .filter(|m| m.key.as_deref() == Some(KEY_STALE_ZONES))
        .count();
    assert_eq!(stale_bars_after, 1, "expected one stale-zone bar after second edit");

    // Clicking Refill invokes zone.fill_stale and removes the bar once refilled.
    let refill_rect = shell.find_text_rect("Refill").expect("Refill button rect");
    click_at(&mut shell, refill_rect.center(), &mut t_ms);
    let after_refill = wait_until_absent(&mut shell, "out of date", Duration::from_secs(5), &mut t_ms);
    assert!(
        !after_refill.contains("out of date"),
        "stale-zone bar should be removed after Refill: {after_refill}"
    );

    // 2. Changed file on disk condition: external modification triggers non-modal bar.
    let ext_pcb = dir.join("ext.kicad_pcb");
    let mut ext_engine = ticad_dsl::front_end_engine();
    ext_engine.new_board(&ext_pcb, 2, &[], None).unwrap();
    let ext_handle = ticad_engine::handle::EngineHandle::spawn(ext_engine);
    let r = ticad_dsl::exec_line(&mut &ext_handle, "outline 0,0 50,50").unwrap();
    assert!(!r.reply.is_error, "ext outline failed: {}", r.reply.text);
    let external_text = ext_handle
        .query(|e| e.session.as_ref().unwrap().to_kicad_string())
        .unwrap();
    std::fs::write(&pcb, &external_text).unwrap();

    let file_texts = wait_for_text(&mut shell, "changed on disk", Duration::from_secs(5), &mut t_ms);
    assert!(file_texts.contains("Reload"), "Reload button missing: {file_texts}");
    assert!(
        file_texts.contains("Keep My Version"),
        "Keep My Version button missing: {file_texts}"
    );

    // Non-modal: editing continues while the file-changed bar is shown.
    let rev_before_file_edit = shell.shell.state.snapshot.as_ref().unwrap().rev;
    shell.shell.state.send_command(
        "via.place",
        Params::new().text("at", "25,25"),
    );
    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline {
        shell.shell.state.poll_changes();
        if shell
            .shell
            .state
            .snapshot
            .as_ref()
            .is_some_and(|s| s.rev > rev_before_file_edit)
        {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(
        shell.shell.state.snapshot.as_ref().unwrap().rev > rev_before_file_edit,
        "editing must continue while file-changed bar is visible"
    );

    // Clicking Reload invokes file.revert and removes the bar.
    let reload_rect = shell.find_text_rect("Reload").expect("Reload button rect");
    click_at(&mut shell, reload_rect.center(), &mut t_ms);
    let after_reload = wait_until_absent(&mut shell, "changed on disk", Duration::from_secs(5), &mut t_ms);
    assert!(
        !after_reload.contains("changed on disk"),
        "file-changed bar should be removed after Reload: {after_reload}"
    );

    let _ = shell.shell.state.handle.close_clean();
    let _ = std::fs::remove_dir_all(&dir);
}

/// True when the message bar holds nothing but the software-renderer notice, which headless
/// runs without a GPU (CI's lavapipe) always show.
fn no_messages_but_gpu_notice(bar: &ticad_ui::status::MessageBar) -> bool {
    bar.messages()
        .iter()
        .all(|m| m.key.as_deref() == Some(ticad_ui::sw_notice::KEY_SOFTWARE_RENDERER))
}
