//! Built-in command families. Each family registers its commands over the existing engine
//! methods; `register_all` is the family list.

use crate::Registry;
use ticad_engine::{EngineError, Reply};

pub mod edit;

/// Register every built-in family. Fails on the first duplicate ID or alias.
pub fn register_all(r: &mut Registry) -> Result<(), String> {
    edit::register(r)
}

/// An engine result as a command reply.
pub(crate) fn reply(r: Result<String, EngineError>) -> Reply {
    match r {
        Ok(s) => Reply::text(s),
        Err(e) => Reply::error(e.0),
    }
}
