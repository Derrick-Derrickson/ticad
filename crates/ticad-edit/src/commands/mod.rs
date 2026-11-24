//! Command families. Each family registers its commands over the existing engine methods.

use crate::Registry;

pub mod check;
pub mod zone;

/// Register every family into `r`.
pub fn register_all(r: &mut Registry) -> Result<(), String> {
    zone::register(r)?;
    check::register(r)?;
    Ok(())
}

/// Whitespace-separated words of a settings string.
pub(crate) fn words(s: &str) -> Vec<&str> {
    s.split_whitespace().collect()
}

/// An engine result as a reply (text, or an error carrying the message).
pub(crate) fn reply(r: Result<String, ticad_engine::EngineError>) -> ticad_engine::Reply {
    match r {
        Ok(s) => ticad_engine::Reply::text(s),
        Err(e) => ticad_engine::Reply::error(e.0),
    }
}
