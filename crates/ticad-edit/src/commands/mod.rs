//! Command families: each file registers one family of commands over the engine's methods.

use crate::Registry;

pub mod board;

/// Register every command family into `reg`.
pub fn register_all(reg: &mut Registry) -> Result<(), String> {
    board::register(reg)
}
