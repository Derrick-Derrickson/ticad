//! Net-based selection commands (`select.net`, `select.net_remove`, `select.net_copper`)
//! for REQ_UI_117, REQ_UI_118, and REQ_RTE_092 (ARCH_UI_008).

use crate::params::{ParamSpec, ParamType};
use crate::registry::{CommandSpec, Registry};
use crate::select_filter::{filter_uuids, SelectFilterHandle};
use crate::selection::SelectionHandle;
use std::collections::HashSet;
use ticad_engine::command::Params;
use ticad_engine::{Engine, Reply};
use ticad_model::board::{Board, PadKind};
use ticad_model::NetId;

fn dedup_preserve_order(items: Vec<String>) -> Vec<String> {
    let mut seen = HashSet::with_capacity(items.len());
    items
        .into_iter()
        .filter(|id| seen.insert(id.clone()))
        .collect()
}

fn uuid_net(board: &Board, uuid: &str) -> Option<NetId> {
    if let Some(i) = board.tracks.by_uuid(uuid) {
        return board.tracks.get(i).map(|t| t.net);
    }
    if let Some(i) = board.vias.by_uuid(uuid) {
        return board.vias.get(i).map(|v| v.net);
    }
    if let Some(i) = board.zones.by_uuid(uuid) {
        return board.zones.get(i).map(|z| z.net);
    }
    for fp in board.footprints.iter() {
        if let Some(p) = fp.pads.iter().find(|p| p.uuid == uuid) {
            return Some(p.net);
        }
    }
    None
}

/// Collect the distinct non-empty nets referenced by `selected` UUIDs on `board`.
pub fn nets_of_selection(board: &Board, selected: &[String]) -> Vec<NetId> {
    let mut seen = HashSet::new();
    let mut nets = Vec::new();
    for id in selected {
        if let Some(net) = uuid_net(board, id)
            && !net.is_none()
            && seen.insert(net)
        {
            nets.push(net);
        }
    }
    nets
}

/// Collect UUIDs of all items (tracks, vias, pads, zones) belonging to any net in `nets`.
pub fn collect_net_items(board: &Board, nets: &[NetId]) -> Vec<String> {
    let want: HashSet<NetId> = nets.iter().copied().filter(|n| !n.is_none()).collect();
    if want.is_empty() {
        return Vec::new();
    }
    let mut out = Vec::new();
    for t in board.tracks.iter() {
        if want.contains(&t.net) {
            out.push(t.uuid.clone());
        }
    }
    for v in board.vias.iter() {
        if want.contains(&v.net) {
            out.push(v.uuid.clone());
        }
    }
    for fp in board.footprints.iter() {
        for p in &fp.pads {
            if want.contains(&p.net) {
                out.push(p.uuid.clone());
            }
        }
    }
    for z in board.zones.iter() {
        if want.contains(&z.net) {
            out.push(z.uuid.clone());
        }
    }
    dedup_preserve_order(out)
}

/// Collect UUIDs of all copper items (tracks, vias, copper pads, copper zones) on `net`.
pub fn collect_net_copper(board: &Board, net: NetId) -> Vec<String> {
    if net.is_none() {
        return Vec::new();
    }
    let mut out = Vec::new();
    for t in board.tracks.iter() {
        if t.net == net && t.layer.is_copper() {
            out.push(t.uuid.clone());
        }
    }
    for v in board.vias.iter() {
        if v.net == net {
            out.push(v.uuid.clone());
        }
    }
    for fp in board.footprints.iter() {
        for p in &fp.pads {
            if p.net == net
                && p.kind != PadKind::NpThruHole
                && !p.kind.is_aperture_only()
                && p.layers.iter().any(|l| l.is_copper())
            {
                out.push(p.uuid.clone());
            }
        }
    }
    for z in board.zones.iter() {
        if z.net == net && z.layers.iter().any(|l| l.is_copper()) {
            out.push(z.uuid.clone());
        }
    }
    dedup_preserve_order(out)
}

fn lookup_net(board: &Board, name: &str, cmd: &str) -> Result<NetId, Reply> {
    match board.net(name) {
        Some(net) if !net.is_none() => Ok(net),
        _ => Err(Reply::error(format!("{cmd}: unknown net '{name}'"))),
    }
}

fn resolve_target_nets(
    board: &Board,
    selection: &SelectionHandle,
    net_arg: Option<&str>,
    cmd: &str,
) -> Result<Vec<NetId>, Reply> {
    if let Some(name) = net_arg {
        return Ok(vec![lookup_net(board, name, cmd)?]);
    }
    let current = selection.items();
    if current.is_empty() {
        return Err(Reply::error(format!("{cmd}: nothing selected")));
    }
    let nets = nets_of_selection(board, &current);
    if nets.is_empty() {
        return Err(Reply::error(format!("{cmd}: selection has no net")));
    }
    Ok(nets)
}

fn run_select_net(
    e: &mut Engine,
    p: &Params,
    selection: &SelectionHandle,
    filter: &SelectFilterHandle,
) -> Reply {
    let snap = match e.snapshot() {
        Ok(s) => s,
        Err(err) => return Reply::error(format!("select.net: {}", err.0)),
    };
    let net_arg = p.str("net").filter(|s| !s.is_empty());
    let nets = match resolve_target_nets(&snap.board, selection, net_arg, "select.net") {
        Ok(n) => n,
        Err(reply) => return reply,
    };
    let items = filter_uuids(
        &snap.board,
        &filter.get(),
        collect_net_items(&snap.board, &nets),
    );
    let count = items.len();
    selection.replace(items);
    Reply::text(format!("selected {count} item(s)"))
}

fn run_select_net_remove(
    e: &mut Engine,
    p: &Params,
    selection: &SelectionHandle,
    filter: &SelectFilterHandle,
) -> Reply {
    let snap = match e.snapshot() {
        Ok(s) => s,
        Err(err) => return Reply::error(format!("select.net_remove: {}", err.0)),
    };
    let net_arg = p.str("net").filter(|s| !s.is_empty());
    let nets = match resolve_target_nets(&snap.board, selection, net_arg, "select.net_remove") {
        Ok(n) => n,
        Err(reply) => return reply,
    };
    let to_remove: HashSet<String> = filter_uuids(
        &snap.board,
        &filter.get(),
        collect_net_items(&snap.board, &nets),
    )
    .into_iter()
    .collect();
    let current = selection.items();
    let before = current.len();
    let remaining: Vec<String> = current
        .into_iter()
        .filter(|id| !to_remove.contains(id))
        .collect();
    let removed = before.saturating_sub(remaining.len());
    selection.replace(remaining);
    Reply::text(format!("deselected {removed} item(s)"))
}

fn run_select_net_copper(
    e: &mut Engine,
    p: &Params,
    selection: &SelectionHandle,
    filter: &SelectFilterHandle,
) -> Reply {
    let snap = match e.snapshot() {
        Ok(s) => s,
        Err(err) => return Reply::error(format!("select.net_copper: {}", err.0)),
    };
    let name = p.str("net").unwrap_or("");
    let net = match lookup_net(&snap.board, name, "select.net_copper") {
        Ok(n) => n,
        Err(reply) => return reply,
    };
    let items = filter_uuids(
        &snap.board,
        &filter.get(),
        collect_net_copper(&snap.board, net),
    );
    let count = items.len();
    selection.replace(items);
    Reply::text(format!("selected {count} copper item(s) on net '{name}'"))
}

fn net_spec(id: &str, title: &str, desc: &str, extra_kw: &[&str]) -> CommandSpec {
    let mut s = CommandSpec::new(id, title);
    s.description = desc.into();
    let mut keywords: Vec<String> = vec!["select".into(), "selection".into(), "net".into()];
    keywords.extend(extra_kw.iter().map(|k| (*k).to_string()));
    s.keywords = keywords;
    s.menu = Some("Edit/Select".into());
    s.read_only = true;
    s
}

/// Register `select.net`, `select.net_remove`, and `select.net_copper`.
pub fn register(r: &mut Registry) -> Result<(), String> {
    let selection = r.selection();
    let filter = r.select_filter();
    let mut spec = net_spec(
        "select.net",
        "Select by net",
        "Select every item of the named net or of the nets in the current selection.",
        &[],
    );
    spec.params = vec![
        ParamSpec::optional_keep("net", ParamType::Text)
            .doc("Net name; defaults to the nets of the current selection."),
    ];
    spec.example = Some("select.net GND".into());
    r.register(
        spec,
        Box::new(move |e: &mut Engine, p| run_select_net(e, p, &selection, &filter)),
    )?;

    let selection = r.selection();
    let filter = r.select_filter();
    let mut spec = net_spec(
        "select.net_remove",
        "Deselect by net",
        "Deselect every item of the named net or of the nets in the current selection.",
        &["deselect", "remove"],
    );
    spec.params = vec![
        ParamSpec::optional_keep("net", ParamType::Text)
            .doc("Net name; defaults to the nets of the current selection."),
    ];
    spec.example = Some("select.net_remove GND".into());
    r.register(
        spec,
        Box::new(move |e: &mut Engine, p| run_select_net_remove(e, p, &selection, &filter)),
    )?;

    let selection = r.selection();
    let filter = r.select_filter();
    let mut spec = net_spec(
        "select.net_copper",
        "Select net copper",
        "Select all copper items (tracks, vias, pads, copper zones) on the named net.",
        &["copper"],
    );
    spec.params = vec![ParamSpec::required("net", ParamType::Text).doc("Net name on the board.")];
    spec.example = Some("select.net_copper GND".into());
    r.register(
        spec,
        Box::new(move |e: &mut Engine, p| run_select_net_copper(e, p, &selection, &filter)),
    )
}
