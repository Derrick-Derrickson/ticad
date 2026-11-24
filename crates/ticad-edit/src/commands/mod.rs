//! Built-in command families. Each family registers its commands over the existing engine methods.

pub mod board;

use crate::Registry;

/// Register every built-in family.
pub fn register_all(r: &mut Registry) -> Result<(), String> {
    board::register(r)
}
