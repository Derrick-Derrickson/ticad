//! MCP tools generated from the command registry: one tool per command, schema from `ParamSpec`.

use rmcp::model::{CallToolResult, JsonObject, Tool};
use serde_json::{json, Value as Json};
use ticad_edit::{CommandSpec, ParamSpec, ParamType, Registry};
use ticad_engine::command::{Params, Value};
use ticad_engine::handle::EngineHandle;
use ticad_engine::invocation::{with_origin, Origin};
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
        ParamType::TextList | ParamType::NumList | ParamType::PointList => json!("array"),
    }
}

/// The JSON item schema of a list parameter.
fn items_json(ty: ParamType) -> Option<Json> {
    match ty {
        ParamType::TextList => Some(json!({"type": "string"})),
        ParamType::NumList => Some(json!({"type": "number"})),
        ParamType::PointList => Some(json!({"type": "array", "items": {"type": "number"}, "minItems": 2, "maxItems": 2})),
        _ => None,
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
    // The doc says what the parameter means; the type and unit follow in brackets.
    let mut facts = vec![p.ty.name().to_string()];
    if let Some(u) = unit {
        facts.push(format!("unit: {u}"));
    }
    let desc = if p.doc.is_empty() {
        format!("{} parameter '{}' ({})", p.ty.name(), p.name, facts.join(", "))
    } else {
        format!("{} ({})", p.doc, facts.join(", "))
    };
    let mut o = JsonObject::new();
    o.insert("type".into(), json_type(p.ty));
    if let Some(items) = items_json(p.ty) {
        o.insert("items".into(), items);
    }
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
    let required: Vec<&str> = params.iter().filter(|p| p.is_required()).map(|p| p.name.as_str()).collect();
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

/// A JSON array as the text the handler splits: `a,b` for text and numbers, `x,y x,y` for points.
fn list_text(ty: ParamType, items: &[Json]) -> Option<String> {
    let num = |j: &Json| j.as_f64().map(|n| n.to_string());
    match ty {
        ParamType::TextList => items.iter().map(|j| j.as_str().map(str::to_owned)).collect::<Option<Vec<_>>>().map(|v| v.join(",")),
        ParamType::NumList => items.iter().map(num).collect::<Option<Vec<_>>>().map(|v| v.join(",")),
        ParamType::PointList => items
            .iter()
            .map(|j| match j.as_array().map(Vec::as_slice) {
                Some([x, y]) => Some(format!("{},{}", num(x)?, num(y)?)),
                _ => None,
            })
            .collect::<Option<Vec<_>>>()
            .map(|v| v.join(" ")),
        _ => None,
    }
}

pub fn to_params(spec: &CommandSpec, args: Option<&JsonObject>) -> Result<Params, String> {
    let mut p = Params::new();
    for (k, v) in args.into_iter().flatten() {
        let ty = spec.params.iter().find(|ps| &ps.name == k).map(|ps| ps.ty);
        let is_length = ty == Some(ParamType::Length);
        let val = match v {
            Json::String(s) => Value::Text(s.clone()),
            Json::Array(items) => match ty.and_then(|t| list_text(t, items)) {
                Some(s) => Value::Text(s),
                None => return Err(format!("argument '{k}' must be a list of the right kind")),
            },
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

/// Whether the command can be answered from a snapshot: it is declared read-only and uses no
/// state of the live engine beyond the board. `view.render` draws with the engine's GPU, scene and
/// active route, `plugin.reload` replaces the engine's registry, `netlist.plan` stores the planned
/// ECO on the live engine for `netlist.apply`, `project.files` reports unsaved changes and
/// `git.status` warns about unsaved edits, neither of which a snapshot records, so those stay on the
/// commit thread.
fn answers_from_snapshot(spec: &CommandSpec) -> bool {
    spec.read_only
        && !matches!(
            spec.id.as_str(),
            "view.render" | "plugin.reload" | "netlist.plan" | "project.files" | "git.status"
        )
}

/// Run the command behind tool `name` on `handle`, and wait for its reply (read-only commands are answered from the newest snapshot, the rest on the commit thread);
/// `None` when no command has that tool name.
pub fn call(reg: &Registry, handle: &EngineHandle, name: &str, args: Option<&JsonObject>) -> Option<CallToolResult> {
    let spec = reg.iter().find(|s| tool_name(s) == name)?;
    let reply = with_origin(Origin::Mcp, || match to_params(spec, args) {
        // A read-only command is answered from the newest snapshot, so it never waits behind a
        // job or a slow command on the commit thread.
        Ok(p) if answers_from_snapshot(spec) => handle.invoke_read(&spec.id, p),
        Ok(p) => handle.invoke_wait(&spec.id, p),
        Err(m) => ticad_engine::Reply::error(format!("{}: {m}", spec.id)),
    });
    crate::to_result(Ok(reply)).ok()
}

/// Run the command behind tool `name` directly on `engine` (for a caller that owns the engine);
/// `None` when no command has that tool name.
pub fn call_engine(reg: &Registry, engine: &mut Engine, name: &str, args: Option<&JsonObject>) -> Option<CallToolResult> {
    let spec = reg.iter().find(|s| tool_name(s) == name)?;
    let reply = match to_params(spec, args) {
        Ok(p) => with_origin(Origin::Mcp, || reg.invoke(engine, &spec.id, p)),
        Err(m) => ticad_engine::Reply::error(format!("{}: {m}", spec.id)),
    };
    crate::to_result(Ok(reply)).ok()
}

#[cfg(test)]
mod tests {
    use super::answers_from_snapshot;
    use ticad_edit::CommandSpec;

    #[test]
    fn netlist_plan_stays_on_commit_thread_despite_read_only() {
        let mut status = CommandSpec::new("git.status", "Git Status");
        status.read_only = true;
        assert!(!answers_from_snapshot(&status));

        let mut plan = CommandSpec::new("netlist.plan", "Plan netlist ECO");
        plan.read_only = true;
        assert!(!answers_from_snapshot(&plan));

        let mut render = CommandSpec::new("view.render", "Render view");
        render.read_only = true;
        assert!(!answers_from_snapshot(&render));

        let mut reload = CommandSpec::new("plugin.reload", "Reload plugins");
        reload.read_only = true;
        assert!(!answers_from_snapshot(&reload));

        let mut query = CommandSpec::new("query.board", "Query board");
        query.read_only = true;
        assert!(answers_from_snapshot(&query));
    }
}
