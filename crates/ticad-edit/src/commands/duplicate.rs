//! Duplicate command: `edit.duplicate` (T2.436, REQ_BRD_111).

use super::object::{resolve, Target};
use super::reply;
use crate::context::{ContextSpec, SelectionState};
use crate::{CommandSpec, ParamSpec, ParamType, Registry};
use std::collections::HashSet;
use ticad_engine::command::Value;
use ticad_engine::{Engine, EngineError};
use ticad_model::item::ItemKind;
use ticad_model::units::Point;

fn is_duplicable_kind(kind: ItemKind) -> bool {
    !matches!(
        kind,
        ItemKind::Pad
            | ItemKind::Stackup
            | ItemKind::Padstack
            | ItemKind::PadShape
            | ItemKind::Variant
    )
}

fn resolve_uuids(e: &Engine, raw: &str) -> Result<Vec<String>, EngineError> {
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
                if !is_duplicable_kind(r.kind) {
                    return Err(EngineError(if r.kind == ItemKind::Pad {
                        format!("cannot duplicate pad '{tok}': duplicate its parent footprint instead")
                    } else {
                        format!(
                            "cannot duplicate {} '{tok}': only board items can be duplicated",
                            r.kind.name()
                        )
                    }));
                }
                if seen.insert(r.uuid.clone()) {
                    out.push(r.uuid);
                }
            }
            _ => return Err(EngineError(format!("'{tok}' is not a board object"))),
        }
    }
    Ok(out)
}

fn run_duplicate(e: &mut Engine, raw: &str, dx: i64, dy: i64) -> Result<String, EngineError> {
    let uuids = resolve_uuids(e, raw)?;
    let snap = e.snapshot()?;
    let ops = ticad_engine::duplicate::duplicate(&snap, &uuids, Point::new(dx, dy))?;
    let n = ops.len();
    e.apply(ops)?;
    Ok(format!("duplicated {n} object(s)"))
}

pub fn register(r: &mut Registry) -> Result<(), String> {
    let mut s = CommandSpec::new("edit.duplicate", "Duplicate Objects");
    s.description = "Duplicate the selected objects in place or at an offset, incrementing footprint reference designators.".into();
    s.keywords = vec!["duplicate".into(), "copy".into(), "clone".into()];
    s.menu = Some("Edit/Duplicate".into());
    s.aliases = vec!["duplicate".into(), "dup".into()];
    s.tl_short = Some("dup".into());
    s.mcp_name = Some("edit_duplicate".into());
    s.example = Some("edit.duplicate U1 dx=5 dy=5".into());
    s.context = Some(ContextSpec {
        selection: SelectionState::NonEmpty,
        ..Default::default()
    });
    s.acts_on_selection = true;
    s.params = vec![
        ParamSpec::required("items", ParamType::Text)
            .rest()
            .doc("Space-separated board object UUIDs or footprint references (e.g. U1)."),
        ParamSpec::optional("dx", ParamType::Length, Value::Length(0))
            .unit("mm")
            .doc("X offset in mm (default 0)."),
        ParamSpec::optional("dy", ParamType::Length, Value::Length(0))
            .unit("mm")
            .doc("Y offset in mm (default 0)."),
    ];
    r.register(
        s,
        Box::new(|e, p| {
            let items = p.str("items").unwrap_or("");
            let dx = p.length("dx").unwrap_or(0);
            let dy = p.length("dy").unwrap_or(0);
            reply(run_duplicate(e, items, dx, dy))
        }),
    )?;
    Ok(())
}
