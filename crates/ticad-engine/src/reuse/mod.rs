//! Layout reuse (ARCH_PLACE_003): matching circuits, for replication, pattern copy and design blocks,
//! and appending another board.

pub mod append;
pub mod block_save;
pub mod matching;
pub mod partial;
pub mod pattern;
pub mod replicate;
pub mod replicate_routing;
pub mod update;

pub use matching::{empty_mapping, match_circuits, Conflict, Mapping, MappingError, NetPair};
pub use partial::{apply_sets, sets_to_text, PartialMapping};
