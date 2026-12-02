//! Built-in DRC checks registered in [`Registry`](crate::check::Registry).

pub mod clearance;
pub mod legacy;

use crate::check::Registry;

/// Registers all built-in DRC checks.
pub fn register(reg: &mut Registry) {
    clearance::register(reg);
    legacy::register(reg);
}
