//! Running any registry command by its identifier (REQ_UI_229), and `commands.list`, which tells
//! a client what there is to run: see "Commands" in the crate documentation.
//!
//! No command is treated apart from the others: parameters are typed by the command's own schema,
//! the request goes to `Engine::invoke` on the commit thread, and the registry checks it, refuses
//! it with its reason when the command is disabled, and echoes it to the console as a tl line.

use crate::json::error;
use base64::Engine as _;
use serde_json::{json, Map, Value as Json};
use ticad_edit::{CommandSpec, ParamSpec, ParamType, Registry};
use ticad_engine::command::{Params, Value};
use ticad_engine::handle::EngineHandle;
use ticad_engine::Reply;

/// Largest length accepted as a number: 1 km, far beyond any board and well inside the range of
/// nanometre coordinates.
const MAX_LENGTH_MM: f64 = 1_000_000.0;

/// Whether the registry has a command of this ID or alias.
pub(crate) fn is_command(handle: &EngineHandle, command: &str) -> bool {
    handle.dispatcher().is_some_and(|d| d.as_any().downcast_ref::<Registry>().is_some_and(|r| r.get(command).is_some()))
}

/// Run the command `command` with the parameters `given` and answer with its reply.
pub(crate) fn invoke(handle: &EngineHandle, id: &Json, command: &str, given: &Map<String, Json>) -> Json {
    let dispatcher = handle.dispatcher();
    let spec = dispatcher.as_ref().and_then(|d| d.as_any().downcast_ref::<Registry>()).and_then(|r| r.get(command));
    let params = match to_params(spec, given) {
        Ok(p) => p,
        Err(m) => return error(id, format!("{command}: {m}")),
    };
    // Every command goes to the commit thread, as from tl: some that are declared read-only, such as
    // `route.width`, set state of the live engine, which a snapshot reader would drop. Route-step
    // images are off, as for tl: a client that wants a picture asks for one.
    let reply = handle.invoke_tl(command, params).recv().unwrap_or_else(|_| Reply::error("commit thread stopped"));
    encode(id, reply)
}

/// Answer `commands.list`: every command of the registry, sorted by ID.
pub(crate) fn list(handle: &EngineHandle, id: &Json, params: &Map<String, Json>) -> Json {
    if let Some(name) = params.keys().next() {
        return error(id, format!("commands.list: unknown parameter '{name}' (known: none)"));
    }
    let dispatcher = handle.dispatcher();
    let Some(registry) = dispatcher.as_ref().and_then(|d| d.as_any().downcast_ref::<Registry>()) else {
        return error(id, "commands.list: there is no command registry");
    };
    let commands: Vec<Json> = registry.iter().map(describe).collect();
    json!({ "id": id, "ok": true, "commands": commands })
}

fn describe(spec: &CommandSpec) -> Json {
    let properties: Map<String, Json> = spec.params.iter().map(|p| (p.name.clone(), property(p))).collect();
    let required: Vec<&str> = spec.params.iter().filter(|p| p.is_required()).map(|p| p.name.as_str()).collect();
    json!({
        "id": spec.id,
        "title": spec.title,
        "description": spec.description,
        "aliases": spec.aliases,
        "read_only": spec.read_only,
        "params_schema": { "type": "object", "properties": properties, "required": required, "additionalProperties": false },
    })
}

/// The JSON schema of one parameter: the JSON types [`to_params`] and the registry accept for it.
/// Every type but text may also be a string, written as in tl.
fn property(p: &ParamSpec) -> Json {
    let (types, items) = match p.ty {
        ParamType::Text => (json!("string"), None),
        ParamType::Int => (json!(["integer", "string"]), None),
        ParamType::Num | ParamType::Angle | ParamType::Length => (json!(["number", "string"]), None),
        ParamType::Bool => (json!(["boolean", "string"]), None),
        ParamType::TextList => (json!(["array", "string"]), Some(json!({ "type": "string" }))),
        ParamType::NumList => (json!(["array", "string"]), Some(json!({ "type": "number" }))),
        ParamType::PointList => {
            (json!(["array", "string"]), Some(json!({ "type": "array", "items": { "type": "number" }, "minItems": 2, "maxItems": 2 })))
        }
    };
    let unit = p.unit.as_deref().or(match p.ty {
        ParamType::Length => Some("mm"),
        ParamType::Angle => Some("deg"),
        _ => None,
    });
    let mut facts = p.ty.name().to_owned();
    if let Some(unit) = unit {
        facts = format!("{facts}, unit: {unit}");
    }
    let description = if p.doc.is_empty() { facts } else { format!("{} ({facts})", p.doc) };
    let mut out = json!({ "type": types, "x-type": p.ty.name(), "description": description });
    if let Some(items) = items {
        out["items"] = items;
    }
    if let Some(default) = &p.default {
        out["default"] = match default {
            Value::Text(s) => json!(s),
            Value::Int(i) => json!(i),
            Value::Num(n) | Value::Angle(n) => json!(n),
            Value::Bool(b) => json!(b),
            Value::Length(nm) => json!(*nm as f64 / 1e6),
        };
    }
    // An annotation, not an `enum`: what a command accepts is for the command to say.
    if !p.choices.is_empty() {
        out["x-choices"] = json!(p.choices);
    }
    out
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
