//! Track editing (ARCH_ROUTE_006): operations that change routed copper after it is placed, each
//! giving the ops of one undoable change. One file per operation.

pub mod break_track;

pub use break_track::{break_at, BreakError};
