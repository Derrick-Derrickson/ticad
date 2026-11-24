//! Command families: each file registers the commands of one group over the existing engine
//! methods. `register_all` is the family list.

use crate::Registry;

pub mod route;

/// Register every command family. Fails on the first duplicate ID or alias.
pub fn register_all(reg: &mut Registry) -> Result<(), String> {
    route::register(reg)?;
    Ok(())
}
