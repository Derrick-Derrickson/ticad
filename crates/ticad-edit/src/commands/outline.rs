//! Board outline from selection and outline validation commands:
//! `outline.from_selection` and `outline.validate` (T2.426, REQ_BRD_003).

use super::reply;
use crate::selection::SelectionHandle;
use crate::{CommandSpec, ParamSpec, ParamType, Registry};
use ticad_engine::command::Value;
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
        return Err(EngineError(
            "select graphics that form a closed contour or pass their UUIDs".into(),
        ));
    }
    Ok(sel)
}

pub fn register(r: &mut Registry) -> Result<(), String> {
    let sel = r.selection();
    let mut s = CommandSpec::new("outline.from_selection", "Set Outline from Selection");
    s.description = "Move or copy selected graphic objects that form a closed contour onto Edge.Cuts, or refuse with the defect position.".into();
    s.keywords = vec![
        "outline".into(),
        "selection".into(),
        "edge".into(),
        "cuts".into(),
        "contour".into(),
    ];
    s.menu = Some("Edit/Board Outline/From Selection".into());
    s.mcp_name = Some("outline_from_selection".into());
    s.example = Some("outline.from_selection".into());
    s.params = vec![
        ParamSpec::optional("copy", ParamType::Bool, Value::Bool(false))
            .doc("Copy the selected graphics to Edge.Cuts instead of moving them."),
        ParamSpec::optional("items", ParamType::Text, Value::Text(String::new()))
            .rest()
            .doc("Optional graphic UUIDs (defaults to the current selection)."),
    ];
    r.register(
        s,
        Box::new(move |e: &mut Engine, p| {
            let uuids = match resolve_uuids(&sel, p.str("items").unwrap_or("")) {
                Ok(u) => u,
                Err(err) => return reply(Err(err)),
            };
            let copy = p.bool("copy").unwrap_or(false);
            reply(e.outline_from_selection(&uuids, copy))
        }),
    )?;

    let mut s = CommandSpec::new("outline.validate", "Validate Board Outline");
    s.description = "Check Edge.Cuts for open ends, self-intersections, and overlapping segments, reporting each defect position.".into();
    s.keywords = vec![
        "outline".into(),
        "validate".into(),
        "check".into(),
        "defect".into(),
        "edge".into(),
    ];
    s.menu = Some("Edit/Board Outline/Validate".into());
    s.mcp_name = Some("outline_validate".into());
    s.read_only = true;
    s.example = Some("outline.validate".into());
    r.register(s, Box::new(|e: &mut Engine, _| reply(e.outline_validate())))?;

    Ok(())
}
