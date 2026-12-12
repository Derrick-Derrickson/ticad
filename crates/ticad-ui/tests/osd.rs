mod common;

use common::TempBoard;
use std::time::Duration;
use ticad_edit::keymap::{Context, KeySequence};
use ticad_engine::command::Params;
use ticad_ui::app::HeadlessShell;

// req: REQ_UI_078
#[test]
fn req_ui_078_indicator_on_display_toggle() {
    let mut shell =
        HeadlessShell::new_with_private_jobs(None, [1024, 640]).expect("headless shell starts");
    // The OSD belongs to the board canvas; with no board the start page is shown instead.
    let _board = TempBoard::open_in(&mut shell, "osd-flip");
    shell.render_initial();

    // Bind a hotkey for a display-mode toggle (view.flip) in the canvas context.
    {
        let km = shell
            .shell
            .state
            .keymap_handle()
            .expect("keymap handle present");
        let mut guard = km.lock();
        guard
            .bind(
                Context::Canvas,
                KeySequence::parse("Ctrl+F").expect("valid key sequence"),
                "view.flip",
            )
            .expect("bind view.flip");
    }

    // Focus the canvas by clicking its center so key events route to Context::Canvas.
    let canvas_rect = shell
        .regions()
        .canvas
        .expect("canvas rect should be laid out");
    assert!(
        canvas_rect.width() > 100.0 && canvas_rect.height() > 100.0,
        "canvas rect should be laid out: {canvas_rect:?}"
    );
    shell.step_input(
        egui::Event::PointerButton {
            pos: canvas_rect.center(),
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: egui::Modifiers::NONE,
        },
        Duration::from_millis(50),
    );
    shell.step_input(
        egui::Event::PointerButton {
            pos: canvas_rect.center(),
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        },
        Duration::from_millis(60),
    );
    let focus_before = shell.focused_id();

    // Press the hotkey at t = 100 ms: indicator must appear in the frame of the key.
    shell.step_input(
        egui::Event::Key {
            key: egui::Key::F,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::CTRL,
        },
        Duration::from_millis(100),
    );

    let indicator_text = "View: Bottom (Flipped)";
    let visible = shell.visible_strings().join("\n");
    assert!(
        visible.contains(indicator_text),
        "expected OSD indicator '{indicator_text}' in the frame of the key; got:\n{visible}"
    );

    // Must not steal focus (UIG-062).
    assert_eq!(
        shell.focused_id(),
        focus_before,
        "OSD indicator must not take keyboard focus"
    );

    // Must be centred near the bottom of the canvas (UIG-062).
    let osd_rect = shell
        .find_text_rect(indicator_text)
        .expect("OSD indicator text rect should be recorded");
    let center_dx = (osd_rect.center().x - canvas_rect.center().x).abs();
    assert!(
        center_dx < 24.0,
        "OSD indicator should be horizontally centred in canvas: osd={osd_rect:?}, canvas={canvas_rect:?}"
    );
    assert!(
        osd_rect.center().y > canvas_rect.center().y && osd_rect.max.y <= canvas_rect.max.y,
        "OSD indicator should be near the bottom of the canvas: osd={osd_rect:?}, canvas={canvas_rect:?}"
    );

    // Must not block input: clicking directly on the OSD rect does not focus an OSD widget
    // and keeps canvas focus intact.
    shell.step_input(
        egui::Event::PointerButton {
            pos: osd_rect.center(),
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: egui::Modifiers::NONE,
        },
        Duration::from_millis(200),
    );
    shell.step_input(
        egui::Event::PointerButton {
            pos: osd_rect.center(),
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        },
        Duration::from_millis(210),
    );
    assert_eq!(shell.focused_id(), focus_before);

    // Still visible before 1 s has elapsed (t = 600 ms -> 500 ms elapsed).
    shell.render_frame(Duration::from_millis(600));
    assert!(
        shell.visible_strings().iter().any(|s| s == indicator_text),
        "OSD indicator should remain visible before 1 s has elapsed"
    );

    // Gone after 1 s (t = 1150 ms -> 1050 ms elapsed).
    shell.render_frame(Duration::from_millis(1150));
    assert!(
        !shell.visible_strings().iter().any(|s| s == indicator_text),
        "OSD indicator should disappear after 1 s"
    );

    // Non-hotkey invocation (menu/palette/command line) must NOT show the OSD indicator.
    shell
        .shell
        .state
        .send_command("view.flip", Params::new());
    shell.render_frame(Duration::from_millis(1200));
    assert!(
        !shell.visible_strings().iter().any(|s| s.contains("View:")),
        "OSD indicator must only be shown for hotkey invocations, got: {:?}",
        shell.visible_strings()
    );
}

#[test]
fn osd_works_for_ratsnest_and_outline_toggles_by_hotkey() {
    let mut shell =
        HeadlessShell::new_with_private_jobs(None, [1024, 640]).expect("headless shell starts");
    let _board = TempBoard::open_in(&mut shell, "osd-ratsnest");
    shell.render_initial();

    {
        let km = shell
            .shell
            .state
            .keymap_handle()
            .expect("keymap handle present");
        let mut guard = km.lock();
        guard
            .bind(
                Context::Canvas,
                KeySequence::parse("Ctrl+R").expect("valid key sequence"),
                "view.ratsnest_toggle",
            )
            .expect("bind view.ratsnest_toggle");
        guard
            .bind(
                Context::Canvas,
                KeySequence::parse("Ctrl+J").expect("valid key sequence"),
                "view.fill track outline",
            )
            .expect("bind view.fill");
    }

    let canvas_rect = shell
        .regions()
        .canvas
        .expect("canvas rect should be laid out");
    shell.step_input(
        egui::Event::PointerButton {
            pos: canvas_rect.center(),
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: egui::Modifiers::NONE,
        },
        Duration::from_millis(50),
    );
    shell.step_input(
        egui::Event::PointerButton {
            pos: canvas_rect.center(),
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        },
        Duration::from_millis(60),
    );

    shell.step_input(
        egui::Event::Key {
            key: egui::Key::R,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::CTRL,
        },
        Duration::from_millis(100),
    );
    assert!(
        shell
            .visible_strings()
            .iter()
            .any(|s| s == "Ratsnest: Off" || s == "Ratsnest: On"),
        "expected ratsnest OSD indicator, got: {:?}",
        shell.visible_strings()
    );

    shell.step_input(
        egui::Event::Key {
            key: egui::Key::J,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::CTRL,
        },
        Duration::from_millis(150),
    );
    assert!(
        shell
            .visible_strings()
            .iter()
            .any(|s| s == "Tracks: Outline"),
        "expected outline OSD indicator, got: {:?}",
        shell.visible_strings()
    );
}
