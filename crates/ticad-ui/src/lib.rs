//! ticad's GPU UI: winit + wgpu, egui application shell, and the board canvas drawn by the
//! shared renderer. The UI thread holds only editor state and the latest immutable board
//! snapshot; every board change is a registry command sent to the commit thread (ARCH_CORE_005).

pub mod a11y;
pub mod app;
pub mod canvas;
pub mod cmdline;
pub mod dialogs;
pub mod documents;
pub mod drawing_doc;
pub mod drc_prefill;
pub mod fps;
pub mod i18n;
pub mod icons;
pub mod input;
pub mod latency;
mod live;
pub use live::Live;
pub mod menus;
pub mod multi_view;
pub mod notifications;
pub mod osd;
pub mod overlays;
pub mod palette;
pub mod palette_goto;
pub mod panels;
pub mod present;
pub mod progress;
pub mod recovery;
pub mod route_run;
pub mod recovery_resume;
pub mod scale;
pub mod session_restore;
pub mod status;
pub mod status_fields;
pub mod status_unrouted;
pub mod sw_notice;
pub mod tokens;
pub mod tool_options;
pub mod touchpad;
pub mod view_arrange;
pub mod widgets;
pub mod workspace;
pub mod workspace_store;
#[cfg(feature = "testkit")]
pub mod testkit;

pub use app::{run, run_headless_live, run_live, snapshot, App};
