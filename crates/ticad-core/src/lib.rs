//! ticad core: editing session (ops, undo/redo, checkpoints), lossless save.

pub mod branch;
pub mod changes;
pub mod history;
pub mod jobs;
pub mod latency;
pub mod lock;
pub mod mech_owner;
pub mod netfile;
pub mod ops;
pub mod ops_codec;
pub mod pipeline;
pub mod repair;
pub mod save;
mod save_fields;
pub use save_fields::derived_uuid as field_uuid;
pub mod session;
pub mod snapshot;

pub use branch::Branch;
pub use changes::ChangeSet;
pub use ops::{
    capture_uuid_sequence, new_uuid, set_uuid_sequence, uuid_sequence,
    with_captured_uuid_sequence, with_uuid_sequence, Op, UuidSequence,
};
pub use session::{Session, SessionError, READ_ONLY_REASON};
pub use snapshot::{Latest, Snapshot};
