//! Acceptance tests for the software renderer notice and persistent status-bar indicator
//! (T2.121, REQ_UI_285, ARCH_UI_013, ARCH_REND_001, UIG-024, UIG-113).

use std::time::Duration;

use ticad_render::gpu::{hardware_adapters, DeviceKind};
use ticad_ui::app::HeadlessShell;
use ticad_ui::sw_notice::{apply_gpu_notice, KEY_SOFTWARE_RENDERER};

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

// req: REQ_UI_285
#[test]
fn req_ui_285_software_renderer_notice_and_indicator() {
    // 1. Forced software fallback: startup message bar names the reason and status-bar indicator
    //    is visible, and remains visible for the rest of the session after dismissing the bar.
    let mut sw_shell = HeadlessShell::new_with_adapter(None, [1280, 800], Some("software"))
        .expect("headless shell starts on software adapter");
    assert_eq!(sw_shell.adapter_kind(), DeviceKind::Software);
    sw_shell.render_initial();

    let bar_msgs: Vec<_> = sw_shell
        .shell
        .state
        .messages
        .messages()
        .iter()
        .filter(|m| m.key.as_deref() == Some(KEY_SOFTWARE_RENDERER))
        .collect();
    assert_eq!(
        bar_msgs.len(),
        1,
        "expected one software-renderer startup message bar, got: {:?}",
        sw_shell.shell.state.messages.messages()
    );

    let initial_texts = sw_shell.visible_strings().join("\n");
    assert!(
        initial_texts.to_lowercase().contains("software renderer"),
        "startup UI must mention software renderer: {initial_texts}"
    );
    assert!(
        initial_texts.contains("Vulkan 1.2") || initial_texts.contains("driver"),
        "startup message bar must name the fallback reason: {initial_texts}"
    );
    assert!(
        sw_shell.shell.state.status.software_renderer,
        "status bar software_renderer flag must be set"
    );

    // Status-bar indicator must be present as text in the status bar region (UIG-024).
    let status_bar_rect = sw_shell
        .regions()
        .status_bar
        .expect("status_bar region present");
    let sw_status_rect = sw_shell
        .find_text_rect("Software renderer")
        .expect("Software renderer indicator text in status bar");
    assert!(
        status_bar_rect.intersects(sw_status_rect),
        "Software renderer indicator {sw_status_rect:?} must be inside status_bar {status_bar_rect:?}"
    );

    // Dismiss the startup message bar and verify the bar disappears while the indicator remains.
    let dismiss_rect = sw_shell
        .find_text_rect("Dismiss")
        .expect("Dismiss button on software renderer message bar");
    let mut t_ms = 100u64;
    click_at(&mut sw_shell, dismiss_rect.center(), &mut t_ms);
    for _ in 0..4 {
        t_ms += 16;
        sw_shell.step_idle(Duration::from_millis(t_ms));
    }

    assert!(
        !sw_shell
            .shell
            .state
            .messages
            .messages()
            .iter()
            .any(|m| m.key.as_deref() == Some(KEY_SOFTWARE_RENDERER)),
        "software-renderer message bar should be gone after dismissing"
    );
    assert!(
        sw_shell.shell.state.status.software_renderer,
        "status-bar indicator flag must remain true for the whole session"
    );
    let sw_status_after = sw_shell
        .find_text_rect("Software renderer")
        .expect("Software renderer indicator must remain in status bar after dismissing");
    assert!(
        status_bar_rect.intersects(sw_status_after),
        "Software renderer indicator must stay in status bar after dismissing"
    );

    // Also verify driver-error reason is surfaced in the message bar when provided.
    apply_gpu_notice(
        &mut sw_shell.shell.state,
        DeviceKind::Software,
        Some("driver error: VK_ERROR_INITIALIZATION_FAILED"),
    );
    t_ms += 16;
    sw_shell.step_input(
        egui::Event::PointerMoved(egui::pos2(10.0, 10.0)),
        Duration::from_millis(t_ms),
    );
    let driver_texts = sw_shell.visible_strings().join("\n");
    assert!(
        driver_texts.contains("VK_ERROR_INITIALIZATION_FAILED"),
        "driver error reason must be named in message bar: {driver_texts}"
    );

    // 2. Hardware GPU: both the startup message bar and status-bar indicator are absent.
    if let Some(hw) = hardware_adapters().into_iter().next() {
        let mut hw_shell =
            HeadlessShell::new_with_adapter(None, [1280, 800], Some(&hw.physical_key))
                .expect("headless shell starts on hardware adapter");
        assert_eq!(hw_shell.adapter_kind(), DeviceKind::Hardware);
        hw_shell.render_initial();

        assert!(
            !hw_shell
                .shell
                .state
                .messages
                .messages()
                .iter()
                .any(|m| m.key.as_deref() == Some(KEY_SOFTWARE_RENDERER)),
            "hardware GPU must not show software-renderer message bar"
        );
        assert!(
            !hw_shell.shell.state.status.software_renderer,
            "hardware GPU must not set status.software_renderer"
        );
        assert!(
            hw_shell.find_text_rect("Software renderer").is_none(),
            "hardware GPU must not show Software renderer in status bar"
        );
    }
}
