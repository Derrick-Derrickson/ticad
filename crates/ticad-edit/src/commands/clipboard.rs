//! Clipboard commands: `edit.copy` and `edit.copy_data` (T2.402, REQ_UI_168).

use super::object::{kind_props, prop_value, resolve, show, Target};
use super::reply;
use crate::context::{ContextSpec, SelectionState};
use crate::{CommandSpec, ParamSpec, ParamType, Registry};
use std::collections::HashSet;
use ticad_core::ops::{find_item, ItemRef};
use ticad_engine::{Engine, EngineError};
use ticad_model::item::{Item, ItemKind};

fn is_copyable_kind(kind: ItemKind) -> bool {
    !matches!(
        kind,
        ItemKind::Pad
            | ItemKind::Stackup
            | ItemKind::Padstack
            | ItemKind::PadShape
            | ItemKind::Variant
    )
}

fn resolve_items(e: &Engine, raw: &str, board_items_only: bool) -> Result<Vec<ItemRef>, EngineError> {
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
                if board_items_only && !is_copyable_kind(r.kind) {
                    return Err(EngineError(if r.kind == ItemKind::Pad {
                        format!("cannot copy pad '{tok}': copy its parent footprint instead")
                    } else {
                        format!(
                            "cannot copy {} '{tok}': clipboard only carries board items",
                            r.kind.name()
                        )
                    }));
                }
                if seen.insert(r.clone()) {
                    out.push(r);
                }
            }
            _ => return Err(EngineError(format!("'{tok}' is not a board object"))),
        }
    }
    Ok(out)
}

fn copy_board_text(e: &Engine, raw: &str) -> Result<String, EngineError> {
    let items = resolve_items(e, raw, true)?;
    let snap = e.snapshot()?;
    let uuids: Vec<String> = items.into_iter().map(|r| r.uuid).collect();
    Ok(ticad_engine::clipboard::copy(&snap, &uuids))
}

fn sanitize_cell(s: &str) -> String {
    s.replace(['\t', '\n', '\r'], " ")
}

fn copy_data_text(e: &Engine, raw: &str) -> Result<String, EngineError> {
    let refs = resolve_items(e, raw, false)?;
    let b = e.board()?;

    let mut groups: Vec<(ItemKind, Vec<Item>)> = Vec::new();
    for r in &refs {
        let item = find_item(b, r)
            .ok_or_else(|| EngineError(format!("no {} {}", r.kind.name(), r.uuid)))?;
        if let Some((_, list)) = groups.iter_mut().find(|(k, _)| *k == item.kind()) {
            list.push(item);
        } else {
            groups.push((item.kind(), vec![item]));
        }
    }

    let mut sections = Vec::with_capacity(groups.len());
    for (kind, items) in groups {
        let props = kind_props(kind);
        let mut lines = Vec::with_capacity(items.len() + 1);
        let mut header = Vec::with_capacity(props.len() + 1);
        header.push("Kind".to_owned());
        for p in &props {
            header.push(p.name.to_owned());
        }
        lines.push(header.join("\t"));

        for item in &items {
            let mut row = Vec::with_capacity(props.len() + 1);
            row.push(kind.name().to_owned());
            for p in &props {
                let v = prop_value(b, item, p.name).map_err(EngineError)?;
                row.push(sanitize_cell(&show(b, &v)));
            }
            lines.push(row.join("\t"));
        }
        sections.push(lines.join("\n"));
    }

    Ok(sections.join("\n\n"))
}

pub fn register(r: &mut Registry) -> Result<(), String> {
    let copy_items_param = ParamSpec::required("items", ParamType::Text)
        .rest()
        .doc("Space-separated board object UUIDs or footprint references (e.g. U1).");
    let data_items_param = ParamSpec::required("items", ParamType::Text)
        .rest()
        .doc("Space-separated object UUIDs, footprint references (e.g. U1), or pad references (e.g. U1.1).");
    let ctx = ContextSpec {
        selection: SelectionState::NonEmpty,
        ..Default::default()
    };

    let mut s = CommandSpec::new("edit.copy", "Copy Objects as Board Text");
    s.description = "Return the selected objects as deterministic board-file text for the clipboard.".into();
    s.keywords = vec!["copy".into(), "clipboard".into(), "yank".into()];
    s.menu = Some("Edit/Copy".into());
    s.aliases = vec!["copy".into()];
    s.tl_short = Some("copy".into());
    s.mcp_name = Some("edit_copy".into());
    s.example = Some("edit.copy U1".into());
    s.context = Some(ctx.clone());
    s.acts_on_selection = true;
    s.params = vec![copy_items_param];
    r.register(s, Box::new(|e, p| reply(copy_board_text(e, p.str("items").unwrap_or("")))))?;

    let mut s = CommandSpec::new("edit.copy_data", "Copy Object Data as Text");
    s.description = "Return the selected objects' properties as tab-separated text through reflection.".into();
    s.keywords = vec!["copy".into(), "data".into(), "properties".into(), "text".into(), "tsv".into()];
    s.menu = Some("Edit/Copy Data as Text".into());
    s.aliases = vec!["copy_data".into()];
    s.tl_short = Some("copy_data".into());
    s.mcp_name = Some("edit_copy_data".into());
    s.example = Some("edit.copy_data U1".into());
    s.context = Some(ctx);
    s.acts_on_selection = true;
    s.params = vec![data_items_param];
    r.register(s, Box::new(|e, p| reply(copy_data_text(e, p.str("items").unwrap_or("")))))?;

    Ok(())
}
