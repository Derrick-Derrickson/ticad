//! Commit groups (REQ_UI_230): see "Commit groups" in the crate documentation.
//!
//! A group does not hold a scope open on the served board, which would take in the commits of the
//! user and of other clients and hold back their undo. It runs its requests on a private copy of
//! the board, on a commit thread of its own, and `commit.end` lands the copy's operations on the
//! served board as one commit. Until then the served board and its history are untouched, so
//! aborting a group is dropping the copy.

use crate::json::error;
use serde_json::{json, Map, Value as Json};
use std::sync::Arc;
use ticad_core::{Branch, Latest};
use ticad_edit::Registry;
use ticad_engine::handle::EngineHandle;

/// The requests the API answers here.
pub(crate) const REQUESTS: [&str; 3] = ["commit.begin", "commit.end", "commit.abort"];

/// Commands that write the board file or the records beside it, put another board in place of the
/// group's, or keep state in the session that would end with the group. A script or macro cannot
/// get round this to save: the copy itself refuses (`Session::save`).
const NOT_IN_A_GROUP: [&str; 16] = [
    "board.close",
    "board.new",
    "board.open",
    "board.save",
    "board.switch",
    "checkpoint.restore",
    "checkpoint.save",
    "file.history_restore",
    "file.revert",
    "import.board",
    "netlist.apply",
    "netlist.import",
    "project.new",
    "project.open_file",
    "project.open_recent",
    "samples.open",
];

/// The open group of one connection. Dropping it aborts it.
pub(crate) struct Group {
    name: String,
    /// The group's own engine: a copy of the board.
    copy: EngineHandle,
    /// The copy's latest-snapshot pointer, which tells whether it still has that board.
    copy_board: Arc<Latest>,
    /// The served board as it was at `commit.begin`, to land the copy's operations on.
    base: Branch,
    /// The served board's latest-snapshot pointer at `commit.begin`.
    served_board: Arc<Latest>,
}

/// Answer the request `commit.<verb>` of a connection whose open group is `group`.
pub(crate) fn answer(handle: &EngineHandle, group: &mut Option<Group>, id: &Json, command: &str, params: &Map<String, Json>) -> Json {
    let named = command == "commit.begin";
    if let Some(name) = params.keys().find(|k| !(named && *k == "name")) {
        return error(id, format!("{command}: unknown parameter '{name}'"));
    }
    let done = match command {
        "commit.begin" if group.is_some() => Err("a commit group is already open, and commit groups do not nest".to_owned()),
        "commit.begin" => match params.get("name").and_then(Json::as_str).filter(|n| !n.trim().is_empty()) {
            Some(name) => begin(handle, name).map(|g| *group = Some(g)),
            None => Err("the parameter 'name' is the title of the undo step".to_owned()),
        },
        "commit.abort" => group.take().map(drop).ok_or_else(none_open),
        _ => end(handle, group),
    };
    match done {
        Ok(()) => json!({ "id": id, "ok": true }),
        Err(m) => error(id, format!("{command}: {m}")),
    }
}

fn none_open() -> String {
    "no commit group is open".to_owned()
}

fn stopped() -> String {
    "commit thread stopped".to_owned()
}

/// Copy the served board, on its commit thread: after every command queued before this request.
fn begin(handle: &EngineHandle, name: &str) -> Result<Group, String> {
    let (engine, base, served_board) = handle
        .query(|e| {
            let session = e.session.as_ref().ok_or("no board is open")?;
            let mut copy = e.fork().map_err(|err| err.0)?;
            copy.route_settings = e.route_settings.clone();
            // Project libraries and settings are found beside the board file.
            if let Some(s) = copy.session.as_mut() {
                s.path = session.path.clone();
            }
            Ok::<_, String>((copy, session.branch(), session.latest()))
        })
        .ok_or_else(stopped)??;
    let copy_board = engine.s().map_err(|e| e.0)?.latest();
    Ok(Group { name: name.to_owned(), copy: EngineHandle::spawn(engine), copy_board, base, served_board })
}

/// Land the open group. It stays open if a route is in progress; otherwise it is closed, whether
/// or not its changes could be applied.
fn end(handle: &EngineHandle, group: &mut Option<Group>) -> Result<(), String> {
    if group.as_ref().ok_or_else(none_open)?.copy.has_active_route() {
        return Err("a route is still in progress: commit or abort it first".to_owned());
    }
    let Group { name, copy, copy_board, mut base, served_board } = group.take().ok_or_else(none_open)?;
    let base_nets = base.board().nets.len();
    let (nets, ops) = copy
        .update(move |e| {
            let s = e.session.as_mut().filter(|s| Arc::ptr_eq(&s.latest(), &copy_board) && s.log_complete());
            let s = s.ok_or("the group was not applied: its board was replaced inside it")?;
            Ok::<_, String>((s.board.nets.get(base_nets..).unwrap_or_default().to_vec(), s.take_log()))
        })
        .ok_or_else(stopped)??;
    let refused = |m: String| format!("the group was not applied: {}", m.strip_prefix("branch not accepted: ").unwrap_or(&m));
    base.apply_run(&nets, ops).map_err(|e| refused(e.0))?;
    handle
        .update(move |e| {
            let s = e.session.as_mut().filter(|s| Arc::ptr_eq(&s.latest(), &served_board));
            let s = s.ok_or_else(|| refused("the board was closed or replaced since commit.begin".to_owned()))?;
            s.accept(base, &name).map_err(|e| refused(e.0))
        })
        .ok_or_else(stopped)?
}

impl Group {
    /// Answer a request that is not about groups, on the group's copy of the board.
    pub(crate) fn run(&self, id: &Json, command: &str, params: &Map<String, Json>) -> Json {
        let dispatcher = self.copy.dispatcher();
        let registry = dispatcher.as_ref().and_then(|d| d.as_any().downcast_ref::<Registry>());
        let spec = registry.and_then(|r| r.get(command));
        if spec.is_some_and(|s| NOT_IN_A_GROUP.contains(&s.id.as_str())) {
            return error(id, format!("{command}: not available inside a commit group"));
        }
        crate::json::dispatch(&self.copy, id, command, params)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_listed_commands_exist_and_the_group_requests_hide_none() {
        let registry = ticad_edit::commands::registry();
        for id in NOT_IN_A_GROUP {
            assert_eq!(registry.get(id).map(|s| s.id.as_str()), Some(id));
        }
        for name in REQUESTS {
            assert!(registry.get(name).is_none(), "'{name}' is also a registry command or alias");
        }
    }
}
