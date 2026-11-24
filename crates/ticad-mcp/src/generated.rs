//! MCP tools generated from the command registry: one tool per command, schema from `ParamSpec`.

use rmcp::model::{CallToolResult, JsonObject, Tool};
use serde_json::{json, Value as Json};
use ticad_edit::{CommandSpec, ParamSpec, ParamType, Registry};
use ticad_engine::command::{Params, Value};
use ticad_engine::Engine;

/// Tool name of a command: its `mcp_name`, else the ID with `.` replaced by `_`.
pub fn tool_name(spec: &CommandSpec) -> String {
    spec.mcp_name.clone().unwrap_or_else(|| spec.id.replace('.', "_"))
}

fn json_type(ty: ParamType) -> Json {
    match ty {
        ParamType::Text => json!("string"),
        ParamType::Int => json!("integer"),
        ParamType::Num | ParamType::Angle => json!("number"),
        ParamType::Bool => json!("boolean"),
        ParamType::Length => json!(["number", "string"]),
    }
}

fn default_json(v: &Value) -> Json {
    match v {
        Value::Text(s) => json!(s),
        Value::Int(i) => json!(i),
        Value::Num(n) | Value::Angle(n) => json!(n),
        Value::Bool(b) => json!(b),
        // Lengths are stored in nanometres and shown in millimetres.
        Value::Length(nm) => json!(*nm as f64 / 1_000_000.0),
    }
}

fn param_schema(p: &ParamSpec) -> Json {
    let unit = match (&p.unit, p.ty) {
        (Some(u), _) => Some(u.as_str()),
        (None, ParamType::Length) => Some("mm"),
        (None, ParamType::Angle) => Some("deg"),
        _ => None,
    };
    let mut desc = format!("{} parameter '{}'", p.ty.name(), p.name);
    if let Some(u) = unit {
        desc.push_str(&format!(", unit: {u}"));
    }
    let mut o = JsonObject::new();
    o.insert("type".into(), json_type(p.ty));
    o.insert("description".into(), json!(desc));
    if let Some(d) = &p.default {
        o.insert("default".into(), default_json(d));
    }
    Json::Object(o)
}

/// The JSON schema of a command's arguments: parameters sorted by name, required ones listed.
pub fn input_schema(spec: &CommandSpec) -> JsonObject {
    let mut params: Vec<&ParamSpec> = spec.params.iter().collect();
    params.sort_by(|a, b| a.name.cmp(&b.name));
    let props: JsonObject = params.iter().map(|p| (p.name.clone(), param_schema(p))).collect();
    let required: Vec<&str> = params.iter().filter(|p| p.default.is_none()).map(|p| p.name.as_str()).collect();
    let mut o = JsonObject::new();
    o.insert("type".into(), json!("object"));
    o.insert("properties".into(), Json::Object(props));
    o.insert("required".into(), json!(required));
    o.insert("additionalProperties".into(), json!(false));
    o
}

/// One tool per registry command, sorted by tool name.
pub fn tools(reg: &Registry) -> Vec<Tool> {
    let mut v: Vec<Tool> = reg.iter().map(|s| Tool::new(tool_name(s), s.description.clone(), input_schema(s))).collect();
    v.sort_by(|a, b| a.name.cmp(&b.name));
    v
}

fn to_params(spec: &CommandSpec, args: Option<&JsonObject>) -> Result<Params, String> {
    let mut p = Params::new();
    for (k, v) in args.into_iter().flatten() {
        let is_length = spec.params.iter().any(|ps| &ps.name == k && ps.ty == ParamType::Length);
        let val = match v {
            Json::String(s) => Value::Text(s.clone()),
            Json::Bool(b) => Value::Bool(*b),
            // A JSON number for a length is millimetres, which the registry parses from text.
            Json::Number(n) if is_length => Value::Text(n.to_string()),
            Json::Number(n) => match n.as_i64() {
                Some(i) => Value::Int(i),
                None => Value::Num(n.as_f64().unwrap_or(0.0)),
            },
            Json::Null => continue,
            _ => return Err(format!("argument '{k}' must be a string, number or boolean")),
        };
        p = p.with(k, val);
    }
    Ok(p)
}

/// Run the command behind tool `name`; `None` when no command has that tool name.
pub fn call(reg: &Registry, engine: &mut Engine, name: &str, args: Option<&JsonObject>) -> Option<CallToolResult> {
    let spec = reg.iter().find(|s| tool_name(s) == name)?;
    let reply = match to_params(spec, args) {
        Ok(p) => reg.invoke(engine, &spec.id, p),
        Err(m) => ticad_engine::Reply::error(format!("{}: {m}", spec.id)),
    };
    crate::to_result(Ok(reply)).ok()
}
