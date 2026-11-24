//! ticad core: editing session (ops, undo/redo, checkpoints), lossless save.

pub mod jobs;
pub mod ops;
pub mod save;
pub mod session;

pub use ops::{new_uuid, Op};
pub use session::{Session, SessionError};
