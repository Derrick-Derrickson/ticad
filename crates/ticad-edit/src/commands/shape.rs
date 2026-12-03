//! Boolean operations on closed graphics: `shape.merge`, `shape.subtract`, `shape.intersect`
//! (T2.429, REQ_BRD_011).

use super::reply;
use crate::selection::SelectionHandle;
use crate::{CommandSpec, ParamSpec, ParamType, Registry};
use ticad_engine::command::Value;
use ticad_engine::shape_boolean::ShapeBoolOp;
use ticad_engine::{Engine, EngineError};

fn resolve_uuids(selection: &SelectionHandle, raw_items: &str) -> Result<Vec<String>, EngineError> {
    let tokens: Vec<String> = raw_items
        .split(|c: char| c.is_whitespace() || c == ',')
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .collect();
    if !tokens.is_empty() {
        return Ok(tokens);
    }
    let sel = selection.items();
    if sel.is_empty() {
        return Err(EngineError("select at least two closed graphics or pass their UUIDs".into()));
    }
    Ok(sel)
}

fn items_param() -> ParamSpec {
    ParamSpec::optional("items", ParamType::Text, Value::Text(String::new()))
        .rest()
        .doc("Optional closed graphic UUIDs in selection order (defaults to the current selection).")
}

pub fn register(r: &mut Registry) -> Result<(), String> {
    let sel_merge = r.selection();
    let mut s = CommandSpec::new("shape.merge", "Merge closed shapes");
    s.description = "Union two or more selected closed graphics onto the layer of the first selected shape.".into();
    s.keywords = vec!["shape".into(), "merge".into(), "union".into(), "boolean".into(), "outline".into()];
    s.menu = Some("Edit/Shape/Merge".into());
    s.mcp_name = Some("shape_merge".into());
    s.example = Some("shape.merge".into());
    s.params = vec![items_param()];
    r.register(
        s,
        Box::new(move |e: &mut Engine, p| {
            let uuids = match resolve_uuids(&sel_merge, p.str("items").unwrap_or("")) {
                Ok(u) => u,
                Err(err) => return reply(Err(err)),
            };
            reply(e.shape_boolean(&uuids, ShapeBoolOp::Merge))
        }),
    )?;

    let sel_sub = r.selection();
    let mut s = CommandSpec::new("shape.subtract", "Subtract closed shapes");
    s.description = "Subtract subsequent selected closed graphics from the first selected shape.".into();
    s.keywords = vec!["shape".into(), "subtract".into(), "difference".into(), "cutout".into(), "boolean".into()];
    s.menu = Some("Edit/Shape/Subtract".into());
    s.mcp_name = Some("shape_subtract".into());
    s.example = Some("shape.subtract".into());
    s.params = vec![items_param()];
    r.register(
        s,
        Box::new(move |e: &mut Engine, p| {
            let uuids = match resolve_uuids(&sel_sub, p.str("items").unwrap_or("")) {
                Ok(u) => u,
                Err(err) => return reply(Err(err)),
            };
            reply(e.shape_boolean(&uuids, ShapeBoolOp::Subtract))
        }),
    )?;

    let sel_int = r.selection();
    let mut s = CommandSpec::new("shape.intersect", "Intersect closed shapes");
    s.description = "Intersect two or more selected closed graphics onto the layer of the first selected shape.".into();
    s.keywords = vec!["shape".into(), "intersect".into(), "boolean".into(), "outline".into()];
    s.menu = Some("Edit/Shape/Intersect".into());
    s.mcp_name = Some("shape_intersect".into());
    s.example = Some("shape.intersect".into());
    s.params = vec![items_param()];
    r.register(
        s,
        Box::new(move |e: &mut Engine, p| {
            let uuids = match resolve_uuids(&sel_int, p.str("items").unwrap_or("")) {
                Ok(u) => u,
                Err(err) => return reply(Err(err)),
            };
            reply(e.shape_boolean(&uuids, ShapeBoolOp::Intersect))
        }),
    )?;

    Ok(())
}
