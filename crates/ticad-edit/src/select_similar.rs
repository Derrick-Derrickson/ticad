//! Find Similar Objects (`select.similar`, T2.107, REQ_UI_150, ARCH_QUERY_001).
//!
//! Builds a query expression from a reference object and per-attribute `same` / `different` /
//! `any` choices, then runs it through [`Query`] over the whole board or the current selection.

use crate::params::{ParamSpec, ParamType};
use crate::props;
use crate::query::Query;
use crate::registry::{CommandSpec, Registry};
use crate::selection::SelectionHandle;
use std::collections::HashSet;
use ticad_core::Snapshot;
use ticad_engine::command::Value as CmdValue;
use ticad_engine::{Engine, Reply};
use ticad_model::board::Board;
use ticad_model::item::{ItemId, ItemKind};
use ticad_model::reflect::Value;
use ticad_model::units::Nm;

/// Per-attribute comparison mode relative to the reference object.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MatchMode {
    Same,
    Different,
    Any,
}

impl MatchMode {
    /// Parse `"same"`, `"different"`, or `"any"` (case-insensitive).
    pub fn parse(s: &str) -> Result<Self, String> {
        match s.trim().to_ascii_lowercase().as_str() {
            "same" => Ok(Self::Same),
            "different" => Ok(Self::Different),
            "any" => Ok(Self::Any),
            other => Err(format!(
                "invalid match mode '{other}' (expected same, different, or any)"
            )),
        }
    }
}

/// Search scope for `select.similar`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum SimilarScope {
    #[default]
    Board,
    Selection,
}

impl SimilarScope {
    /// Parse `"board"` or `"selection"` (case-insensitive).
    pub fn parse(s: &str) -> Result<Self, String> {
        match s.trim().to_ascii_lowercase().as_str() {
            "" | "board" => Ok(Self::Board),
            "selection" => Ok(Self::Selection),
            other => Err(format!(
                "invalid scope '{other}' (expected board or selection)"
            )),
        }
    }
}

/// Outcome of running `select.similar`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SimilarResult {
    pub expr: String,
    pub items: Vec<ItemId>,
    pub uuids: Vec<String>,
}

const QUERY_PROPS: &[&str] = &[
    "Type",
    "NetName",
    "NetClass",
    "Component",
    "Footprint",
    "ComponentClass",
    "Via_Type",
    "DiffPair",
    "DiffPairClass",
    "NetGroup",
    "Length",
    "Area",
    "Resolved_Clearance",
];

fn item_type_name(kind: ItemKind) -> &'static str {
    match kind {
        ItemKind::Track => "Track",
        ItemKind::Via => "Via",
        ItemKind::Pad => "Pad",
        ItemKind::Footprint => "Footprint",
        ItemKind::Zone => "Zone",
        ItemKind::Graphic => "Graphic",
        ItemKind::Text => "Text",
        ItemKind::Barcode => "Barcode",
        ItemKind::Stackup => "Stackup",
        ItemKind::Padstack => "Padstack",
        ItemKind::PadShape => "PadShape",
        ItemKind::Area => "Area",
        ItemKind::Variant => "Variant",
        ItemKind::Group => "Group",
        ItemKind::Generated => "Generated",
        ItemKind::FabNote => "FabNote",
        ItemKind::Region => "Region",
        ItemKind::Dimension => "Dimension",
        ItemKind::Table => "Table",
        ItemKind::Leader => "Leader",
    }
}

fn kind_has_uuid(board: &Board, kind: ItemKind, uuid: &str) -> bool {
    match kind {
        ItemKind::Track => board.tracks.by_uuid(uuid).is_some(),
        ItemKind::Via => board.vias.by_uuid(uuid).is_some(),
        ItemKind::Footprint => board.footprints.by_uuid(uuid).is_some(),
        ItemKind::Zone => board.zones.by_uuid(uuid).is_some(),
        ItemKind::Graphic => board.graphics.by_uuid(uuid).is_some(),
        ItemKind::Stackup => board.stackups.by_uuid(uuid).is_some(),
        ItemKind::Padstack => board.padstacks.by_uuid(uuid).is_some(),
        ItemKind::PadShape => board.pad_shapes.by_uuid(uuid).is_some(),
        ItemKind::Area => board.areas.by_uuid(uuid).is_some(),
        ItemKind::Variant => board.variants.by_uuid(uuid).is_some(),
        ItemKind::Group => board.groups.by_uuid(uuid).is_some(),
        ItemKind::Generated => board.generated.by_uuid(uuid).is_some(),
        ItemKind::FabNote => board.fab_notes.by_uuid(uuid).is_some(),
        ItemKind::Region => board.regions.by_uuid(uuid).is_some(),
        ItemKind::Text => board.texts.by_uuid(uuid).is_some(),
        ItemKind::Dimension => board.dimensions.by_uuid(uuid).is_some(),
        ItemKind::Table => board.tables.by_uuid(uuid).is_some(),
        ItemKind::Barcode => board.barcodes.by_uuid(uuid).is_some(),
        ItemKind::Leader => board.leaders.by_uuid(uuid).is_some(),
        ItemKind::Pad => board
            .footprints
            .iter()
            .any(|fp| fp.pads.iter().any(|p| p.uuid == uuid)),
    }
}

/// Resolve a reference UUID or designator (`U1`, `U1.1`) to an [`ItemId`] on `board`.
pub fn resolve_reference(board: &Board, raw: &str) -> Result<ItemId, String> {
    let text = raw.trim();
    if text.is_empty() {
        return Err("reference object cannot be empty".into());
    }
    for kind in ItemKind::ALL {
        if kind_has_uuid(board, kind, text)
            && let Some(id) = board
                .item_ids(kind)
                .into_iter()
                .find(|&id| board.item(id).is_some_and(|it| it.uuid() == text))
        {
            return Ok(id);
        }
    }
    if let Some((fp_ref, pad_no)) = text.split_once('.')
        && let Some((fp_idx, fp)) = board
            .footprints
            .iter()
            .enumerate()
            .find(|(_, f)| f.reference == fp_ref)
    {
        return fp
            .pads
            .iter()
            .position(|p| p.number == pad_no)
            .map(|pad_idx| ItemId::pad(fp_idx as u32, pad_idx as u32))
            .ok_or_else(|| format!("no pad '{pad_no}' on '{fp_ref}'"));
    }
    if let Some((fp_idx, _)) = board
        .footprints
        .iter()
        .enumerate()
        .find(|(_, f)| f.reference == text)
    {
        return Ok(ItemId::new(ItemKind::Footprint, fp_idx as u32));
    }
    Err(format!(
        "unknown reference object '{text}' (give a UUID or designator such as U1 or U1.1)"
    ))
}

fn canonical_prop(kind: ItemKind, attr: &str) -> String {
    let trimmed = attr.trim();
    if let Some(desc) = props::descriptors(kind)
        .into_iter()
        .find(|d| d.name.eq_ignore_ascii_case(trimmed))
    {
        return desc.name.to_owned();
    }
    if let Some(&qname) = QUERY_PROPS
        .iter()
        .find(|&&q| q.eq_ignore_ascii_case(trimmed))
    {
        return qname.to_owned();
    }
    match (kind, trimmed.to_ascii_lowercase().as_str()) {
        (ItemKind::Via, "size") => "Diameter".to_owned(),
        (ItemKind::Track, "size") => "Width".to_owned(),
        (_, "net") => "Net".to_owned(),
        _ => trimmed.to_owned(),
    }
}

fn format_mm_literal(nm: Nm) -> String {
    let raw = format!("{:.6}", nm as f64 / 1_000_000.0);
    let trimmed = raw.trim_end_matches('0').trim_end_matches('.');
    let num = if trimmed == "-0" || trimmed.is_empty() {
        "0"
    } else {
        trimmed
    };
    format!("{num}mm")
}

fn quote_str(s: &str) -> String {
    let escaped = s.replace('\\', "\\\\").replace('\'', "\\'");
    format!("'{escaped}'")
}

fn value_literal(board: &Board, prop: &str, v: Value) -> Result<String, String> {
    match v {
        Value::Bool(b) => Ok(b.to_string()),
        Value::Int(n) => Ok(n.to_string()),
        Value::Float(f) | Value::Angle(f) => Ok(f.to_string()),
        Value::OptFloat(Some(f)) | Value::OptAngle(Some(f)) => Ok(f.to_string()),
        Value::Length(nm) | Value::OptLength(Some(nm)) => Ok(format_mm_literal(nm)),
        Value::Str(s) => Ok(quote_str(&s)),
        Value::Net(id) => Ok(quote_str(board.net_name(id))),
        Value::Layer(l) => Ok(quote_str(&l.name())),
        Value::Layers(set) => {
            let names: Vec<String> = set.iter().map(|l| l.name()).collect();
            Ok(quote_str(&names.join(",")))
        }
        Value::OptLength(None)
        | Value::OptAngle(None)
        | Value::OptFloat(None)
        | Value::Point(_)
        | Value::Size(..) => Err(format!(
            "attribute '{prop}' has no comparable scalar value on the reference object"
        )),
    }
}

fn reference_literal(snapshot: &Snapshot, id: ItemId, prop: &str) -> Result<String, String> {
    let board = &snapshot.board;
    if prop == "Type" {
        return Ok(quote_str(item_type_name(id.kind)));
    }
    if prop == "NetName" {
        let v = props::get(snapshot, id, "Net")
            .map_err(|e| format!("attribute '{prop}' is not available on reference object: {e}"))?;
        return value_literal(board, prop, v);
    }
    if prop == "Footprint" && id.kind == ItemKind::Footprint {
        let v = props::get(snapshot, id, "Library_Id")
            .map_err(|e| format!("attribute '{prop}' is not available on reference object: {e}"))?;
        return value_literal(board, prop, v);
    }
    if prop == "Component" && id.kind == ItemKind::Footprint {
        let v = props::get(snapshot, id, "Reference")
            .map_err(|e| format!("attribute '{prop}' is not available on reference object: {e}"))?;
        return value_literal(board, prop, v);
    }
    let v = props::get(snapshot, id, prop)
        .map_err(|e| format!("attribute '{prop}' is not available on reference object: {e}"))?;
    value_literal(board, prop, v)
}

/// Build a query expression for `reference` and per-attribute `rules`.
///
/// Unless `Type` is explicitly present in `rules`, `Type == '<kind>'` is included so only objects
/// of the same kind are matched.
pub fn build_similar_query(
    snapshot: &Snapshot,
    reference: ItemId,
    rules: &[(String, MatchMode)],
) -> Result<String, String> {
    let mut clauses = Vec::new();
    let has_explicit_type = rules
        .iter()
        .any(|(attr, _)| attr.trim().eq_ignore_ascii_case("Type"));

    if !has_explicit_type {
        clauses.push(format!(
            "Type == {}",
            quote_str(item_type_name(reference.kind))
        ));
    }

    for (attr, mode) in rules {
        if *mode == MatchMode::Any {
            continue;
        }
        let prop = canonical_prop(reference.kind, attr);
        let lit = reference_literal(snapshot, reference, &prop)?;
        let op = match mode {
            MatchMode::Same => "==",
            MatchMode::Different => "!=",
            MatchMode::Any => unreachable!(),
        };
        clauses.push(format!("{prop} {op} {lit}"));
    }

    if clauses.is_empty() {
        Ok("true".to_owned())
    } else {
        Ok(clauses.join(" && "))
    }
}

/// Build the query, parse and run it via [`Query`], and optionally restrict to `current_selection`.
pub fn run_similar(
    snapshot: &Snapshot,
    reference: ItemId,
    rules: &[(String, MatchMode)],
    scope: SimilarScope,
    current_selection: &[String],
) -> Result<SimilarResult, String> {
    let expr = build_similar_query(snapshot, reference, rules)?;
    let query = Query::parse(&expr).map_err(|e| format!("invalid generated query '{expr}': {e}"))?;
    let mut items = query.run(snapshot);

    if scope == SimilarScope::Selection {
        let allowed: HashSet<&str> = current_selection.iter().map(String::as_str).collect();
        items.retain(|&id| {
            snapshot
                .board
                .item(id)
                .is_some_and(|it| allowed.contains(it.uuid()))
        });
    }

    let uuids: Vec<String> = items
        .iter()
        .filter_map(|&id| snapshot.board.item(id))
        .map(|it| it.uuid().to_owned())
        .filter(|u| !u.is_empty())
        .collect();

    Ok(SimilarResult { expr, items, uuids })
}

/// Parse `attr=mode` pairs separated by whitespace or commas.
pub fn parse_attribute_rules(raw: &str) -> Result<Vec<(String, MatchMode)>, String> {
    let mut rules = Vec::new();
    for token in raw.split(|c: char| c.is_whitespace() || c == ',') {
        let tok = token.trim();
        if tok.is_empty() {
            continue;
        }
        let Some((attr, mode_str)) = tok.split_once('=') else {
            return Err(format!(
                "invalid attribute rule '{tok}' (expected attr=same|different|any)"
            ));
        };
        let attr = attr.trim();
        if attr.is_empty() {
            return Err(format!("empty attribute name in '{tok}'"));
        }
        let mode = MatchMode::parse(mode_str)?;
        rules.push((attr.to_owned(), mode));
    }
    Ok(rules)
}

fn run_select_similar(
    e: &mut Engine,
    p: &ticad_engine::command::Params,
    selection: &SelectionHandle,
) -> Reply {
    let snap = match e.snapshot() {
        Ok(s) => s,
        Err(err) => return Reply::error(format!("select.similar: {}", err.0)),
    };

    let current = selection.items();
    let ref_arg = p.str("reference").map(str::trim).filter(|s| !s.is_empty());
    let ref_text = match ref_arg {
        Some(r) => r.to_owned(),
        None => match current.first() {
            Some(first) => first.clone(),
            None => {
                return Reply::error(
                    "select.similar: no reference object (pass a reference or select an object)",
                )
            }
        },
    };

    let ref_id = match resolve_reference(&snap.board, &ref_text) {
        Ok(id) => id,
        Err(err) => return Reply::error(format!("select.similar: {err}")),
    };

    let scope = match SimilarScope::parse(p.str("scope").unwrap_or("board")) {
        Ok(s) => s,
        Err(err) => return Reply::error(format!("select.similar: {err}")),
    };

    let rules = match parse_attribute_rules(p.str("attributes").unwrap_or_default()) {
        Ok(r) => r,
        Err(err) => return Reply::error(format!("select.similar: {err}")),
    };

    let res = match run_similar(&snap, ref_id, &rules, scope, &current) {
        Ok(r) => r,
        Err(err) => return Reply::error(format!("select.similar: {err}")),
    };

    let count = res.uuids.len();
    selection.replace(res.uuids);
    Reply::text(format!("selected {count} object(s); expr: {}", res.expr))
}

/// Register `select.similar` in the command registry.
pub fn register(r: &mut Registry) -> Result<(), String> {
    let selection = r.selection();
    let mut spec = CommandSpec::new("select.similar", "Find similar objects");
    spec.description = "Select objects whose chosen attributes are the same as, different from, or any value relative to a reference object.".into();
    spec.keywords = vec![
        "select".into(),
        "similar".into(),
        "find".into(),
        "query".into(),
        "match".into(),
    ];
    spec.menu = Some("Edit/Select".into());
    spec.mcp_name = Some("select_similar".into());
    spec.example = Some("select.similar U1 attributes=\"Layer=same\"".into());
    spec.read_only = true;
    spec.params = vec![
        ParamSpec::optional_keep("reference", ParamType::Text)
            .doc("Reference object UUID or designator (e.g. U1, U1.1); defaults to the first currently selected object."),
        ParamSpec::optional("scope", ParamType::Text, CmdValue::Text("board".into()))
            .doc("Search scope: board (whole board, default) or selection (current selection)."),
        ParamSpec::optional("attributes", ParamType::Text, CmdValue::Text(String::new()))
            .rest()
            .doc("Attribute match choices as attr=same|different|any separated by spaces or commas (e.g. 'Net=same Size=different Layer=any')."),
    ];

    r.register(
        spec,
        Box::new(move |e: &mut Engine, p| run_select_similar(e, p, &selection)),
    )
}
