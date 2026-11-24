//! The built-in command families. Each family registers its commands over the engine methods.

use crate::Registry;

pub mod query;

/// Register every built-in family. Fails on the first duplicate ID or alias.
pub fn register_all(r: &mut Registry) -> Result<(), String> {
    query::register(r)
}
