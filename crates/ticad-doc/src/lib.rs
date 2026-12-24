//! Documents that sit beside a board (ARCH_OUT_007): the drawing, with its own editing session
//! and its own text file in the project.

pub mod drawing;
pub mod file;

pub use drawing::{Annotation, DocError, Drawing, DrawingSession, DrawingSheet, Scale, ViewItem, ViewRef, board_revision};
