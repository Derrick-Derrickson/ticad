//! Layout reuse (ARCH_PLACE_003): matching circuits, for replication and design blocks.

pub mod matching;

pub use matching::{match_circuits, Conflict, Mapping, MappingError, NetPair};
