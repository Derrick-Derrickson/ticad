//! Startup message bar and persistent status-bar indicator when using the software renderer
//! (T2.121, REQ_UI_285, ARCH_UI_013, ARCH_REND_001, UIG-024, UIG-113).

use ticad_render::gpu::DeviceKind;

use crate::app::ShellState;
use crate::status::Message;

/// Deduplication key for the software-renderer startup message bar.
pub const KEY_SOFTWARE_RENDERER: &str = "render.software_fallback";

/// Apply the software-renderer startup notice and persistent status-bar indicator when `kind`
/// is [`DeviceKind::Software`]. When `kind` is [`DeviceKind::Hardware`], clears the indicator
/// and dismisses any prior notice.
pub fn apply_gpu_notice(state: &mut ShellState, kind: DeviceKind, reason: Option<&str>) {
    match kind {
        DeviceKind::Software => {
            state.status.software_renderer = true;
            let reason_text = match reason.map(str::trim).filter(|s| !s.is_empty()) {
                Some(err) => err.to_owned(),
                None => crate::tr!(
                    "sw-renderer-reason-no-device",
                    context: "Fallback reason when no Vulkan 1.2 hardware device is available"
                ),
            };
            let text = crate::tr!(
                "sw-renderer-notice",
                context: "Non-modal startup message bar when running on the software renderer",
                reason = reason_text
            );
            let msg = Message::warning(text)
                .with_key(KEY_SOFTWARE_RENDERER)
                .dismissible(true);
            state.notify(msg);
        }
        DeviceKind::Hardware => {
            state.status.software_renderer = false;
            state.messages.dismiss_key(KEY_SOFTWARE_RENDERER);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Live;
    use ticad_engine::handle::EngineHandle;

    fn test_state() -> ShellState {
        let engine = ticad_dsl::front_end_engine();
        let handle = EngineHandle::spawn(engine);
        ShellState::new(handle, Live::default())
    }

    #[test]
    fn software_notice_sets_indicator_and_default_reason() {
        let mut state = test_state();
        apply_gpu_notice(&mut state, DeviceKind::Software, None);
        assert!(state.status.software_renderer);
        let msgs = state.messages.messages();
        assert_eq!(msgs.len(), 1);
        assert_eq!(msgs[0].key.as_deref(), Some(KEY_SOFTWARE_RENDERER));
        assert!(msgs[0].text.contains("Vulkan 1.2"));
    }

    #[test]
    fn software_notice_includes_driver_reason_and_hardware_clears() {
        let mut state = test_state();
        apply_gpu_notice(&mut state, DeviceKind::Software, Some("driver error: init failed"));
        assert!(state.status.software_renderer);
        assert!(state.messages.messages()[0].text.contains("driver error: init failed"));

        apply_gpu_notice(&mut state, DeviceKind::Hardware, None);
        assert!(!state.status.software_renderer);
        assert!(state.messages.is_empty());
    }
}
