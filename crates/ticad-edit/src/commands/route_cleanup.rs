//! Track and via cleanup command: `route.cleanup` (T3.015, REQ_RTE_095, REQ_RTE_096).

use crate::selection::SelectionHandle;
use crate::{CommandSpec, ParamSpec, ParamType, Registry};
use ticad_core::Op;
use ticad_engine::command::{Params, Value};
use ticad_engine::{Engine, Reply};
use ticad_route::edit::cleanup::{
    cleanup_with_report, CleanupOptions, CleanupScope,
};

fn resolve_uuids(sel: &SelectionHandle, raw_target: &str) -> Vec<String> {
    let tokens: Vec<String> = raw_target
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

fn run_cleanup(e: &mut Engine, sel: &SelectionHandle, p: &Params) -> Reply {
    let snap = match e.snapshot() {
        Ok(s) => s,
        Err(err) => return Reply::error(err.0),
    };

    let scope_raw = p.str("scope").unwrap_or("board").trim().to_ascii_lowercase();
    let target = p.str("target").unwrap_or("").trim();
    let preview = p.bool("preview").unwrap_or(false);

    let scope = match scope_raw.as_str() {
        "" | "board" => CleanupScope::Board,
        "net" => {
            if target.is_empty() {
                return Reply::error("route.cleanup: net name is required");
            }
            let Some(net_id) = snap.board.net(target) else {
                return Reply::error(format!("route.cleanup: no net '{target}'"));
            };
            CleanupScope::Net(net_id)
        }
        "net_class" | "netclass" => {
            if target.is_empty() {
                return Reply::error("route.cleanup: net class name is required");
            }
            if !snap.board.rules.netclasses().iter().any(|nc| nc.name == target) {
                return Reply::error(format!("route.cleanup: no net class '{target}'"));
            }
            CleanupScope::NetClass(target.to_owned())
        }
        "layer" => {
            if target.is_empty() {
                return Reply::error("route.cleanup: layer name is required");
            }
            let Some(layer_id) = snap.board.layer_by_name(target) else {
                return Reply::error(format!("route.cleanup: unknown layer '{target}'"));
            };
            CleanupScope::Layer(layer_id)
        }
        "selection" => {
            let uuids = resolve_uuids(sel, target);
            if uuids.is_empty() {
                return Reply::error("route.cleanup: no items selected or given");
            }
            CleanupScope::Selection(uuids)
        }
        other => {
            return Reply::error(format!(
                "route.cleanup: unknown scope '{other}' (expected board, net, net_class, layer, or selection)"
            ));
        }
    };

    let opts = CleanupOptions {
        remove_single_layer_vias: p.bool("single_layer_vias").unwrap_or(true),
        remove_dangling_tracks: p.bool("dangling_tracks").unwrap_or(true),
        remove_tracks_inside_pads: p.bool("tracks_inside_pads").unwrap_or(true),
        remove_duplicate_and_zero_length: p.bool("duplicates_and_zero").unwrap_or(true),
        merge_collinear: p.bool("collinear").unwrap_or(true),
        remove_shorting_tracks: p.bool("shorting_tracks").unwrap_or(true),
    };

    let report = cleanup_with_report(&snap, &scope, &opts);

    if preview {
        if report.items.is_empty() {
            return Reply::text("cleanup preview: 0 item(s)");
        }
        let mut lines = Vec::with_capacity(report.items.len() + 1);
        lines.push(format!("cleanup preview: {} item(s)", report.items.len()));
        for item in &report.items {
            lines.push(format!(
                "{} {} [{}] ({}, {}): {}",
                item.kind.label(),
                item.uuid,
                item.reason.label(),
                item.net,
                item.layer,
                item.summary,
            ));
        }
        return Reply::text(lines.join("\n"));
    }

    let n_tracks = report
        .ops
        .iter()
        .filter(|op| matches!(op, Op::RemoveTrack { .. }))
        .count();
    let n_vias = report
        .ops
        .iter()
        .filter(|op| matches!(op, Op::RemoveVia { .. }))
        .count();
    let n_merged = report
        .ops
        .iter()
        .filter(|op| matches!(op, Op::AddTrack(_)))
        .count();

    if !report.ops.is_empty()
        && let Err(err) = e.apply(report.ops)
    {
        return Reply::error(err.0);
    }

    let mut msg = format!("cleaned up {n_tracks} track(s) and {n_vias} via(s)");
    if n_merged > 0 {
        msg.push_str(&format!(" ({n_merged} merged segment(s))"));
    }
    if !report.skipped_locked.is_empty() {
        msg.push_str(&format!(
            "; skipped {} locked item(s): {}",
            report.skipped_locked.len(),
            report.skipped_locked.join(", ")
        ));
    }
    Reply::text(msg)
}

pub fn register(r: &mut Registry) -> Result<(), String> {
    let sel = r.selection();
    let mut s = CommandSpec::new("route.cleanup", "Clean Up Routing");
    s.description = "Remove redundant vias, dangling tracks, tracks inside pads, duplicates, collinear segments, and shorts.".into();
    s.keywords = vec![
        "route".into(),
        "cleanup".into(),
        "clean".into(),
        "via".into(),
        "dangling".into(),
        "redundant".into(),
        "prune".into(),
    ];
    s.menu = Some("Route/Clean Up Routing".into());
    s.mcp_name = Some("route_cleanup".into());
    s.example = Some("route.cleanup board".into());
    s.params = vec![
        ParamSpec::optional("scope", ParamType::Text, Value::Text("board".into()))
            .doc("Cleanup scope: \"board\", \"net\", \"net_class\", \"layer\", or \"selection\"."),
        ParamSpec::optional("target", ParamType::Text, Value::Text(String::new()))
            .doc("Target for the scope: net name, net class name, layer name, or item UUIDs."),
        ParamSpec::optional("preview", ParamType::Bool, Value::Bool(false))
            .doc("When true, list items to remove without committing changes."),
        ParamSpec::optional("single_layer_vias", ParamType::Bool, Value::Bool(true))
            .doc("Remove vias joining copper on one layer only."),
        ParamSpec::optional("dangling_tracks", ParamType::Bool, Value::Bool(true))
            .doc("Remove tracks with an unconnected endpoint."),
        ParamSpec::optional("tracks_inside_pads", ParamType::Bool, Value::Bool(true))
            .doc("Remove tracks lying wholly inside a pad."),
        ParamSpec::optional("duplicates_and_zero", ParamType::Bool, Value::Bool(true))
            .doc("Remove duplicate and zero-length track segments."),
        ParamSpec::optional("collinear", ParamType::Bool, Value::Bool(true))
            .doc("Merge collinear track segments."),
        ParamSpec::optional("shorting_tracks", ParamType::Bool, Value::Bool(true))
            .doc("Remove tracks shorting different nets."),
    ];
    r.register(s, Box::new(move |e, p| run_cleanup(e, &sel, p)))
}
