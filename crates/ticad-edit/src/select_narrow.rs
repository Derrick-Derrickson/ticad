//! Narrow and exclude the current selection (`select.narrow`, `select.exclude`, T2.106, REQ_UI_115).
//!
//! Keeps only currently selected objects that match (or, for `select.exclude`, do not match)
//! the given object types, layers, and/or query expression, updating the selection with a single
//! `SelectionChanged` event for the whole operation.

use crate::params::{ParamSpec, ParamType};
use crate::pick::Filter;
use crate::query::Query;
use crate::registry::{CommandSpec, Registry};
use crate::select_filter::{apply_types_spec, copper_stack, filter_allows_uuid};
use crate::selection::SelectionHandle;
use std::collections::HashSet;
use ticad_core::Snapshot;
use ticad_engine::command::{Params, Value};
use ticad_engine::{Engine, Reply};
use ticad_geom::index::via_layers;
use ticad_model::board::Board;
use ticad_model::layer::LayerId;

/// Parsed criteria for `select.narrow` and `select.exclude`.
#[derive(Clone, Debug)]
pub struct NarrowCriteria {
    type_filter: Option<Filter>,
    layers: Vec<LayerId>,
    query_uuids: Option<HashSet<String>>,
}

impl NarrowCriteria {
    /// Parse `types`, `layers`, and `query` parameters against `snapshot`.
    pub fn from_params(snapshot: &Snapshot, p: &Params) -> Result<Self, String> {
        let types_raw = p.str("types").unwrap_or_default().trim();
        let layers_raw = p.str("layers").unwrap_or_default().trim();
        let query_raw = p.str("query").unwrap_or_default().trim();

        if types_raw.is_empty() && layers_raw.is_empty() && query_raw.is_empty() {
            return Err("specify at least one of types, layers, or query".into());
        }

        let type_filter = if types_raw.is_empty() {
            None
        } else {
            let mut f = Filter::default();
            apply_types_spec(&mut f, types_raw)?;
            Some(f)
        };

        let layers = if layers_raw.is_empty() {
            Vec::new()
        } else {
            parse_layers_spec(layers_raw)?
        };

        let query_uuids = if query_raw.is_empty() {
            None
        } else {
            let query = Query::parse(query_raw).map_err(|e| e.to_string())?;
            let matched: HashSet<String> = query
                .run(snapshot)
                .into_iter()
                .filter_map(|id| snapshot.board.item(id))
                .map(|it| it.uuid().to_owned())
                .filter(|u| !u.is_empty())
                .collect();
            Some(matched)
        };

        Ok(Self {
            type_filter,
            layers,
            query_uuids,
        })
    }

    /// Return `true` if `uuid` on `board` satisfies all active criteria.
    pub fn matches(&self, board: &Board, uuid: &str) -> bool {
        if let Some(filter) = &self.type_filter
            && !filter_allows_uuid(board, filter, uuid)
        {
            return false;
        }
        if !self.layers.is_empty() && !uuid_matches_any_layer(board, uuid, &self.layers) {
            return false;
        }
        if let Some(uuids) = &self.query_uuids
            && !uuids.contains(uuid)
        {
            return false;
        }
        true
    }
}

fn parse_layers_spec(spec: &str) -> Result<Vec<LayerId>, String> {
    let mut layers = Vec::new();
    for tok in spec.split([',', ' ']).filter(|s| !s.is_empty()) {
        let id = LayerId::from_name(tok).ok_or_else(|| format!("unknown layer '{tok}'"))?;
        if !layers.contains(&id) {
            layers.push(id);
        }
    }
    Ok(layers)
}

fn uuid_matches_any_layer(board: &Board, uuid: &str, layers: &[LayerId]) -> bool {
    if let Some(i) = board.tracks.by_uuid(uuid)
        && let Some(t) = board.tracks.get(i)
    {
        return layers.contains(&t.layer);
    }
    if let Some(i) = board.vias.by_uuid(uuid)
        && let Some(v) = board.vias.get(i)
    {
        let stack = copper_stack(board);
        let span = via_layers(&stack, v);
        return layers.iter().any(|&l| span.contains(l));
    }
    if let Some(i) = board.footprints.by_uuid(uuid)
        && let Some(f) = board.footprints.get(i)
    {
        return layers.contains(&f.layer);
    }
    if let Some(i) = board.zones.by_uuid(uuid)
        && let Some(z) = board.zones.get(i)
    {
        return layers.iter().any(|&l| z.layers.contains(l));
    }
    if board.areas.by_uuid(uuid).is_some()
        && let Some(area) = board.areas().into_iter().find(|a| a.uuid == uuid)
    {
        return layers.iter().any(|&l| area.layers.contains(l));
    }
    if let Some(i) = board.texts.by_uuid(uuid)
        && let Some(t) = board.texts.get(i)
    {
        return layers.contains(&t.layer);
    }
    if let Some(i) = board.graphics.by_uuid(uuid)
        && let Some(g) = board.graphics.get(i)
    {
        return layers.contains(&g.layer);
    }
    if let Some(i) = board.dimensions.by_uuid(uuid)
        && let Some(d) = board.dimensions.get(i)
    {
        return layers.contains(&d.layer);
    }
    if let Some(i) = board.barcodes.by_uuid(uuid)
        && let Some(bc) = board.barcodes.get(i)
    {
        return layers.contains(&bc.layer);
    }
    if let Some(i) = board.leaders.by_uuid(uuid)
        && let Some(l) = board.leaders.get(i)
    {
        return layers.contains(&l.callout.layer);
    }
    if let Some(i) = board.tables.by_uuid(uuid)
        && let Some(t) = board.tables.get(i)
    {
        return layers.contains(&t.layer);
    }

    for fp in &board.footprints {
        if let Some(p) = fp.pads.iter().find(|p| p.uuid == uuid) {
            return layers.iter().any(|&l| p.layers.contains(l));
        }
        if let Some(g) = fp.graphics.iter().find(|g| g.uuid == uuid) {
            return layers.contains(&g.layer);
        }
        if let Some(bc) = fp.barcodes.iter().find(|bc| bc.uuid == uuid) {
            return layers.contains(&bc.layer);
        }
        if let Some(z) = fp.zones.iter().find(|z| z.uuid == uuid) {
            return layers.iter().any(|&l| z.layers.contains(l));
        }
    }

    false
}

/// Apply `criteria` to `selection` in a single `replace` (one change event).
/// Returns `(kept, removed)`.
pub fn apply_narrow(
    snapshot: &Snapshot,
    selection: &SelectionHandle,
    criteria: &NarrowCriteria,
    exclude: bool,
) -> (usize, usize) {
    let current = selection.items();
    let total = current.len();
    let kept: Vec<String> = current
        .into_iter()
        .filter(|uuid| {
            let matched = criteria.matches(&snapshot.board, uuid);
            if exclude { !matched } else { matched }
        })
        .collect();
    let kept_count = kept.len();
    selection.replace(kept);
    (kept_count, total - kept_count)
}

fn run_narrow_cmd(
    e: &mut Engine,
    p: &Params,
    selection: &SelectionHandle,
    exclude: bool,
) -> Reply {
    let cmd = if exclude {
        "select.exclude"
    } else {
        "select.narrow"
    };
    let snap = match e.snapshot() {
        Ok(s) => s,
        Err(err) => return Reply::error(format!("{cmd}: {}", err.0)),
    };
    let criteria = match NarrowCriteria::from_params(&snap, p) {
        Ok(c) => c,
        Err(err) => return Reply::error(format!("{cmd}: {err}")),
    };
    let (kept, removed) = apply_narrow(&snap, selection, &criteria, exclude);
    if exclude {
        Reply::text(format!(
            "excluded {removed} object(s); {kept} remaining in selection"
        ))
    } else {
        Reply::text(format!(
            "narrowed selection to {kept} object(s) (removed {removed})"
        ))
    }
}

fn narrow_params() -> Vec<ParamSpec> {
    vec![
        ParamSpec::optional("types", ParamType::Text, Value::Text(String::new()))
            .doc("Comma- or space-separated object types (e.g. tracks,vias,footprints)."),
        ParamSpec::optional("layers", ParamType::Text, Value::Text(String::new()))
            .doc("Comma- or space-separated layer names (e.g. F.Cu,B.Cu)."),
        ParamSpec::optional("query", ParamType::Text, Value::Text(String::new()))
            .rest()
            .doc("Query expression to match objects against (e.g. NetName == 'VCC')."),
    ]
}

/// Register `select.narrow` and `select.exclude` in the command registry.
pub fn register(r: &mut Registry) -> Result<(), String> {
    let sel_narrow = r.selection();
    let mut narrow_spec = CommandSpec::new("select.narrow", "Narrow selection");
    narrow_spec.description =
        "Keep only currently selected objects matching the given types, layers, or query."
            .into();
    narrow_spec.keywords = vec![
        "select".into(),
        "narrow".into(),
        "filter".into(),
        "keep".into(),
        "query".into(),
    ];
    narrow_spec.menu = Some("Edit/Select".into());
    narrow_spec.mcp_name = Some("select_narrow".into());
    narrow_spec.example = Some("select.narrow types=tracks layers=F.Cu".into());
    narrow_spec.read_only = true;
    narrow_spec.params = narrow_params();
    r.register(
        narrow_spec,
        Box::new(move |e: &mut Engine, p| run_narrow_cmd(e, p, &sel_narrow, false)),
    )?;

    let sel_exclude = r.selection();
    let mut exclude_spec = CommandSpec::new("select.exclude", "Exclude from selection");
    exclude_spec.description =
        "Remove currently selected objects matching the given types, layers, or query."
            .into();
    exclude_spec.keywords = vec![
        "select".into(),
        "exclude".into(),
        "remove".into(),
        "filter".into(),
        "query".into(),
    ];
    exclude_spec.menu = Some("Edit/Select".into());
    exclude_spec.mcp_name = Some("select_exclude".into());
    exclude_spec.example = Some("select.exclude types=vias".into());
    exclude_spec.read_only = true;
    exclude_spec.params = narrow_params();
    r.register(
        exclude_spec,
        Box::new(move |e: &mut Engine, p| run_narrow_cmd(e, p, &sel_exclude, true)),
    )?;

    Ok(())
}
