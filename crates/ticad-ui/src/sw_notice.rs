//! Startup message bar and persistent status-bar indicator when using the software renderer
//! (T2.121, REQ_UI_285, ARCH_UI_013, ARCH_REND_001, UIG-024, UIG-113).

use crate::app::ShellState;
use crate::status::Message;

/// Deduplication key for the software-renderer startup message bar.
pub const KEY_SOFTWARE_RENDERER: &str = "render.software_fallback";

/// How the active GPU device was selected, for deciding whether to show the software-renderer
/// fallback notice (REQ_UI_285).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GpuNoticeKind {
    /// A hardware GPU is in use.
    Hardware,
    /// Software renderer was explicitly requested (e.g. `prefer_adapter = Some("software")`).
    ExplicitSoftware,
    /// Automatic selection fell back to the software renderer.
    SoftwareFallback {
        /// Driver error text when a hardware adapter failed to create a device; `None` when no
        /// Vulkan 1.2 hardware adapter was found.
        reason: Option<String>,
    },
}

/// Result of opening a graphics adapter and device with automatic software fallback.
pub struct OpenedWithFallback<A, D> {
    pub adapter: A,
    pub device: D,
    /// Driver error message when a hardware adapter was found but failed to open a device and
    /// selection fell back to the software adapter.
    pub driver_error: Option<String>,
}

/// Acquire an adapter and device, falling back to the software adapter if either no primary
/// adapter is available or creating a device on a hardware adapter fails.
pub fn open_with_fallback<A, D, E: std::fmt::Display>(
    request_adapter: impl Fn(bool) -> Option<A>,
    is_hardware: impl Fn(&A) -> bool,
    adapter_name: impl Fn(&A) -> String,
    request_device: impl Fn(&A) -> Result<D, E>,
) -> Result<OpenedWithFallback<A, D>, String> {
    if let Some(primary) = request_adapter(false) {
        match request_device(&primary) {
            Ok(device) => {
                return Ok(OpenedWithFallback {
                    adapter: primary,
                    device,
                    driver_error: None,
                });
            }
            Err(err) if is_hardware(&primary) => {
                let reason = format!("driver error on {}: {err}", adapter_name(&primary));
                let fallback = request_adapter(true).ok_or_else(|| {
                    format!(
                        "{reason}; and no software fallback adapter with Vulkan 1.2 support is available"
                    )
                })?;
                let device = request_device(&fallback).map_err(|sw_err| {
                    format!(
                        "{reason}; software fallback {} also failed: {sw_err}",
                        adapter_name(&fallback)
                    )
                })?;
                return Ok(OpenedWithFallback {
                    adapter: fallback,
                    device,
                    driver_error: Some(reason),
                });
            }
            Err(err) => {
                return Err(format!(
                    "Vulkan 1.2 baseline device creation failed on {}: {err}",
                    adapter_name(&primary)
                ));
            }
        }
    }

    let fallback = request_adapter(true).ok_or_else(|| {
        "no graphics adapter with Vulkan 1.2 support available; install a Vulkan 1.2 driver or lavapipe (mesa-vulkan-drivers)".to_string()
    })?;
    let device = request_device(&fallback).map_err(|err| {
        format!(
            "Vulkan 1.2 baseline device creation failed on {}: {err}",
            adapter_name(&fallback)
        )
    })?;
    Ok(OpenedWithFallback {
        adapter: fallback,
        device,
        driver_error: None,
    })
}

/// Apply the software-renderer startup notice and persistent status-bar indicator according to
/// [`GpuNoticeKind`].
///
/// - [`GpuNoticeKind::SoftwareFallback`]: sets the status-bar indicator and shows a dismissible
///   warning bar naming the fallback reason (`"no Vulkan 1.2 device found"` or the driver error).
/// - [`GpuNoticeKind::ExplicitSoftware`]: sets the status-bar indicator without showing a
///   fallback warning bar, since the software renderer was chosen on purpose.
/// - [`GpuNoticeKind::Hardware`]: clears the indicator and dismisses any prior notice.
pub fn apply_gpu_notice(state: &mut ShellState, kind: GpuNoticeKind) {
    match kind {
        GpuNoticeKind::SoftwareFallback { reason } => {
            state.status.software_renderer = true;
            let reason_text = match reason.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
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
        GpuNoticeKind::ExplicitSoftware => {
            state.status.software_renderer = true;
            state.messages.dismiss_key(KEY_SOFTWARE_RENDERER);
        }
        GpuNoticeKind::Hardware => {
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
    fn software_fallback_sets_indicator_and_default_reason() {
        let mut state = test_state();
        apply_gpu_notice(&mut state, GpuNoticeKind::SoftwareFallback { reason: None });
        assert!(state.status.software_renderer);
        let msgs = state.messages.messages();
        assert_eq!(msgs.len(), 1);
        assert_eq!(msgs[0].key.as_deref(), Some(KEY_SOFTWARE_RENDERER));
        assert!(msgs[0].text.contains("Vulkan 1.2"));
    }

    #[test]
    fn explicit_software_sets_indicator_without_fallback_bar() {
        let mut state = test_state();
        apply_gpu_notice(&mut state, GpuNoticeKind::ExplicitSoftware);
        assert!(state.status.software_renderer);
        assert!(state.messages.is_empty());
    }

    #[test]
    fn software_fallback_includes_driver_reason_and_hardware_clears() {
        let mut state = test_state();
        apply_gpu_notice(
            &mut state,
            GpuNoticeKind::SoftwareFallback {
                reason: Some("driver error: init failed".to_string()),
            },
        );
        assert!(state.status.software_renderer);
        assert!(state.messages.messages()[0].text.contains("driver error: init failed"));

        apply_gpu_notice(&mut state, GpuNoticeKind::Hardware);
        assert!(!state.status.software_renderer);
        assert!(state.messages.is_empty());
    }

    #[test]
    fn open_with_fallback_retries_software_on_hardware_device_error() {
        #[derive(Clone, Debug, PartialEq, Eq)]
        struct FakeAdapter {
            name: &'static str,
            hw: bool,
        }

        let opened = open_with_fallback(
            |force_fallback| {
                if force_fallback {
                    Some(FakeAdapter { name: "llvmpipe", hw: false })
                } else {
                    Some(FakeAdapter { name: "Broken GPU", hw: true })
                }
            },
            |a| a.hw,
            |a| a.name.to_string(),
            |a| {
                if a.hw {
                    Err("VK_ERROR_INITIALIZATION_FAILED")
                } else {
                    Ok("sw-device")
                }
            },
        )
        .expect("should fall back to software adapter");

        assert_eq!(opened.adapter.name, "llvmpipe");
        assert_eq!(opened.device, "sw-device");
        let reason = opened.driver_error.expect("driver error reason should be recorded");
        assert!(reason.contains("driver error"));
        assert!(reason.contains("Broken GPU"));
        assert!(reason.contains("VK_ERROR_INITIALIZATION_FAILED"));
    }
}
