//! The command families. `registry()` is the single place the full command set is built; the
//! binary, `tl`, the MCP server and the registry lint all take their registry from here, and each
//! family registers itself below as it lands.

use crate::Registry;
use std::sync::Arc;
use ticad_engine::{EngineError, Reply};

pub mod board;
pub mod check;
pub mod edit;
pub mod group;
pub mod history;
pub mod object;
pub mod zone;
pub mod route;
pub mod script;
pub mod silk;
pub mod units;

pub mod query;

/// The registry holding every released command, with the plugins found on the default plugin path.
pub fn registry() -> Registry {
    registry_with(script::PluginState::from_environment())
}

/// The registry of the core commands and the plugins found on `plugins`'s path.
pub fn registry_with(plugins: Arc<script::PluginState>) -> Registry {
    let mut reg = Registry::new();
    board::register(&mut reg).expect("board command family");
    edit::register(&mut reg).expect("edit command family");
    history::register(&mut reg).expect("history command family");
    object::register(&mut reg).expect("object command family");
    zone::register(&mut reg).expect("zone command family");
    check::register(&mut reg).expect("check command family");
    route::register(&mut reg).expect("route command family");
    query::register(&mut reg).expect("query family registers");
    group::register(&mut reg).expect("group command family");
    silk::register(&mut reg).expect("silk command family");
    units::register(&mut reg).expect("units command family");
    script::register(&mut reg, plugins.clone()).expect("script command family");
    script::register_plugins(&plugins, &mut reg);
    reg
}

/// An engine result as a command reply.
pub(crate) fn reply(r: Result<String, EngineError>) -> Reply {
    match r {
        Ok(s) => Reply::text(s),
        Err(e) => Reply::error(e.0),
    }
}
