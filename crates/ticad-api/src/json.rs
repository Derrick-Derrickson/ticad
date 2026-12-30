//! The JSON encoding: request lines in, reply lines out.

use crate::commit::{self, Group};
use crate::{view, API_VERSION, TICAD_VERSION};
use serde_json::{json, Map, Value as Json};
use ticad_engine::handle::EngineHandle;

const SELECTION_REQUESTS: [&str; 5] = ["selection.get", "selection.set", "selection.add", "selection.remove", "selection.clear"];

/// The reply to a request that failed.
pub fn error(id: &Json, message: impl Into<String>) -> Json {
    json!({ "id": id, "ok": false, "error": message.into() })
}

/// One request line as an object.
pub fn parse(line: &[u8]) -> Result<Map<String, Json>, String> {
    match serde_json::from_slice(line) {
        Ok(Json::Object(o)) => Ok(o),
        Ok(_) => Err("a request is a JSON object".to_owned()),
        Err(e) => Err(format!("malformed request: {e}")),
    }
}

/// What the first request of a connection got.
pub enum Hello {
    /// The token was right: the greeting.
    Accepted(Json),
    /// The line could not be used; the client may try again.
    Retry(Json),
    /// No token or a wrong one: the reply, after which the connection is closed.
    Refused(Json),
}

pub fn hello(line: &[u8], token: &str) -> Hello {
    let request = match parse(line) {
        Ok(r) => r,
        Err(m) => return Hello::Retry(error(&Json::Null, m)),
    };
    let id = request.get("id").cloned().unwrap_or(Json::Null);
    let given = request.get("token").and_then(Json::as_str);
    if !given.is_some_and(|g| same(g.as_bytes(), token.as_bytes())) {
        return Hello::Refused(error(&id, "a connection starts with the session token: {\"token\":\"...\"}"));
    }
    if request.contains_key("command") {
        return Hello::Retry(error(&id, "send the token on a line of its own, then the commands"));
    }
    Hello::Accepted(json!({ "id": id, "ok": true, "greeting": "ticad", "api_version": API_VERSION, "ticad_version": TICAD_VERSION }))
}

/// Equality that takes the same time wherever two tokens of one length differ.
fn same(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0, |d, (x, y)| d | (x ^ y)) == 0
}

/// Answer one request line of an accepted connection, whose open commit group is `group`.
pub fn answer(handle: &EngineHandle, group: &mut Option<Group>, line: &[u8]) -> Json {
    let request = match parse(line) {
        Ok(r) => r,
        Err(m) => return error(&Json::Null, m),
    };
    let id = request.get("id").cloned().unwrap_or(Json::Null);
    let Some(command) = request.get("command").and_then(Json::as_str) else {
        return error(&id, "a request names its command: {\"id\":1,\"command\":\"board.info\"}");
    };
    let no_params = Map::new();
    let params = match request.get("params") {
        None | Some(Json::Null) => &no_params,
        Some(Json::Object(o)) => o,
        Some(_) => return error(&id, "params is an object of parameters by name"),
    };
    if command == "api.version" {
        return match params.keys().next() {
            Some(name) => error(&id, format!("api.version: unknown parameter '{name}' (known: none)")),
            None => json!({ "id": id, "ok": true, "api_version": API_VERSION, "ticad_version": TICAD_VERSION }),
        };
    }
    if commit::REQUESTS.contains(&command) {
        return commit::answer(handle, group, &id, command, params);
    }
    // View state is not part of the board, so not of a commit group: a group's copy of the board
    // has no editor to show it.
    if view::REQUESTS.contains(&command) {
        return view::answer(handle, &id, command, params);
    }
    match group {
        Some(g) => g.run(&id, command, params),
        None => dispatch(handle, &id, command, params),
    }
}

/// Carry out a request on the board behind `handle`: the served one, or a commit group's copy.
pub(crate) fn dispatch(handle: &EngineHandle, id: &Json, command: &str, params: &Map<String, Json>) -> Json {
    // The selection requests are the API's own. Another name in their group is a command if the
    // registry has it (a plugin's), and runs like every command.
    if command.starts_with("selection.") && (SELECTION_REQUESTS.contains(&command) || !crate::invoke::is_command(handle, command)) {
        return crate::selection::answer(handle, id, command, params);
    }
    match command {
        "commands.list" => crate::invoke::list(handle, id, params),
        _ => crate::invoke::invoke(handle, id, command, params),
    }
}
