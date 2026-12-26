//! Layout reuse (ARCH_PLACE_003): matching circuits, for replication and design blocks.

pub mod matching;
pub mod partial;
pub mod replicate;
pub mod replicate_routing;

pub use matching::{empty_mapping, match_circuits, Conflict, Mapping, MappingError, NetPair};
pub use partial::{apply_sets, sets_to_text, PartialMapping};
