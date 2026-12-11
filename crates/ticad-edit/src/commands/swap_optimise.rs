//! Automatic pin and gate swap optimisation command: `swap.optimise` (T2.573, REQ_BRD_190).

use super::object::{resolve, Target};
use crate::params::{ParamSpec, ParamType};
use crate::registry::{CommandSpec, Registry};
use crate::selection::SelectionHandle;
use std::collections::BTreeSet;
use ticad_engine::command::Value;
use ticad_engine::{Engine, EngineError, Reply};
use ticad_model::ItemKind;

fn resolve_target_refs(
    e: &Engine,
    selection: &SelectionHandle,
    raw_scope: &str,
) -> Result<Option<Vec<String>>, EngineError> {
    let scope = raw_scope.trim();
    if scope.is_empty() || scope.eq_ignore_ascii_case("all") {
        return Ok(None);
    }

    let b = e.board()?;
    if scope.eq_ignore_ascii_case("selection") {
        let sel = selection.items();
        if sel.is_empty() {
            return Err(EngineError(
                "nothing selected; select components or pass 'all'".into(),
            ));
        }
        let mut refs = BTreeSet::new();
        for uuid in &sel {
            if let Some(fp) = b.footprints.iter().find(|f| f.uuid == *uuid) {
                refs.insert(fp.reference.clone());
            }
        }
        if refs.is_empty() {
            return Err(EngineError("selection contains no components".into()));
        }
        return Ok(Some(refs.into_iter().collect()));
    }

    let tokens: Vec<&str> = scope
        .split(|c: char| c.is_whitespace() || c == ',')
        .filter(|s| !s.is_empty())
        .collect();
    let mut refs = BTreeSet::new();
    for tok in tokens {
        match resolve(b, tok).map_err(EngineError)? {
            Target::Object(r) if r.kind == ItemKind::Footprint => {
                if let Some(fp) = b.footprints.iter().find(|f| f.uuid == r.uuid) {
                    refs.insert(fp.reference.clone());
                }
            }
            _ => {
                return Err(EngineError(format!("'{tok}' is not a component")));
            }
        }
    }
    Ok(Some(refs.into_iter().collect()))
}

pub fn register(reg: &mut Registry) -> Result<(), String> {
    let sel = reg.selection();
    let mut s = CommandSpec::new("swap.optimise", "Optimise Pin and Gate Swaps");
    s.description = "Automatically swap equivalent pins and gates on the chosen components to shorten total ratsnest length, leaving pads with routed copper alone unless routed=yes.".into();
    s.keywords = ["swap", "optimise", "optimize", "pin", "gate", "ratsnest"]
        .iter()
        .map(|k| k.to_string())
        .collect();
    s.menu = Some("Edit/Optimise swaps".into());
    s.params = vec![
        ParamSpec::optional("scope", ParamType::Text, Value::Text("all".into()))
            .doc("Target components: 'all' (default), 'selection', or space-separated component references or UUIDs."),
        ParamSpec::optional("routed", ParamType::Bool, Value::Bool(false))
            .doc("When true/yes, also swap pads that have routed copper attached (default false)."),
    ];
    s.mcp_name = Some("swap_optimise".into());
    s.example = Some("swap.optimise all".into());
    reg.register(
        s,
        Box::new(move |e: &mut Engine, p| {
            let refs = match resolve_target_refs(e, &sel, p.str("scope").unwrap_or("all")) {
                Ok(r) => r,
                Err(err) => return Reply::error(err.0),
            };
            let routed = p.bool("routed").unwrap_or(false);
            e.swap_optimise_reply(refs.as_deref(), routed)
        }),
    )?;
    Ok(())
}
