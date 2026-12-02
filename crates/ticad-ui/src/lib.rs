//! ticad's GPU UI: winit + wgpu, egui application shell, and the board canvas drawn by the
//! shared renderer. The UI thread holds only editor state and the latest immutable board
//! snapshot; every board change is a registry command sent to the commit thread (ARCH_CORE_005).

pub mod app;
pub mod i18n;
pub use ticad_core::latency;
mod live;
pub use live::Live;
pub mod panels;
pub mod tokens;
pub mod workspace;

pub use app::{run, run_live, snapshot, App};
