//! Teardrop generation and removal commands: `route.teardrops_add`, `route.teardrops_remove` (T3.016, REQ_RTE_098, REQ_RTE_099).

use crate::selection::SelectionHandle;
use crate::{CommandSpec, ParamSpec, ParamType, Registry};
use ticad_core::lock::describe_item;
use ticad_engine::command::Value;
use ticad_engine::{Engine, Reply};
use ticad_model::Nm;
use ticad_route::edit::teardrop::{
    teardrops_remove_leaving_owned, teardrops_with_report, TeardropParams, TeardropScope,
};

fn resolve_uuids(sel: &SelectionHandle, raw_items: &str) -> Vec<String> {
    let tokens: Vec<String> = raw_items
        .split(|c: char| c.is_whitespace() || c == ',')
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .collect();
    if tokens.is_empty() {
        sel.items()
    } else {
        tokens
    }
}

fn parse_scope(sel: &SelectionHandle, scope_raw: &str, items_raw: &str) -> Result<TeardropScope, String> {
    match scope_raw.trim().to_ascii_lowercase().as_str() {
        "" | "board" | "all" => Ok(TeardropScope::Board),
        "selection" | "selected" => {
            let uuids = resolve_uuids(sel, items_raw);
            if uuids.is_empty() {
                return Err("no items selected".into());
            }
            Ok(TeardropScope::Selection(uuids))
        }
        other => Err(format!(
            "unknown scope '{other}' (expected board or selection)"
        )),
    }
}

fn run_add(
    e: &mut Engine,
    sel: &SelectionHandle,
    scope_raw: &str,
    items_raw: &str,
    params: TeardropParams,
) -> Reply {
    let snap = match e.snapshot() {
        Ok(s) => s,
        Err(err) => return Reply::error(err.0),
    };
    let scope = match parse_scope(sel, scope_raw, items_raw) {
        Ok(s) => s,
        Err(msg) => return Reply::error(format!("route.teardrops_add: {msg}")),
    };
    let (ops, report) = teardrops_with_report(&snap, &scope, &params);
    if !ops.is_empty()
        && let Err(err) = e.apply(ops)
    {
        return Reply::error(err.0);
    }
    if report.skipped.is_empty() {
        Reply::text(format!("added {} teardrop(s)", report.added))
    } else {
        Reply::text(format!(
            "added {} teardrop(s), skipped {} (blocked by region or clearance)",
            report.added,
            report.skipped.len()
        ))
    }
}

fn run_remove(e: &mut Engine, sel: &SelectionHandle, scope_raw: &str, items_raw: &str) -> Reply {
    let snap = match e.snapshot() {
        Ok(s) => s,
        Err(err) => return Reply::error(err.0),
    };
    let scope = match parse_scope(sel, scope_raw, items_raw) {
        Ok(s) => s,
        Err(msg) => return Reply::error(format!("route.teardrops_remove: {msg}")),
    };
    let (ops, count, owned) = teardrops_remove_leaving_owned(&snap, &scope);
    if !ops.is_empty()
        && let Err(err) = e.apply(ops)
    {
        return Reply::error(err.0);
    }
    let mut text = format!("removed {count} teardrop(s)");
    if !owned.is_empty() {
        let names: Vec<String> = owned.iter().map(|u| describe_item(&snap.board, None, u)).collect();
        text.push_str(&format!("; mechanically owned and left: {}", names.join(", ")));
    }
    Reply::text(text)
}

pub fn register(r: &mut Registry) -> Result<(), String> {
    let def = TeardropParams::default();

    let sel_add = r.selection();
    let mut s = CommandSpec::new("route.teardrops_add", "Add Teardrops");
    s.description =
        "Add teardrops at pad, via, and track-width-change junctions.".into();
    s.keywords = vec![
        "route".into(),
        "teardrop".into(),
        "teardrops".into(),
        "pad".into(),
        "via".into(),
    ];
    s.menu = Some("Route/Add teardrops".into());
    s.mcp_name = Some("route_teardrops_add".into());
    s.example = Some("route.teardrops_add board".into());
    s.params = vec![
        ParamSpec::optional("scope", ParamType::Text, Value::Text("board".into()))
            .doc("Target scope: board or selection (default: board)."),
        ParamSpec::optional(
            "length_ratio",
            ParamType::Num,
            Value::Num(def.best_length_ratio),
        )
        .doc("Teardrop length as a ratio of pad/via size or wider track width."),
        ParamSpec::optional("max_length", ParamType::Length, Value::Length(def.max_length))
            .unit("mm")
            .doc("Maximum teardrop length in mm."),
        ParamSpec::optional(
            "width_ratio",
            ParamType::Num,
            Value::Num(def.best_width_ratio),
        )
        .doc("Teardrop base width as a ratio of pad/via size or wider track width."),
        ParamSpec::optional("max_width", ParamType::Length, Value::Length(def.max_width))
            .unit("mm")
            .doc("Maximum teardrop base width in mm."),
        ParamSpec::optional("curved", ParamType::Bool, Value::Bool(def.curved_edges))
            .doc("Use curved edges instead of straight edges."),
        ParamSpec::optional(
            "min_ratio",
            ParamType::Num,
            Value::Num(def.size_ratio_threshold),
        )
        .doc("Minimum target-to-track size ratio required to generate a teardrop."),
        ParamSpec::optional("items", ParamType::Text, Value::Text(String::new()))
            .rest()
            .doc("Optional space- or comma-separated UUIDs when scope is selection."),
    ];
    r.register(
        s,
        Box::new(move |e, p| {
            let scope = p.str("scope").unwrap_or("board");
            let items = p.str("items").unwrap_or("");
            let params = TeardropParams {
                best_length_ratio: p.num("length_ratio").unwrap_or(def.best_length_ratio),
                max_length: p.length("max_length").unwrap_or(def.max_length) as Nm,
                best_width_ratio: p.num("width_ratio").unwrap_or(def.best_width_ratio),
                max_width: p.length("max_width").unwrap_or(def.max_width) as Nm,
                curved_edges: p.bool("curved").unwrap_or(def.curved_edges),
                size_ratio_threshold: p.num("min_ratio").unwrap_or(def.size_ratio_threshold),
            };
            run_add(e, &sel_add, scope, items, params)
        }),
    )?;

    let sel_rm = r.selection();
    let mut s = CommandSpec::new("route.teardrops_remove", "Remove Teardrops");
    s.description = "Remove teardrops from the selection or the whole board.".into();
    s.keywords = vec![
        "route".into(),
        "teardrop".into(),
        "teardrops".into(),
        "remove".into(),
    ];
    s.menu = Some("Route/Remove teardrops".into());
    s.mcp_name = Some("route_teardrops_remove".into());
    s.example = Some("route.teardrops_remove board".into());
    s.params = vec![
        ParamSpec::optional("scope", ParamType::Text, Value::Text("board".into()))
            .doc("Target scope: board or selection (default: board)."),
        ParamSpec::optional("items", ParamType::Text, Value::Text(String::new()))
            .rest()
            .doc("Optional space- or comma-separated UUIDs when scope is selection."),
    ];
    r.register(
        s,
        Box::new(move |e, p| {
            let scope = p.str("scope").unwrap_or("board");
            let items = p.str("items").unwrap_or("");
            run_remove(e, &sel_rm, scope, items)
        }),
    )?;

    Ok(())
}
