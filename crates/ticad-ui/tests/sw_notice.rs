//! Acceptance tests for the software renderer notice and persistent status-bar indicator
//! (T2.121, REQ_UI_285, ARCH_UI_013, ARCH_REND_001, UIG-024, UIG-113).

use std::time::Duration;

use ticad_render::gpu::{hardware_adapters, DeviceKind};
use ticad_ui::app::HeadlessShell;
use ticad_ui::sw_notice::{
    apply_gpu_notice, open_with_fallback, GpuNoticeKind, KEY_SOFTWARE_RENDERER,
};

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
    // 1. Explicit software selection: status-bar indicator is shown, but no fallback warning bar
    //    claims "no Vulkan 1.2 device found".
    let mut sw_shell = HeadlessShell::new_with_adapter(None, [1280, 800], Some("software"))
        .expect("headless shell starts on software adapter");
    assert_eq!(sw_shell.adapter_kind(), DeviceKind::Software);
    sw_shell.render_initial();

    assert!(
        !sw_shell
            .shell
            .state
            .messages
            .messages()
            .iter()
            .any(|m| m.key.as_deref() == Some(KEY_SOFTWARE_RENDERER)),
        "explicit software selection must not show fallback warning bar"
    );
    assert!(
        sw_shell.shell.state.status.software_renderer,
        "status bar software_renderer flag must be set"
    );

    // 2. Fallback because no Vulkan 1.2 hardware device was found: startup message bar names the
    //    reason and status-bar indicator remains in the status bar after dismissing the bar.
    apply_gpu_notice(
        &mut sw_shell.shell.state,
        GpuNoticeKind::SoftwareFallback { reason: None },
    );
    let mut t_ms = 50u64;
    sw_shell.step_input(
        egui::Event::PointerMoved(egui::pos2(10.0, 10.0)),
        Duration::from_millis(t_ms),
    );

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
        initial_texts.contains("no Vulkan 1.2 device found"),
        "startup message bar must name the no-device fallback reason: {initial_texts}"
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

    // 3. Fallback due to driver error on a hardware adapter: exercise the real open_with_fallback
    //    path where request_device fails on a hardware adapter and retries with force_fallback=true.
    #[derive(Clone)]
    struct AdapterChoice {
        name: &'static str,
        hardware: bool,
    }
    let opened = open_with_fallback(
        |force_fallback| {
            if force_fallback {
                Some(AdapterChoice {
                    name: "llvmpipe",
                    hardware: false,
                })
            } else {
                Some(AdapterChoice {
                    name: "Test Hardware GPU",
                    hardware: true,
                })
            }
        },
        |a| a.hardware,
        |a| a.name.to_string(),
        |a| {
            if a.hardware {
                Err("VK_ERROR_INITIALIZATION_FAILED")
            } else {
                Ok(())
            }
        },
    )
    .expect("hardware device error must fall back to software adapter");
    assert!(!opened.adapter.hardware);
    assert!(
        opened.driver_error.is_some(),
        "fallback after hardware request_device failure must record driver_error"
    );

    apply_gpu_notice(
        &mut sw_shell.shell.state,
        GpuNoticeKind::SoftwareFallback {
            reason: opened.driver_error,
        },
    );
    t_ms += 16;
    sw_shell.step_input(
        egui::Event::PointerMoved(egui::pos2(10.0, 10.0)),
        Duration::from_millis(t_ms),
    );
    let driver_texts = sw_shell.visible_strings().join("\n");
    assert!(
        driver_texts.contains("driver error")
            && driver_texts.contains("VK_ERROR_INITIALIZATION_FAILED"),
        "driver error reason must be named in message bar: {driver_texts}"
    );

    // 4. Hardware GPU: both the startup message bar and status-bar indicator are absent.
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
