//! Documents that sit beside a board: the manufacturing panel (ARCH_OUT_008).

pub mod panel;
pub mod panel_file;

pub use panel::{Instance, Panel, PanelError, Transform};
