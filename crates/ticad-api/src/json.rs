//! The JSON encoding: request lines in, reply lines out.

use crate::{API_VERSION, TICAD_VERSION};
use base64::Engine as _;
use serde_json::{json, Map, Value as Json};
use ticad_edit::{CommandSpec, ParamType, Registry};
use ticad_engine::command::{Params, Value};
use ticad_engine::handle::EngineHandle;
use ticad_engine::Reply;

/// Largest length accepted as a number: 1 km, far beyond any board and well inside the range of
/// nanometre coordinates.
const MAX_LENGTH_MM: f64 = 1_000_000.0;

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

/// Answer one request line of an accepted connection.
pub fn answer(handle: &EngineHandle, line: &[u8]) -> Json {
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
    if command.starts_with("selection.") {
        return crate::selection::answer(handle, &id, command, params);
    }
    let dispatcher = handle.dispatcher();
    let spec = dispatcher.as_ref().and_then(|d| d.as_any().downcast_ref::<Registry>()).and_then(|r| r.get(command));
    let params = match to_params(spec, params) {
        Ok(p) => p,
        Err(m) => return error(&id, format!("{command}: {m}")),
    };
    // Every command goes to the commit thread, as from tl: some that are declared read-only, such as
    // `route.width`, set state of the live engine, which a snapshot reader would drop. Route-step
    // images are off, as for tl: a client that wants a picture asks for one.
    let reply = handle.invoke_tl(command, params).recv().unwrap_or_else(|_| Reply::error("commit thread stopped"));
    encode(&id, reply)
}

fn encode(id: &Json, reply: Reply) -> Json {
    let mut out = if reply.is_error { error(id, reply.text) } else { json!({ "id": id, "ok": true, "text": reply.text }) };
    if let Some(warning) = reply.warning {
        out["warning"] = json!(warning);
    }
    if let Some(png) = reply.png {
        out["png"] = json!(base64::engine::general_purpose::STANDARD.encode(png));
    }
    out
}

/// JSON parameters as the registry's. `spec` is absent for an unknown command, which the registry
/// then reports.
fn to_params(spec: Option<&CommandSpec>, given: &Map<String, Json>) -> Result<Params, String> {
    let mut out = Params::new();
    for (name, v) in given {
        let ty = spec.and_then(|s| s.params.iter().find(|p| &p.name == name)).map(|p| p.ty);
        let value = match v {
            Json::Null => continue,
            Json::String(s) => Value::Text(s.clone()),
            Json::Bool(b) => Value::Bool(*b),
            Json::Number(n) if ty == Some(ParamType::Length) => {
                let mm = n.as_f64().filter(|mm| mm.abs() <= MAX_LENGTH_MM).ok_or_else(|| format!("parameter '{name}' is out of range"))?;
                Value::Length((mm * 1e6).round() as i64)
            }
            Json::Number(n) => match n.as_i64() {
                Some(i) => Value::Int(i),
                None => Value::Num(n.as_f64().ok_or_else(|| format!("parameter '{name}' is out of range"))?),
            },
            // No type: the command or the name is unknown, which the registry reports.
            Json::Array(_) if ty.is_none() => Value::Text(String::new()),
            Json::Array(items) => Value::Text(
                ty.and_then(|t| list_text(t, items)).ok_or_else(|| format!("parameter '{name}' must be a list of the right kind"))?,
            ),
            Json::Object(_) => return Err(format!("parameter '{name}' must be a string, number, boolean or list")),
        };
        out = out.with(name, value);
    }
    Ok(out)
}

/// A JSON array as the text the handler splits: `a,b` for text and numbers, `x,y x,y` for points.
fn list_text(ty: ParamType, items: &[Json]) -> Option<String> {
    let number = |j: &Json| j.as_f64().map(|n| n.to_string());
    let join = |parts: Option<Vec<String>>, by: &str| parts.map(|p| p.join(by));
    match ty {
        ParamType::TextList => join(items.iter().map(|j| j.as_str().map(str::to_owned)).collect(), ","),
        ParamType::NumList => join(items.iter().map(number).collect(), ","),
        ParamType::PointList => join(
            items
                .iter()
                .map(|j| match j.as_array().map(Vec::as_slice) {
                    Some([x, y]) => Some(format!("{},{}", number(x)?, number(y)?)),
                    _ => None,
                })
                .collect(),
            " ",
        ),
        _ => None,
    }
}
