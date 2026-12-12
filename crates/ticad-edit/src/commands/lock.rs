//! Lock and unlock commands: `edit.lock` and `edit.unlock` (T2.401, REQ_UI_169, REQ_BRD_110).

use super::object::{resolve, Target};
use super::reply;
use crate::context::{ContextSpec, SelectionState};
use crate::{CommandSpec, ParamSpec, ParamType, Registry};
use std::collections::HashSet;
use ticad_core::ops::{ItemRef, Op};
use ticad_engine::{Engine, EngineError};

fn resolve_items(e: &Engine, raw: &str) -> Result<Vec<ItemRef>, EngineError> {
    let b = e.board()?;
    let tokens: Vec<&str> = raw
        .split(|c: char| c.is_whitespace() || c == ',')
        .filter(|s| !s.is_empty())
        .collect();
    if tokens.is_empty() {
        return Err(EngineError("give at least one object UUID or reference".into()));
    }
    let mut seen = HashSet::new();
    let mut out = Vec::with_capacity(tokens.len());
    for tok in tokens {
        match resolve(b, tok).map_err(EngineError)? {
            Target::Object(r) => {
                if seen.insert(r.clone()) {
                    out.push(r);
                }
            }
            _ => return Err(EngineError(format!("'{tok}' is not a board object"))),
        }
    }
    Ok(out)
}

fn set_lock(e: &mut Engine, raw: &str, locked: bool) -> Result<String, EngineError> {
    let items = resolve_items(e, raw)?;
    let n = items.len();
    e.apply(vec![Op::SetLocked { items, locked }])?;
    Ok(format!("{} {n} object(s)", if locked { "locked" } else { "unlocked" }))
}

pub fn register(r: &mut Registry) -> Result<(), String> {
    let items_param = || {
        ParamSpec::required("items", ParamType::Text)
            .rest()
            .doc("Space-separated object UUIDs, footprint references (e.g. U1), or pad references (e.g. U1.1).")
    };
    let ctx = ContextSpec {
        selection: SelectionState::NonEmpty,
        ..Default::default()
    };

    let mut s = CommandSpec::new("edit.lock", "Lock Objects");
    s.description = "Lock one or more objects (by UUID, footprint reference, or pad reference) against moving, reshaping, or deletion.".into();
    s.keywords = vec!["lock".into(), "fix".into(), "protect".into()];
    s.menu = Some("Edit/Lock".into());
    s.aliases = vec!["lock".into()];
    s.tl_short = Some("lock".into());
    s.mcp_name = Some("edit_lock".into());
    s.example = Some("edit.lock U1".into());
    s.context = Some(ctx.clone());
    s.acts_on_selection = true;
    s.params = vec![items_param()];
    r.register(s, Box::new(|e, p| reply(set_lock(e, p.str("items").unwrap_or(""), true))))?;

    let mut s = CommandSpec::new("edit.unlock", "Unlock Objects");
    s.description = "Unlock one or more locked objects (by UUID, footprint reference, or pad reference) so they can be edited again.".into();
    s.keywords = vec!["unlock".into(), "unfix".into()];
    s.menu = Some("Edit/Unlock".into());
    s.aliases = vec!["unlock".into()];
    s.tl_short = Some("unlock".into());
    s.mcp_name = Some("edit_unlock".into());
    s.example = Some("edit.unlock U1".into());
    s.context = Some(ctx);
    s.acts_on_selection = true;
    s.params = vec![items_param()];
    r.register(s, Box::new(|e, p| reply(set_lock(e, p.str("items").unwrap_or(""), false))))?;

    Ok(())
}
