//! Query expression language and selection/filter commands (T2.068, REQ_UI_151, ARCH_QUERY_001).
//!
//! Uses the stage 1 rule scope expression language (`ticad_rules::scope`) directly for parsing
//! and `ItemRef`-backed evaluation, with local evaluation only for non-`ItemRef` items such as
//! footprints. Evaluation is chunked over the worker pool and deterministic in order.

use crate::appearance::AppearanceHandle;
use crate::params::{ParamSpec, ParamType};
use crate::props;
use crate::registry::{CommandSpec, Registry};
use rayon::prelude::*;
use std::collections::{BTreeSet, HashSet};
use std::sync::{Arc, Mutex};
use ticad_core::Snapshot;
use ticad_engine::{Engine, Reply};
use ticad_geom::index::{graphic_prims, pad_prims, track_prims};
use ticad_geom::{ItemRef, Prim};
use ticad_model::board::{glob_match, Board, Footprint, NetId};
use ticad_model::item::{ItemId, ItemKind};
use ticad_model::layer::LayerId;
use ticad_model::reflect::Value;
use ticad_rules::scope::{Ctx, Expr as RuleExpr, ScopeError, Subject};
use ticad_rules::Resolver;

const CHUNK_SIZE: usize = 512;

/// Parse error with what failed and where (character position) in the query string (UIG-114).
pub type QueryError = ScopeError;

/// Active query filter state produced by `filter.query`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QueryFilter {
    pub expr: String,
    pub items: Vec<ItemId>,
    pub uuids: HashSet<String>,
}

impl QueryFilter {
    pub fn matches_uuid(&self, uuid: &str) -> bool {
        self.uuids.contains(uuid)
    }

    pub fn matches_item(&self, id: ItemId) -> bool {
        self.items.contains(&id)
    }
}

/// Shared, switchable handle to the active query filter updated by `filter.query`.
#[derive(Clone, Debug, Default)]
pub struct QueryFilterHandle {
    inner: Arc<Mutex<Option<QueryFilter>>>,
    appearance: Option<AppearanceHandle>,
}

impl QueryFilterHandle {
    /// Create a handle that synchronises active filter UUIDs with `appearance`.
    pub fn with_appearance(appearance: AppearanceHandle) -> Self {
        Self {
            inner: Arc::new(Mutex::new(None)),
            appearance: Some(appearance),
        }
    }

    pub fn get(&self) -> Option<QueryFilter> {
        self.inner.lock().unwrap().clone()
    }

    pub fn set(&self, filter: Option<QueryFilter>) {
        let uuids = filter
            .as_ref()
            .map(|f| f.uuids.iter().cloned().collect::<BTreeSet<String>>());
        *self.inner.lock().unwrap() = filter;
        if let Some(app) = &self.appearance {
            app.set_filter_matched_uuids(uuids);
        }
    }

    pub fn clear(&self) {
        self.set(None);
    }
}

/// Parsed object query expression (`ARCH_QUERY_001`).
#[derive(Clone, Debug, PartialEq)]
pub struct Query {
    source: String,
    expr: RuleExpr,
    needs_prims: bool,
    needs_resolver: bool,
}

fn has_area_call(e: &RuleExpr) -> bool {
    match e {
        RuleExpr::Call(_, name, args) => {
            matches!(name.as_str(), "intersectsArea" | "enclosedByArea" | "insideArea")
                || args.iter().any(has_area_call)
        }
        RuleExpr::Not(x) => has_area_call(x),
        RuleExpr::Bin(l, _, r) => has_area_call(l) || has_area_call(r),
        RuleExpr::Str(_) | RuleExpr::Num(_) | RuleExpr::Bool(_) | RuleExpr::Prop(..) => false,
    }
}

fn has_resolved_clearance(e: &RuleExpr) -> bool {
    match e {
        RuleExpr::Prop(_, name) => name == "Resolved_Clearance",
        RuleExpr::Call(_, _, args) => args.iter().any(has_resolved_clearance),
        RuleExpr::Not(x) => has_resolved_clearance(x),
        RuleExpr::Bin(l, _, r) => has_resolved_clearance(l) || has_resolved_clearance(r),
        RuleExpr::Str(_) | RuleExpr::Num(_) | RuleExpr::Bool(_) => false,
    }
}

impl Query {
    /// Parse a query expression using the rule scope parser, returning a positioned error when
    /// invalid (UIG-114).
    pub fn parse(text: &str) -> Result<Query, QueryError> {
        let expr = RuleExpr::parse_query_located(text)?;
        let needs_resolver = has_resolved_clearance(&expr);
        let needs_prims = has_area_call(&expr) || needs_resolver;
        Ok(Query {
            source: text.to_owned(),
            expr,
            needs_prims,
            needs_resolver,
        })
    }

    /// Original query text.
    pub fn source(&self) -> &str {
        &self.source
    }

    /// Evaluate the query over all board items in `snapshot` using chunked worker-pool execution,
    /// returning matching `ItemId`s in deterministic order.
    pub fn run(&self, snapshot: &Snapshot) -> Vec<ItemId> {
        let ids: Vec<ItemId> = ItemKind::ALL
            .iter()
            .flat_map(|&k| snapshot.board.item_ids(k))
            .collect();
        if ids.is_empty() {
            return Vec::new();
        }
        let expr = &self.expr;
        let needs_prims = self.needs_prims;
        let resolver = self.needs_resolver.then(|| Resolver::new(&snapshot.board));
        ticad_engine::run_in_pool(|| {
            ids.par_chunks(CHUNK_SIZE)
                .map(|chunk| {
                    chunk
                        .iter()
                        .copied()
                        .filter(|&id| eval_item(snapshot, id, expr, needs_prims, resolver.as_ref()))
                        .collect::<Vec<_>>()
                })
                .collect::<Vec<_>>()
                .into_iter()
                .flatten()
                .collect()
        })
    }
}

#[derive(Clone, Debug, PartialEq)]
enum Val {
    S(String),
    N(f64),
    B(bool),
    Null,
}

impl Val {
    fn truthy(&self) -> bool {
        match self {
            Val::B(b) => *b,
            Val::N(n) => *n != 0.0,
            Val::S(s) => !s.is_empty(),
            Val::Null => false,
        }
    }
}

fn wild_eq(pat: &str, s: &str) -> bool {
    glob_match(&pat.to_lowercase(), &s.to_lowercase())
}

pub(crate) fn kind_type_name(kind: ItemKind) -> &'static str {
    match kind {
        ItemKind::Track => "Track",
        ItemKind::Via => "Via",
        ItemKind::Pad => "Pad",
        ItemKind::Footprint => "Footprint",
        ItemKind::Zone => "Zone",
        ItemKind::Graphic | ItemKind::Text | ItemKind::Barcode => "Graphic",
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
        ItemKind::WireBond => "WireBond",
    }
}

fn value_to_val(b: &Board, v: Value) -> Val {
    match v {
        Value::Bool(x) => Val::B(x),
        Value::Int(n) => Val::N(n as f64),
        Value::Float(x) | Value::Angle(x) => Val::N(x),
        Value::Str(s) => Val::S(s),
        Value::Length(n) => Val::N(n as f64),
        Value::OptLength(n) => n.map_or(Val::Null, |n| Val::N(n as f64)),
        Value::OptAngle(a) => a.map_or(Val::Null, Val::N),
        Value::OptFloat(f) => f.map_or(Val::Null, Val::N),
        Value::Net(n) => Val::S(b.net_name(n).to_owned()),
        Value::Layer(l) => Val::S(l.name()),
        Value::Layers(set) => Val::S(set.iter().map(|l| l.name()).collect::<Vec<_>>().join(",")),
        Value::Point(_) | Value::Size(..) => Val::Null,
    }
}

fn eval_non_ref_prop(snap: &Snapshot, id: ItemId, name: &str) -> Val {
    let b = &snap.board;
    let i = id.index as usize;
    match name {
        "Type" => Val::S(kind_type_name(id.kind).into()),
        "Reference" | "Component" if id.kind == ItemKind::Footprint => b
            .footprints
            .nth(i)
            .map_or(Val::Null, |fp| Val::S(fp.reference.clone())),
        "Footprint" if id.kind == ItemKind::Footprint => b
            .footprints
            .nth(i)
            .map_or(Val::Null, |fp| Val::S(fp.lib_id.clone())),
        "ComponentClass" if id.kind == ItemKind::Footprint => match b.footprints.nth(i) {
            Some(fp) if !fp.component_class.is_empty() => Val::S(fp.component_class.join(",")),
            _ => Val::Null,
        },
        _ => props::get(snap, id, name).map_or(Val::Null, |v| value_to_val(b, v)),
    }
}

fn rule_subject(b: &Board, id: ItemId, needs_prims: bool) -> Option<(ItemRef, NetId, Option<LayerId>, Vec<Prim>)> {
    let i = id.index as usize;
    match id.kind {
        ItemKind::Track => {
            let t = b.tracks.nth(i)?;
            let prims = if needs_prims { track_prims(t) } else { Vec::new() };
            Some((ItemRef::Track(id.index), t.net, Some(t.layer), prims))
        }
        ItemKind::Via => {
            let v = b.vias.nth(i)?;
            let prims = if needs_prims {
                vec![Prim::cap(v.pos, v.pos, v.size / 2)]
            } else {
                Vec::new()
            };
            Some((ItemRef::Via(id.index), v.net, None, prims))
        }
        ItemKind::Pad => {
            let fp = b.footprints.nth(i)?;
            let p = fp.pads.get(id.sub as usize)?;
            let prims = if needs_prims { pad_prims(p) } else { Vec::new() };
            Some((ItemRef::Pad { fp: id.index, pad: id.sub }, p.net, Some(fp.layer), prims))
        }
        ItemKind::Zone => {
            let z = b.zones.nth(i)?;
            let prims = if needs_prims {
                z.outline
                    .first()
                    .map(|pts| vec![Prim::Poly { pts: pts.iter().map(|p| (*p).into()).collect() }])
                    .unwrap_or_default()
            } else {
                Vec::new()
            };
            Some((
                ItemRef::ZoneFill { zone: id.index, fill: 0 },
                z.net,
                z.layers.iter().next(),
                prims,
            ))
        }
        ItemKind::Graphic => {
            let g = b.graphics.nth(i)?;
            let prims = if needs_prims { graphic_prims(g) } else { Vec::new() };
            Some((ItemRef::Graphic(id.index), g.net, Some(g.layer), prims))
        }
        ItemKind::Text => {
            let t = b.texts.nth(i)?;
            Some((ItemRef::Text(id.index), NetId::NONE, Some(t.layer), Vec::new()))
        }
        ItemKind::Barcode => {
            let bc = b.barcodes.nth(i)?;
            Some((ItemRef::Barcode(id.index), NetId::NONE, Some(bc.layer), Vec::new()))
        }
        _ => None,
    }
}

fn eval_footprint_call(fp: &Footprint, name: &str, args: &[Val]) -> Val {
    let arg = |i: usize| match args.get(i) {
        Some(Val::S(s)) => s.as_str(),
        _ => "",
    };
    match name {
        "hasComponentClass" => {
            let pat = arg(0);
            Val::B(fp.component_class.iter().any(|c| wild_eq(pat, c)))
        }
        "memberOf" | "memberOfGroup" | "memberOfFootprint" => Val::B(wild_eq(arg(0), &fp.reference)),
        "getField" => {
            let key = arg(0);
            match key.to_lowercase().as_str() {
                "reference" => Val::S(fp.reference.clone()),
                "value" => Val::S(fp.value.clone()),
                _ => fp
                    .fields
                    .iter()
                    .find(|x| wild_eq(key, &x.name))
                    .map_or(Val::Null, |x| Val::S(x.text.clone())),
            }
        }
        "existsOnLayer" => Val::B(wild_eq(arg(0), &fp.layer.name())),
        _ => Val::B(false),
    }
}

fn eval_non_ref(snap: &Snapshot, id: ItemId, e: &RuleExpr) -> Val {
    match e {
        RuleExpr::Str(s) => Val::S(s.clone()),
        RuleExpr::Num(n) => Val::N(*n),
        RuleExpr::Bool(b) => Val::B(*b),
        RuleExpr::Prop(t, name) => {
            if *t == 'B' {
                Val::Null
            } else {
                eval_non_ref_prop(snap, id, name)
            }
        }
        RuleExpr::Call(_, name, args) => {
            let evaluated: Vec<Val> = args.iter().map(|a| eval_non_ref(snap, id, a)).collect();
            if id.kind == ItemKind::Footprint
                && let Some(fp) = snap.board.footprints.nth(id.index as usize)
            {
                return eval_footprint_call(fp, name, &evaluated);
            }
            Val::B(false)
        }
        RuleExpr::Not(x) => Val::B(!eval_non_ref(snap, id, x).truthy()),
        RuleExpr::Bin(l, op, r) => {
            if op == "&&" {
                return Val::B(eval_non_ref(snap, id, l).truthy() && eval_non_ref(snap, id, r).truthy());
            }
            if op == "||" {
                return Val::B(eval_non_ref(snap, id, l).truthy() || eval_non_ref(snap, id, r).truthy());
            }
            if (op == "==" || op == "!=")
                && matches!(&**l, RuleExpr::Prop(_, n) if n == "ComponentClass")
            {
                return match (eval_non_ref(snap, id, l), eval_non_ref(snap, id, r)) {
                    (Val::S(list), Val::S(pat)) => {
                        let hit = list.split(',').any(|c| wild_eq(&pat, c));
                        Val::B(if op == "==" { hit } else { !hit })
                    }
                    _ => Val::B(false),
                };
            }
            let a = eval_non_ref(snap, id, l);
            let c = eval_non_ref(snap, id, r);
            let eq = match (&a, &c) {
                (Val::S(x), Val::S(y)) => wild_eq(y, x) || wild_eq(x, y),
                (Val::N(x), Val::N(y)) => (x - y).abs() < 1e-9,
                (Val::B(x), Val::B(y)) => x == y,
                _ => false,
            };
            match op.as_str() {
                "==" => Val::B(eq),
                "!=" => Val::B(!eq && a != Val::Null),
                _ => {
                    let (Val::N(x), Val::N(y)) = (a, c) else {
                        return Val::B(false);
                    };
                    Val::B(match op.as_str() {
                        "<" => x < y,
                        ">" => x > y,
                        "<=" => x <= y,
                        _ => x >= y,
                    })
                }
            }
        }
    }
}

fn eval_item(snap: &Snapshot, id: ItemId, expr: &RuleExpr, needs_prims: bool, resolver: Option<&Resolver>) -> bool {
    if let Some((item, net, layer, prims)) = rule_subject(&snap.board, id, needs_prims) {
        let ctx = Ctx {
            b: &snap.board,
            a: Subject { item, net, prims: &prims },
            bb: None,
            layer,
            maybe: None,
            cache: None,
        };
        return ctx.matches_query(expr, resolver);
    }
    eval_non_ref(snap, id, expr).truthy()
}

pub(crate) fn item_uuids(board: &Board, ids: &[ItemId]) -> Vec<String> {
    let mut out = Vec::with_capacity(ids.len());
    for &id in ids {
        if let Some(item) = board.item(id) {
            let u = item.uuid();
            if !u.is_empty() {
                out.push(u.to_owned());
            }
        }
    }
    out
}

/// Register `select.query` and `filter.query` in the command registry.
pub fn register(r: &mut Registry) -> Result<(), String> {
    let sel_handle = r.selection();
    let store_select = r.query_store();
    let mut select_spec = CommandSpec::new("select.query", "Select by Query");
    select_spec.description = "Select all board objects matching a query expression.".into();
    select_spec.keywords = vec![
        "select".into(),
        "query".into(),
        "find".into(),
        "expression".into(),
    ];
    select_spec.menu = Some("Edit/Select".into());
    select_spec.mcp_name = Some("select_query".into());
    select_spec.example = Some("select.query Type == 'Track'".into());
    select_spec.read_only = true;
    select_spec.params = vec![
        ParamSpec::required("expr", ParamType::Text)
            .rest()
            .doc("Query expression combining type, layer, net, class and property comparisons."),
    ];

    r.register(
        select_spec,
        Box::new(move |e: &mut Engine, p| {
            let raw = p.str("expr").unwrap_or_default();
            let q = match Query::parse(raw) {
                Ok(q) => q,
                Err(err) => return Reply::error(format!("select.query: {err}")),
            };
            let snap = match e.snapshot() {
                Ok(s) => s,
                Err(err) => return Reply::error(err.0),
            };
            let ids = q.run(&snap);
            store_select.record_history(q.source());
            let uuids = item_uuids(&snap.board, &ids);
            let count = uuids.len();
            sel_handle.replace(uuids);
            Reply::text(format!("selected {count} object(s)"))
        }),
    )?;

    let filter_handle = r.query_filter();
    let store_filter = r.query_store();
    let mut filter_spec = CommandSpec::new("filter.query", "Filter by Query");
    filter_spec.description = "Filter board objects using a query expression.".into();
    filter_spec.keywords = vec![
        "filter".into(),
        "query".into(),
        "isolate".into(),
        "expression".into(),
    ];
    filter_spec.menu = Some("View/Filter".into());
    filter_spec.mcp_name = Some("filter_query".into());
    filter_spec.example = Some("filter.query Type == 'Via'".into());
    filter_spec.read_only = true;
    filter_spec.params = vec![
        ParamSpec::required("expr", ParamType::Text)
            .rest()
            .doc("Query expression combining type, layer, net, class and property comparisons."),
    ];

    r.register(
        filter_spec,
        Box::new(move |e: &mut Engine, p| {
            let raw = p.str("expr").unwrap_or_default();
            let q = match Query::parse(raw) {
                Ok(q) => q,
                Err(err) => return Reply::error(format!("filter.query: {err}")),
            };
            let snap = match e.snapshot() {
                Ok(s) => s,
                Err(err) => return Reply::error(err.0),
            };
            let items = q.run(&snap);
            store_filter.record_history(q.source());
            let uuids: HashSet<String> = item_uuids(&snap.board, &items).into_iter().collect();
            let count = items.len();
            filter_handle.set(Some(QueryFilter {
                expr: q.source().to_owned(),
                items,
                uuids,
            }));
            Reply::text(format!("filtered {count} object(s)"))
        }),
    )?;

    Ok(())
}
