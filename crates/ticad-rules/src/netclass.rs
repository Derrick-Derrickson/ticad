//! Net classes: parameters, multiple membership and pattern assignment (REQ_RUL_027..029).
//! `NetClass` is defined in `ticad-model` (the board owns its rules); this module is the
//! rules-side entry point for membership and effective values.

pub use ticad_model::netclass::{classes_of, effective, pattern_matches, Regex};
pub use ticad_model::NetClass;
