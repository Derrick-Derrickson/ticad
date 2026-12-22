//! Geographic re-annotation command: `place.reannotate` (T3.024, REQ_BRD_135).

use super::object::{resolve, Target};
use super::reply;
use crate::selection::SelectionHandle;
use crate::{CommandSpec, ParamSpec, ParamType, Registry};
use std::collections::BTreeSet;
use ticad_engine::command::Value;
use ticad_engine::place_auto::reannotate::{
    parse_reannotate_direction, parse_reannotate_side, reannotate_components, ReannotateOptions,
};
use ticad_engine::{Engine, EngineError};
use ticad_model::ItemKind;

fn resolve_scope_uuids(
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
        let mut uuids = BTreeSet::new();
        for uuid in &sel {
            if b.footprints.iter().any(|f| f.uuid == *uuid) {
                uuids.insert(uuid.clone());
            }
        }
        if uuids.is_empty() {
            return Err(EngineError("selection contains no components".into()));
        }
        return Ok(Some(uuids.into_iter().collect()));
    }

    let tokens: Vec<&str> = scope
        .split(|c: char| c.is_whitespace() || c == ',')
        .filter(|s| !s.is_empty())
        .collect();
    let mut uuids = BTreeSet::new();
    for tok in tokens {
        match resolve(b, tok).map_err(EngineError)? {
            Target::Object(r) if r.kind == ItemKind::Footprint => {
                uuids.insert(r.uuid);
            }
            _ => {
                return Err(EngineError(format!("'{tok}' is not a component")));
            }
        }
    }
    Ok(Some(uuids.into_iter().collect()))
}

pub fn register(r: &mut Registry) -> Result<(), String> {
    let sel = r.selection();
    let mut s = CommandSpec::new("place.reannotate", "Geographic Re-annotate");
    s.description = "Renumber component reference designators geographically by board position, keeping prefixes and recording changes for back-annotation.".into();
    s.keywords = vec![
        "reannotate".into(),
        "renumber".into(),
        "reference".into(),
        "geographic".into(),
        "place".into(),
    ];
    s.menu = Some("Place/Re-annotate Geographically".into());
    s.mcp_name = Some("place_reannotate".into());
    s.example = Some("place.reannotate direction=ltr-ttb side=front start=100".into());
    s.params = vec![
        ParamSpec::optional("direction", ParamType::Text, Value::Text("ltr-ttb".into()))
            .doc("Sweep direction: 'ltr-ttb', 'rtl-ttb', 'ltr-btt', 'rtl-btt', 'ttb-ltr', 'btt-ltr', 'ttb-rtl', or 'btt-rtl'."),
        ParamSpec::optional("side", ParamType::Text, Value::Text("both".into()))
            .doc("Board side: 'front', 'back', or 'both' (default)."),
        ParamSpec::optional("start", ParamType::Int, Value::Int(1))
            .doc("Starting number for each prefix (default 1)."),
        ParamSpec::optional("tolerance", ParamType::Length, Value::Length(1_000_000))
            .unit("mm")
            .doc("Row/column grouping tolerance (default 1 mm)."),
        ParamSpec::optional("keep_locked", ParamType::Bool, Value::Bool(true))
            .doc("Keep existing reference designators on locked footprints (default true)."),
        ParamSpec::optional("scope", ParamType::Text, Value::Text("all".into()))
            .rest()
            .doc("Target components: 'all' (default), 'selection', or comma/space-separated references or UUIDs."),
    ];
    r.register(
        s,
        Box::new(move |e, p| {
            let res = (|| {
                let direction = parse_reannotate_direction(p.str("direction").unwrap_or("ltr-ttb"))?;
                let side = parse_reannotate_side(p.str("side").unwrap_or("both"))?;
                let start_i = p.int("start").unwrap_or(1);
                if start_i < 0 || start_i > u32::MAX as i64 {
                    return Err(EngineError("start must be a non-negative integer".into()));
                }
                let start = start_i as u32;
                let tolerance = p.length("tolerance").unwrap_or(1_000_000);
                let keep_locked = p.bool("keep_locked").unwrap_or(true);
                let scope = resolve_scope_uuids(e, &sel, p.str("scope").unwrap_or("all"))?;

                let snap = e.snapshot()?;
                let outcome = reannotate_components(
                    &snap,
                    ReannotateOptions {
                        direction,
                        side,
                        start,
                        tolerance,
                        keep_locked,
                        scope,
                    },
                )?;
                let msg = outcome.describe();
                if !outcome.ops.is_empty() {
                    e.apply(outcome.ops)?;
                }
                Ok(msg)
            })();
            reply(res)
        }),
    )?;
    Ok(())
}
