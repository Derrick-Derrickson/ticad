//! The command families. `registry()` is the single place the full command set is built; the
//! binary, `tl`, the MCP server and the registry lint all take their registry from here, and each
//! family registers itself below as it lands.

use crate::Registry;

pub mod board;

/// The registry holding every released command.
pub fn registry() -> Registry {
    let mut reg = Registry::new();
    board::register(&mut reg).expect("board command family");
    reg
}
