//! Mechanical ownership command: `mech.release` (T4.026, REQ_LIB_151, REQ_LIB_152).

use super::object::{resolve, Target};
use super::reply;
use super::transform::resolve_uuids;
use crate::context::{ContextSpec, SelectionState};
use crate::selection::SelectionHandle;
use crate::{CommandSpec, ParamSpec, ParamType, Registry};
use ticad_core::mech_owner::{is_owned, set_owned_op};
use ticad_engine::command::Value;
use ticad_engine::{Engine, EngineError};

fn release(e: &mut Engine, selection: &SelectionHandle, raw: &str) -> Result<String, EngineError> {
    let uuids = resolve_uuids(e, selection, raw)?;
    let b = e.board()?;
    let mut items = Vec::new();
    for uuid in uuids {
        if !is_owned(b, &uuid) {
            continue;
        }
        match resolve(b, &uuid).map_err(EngineError)? {
            Target::Object(r) => items.push(r),
            _ => return Err(EngineError(format!("'{uuid}' is not a board object"))),
        }
    }
    let n = items.len();
    let Some(op) = set_owned_op(b, &items, false).map_err(|x| EngineError(x.0))? else {
        return Ok("nothing to release: none of these objects is mechanically owned".into());
    };
    e.apply(vec![op])?;
    Ok(format!("released {n} object(s) from mechanical ownership"))
}

pub fn register(r: &mut Registry) -> Result<(), String> {
    let sel = r.selection();
    let mut s = CommandSpec::new("mech.release", "Release Mechanical Ownership");
    s.description = "Clear the mechanically owned flag of one or more objects, so that electrical edits may move, rotate or delete them.".into();
    s.keywords = vec!["mechanical".into(), "release".into(), "mcad".into(), "owner".into()];
    s.menu = Some("Edit/Release Mechanical Ownership".into());
    s.mcp_name = Some("mech_release".into());
    s.example = Some("mech.release U1".into());
    s.context = Some(ContextSpec {
        selection: SelectionState::NonEmpty,
        ..Default::default()
    });
    s.acts_on_selection = true;
    s.params = vec![ParamSpec::optional("items", ParamType::Text, Value::Text(String::new()))
        .rest()
        .doc("Space-separated object UUIDs or footprint references (defaults to the current selection).")];
    r.register(s, Box::new(move |e, p| reply(release(e, &sel, p.str("items").unwrap_or("")))))?;
    Ok(())
}
