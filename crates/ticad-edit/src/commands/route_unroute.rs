//! Unroute command: `route.unroute` (T3.014, REQ_RTE_090).

use crate::selection::SelectionHandle;
use crate::{CommandSpec, ParamSpec, ParamType, Registry};
use ticad_core::Op;
use ticad_engine::command::Value;
use ticad_engine::{Engine, Reply};
use ticad_route::edit::unroute::{unroute, UnrouteScope};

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

fn find_room_uuid(b: &ticad_model::Board, key: &str) -> Result<String, String> {
    let key = key.trim();
    if key.is_empty() {
        return Err("route.unroute: room name or UUID is required".into());
    }
    let areas = b.areas();
    if let Some(a) = areas.iter().find(|a| a.uuid == key) {
        if a.room.is_some() {
            return Ok(a.uuid.clone());
        }
        return Err(format!("route.unroute: '{key}' is not a room"));
    }
    let named: Vec<_> = areas
        .into_iter()
        .filter(|a| a.room.is_some() && a.name == key)
        .collect();
    match named.len() {
        0 => Err(format!("route.unroute: no room '{key}'")),
        1 => Ok(named[0].uuid.clone()),
        _ => Err(format!(
            "route.unroute: multiple rooms named '{key}'; pass a room UUID"
        )),
    }
}

fn run_unroute(e: &mut Engine, sel: &SelectionHandle, scope_raw: &str, target_raw: &str) -> Reply {
    let snap = match e.snapshot() {
        Ok(s) => s,
        Err(err) => return Reply::error(err.0),
    };
    let scope_lc = scope_raw.trim().to_ascii_lowercase();
    let target = target_raw.trim();

    let scope = match scope_lc.as_str() {
        "segment" => {
            let uuids = resolve_uuids(sel, target);
            if uuids.is_empty() {
                return Reply::error("route.unroute: no segment selected or given");
            }
            UnrouteScope::Segments(uuids)
        }
        "connection" => {
            let uuids = resolve_uuids(sel, target);
            if uuids.is_empty() {
                return Reply::error("route.unroute: no track or via selected or given");
            }
            UnrouteScope::Connection(uuids)
        }
        "net" => {
            if target.is_empty() {
                return Reply::error("route.unroute: net name is required");
            }
            let Some(net_id) = snap.board.net(target) else {
                return Reply::error(format!("route.unroute: no net '{target}'"));
            };
            UnrouteScope::Net(net_id)
        }
        "component" => {
            if target.is_empty() {
                return Reply::error("route.unroute: component refdes is required");
            }
            if !snap.board.footprints.iter().any(|f| f.reference == target) {
                return Reply::error(format!("route.unroute: no component '{target}'"));
            }
            UnrouteScope::Component(target.to_owned())
        }
        "room" => match find_room_uuid(&snap.board, target) {
            Ok(uuid) => UnrouteScope::Room(uuid),
            Err(msg) => return Reply::error(msg),
        },
        "board" => UnrouteScope::Board,
        other => {
            return Reply::error(format!(
                "route.unroute: unknown scope '{other}' (expected segment, connection, net, component, room, or board)"
            ));
        }
    };

    let ops = unroute(&snap, &scope);
    let n_tracks = ops
        .iter()
        .filter(|op| matches!(op, Op::RemoveTrack { .. }))
        .count();
    let n_vias = ops
        .iter()
        .filter(|op| matches!(op, Op::RemoveVia { .. }))
        .count();
    if !ops.is_empty()
        && let Err(err) = e.apply(ops)
    {
        return Reply::error(err.0);
    }
    Reply::text(format!("unrouted {n_tracks} track(s) and {n_vias} via(s)"))
}

pub fn register(r: &mut Registry) -> Result<(), String> {
    let sel = r.selection();
    let mut s = CommandSpec::new("route.unroute", "Unroute");
    s.description =
        "Remove routing of a segment, connection, net, component, room, or the whole board."
            .into();
    s.keywords = vec![
        "route".into(),
        "unroute".into(),
        "rip".into(),
        "delete".into(),
        "clear".into(),
    ];
    s.menu = Some("Route/Unroute".into());
    s.mcp_name = Some("route_unroute".into());
    s.example = Some("route.unroute board".into());
    s.params = vec![
        ParamSpec::required("scope", ParamType::Text)
            .doc("Unroute scope: \"segment\", \"connection\", \"net\", \"component\", \"room\", or \"board\"."),
        ParamSpec::optional("target", ParamType::Text, Value::Text(String::new()))
            .rest()
            .doc("Target for the scope: net name, component refdes, room name/UUID, or item UUIDs (defaults to selection for segment/connection)."),
    ];
    r.register(
        s,
        Box::new(move |e, p| {
            let scope = p.str("scope").unwrap_or("");
            let target = p.str("target").unwrap_or("");
            run_unroute(e, &sel, scope, target)
        }),
    )
}
