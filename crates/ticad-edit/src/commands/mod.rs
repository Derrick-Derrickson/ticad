//! The command families. `registry()` is the single place the full command set is built; the
//! binary, `tl`, the MCP server and the registry lint all take their registry from here, and each
//! family registers itself below as it lands.

use crate::Registry;

pub mod query;

/// The registry holding every released command.
pub fn registry() -> Registry {
    let mut r = Registry::new();
    query::register(&mut r).expect("query family registers");
    r
}
