//! The selection requests of the JSON encoding (REQ_UI_228): see "Selection" in the crate
//! documentation.
//!
//! The selection is the one of the served board's command registry, which an editor attaches to,
//! and every change goes through the registry's `select.set`.

use crate::json::error;
use serde_json::{json, Map, Value as Json};
use std::collections::{HashMap, HashSet};
use std::sync::{Mutex, PoisonError};
use ticad_edit::overlays::markers::is_marker_selection_id;
use ticad_edit::Registry;
use ticad_engine::command::Params;
use ticad_engine::handle::EngineHandle;
use ticad_model::{Board, ItemKind, NetId};

/// Held over each change: `selection.add` and `selection.remove` read the selection before they
/// write it, so two clients must not do so at once.
static CHANGES: Mutex<()> = Mutex::new(());

/// Answer the request `selection.<verb>`.
pub(crate) fn answer(handle: &EngineHandle, id: &Json, command: &str, params: &Map<String, Json>) -> Json {
    let takes_items = match command {
        "selection.get" | "selection.clear" => false,
        "selection.set" | "selection.add" | "selection.remove" => true,
        _ => return error(id, format!("unknown command '{command}'")),
    };
    if let Some(name) = params.keys().find(|k| !(takes_items && *k == "items")) {
        return error(id, format!("{command}: unknown parameter '{name}'"));
    }
    let done = match command {
        "selection.get" => Ok(()),
        _ => change(handle, command, params.get("items")),
    };
    match done.and_then(|()| report(handle)) {
        Ok(selection) => json!({ "id": id, "ok": true, "selection": selection }),
        Err(m) => error(id, format!("{command}: {m}")),
    }
}

/// The selected UUIDs, read on the commit thread: after every command queued before this request.
fn selected(handle: &EngineHandle) -> Result<Vec<String>, String> {
    let dispatcher = handle.dispatcher();
    let registry = dispatcher.as_ref().and_then(|d| d.as_any().downcast_ref::<Registry>());
    let selection = registry.ok_or("there is no command registry")?.selection();
    handle.query(move |_| selection.items()).ok_or_else(|| "commit thread stopped".to_owned())
}

/// The `items` parameter: a list, or one string separated by spaces as in tl.
fn tokens(items: Option<&Json>) -> Result<Vec<&str>, String> {
    match items {
        Some(Json::String(s)) => Some(s.split_whitespace().collect()),
        Some(Json::Array(a)) => a.iter().map(Json::as_str).collect(),
        _ => None,
    }
    .ok_or_else(|| "items is a list of UUIDs or references".to_owned())
}

/// Carry out a change: work out the UUIDs to be selected and give them to `select.set`.
fn change(handle: &EngineHandle, command: &str, items: Option<&Json>) -> Result<(), String> {
    let given = if command == "selection.clear" { Vec::new() } else { tokens(items)? };
    let _one_at_a_time = CHANGES.lock().unwrap_or_else(PoisonError::into_inner);
    let current = selected(handle)?;
    let snapshot = handle.latest().ok_or("no board is open")?;
    let board = &snapshot.board;
    let objects = objects(board);

    let named = named(board, &objects, given)?;

    // `select.set` names board objects only: what has been deleted, and DRC markers, are left out.
    let kept = current.iter().map(String::as_str).filter(|u| objects.contains_key(u));
    let next: Vec<&str> = match command {
        "selection.add" => kept.chain(named).collect(),
        "selection.remove" => {
            let named: HashSet<&str> = named.into_iter().collect();
            kept.filter(|u| !named.contains(u)).collect()
        }
        _ => named,
    };
    let reply = handle.invoke_tl("select.set", Params::new().text("items", &next.join(" "))).recv();
    match reply {
        Ok(r) if r.is_error => Err(r.text),
        Ok(_) => Ok(()),
        Err(_) => Err("commit thread stopped".to_owned()),
    }
}

/// The UUIDs that the `given` UUIDs and footprint references stand for.
pub(crate) fn named<'a>(board: &'a Board, objects: &HashMap<&str, Object>, given: Vec<&'a str>) -> Result<Vec<&'a str>, String> {
    let mut named = Vec::with_capacity(given.len());
    let mut unknown = Vec::new();
    for token in given {
        if objects.contains_key(token) {
            named.push(token);
        } else if let Some(f) = board.footprints.iter().find(|f| f.reference == token) {
            named.push(f.uuid.as_str());
        } else {
            unknown.push(format!("'{token}'"));
        }
    }
    if !unknown.is_empty() {
        return Err(format!("unknown item(s) {}", unknown.join(", ")));
    }
    Ok(named)
}

/// The object `uuid` as replies give it, if it is on the board.
pub(crate) fn describe(board: &Board, objects: &HashMap<&str, Object>, uuid: &str) -> Option<Json> {
    let object = objects.get(uuid)?;
    let mut out = json!({ "uuid": uuid, "kind": object.kind.name() });
    if let Some(reference) = &object.reference {
        out["reference"] = json!(reference);
    }
    let net = board.net_name(object.net);
    if !net.is_empty() {
        out["net"] = json!(net);
    }
    Some(out)
}

/// The selection as replies give it, in selection order.
fn report(handle: &EngineHandle) -> Result<Vec<Json>, String> {
    let current = selected(handle)?;
    let snapshot = handle.latest().ok_or("no board is open")?;
    let board = &snapshot.board;
    let objects = objects(board);
    // A deleted object stays in the selection until an editor reconciles it.
    let marker = |uuid: &str| is_marker_selection_id(uuid).then(|| json!({ "uuid": uuid, "kind": "marker" }));
    Ok(current.iter().filter_map(|u| describe(board, &objects, u).or_else(|| marker(u))).collect())
}

pub(crate) struct Object {
    kind: ItemKind,
    /// The footprint's reference, for it and its parts; `R1.2` for a pad.
    reference: Option<String>,
    net: NetId,
}

/// Every object `select.set` can name, by UUID.
pub(crate) fn objects(b: &Board) -> HashMap<&str, Object> {
    let mut out = HashMap::new();
    let mut put = |uuid, kind, reference, net| {
        out.insert(uuid, Object { kind, reference, net });
    };
    let none = NetId::default();
    b.tracks.iter().for_each(|x| put(x.uuid.as_str(), ItemKind::Track, None, x.net));
    b.vias.iter().for_each(|x| put(&x.uuid, ItemKind::Via, None, x.net));
    b.zones.iter().for_each(|x| put(&x.uuid, ItemKind::Zone, None, x.net));
    b.graphics.iter().for_each(|x| put(&x.uuid, ItemKind::Graphic, None, x.net));
    b.texts.iter().for_each(|x| put(&x.uuid, ItemKind::Text, None, none));
    b.dimensions.iter().for_each(|x| put(&x.uuid, ItemKind::Dimension, None, none));
    b.tables.iter().for_each(|x| put(&x.uuid, ItemKind::Table, None, none));
    b.barcodes.iter().for_each(|x| put(&x.uuid, ItemKind::Barcode, None, none));
    b.leaders.iter().for_each(|x| put(&x.uuid, ItemKind::Leader, None, none));
    b.areas.iter().for_each(|x| put(&x.uuid, ItemKind::Area, None, none));
    b.regions.iter().for_each(|x| put(&x.uuid, ItemKind::Region, None, none));
    b.groups.iter().for_each(|x| put(&x.uuid, ItemKind::Group, None, none));
    b.fab_notes.iter().for_each(|x| put(&x.uuid, ItemKind::FabNote, None, none));
    b.variants.iter().for_each(|x| put(&x.uuid, ItemKind::Variant, None, none));
    b.stackups.iter().for_each(|x| put(&x.uuid, ItemKind::Stackup, None, none));
    b.padstacks.iter().for_each(|x| put(&x.uuid, ItemKind::Padstack, None, none));
    b.pad_shapes.iter().for_each(|x| put(&x.uuid, ItemKind::PadShape, None, none));
    for f in b.footprints.iter() {
        let of = || Some(f.reference.clone());
        put(&f.uuid, ItemKind::Footprint, of(), none);
        f.pads.iter().for_each(|x| put(&x.uuid, ItemKind::Pad, Some(format!("{}.{}", f.reference, x.number)), x.net));
        f.graphics.iter().for_each(|x| put(&x.uuid, ItemKind::Graphic, of(), x.net));
        f.barcodes.iter().for_each(|x| put(&x.uuid, ItemKind::Barcode, of(), none));
        f.zones.iter().for_each(|x| put(&x.uuid, ItemKind::Zone, of(), x.net));
    }
    out
}
