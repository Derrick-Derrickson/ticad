//! Query expression language and selection/filter commands (T2.068, REQ_UI_151, ARCH_QUERY_001).
//!
//! Built on top of the stage 1 rule scope expression language (`ticad_rules::scope`) with all
//! property names from the property table (`crate::props`). Evaluation is chunked over the
//! worker pool and deterministic in order.

use crate::params::{ParamSpec, ParamType};
use crate::props;
use crate::registry::{CommandSpec, Registry};
use crate::selection::Selection;
use rayon::prelude::*;
use std::collections::HashSet;
use std::fmt;
use std::sync::{Arc, Mutex, OnceLock};
use ticad_core::Snapshot;
use ticad_engine::{Engine, Reply};
use ticad_geom::index::{graphic_prims, pad_prims, track_prims};
use ticad_geom::{ItemRef, Prim};
use ticad_model::board::{glob_match, Board, Footprint, NetId};
use ticad_model::item::{ItemId, ItemKind};
use ticad_model::layer::LayerId;
use ticad_model::numeric::{parse_length, LengthUnit};
use ticad_model::reflect::Value;
use ticad_rules::scope::{is_property as is_rule_property, Ctx, Expr as RuleExpr, Subject};

const CHUNK_SIZE: usize = 512;

/// Parse error with what failed and where (character position) in the query string (UIG-114).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QueryError {
    pub message: String,
    pub position: usize,
}

impl fmt::Display for QueryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} at position {}", self.message, self.position)
    }
}

impl std::error::Error for QueryError {}

/// Shared, switchable handle to the editor selection updated by `select.query`.
#[derive(Clone, Debug, Default)]
pub struct SelectionHandle(Arc<Mutex<Selection>>);

impl SelectionHandle {
    pub fn get(&self) -> Selection {
        self.0.lock().unwrap().clone()
    }

    pub fn replace(&self, uuids: Vec<String>) -> bool {
        self.0.lock().unwrap().replace(uuids)
    }

    pub fn with<R>(&self, f: impl FnOnce(&mut Selection) -> R) -> R {
        f(&mut self.0.lock().unwrap())
    }
}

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
pub struct QueryFilterHandle(Arc<Mutex<Option<QueryFilter>>>);

impl QueryFilterHandle {
    pub fn get(&self) -> Option<QueryFilter> {
        self.0.lock().unwrap().clone()
    }

    pub fn set(&self, filter: Option<QueryFilter>) {
        *self.0.lock().unwrap() = filter;
    }

    pub fn clear(&self) {
        self.set(None);
    }
}

#[derive(Clone, Debug, PartialEq)]
enum QExpr {
    Str(String),
    Num(f64),
    Bool(bool),
    Prop(char, String),
    Call(char, String, Vec<QExpr>),
    Not(Box<QExpr>),
    Bin(Box<QExpr>, String, Box<QExpr>),
}

#[derive(Clone, Debug, PartialEq)]
enum Tok {
    Str(String),
    Num(f64),
    Bool(bool),
    Ident(String),
    Op(String),
    LParen,
    RParen,
    Comma,
}

fn table_properties() -> &'static HashSet<&'static str> {
    static SET: OnceLock<HashSet<&'static str>> = OnceLock::new();
    SET.get_or_init(|| {
        let mut s = HashSet::new();
        for &kind in &ItemKind::ALL {
            for desc in props::descriptors(kind) {
                s.insert(desc.name);
            }
        }
        s
    })
}

fn is_query_property(name: &str) -> bool {
    is_rule_property(name) || table_properties().contains(name)
}

fn lex(s: &str) -> Result<(Vec<Tok>, Vec<usize>), QueryError> {
    let c: Vec<char> = s.chars().collect();
    let mut i = 0;
    let mut out = Vec::new();
    let mut pos = Vec::new();
    while i < c.len() {
        let start = i;
        let ch = c[i];
        if ch.is_whitespace() {
            i += 1;
            continue;
        } else if ch == '\'' || ch == '"' {
            let q = ch;
            let mut j = i + 1;
            while j < c.len() && c[j] != q {
                j += 1;
            }
            if j >= c.len() {
                return Err(QueryError {
                    message: "unterminated string literal".into(),
                    position: start,
                });
            }
            out.push(Tok::Str(c[i + 1..j].iter().collect()));
            i = j + 1;
        } else if ch == '(' {
            out.push(Tok::LParen);
            i += 1;
        } else if ch == ')' {
            out.push(Tok::RParen);
            i += 1;
        } else if ch == ',' {
            out.push(Tok::Comma);
            i += 1;
        } else if ch.is_ascii_digit()
            || (ch == '.' && c.get(i + 1).is_some_and(|d| d.is_ascii_digit()))
        {
            let mut j = i;
            while j < c.len() && (c[j].is_ascii_alphanumeric() || c[j] == '.') {
                j += 1;
            }
            let t: String = c[i..j].iter().collect();
            let v = if t.ends_with("mm")
                || t.ends_with("mil")
                || t.ends_with("in")
                || t.ends_with("um")
            {
                parse_length(&t, LengthUnit::Mm).map(|n| n as f64).ok()
            } else {
                t.parse::<f64>().ok()
            }
            .ok_or_else(|| QueryError {
                message: format!("bad number '{t}'"),
                position: start,
            })?;
            out.push(Tok::Num(v));
            i = j;
        } else if ch.is_alphabetic() || ch == '_' {
            let mut j = i;
            while j < c.len() && (c[j].is_alphanumeric() || c[j] == '_' || c[j] == '.') {
                j += 1;
            }
            let ident: String = c[i..j].iter().collect();
            match ident.to_ascii_lowercase().as_str() {
                "and" => out.push(Tok::Op("&&".into())),
                "or" => out.push(Tok::Op("||".into())),
                "not" => out.push(Tok::Op("!".into())),
                "true" => out.push(Tok::Bool(true)),
                "false" => out.push(Tok::Bool(false)),
                _ => out.push(Tok::Ident(ident)),
            }
            i = j;
        } else {
            let two: String = c[i..(i + 2).min(c.len())].iter().collect();
            if ["==", "!=", "&&", "||", "<=", ">="].contains(&two.as_str()) {
                out.push(Tok::Op(two));
                i += 2;
            } else if "<>!".contains(ch) {
                out.push(Tok::Op(ch.to_string()));
                i += 1;
            } else {
                return Err(QueryError {
                    message: format!("unexpected '{ch}'"),
                    position: start,
                });
            }
        }
        pos.resize(out.len(), start);
    }
    Ok((out, pos))
}

struct Parser {
    t: Vec<Tok>,
    pos: Vec<usize>,
    i: usize,
    end: usize,
}

impl Parser {
    fn here(&self) -> usize {
        self.pos.get(self.i).copied().unwrap_or(self.end)
    }

    fn peek(&self) -> Option<&Tok> {
        self.t.get(self.i)
    }

    fn next(&mut self) -> Option<Tok> {
        let tok = self.t.get(self.i).cloned();
        self.i += 1;
        tok
    }

    fn err(&self, message: impl Into<String>) -> QueryError {
        QueryError {
            message: message.into(),
            position: self.here(),
        }
    }

    fn or(&mut self) -> Result<QExpr, QueryError> {
        let mut l = self.and()?;
        while self.peek() == Some(&Tok::Op("||".into())) {
            self.i += 1;
            l = QExpr::Bin(Box::new(l), "||".into(), Box::new(self.and()?));
        }
        Ok(l)
    }

    fn and(&mut self) -> Result<QExpr, QueryError> {
        let mut l = self.cmp()?;
        while self.peek() == Some(&Tok::Op("&&".into())) {
            self.i += 1;
            l = QExpr::Bin(Box::new(l), "&&".into(), Box::new(self.cmp()?));
        }
        Ok(l)
    }

    fn cmp(&mut self) -> Result<QExpr, QueryError> {
        let l = self.unary()?;
        if let Some(Tok::Op(op)) = self.peek().cloned()
            && ["==", "!=", "<", ">", "<=", ">="].contains(&op.as_str())
        {
            self.i += 1;
            return Ok(QExpr::Bin(Box::new(l), op, Box::new(self.unary()?)));
        }
        Ok(l)
    }

    fn unary(&mut self) -> Result<QExpr, QueryError> {
        let at = self.here();
        match self.next() {
            Some(Tok::Op(o)) if o == "!" => Ok(QExpr::Not(Box::new(self.unary()?))),
            Some(Tok::LParen) => {
                let e = self.or()?;
                if self.next() != Some(Tok::RParen) {
                    return Err(QueryError {
                        message: "expected ')'".into(),
                        position: self.pos.get(self.i.saturating_sub(1)).copied().unwrap_or(self.end),
                    });
                }
                Ok(e)
            }
            Some(Tok::Str(s)) => Ok(QExpr::Str(s)),
            Some(Tok::Num(n)) => Ok(QExpr::Num(n)),
            Some(Tok::Bool(b)) => Ok(QExpr::Bool(b)),
            Some(Tok::Ident(id)) => {
                let (target, name) = match id.split_once('.') {
                    Some(("A", n)) => ('A', n.to_owned()),
                    Some(("B", n)) => ('B', n.to_owned()),
                    Some(("AB", n)) => ('X', n.to_owned()),
                    _ => ('A', id.clone()),
                };
                if self.peek() == Some(&Tok::LParen) {
                    self.i += 1;
                    let mut args = Vec::new();
                    while self.peek() != Some(&Tok::RParen) {
                        args.push(self.or()?);
                        if self.peek() == Some(&Tok::Comma) {
                            self.i += 1;
                        } else {
                            break;
                        }
                    }
                    if self.next() != Some(Tok::RParen) {
                        return Err(QueryError {
                            message: "expected ')' after arguments".into(),
                            position: self.pos.get(self.i.saturating_sub(1)).copied().unwrap_or(self.end),
                        });
                    }
                    Ok(QExpr::Call(target, name, args))
                } else if is_query_property(&name) {
                    Ok(QExpr::Prop(target, name))
                } else {
                    Err(QueryError {
                        message: format!("unknown property '{id}'"),
                        position: at,
                    })
                }
            }
            None => Err(QueryError {
                message: "expected expression".into(),
                position: at,
            }),
            Some(tok) => Err(QueryError {
                message: format!("unexpected token {tok:?}"),
                position: at,
            }),
        }
    }
}

/// Parsed object query expression (`ARCH_QUERY_001`).
#[derive(Clone, Debug, PartialEq)]
pub struct Query {
    source: String,
    expr: QExpr,
    needs_prims: bool,
}

fn has_area_call(e: &QExpr) -> bool {
    match e {
        QExpr::Call(_, name, args) => {
            matches!(name.as_str(), "intersectsArea" | "enclosedByArea" | "insideArea")
                || args.iter().any(has_area_call)
        }
        QExpr::Not(x) => has_area_call(x),
        QExpr::Bin(l, _, r) => has_area_call(l) || has_area_call(r),
        QExpr::Str(_) | QExpr::Num(_) | QExpr::Bool(_) | QExpr::Prop(..) => false,
    }
}

impl Query {
    /// Parse a query expression, returning a positioned error when invalid (UIG-114).
    pub fn parse(text: &str) -> Result<Query, QueryError> {
        let (t, pos) = lex(text)?;
        let end = text.chars().count();
        if t.is_empty() {
            return Err(QueryError {
                message: "empty query expression".into(),
                position: end,
            });
        }
        let mut p = Parser { t, pos, i: 0, end };
        let expr = p.or()?;
        if p.i < p.t.len() {
            return Err(p.err("unexpected trailing token"));
        }
        let needs_prims = has_area_call(&expr);
        Ok(Query {
            source: text.to_owned(),
            expr,
            needs_prims,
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
        ticad_engine::run_in_pool(|| {
            ids.par_chunks(CHUNK_SIZE)
                .map(|chunk| {
                    chunk
                        .iter()
                        .copied()
                        .filter(|&id| eval_item(snapshot, id, expr, needs_prims))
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

fn kind_type_name(kind: ItemKind) -> &'static str {
    match kind {
        ItemKind::Track => "Track",
        ItemKind::Via => "Via",
        ItemKind::Pad => "Pad",
        ItemKind::Footprint => "Footprint",
        ItemKind::Zone => "Zone",
        ItemKind::Graphic => "Graphic",
        ItemKind::Stackup => "Stackup",
        ItemKind::Padstack => "Padstack",
        ItemKind::PadShape => "PadShape",
        ItemKind::Area => "Area",
        ItemKind::Variant => "Variant",
        ItemKind::Group => "Group",
        ItemKind::FabNote => "FabNote",
        ItemKind::Region => "Region",
        ItemKind::Text => "Text",
        ItemKind::Dimension => "Dimension",
        ItemKind::Table => "Table",
        ItemKind::Barcode => "Barcode",
        ItemKind::Leader => "Leader",
    }
}

fn item_net(b: &Board, id: ItemId) -> Option<NetId> {
    let i = id.index as usize;
    match id.kind {
        ItemKind::Track => b.tracks.nth(i).map(|t| t.net),
        ItemKind::Via => b.vias.nth(i).map(|v| v.net),
        ItemKind::Pad => b
            .footprints
            .nth(i)
            .and_then(|fp| fp.pads.get(id.sub as usize))
            .map(|p| p.net),
        ItemKind::Zone => b.zones.nth(i).map(|z| z.net),
        ItemKind::Graphic => b.graphics.nth(i).map(|g| g.net),
        _ => None,
    }
}

fn via_type(b: &Board, layers: (LayerId, LayerId)) -> &'static str {
    let stack = b.copper_stack();
    let at = |l: LayerId| stack.iter().position(|x| *x == l);
    match (at(layers.0), at(layers.1)) {
        (Some(x), Some(y)) => {
            let last = stack.len().saturating_sub(1);
            let outer = |p: usize| p == 0 || p == last;
            match (outer(x), outer(y)) {
                (true, true) => "Through",
                (false, false) => "Buried",
                _ => "Blind",
            }
        }
        _ => "Through",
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

fn eval_prop(snap: &Snapshot, id: ItemId, name: &str) -> Val {
    let b = &snap.board;
    let i = id.index as usize;
    match name {
        "Type" => Val::S(kind_type_name(id.kind).into()),
        "Layer" => match id.kind {
            ItemKind::Track => b.tracks.nth(i).map_or(Val::Null, |t| Val::S(t.layer.name())),
            ItemKind::Via => Val::Null,
            ItemKind::Pad | ItemKind::Footprint => b
                .footprints
                .nth(i)
                .map_or(Val::Null, |fp| Val::S(fp.layer.name())),
            ItemKind::Zone => b
                .zones
                .nth(i)
                .and_then(|z| z.layers.iter().next())
                .map_or(Val::Null, |l| Val::S(l.name())),
            ItemKind::Graphic => b.graphics.nth(i).map_or(Val::Null, |g| Val::S(g.layer.name())),
            ItemKind::Text => b.texts.nth(i).map_or(Val::Null, |t| Val::S(t.layer.name())),
            ItemKind::Barcode => b.barcodes.nth(i).map_or(Val::Null, |bc| Val::S(bc.layer.name())),
            _ => props::get(snap, id, "Layer").map_or(Val::Null, |v| value_to_val(b, v)),
        },
        "NetName" => item_net(b, id).map_or(Val::Null, |n| Val::S(b.net_name(n).to_owned())),
        "NetClass" => item_net(b, id).map_or(Val::Null, |n| {
            Val::S(b.netclass_for(n).map_or("Default".into(), |c| c.name.clone()))
        }),
        "Reference" | "Component" => match id.kind {
            ItemKind::Footprint | ItemKind::Pad => b
                .footprints
                .nth(i)
                .map_or(Val::Null, |fp| Val::S(fp.reference.clone())),
            _ => Val::Null,
        },
        "Footprint" => match id.kind {
            ItemKind::Footprint | ItemKind::Pad => b
                .footprints
                .nth(i)
                .map_or(Val::Null, |fp| Val::S(fp.lib_id.clone())),
            _ => Val::Null,
        },
        "ComponentClass" => match id.kind {
            ItemKind::Footprint | ItemKind::Pad => match b.footprints.nth(i) {
                Some(fp) if !fp.component_class.is_empty() => {
                    Val::S(fp.component_class.join(","))
                }
                _ => Val::Null,
            },
            _ => Val::Null,
        },
        "Via_Type" => match id.kind {
            ItemKind::Via => b
                .vias
                .nth(i)
                .map_or(Val::Null, |v| Val::S(via_type(b, v.layers).into())),
            _ => Val::Null,
        },
        "DiffPair" => item_net(b, id)
            .and_then(|n| ticad_rules::diffpair::pair_name_of(b, n))
            .map_or(Val::Null, Val::S),
        "DiffPairClass" => item_net(b, id)
            .and_then(|n| ticad_rules::diffpair::pair_class_of(b, n))
            .map_or(Val::Null, Val::S),
        "NetGroup" => item_net(b, id)
            .and_then(|n| {
                let pair = ticad_rules::diffpair::pair_name_of(b, n);
                b.net_groups.groups.iter().find(|g| {
                    g.members.iter().any(|m| match m {
                        ticad_model::netgroup::Member::Net(name) => b.net(name) == Some(n),
                        ticad_model::netgroup::Member::DiffPair(name) => {
                            pair.as_deref() == Some(name.as_str())
                        }
                        ticad_model::netgroup::Member::PinPair { .. } => false,
                    })
                })
            })
            .map_or(Val::Null, |g| Val::S(g.name.clone())),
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

fn eval_call(snap: &Snapshot, id: ItemId, t: char, name: &str, args: &[Val], needs_prims: bool) -> Val {
    let b = &snap.board;
    if id.kind == ItemKind::Footprint {
        if let Some(fp) = b.footprints.nth(id.index as usize) {
            return eval_footprint_call(fp, name, args);
        }
        return Val::B(false);
    }
    let Some((item, net, layer, prims)) = rule_subject(b, id, needs_prims) else {
        return Val::B(false);
    };
    if name == "getField" {
        if let ItemRef::Pad { fp, .. } = item
            && let Some(f) = b.footprints.nth(fp as usize)
        {
            return eval_footprint_call(f, name, args);
        }
        return Val::Null;
    }
    let rule_args: Vec<RuleExpr> = args
        .iter()
        .map(|v| match v {
            Val::S(s) => RuleExpr::Str(s.clone()),
            Val::N(n) => RuleExpr::Num(*n),
            Val::B(b) => RuleExpr::Num(if *b { 1.0 } else { 0.0 }),
            Val::Null => RuleExpr::Str(String::new()),
        })
        .collect();
    let call_expr = RuleExpr::Call(t, name.to_owned(), rule_args);
    let ctx = Ctx {
        b,
        a: Subject { item, net, prims: &prims },
        bb: None,
        layer,
        maybe: None,
        cache: None,
    };
    Val::B(ctx.matches(&call_expr))
}

fn eval_expr(snap: &Snapshot, id: ItemId, e: &QExpr, needs_prims: bool) -> Val {
    match e {
        QExpr::Str(s) => Val::S(s.clone()),
        QExpr::Num(n) => Val::N(*n),
        QExpr::Bool(b) => Val::B(*b),
        QExpr::Prop(t, name) => {
            if *t == 'B' {
                Val::Null
            } else {
                eval_prop(snap, id, name)
            }
        }
        QExpr::Call(t, name, args) => {
            let evaluated: Vec<Val> = args.iter().map(|a| eval_expr(snap, id, a, needs_prims)).collect();
            eval_call(snap, id, *t, name, &evaluated, needs_prims)
        }
        QExpr::Not(x) => Val::B(!eval_expr(snap, id, x, needs_prims).truthy()),
        QExpr::Bin(l, op, r) => {
            if op == "&&" {
                return Val::B(
                    eval_expr(snap, id, l, needs_prims).truthy()
                        && eval_expr(snap, id, r, needs_prims).truthy(),
                );
            }
            if op == "||" {
                return Val::B(
                    eval_expr(snap, id, l, needs_prims).truthy()
                        || eval_expr(snap, id, r, needs_prims).truthy(),
                );
            }
            if (op == "==" || op == "!=")
                && matches!(&**l, QExpr::Prop(_, n) if n == "ComponentClass")
            {
                return match (
                    eval_expr(snap, id, l, needs_prims),
                    eval_expr(snap, id, r, needs_prims),
                ) {
                    (Val::S(list), Val::S(pat)) => {
                        let hit = list.split(',').any(|c| wild_eq(&pat, c));
                        Val::B(if op == "==" { hit } else { !hit })
                    }
                    _ => Val::B(false),
                };
            }
            let a = eval_expr(snap, id, l, needs_prims);
            let c = eval_expr(snap, id, r, needs_prims);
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

fn eval_item(snap: &Snapshot, id: ItemId, expr: &QExpr, needs_prims: bool) -> bool {
    eval_expr(snap, id, expr, needs_prims).truthy()
}

fn item_uuids(board: &Board, ids: &[ItemId]) -> Vec<String> {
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
    let mut select_spec = CommandSpec::new("select.query", "Select by query");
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
            let uuids = item_uuids(&snap.board, &ids);
            let count = uuids.len();
            sel_handle.replace(uuids);
            Reply::text(format!("selected {count} object(s)"))
        }),
    )?;

    let filter_handle = r.query_filter();
    let mut filter_spec = CommandSpec::new("filter.query", "Filter by query");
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
