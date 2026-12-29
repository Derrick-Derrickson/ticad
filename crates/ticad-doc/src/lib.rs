//! Documents that sit beside a board: the drawing (ARCH_OUT_007), with its own editing session
//! and its own text file in the project, and the manufacturing panel (ARCH_OUT_008).

pub mod commands;
pub mod drawing;
pub mod file;
pub mod panel;
pub mod panel_file;

pub use drawing::{Annotation, DocError, Drawing, DrawingSession, DrawingSheet, Scale, ViewItem, ViewRef, board_revision};
pub use panel::{Instance, Panel, PanelError, Transform};
