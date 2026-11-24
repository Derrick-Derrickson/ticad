//! The command families. `registry()` is the single place the full command set is built; the
//! binary, `tl`, the MCP server and the registry lint all take their registry from here, and each
//! family registers itself below as it lands.

use crate::Registry;
use ticad_engine::{EngineError, Reply};

pub mod board;
pub mod edit;
pub mod history;

/// The registry holding every released command.
pub fn registry() -> Registry {
    let mut reg = Registry::new();
    board::register(&mut reg).expect("board command family");
    edit::register(&mut reg).expect("edit command family");
    history::register(&mut reg).expect("history command family");
    reg
}

/// An engine result as a command reply.
pub(crate) fn reply(r: Result<String, EngineError>) -> Reply {
    match r {
        Ok(s) => Reply::text(s),
        Err(e) => Reply::error(e.0),
    }
}
