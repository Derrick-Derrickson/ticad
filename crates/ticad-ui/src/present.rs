//! Surface presentation mode selection for lowest input-to-present latency (ARCH_UI_001, UIG-109).

/// Surface presentation settings chosen from the driver's supported modes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PresentSelection {
    pub mode: wgpu::PresentMode,
    pub desired_maximum_frame_latency: u32,
}

/// Choose the lowest-latency present mode the driver offers:
/// `Mailbox`, else `Immediate`, else `Fifo` with one frame of latency (UIG-109).
pub fn select_present_mode(available: &[wgpu::PresentMode]) -> PresentSelection {
    let mode = if available.contains(&wgpu::PresentMode::Mailbox) {
        wgpu::PresentMode::Mailbox
    } else if available.contains(&wgpu::PresentMode::Immediate) {
        wgpu::PresentMode::Immediate
    } else {
        wgpu::PresentMode::Fifo
    };
    PresentSelection {
        mode,
        desired_maximum_frame_latency: 1,
    }
}
