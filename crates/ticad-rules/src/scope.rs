//! Condition expressions and their evaluator.

use crate::areas::{membership, Membership};
use crate::file::parse_len;
use std::fmt;
use ticad_geom::prim::ArcC;
use ticad_geom::{ItemRef, Prim};
use ticad_model::*;

/// Item-level properties that need board context (net and class tables, the stack); every other
/// property name is read through the item's `Reflect` table.
pub const BOARD_PROPS: [&str; 17] = ["NetClass", "NetName", "Type", "Layer", "Via_Type", "Component", "Footprint", "DiffPair", "DiffPairClass", "NetGroup", "ComponentClass", "Mechanical_Owner", "Model_Offset", "Model_Rotation", "Model_Scale", "Model_Opacity", "Model_Visible"];

/// Is `name` a property a condition may read (board-aware, derived, or in some item's `Reflect` table)?
pub fn is_property(name: &str) -> bool {
    fn in_table<T: Reflect>(name: &str) -> bool {
        T::property(name).is_some()
    }
    BOARD_PROPS.contains(&name)
        || matches!(name, "Length" | "Area")
        || in_table::<Track>(name)
        || in_table::<Via>(name)
        || in_table::<Pad>(name)
        || in_table::<Footprint>(name)
        || in_table::<Zone>(name)
        || in_table::<Graphic>(name)
}

/// Is `name` a query-only property (allowed in object queries, not in DRC rule conditions)?
///
/// `Resolved_Clearance` invokes [`crate::Resolver::clearance_bound`], which itself evaluates
/// custom rule conditions; allowing it inside rule conditions would cause unbounded recursion.
pub fn is_query_property(name: &str) -> bool {
    name == "Resolved_Clearance"
}

/// Parse error with what failed and its character position in the expression (UIG-114).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScopeError {
    pub message: String,
    pub position: usize,
}

impl fmt::Display for ScopeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} at position {}", self.message, self.position)
    }
}

impl std::error::Error for ScopeError {}

#[derive(Clone, Debug, PartialEq)]
pub enum Expr {
    Str(String),
    Num(f64),
    Bool(bool),
    /// `A.Prop` / `B.Prop` / `AB.fn` target + property name
    Prop(char, String),
    Call(char, String, Vec<Expr>),
    Not(Box<Expr>),
    Bin(Box<Expr>, String, Box<Expr>),
}

#[derive(Clone, Debug, PartialEq)]
enum Tok {
    Str(String),
    /// Length literal (already in nanometres).
    Len(f64),
    /// Area literal (already in square nanometres).
    Area(f64),
    /// Bare numeric literal without a unit suffix (defaults to mm, or mm² when compared to `Area`).
    Bare(f64),
    Bool(bool),
    Ident(String),
    Op(String),
    LParen,
    RParen,
    Comma,
}

impl fmt::Display for Tok {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Tok::Str(s) => write!(f, "'{s}'"),
            Tok::Len(n) | Tok::Area(n) | Tok::Bare(n) => write!(f, "{n}"),
            Tok::Bool(b) => write!(f, "{b}"),
            Tok::Ident(id) => f.write_str(id),
            Tok::Op(op) => f.write_str(op),
            Tok::LParen => f.write_str("'('"),
            Tok::RParen => f.write_str("')'"),
            Tok::Comma => f.write_str("','"),
        }
    }
}

/// Tokens, and the character position where each one starts.
fn lex(s: &str) -> Result<(Vec<Tok>, Vec<usize>), ScopeError> {
    let c: Vec<char> = s.chars().collect();
    let mut i = 0;
    let mut out = Vec::new();
    let mut pos = Vec::new();
    while i < c.len() {
        let start = i;
        let ch = c[i];
        if ch.is_whitespace() {
            i += 1;
        } else if ch == '\'' || ch == '"' {
            let q = ch;
            let mut j = i + 1;
            while j < c.len() && c[j] != q {
                j += 1;
            }
            if j >= c.len() {
                return Err(ScopeError { message: "a quoted string is unterminated (no closing quote)".into(), position: start });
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
        } else if ch.is_ascii_digit() || (ch == '.' && c.get(i + 1).is_some_and(|d| d.is_ascii_digit())) {
            let mut j = i;
            while j < c.len() && (c[j].is_alphanumeric() || c[j] == '.' || c[j] == '²') {
                j += 1;
            }
            let t: String = c[i..j].iter().collect();
            if let Some(area) = parse_area(&t) {
                out.push(Tok::Area(area));
            } else if let Ok(bare) = t.parse::<f64>() {
                out.push(Tok::Bare(bare));
            } else if let Some(len) = parse_len(&t) {
                out.push(Tok::Len(len as f64));
            } else {
                return Err(ScopeError { message: format!("bad number '{t}'"), position: start });
            }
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
                return Err(ScopeError { message: format!("unexpected '{ch}'"), position: start });
            }
        }
        pos.resize(out.len(), start);
    }
    Ok((out, pos))
}

/// Parse an area literal (`mm2`/`mm²`, `um2`/`um²`, `mil2`/`mil²`, `in2`/`in²`) into nm².
fn parse_area(s: &str) -> Option<f64> {
    const MM2: f64 = 1e12;
    const UM2: f64 = 1e6;
    const MIL2: f64 = 25_400.0 * 25_400.0;
    const IN2: f64 = 25_400_000.0 * 25_400_000.0;
    for (suffix, scale) in [
        ("mm2", MM2),
        ("mm²", MM2),
        ("um2", UM2),
        ("um²", UM2),
        ("mil2", MIL2),
        ("mil²", MIL2),
        ("in2", IN2),
        ("in²", IN2),
    ] {
        if let Some(v) = s.strip_suffix(suffix) {
            return v.parse::<f64>().ok().map(|n| n * scale);
        }
    }
    None
}

enum Lit {
    Bare(f64),
    Len,
    Area,
}

struct Parser {
    t: Vec<Tok>,
    pos: Vec<usize>,
    i: usize,
    /// Length of the input in characters: the position of the end of the text.
    end: usize,
    allow_query_props: bool,
}

impl Parser {
    /// `msg` with the character position of the token the parser is at (the end of the text when
    /// it has run out), so every syntax error says where in the expression it is.
    fn err(&self, msg: &str) -> ScopeError {
        ScopeError { message: msg.into(), position: self.here() }
    }
    /// The character position of the next token (the end of the text when there is none).
    fn here(&self) -> usize {
        self.pos.get(self.i).copied().unwrap_or(self.end)
    }
    fn peek(&self) -> Option<&Tok> {
        self.t.get(self.i)
    }
    fn next(&mut self) -> Option<Tok> {
        let t = self.t.get(self.i).cloned();
        self.i += 1;
        t
    }
    fn or(&mut self) -> Result<Expr, ScopeError> {
        let mut l = self.and()?;
        while self.peek() == Some(&Tok::Op("||".into())) {
            self.i += 1;
            l = Expr::Bin(Box::new(l), "||".into(), Box::new(self.and()?));
        }
        Ok(l)
    }
    fn and(&mut self) -> Result<Expr, ScopeError> {
        let mut l = self.cmp()?;
        while self.peek() == Some(&Tok::Op("&&".into())) {
            self.i += 1;
            l = Expr::Bin(Box::new(l), "&&".into(), Box::new(self.cmp()?));
        }
        Ok(l)
    }
    fn bare_or_unary(&mut self) -> Result<(Expr, Option<Lit>, usize), ScopeError> {
        let at = self.here();
        match self.peek().cloned() {
            Some(Tok::Bare(n)) => {
                self.i += 1;
                Ok((Expr::Num((n * 1_000_000.0).round()), Some(Lit::Bare(n)), at))
            }
            Some(Tok::Len(n)) => {
                self.i += 1;
                Ok((Expr::Num(n), Some(Lit::Len), at))
            }
            Some(Tok::Area(n)) => {
                self.i += 1;
                Ok((Expr::Num(n), Some(Lit::Area), at))
            }
            _ => Ok((self.unary()?, None, at)),
        }
    }
    fn cmp(&mut self) -> Result<Expr, ScopeError> {
        let (mut l, l_lit, l_at) = self.bare_or_unary()?;
        if let Some(Tok::Op(op)) = self.peek().cloned()
            && ["==", "!=", "<", ">", "<=", ">="].contains(&op.as_str()) {
                self.i += 1;
                let (mut r, r_lit, r_at) = self.bare_or_unary()?;
                let is_area = |e: &Expr| matches!(e, Expr::Prop(_, n) if n == "Area");
                if is_area(&l) {
                    match r_lit {
                        Some(Lit::Bare(n)) => r = Expr::Num((n * 1e12).round()),
                        Some(Lit::Len) => {
                            return Err(ScopeError {
                                message: "Area requires an area unit (e.g. mm2) or bare number, not a length unit".into(),
                                position: r_at,
                            });
                        }
                        _ => {}
                    }
                } else if is_area(&r) {
                    match l_lit {
                        Some(Lit::Bare(n)) => l = Expr::Num((n * 1e12).round()),
                        Some(Lit::Len) => {
                            return Err(ScopeError {
                                message: "Area requires an area unit (e.g. mm2) or bare number, not a length unit".into(),
                                position: l_at,
                            });
                        }
                        _ => {}
                    }
                }
                return Ok(Expr::Bin(Box::new(l), op, Box::new(r)));
            }
        Ok(l)
    }
    fn unary(&mut self) -> Result<Expr, ScopeError> {
        let at = self.here();
        match self.next() {
            Some(Tok::Op(o)) if o == "!" => Ok(Expr::Not(Box::new(self.unary()?))),
            Some(Tok::LParen) => {
                let e = self.or()?;
                let at = self.here();
                if self.next() != Some(Tok::RParen) {
                    return Err(ScopeError { message: "expected )".into(), position: at });
                }
                Ok(e)
            }
            Some(Tok::Str(s)) => Ok(Expr::Str(s)),
            Some(Tok::Len(n)) | Some(Tok::Area(n)) => Ok(Expr::Num(n)),
            Some(Tok::Bare(n)) => Ok(Expr::Num((n * 1_000_000.0).round())),
            Some(Tok::Bool(b)) => Ok(Expr::Bool(b)),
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
                    let at = self.here();
                    if self.next() != Some(Tok::RParen) {
                        return Err(ScopeError { message: "expected ) after the arguments".into(), position: at });
                    }
                    Ok(Expr::Call(target, name, args))
                } else if is_property(&name) || (self.allow_query_props && is_query_property(&name)) {
                    Ok(Expr::Prop(target, name))
                } else {
                    Err(ScopeError { message: format!("unknown property '{id}'"), position: at })
                }
            }
            None => Err(ScopeError { message: "expected expression".into(), position: at }),
            Some(t) => Err(ScopeError { message: format!("unexpected token {t}"), position: at }),
        }
    }
}

impl Expr {
    fn parse_with_mode(s: &str, allow_query_props: bool) -> Result<Expr, ScopeError> {
        let (t, pos) = lex(s)?;
        let end = s.chars().count();
        if t.is_empty() {
            return Err(ScopeError { message: "empty expression".into(), position: end });
        }
        let mut p = Parser { t, pos, i: 0, end, allow_query_props };
        let e = p.or()?;
        if p.i < p.t.len() {
            return Err(p.err("unexpected trailing text after the expression"));
        }
        Ok(e)
    }

    pub fn parse_located(s: &str) -> Result<Expr, ScopeError> {
        Self::parse_with_mode(s, false)
    }

    /// Parse an object query expression, allowing query-only properties such as `Resolved_Clearance`.
    pub fn parse_query_located(s: &str) -> Result<Expr, ScopeError> {
        Self::parse_with_mode(s, true)
    }

    pub fn parse(s: &str) -> Result<Expr, String> {
        Self::parse_located(s).map_err(|e| e.to_string())
    }
}

#[derive(Clone, Debug, PartialEq)]
enum Val {
    S(String),
    N(f64),
    B(bool),
    Null,
    /// Depends on the unknown other item (three-valued evaluation).
    Unknown,
}

impl Val {
    fn truthy(&self) -> bool {
        match self {
            Val::B(b) => *b,
            Val::N(n) => *n != 0.0,
            Val::S(s) => !s.is_empty(),
            Val::Null => false,
            Val::Unknown => true,
        }
    }
}

/// An item as seen by rule conditions.
#[derive(Clone, Copy)]
pub struct Subject<'a> {
    pub item: ItemRef,
    pub net: NetId,
    pub prims: &'a [Prim],
}

pub struct Ctx<'a> {
    pub b: &'a Board,
    pub a: Subject<'a>,
    pub bb: Option<Subject<'a>>,
    pub layer: Option<LayerId>,
    /// When set, the missing item(s) are *unknown* rather than absent: the evaluation
    /// answers "could this match?" (used to bound clearances for GPU filtering).
    pub maybe: Option<char>,
    /// Per-run table of (item, area pattern) -> intersects, read-only (primed by the caller, e.g. a
    /// `Resolver` for one DRC pass, so edits between runs can never see stale entries).
    pub cache: Option<&'a AreaCache>,
}

/// Area membership by (item, area name), filled before a parallel fan-out (`Resolver::prime_areas`)
/// and only read during it. A miss is computed without being stored.
pub type AreaCache = std::collections::HashMap<(ItemRef, String), Membership>;

/// The area names a condition tests with `intersectsArea`, `enclosedByArea` or `insideArea`
/// and a literal argument.
pub fn area_names(e: &Expr, out: &mut Vec<String>) {
    match e {
        Expr::Call(_, name, args) => {
            if matches!(name.as_str(), "intersectsArea" | "enclosedByArea" | "insideArea")
                && let Some(Expr::Str(s)) = args.first() {
                    out.push(s.clone());
                }
            for a in args {
                area_names(a, out);
            }
        }
        Expr::Not(x) => area_names(x, out),
        Expr::Bin(a, _, c) => {
            area_names(a, out);
            area_names(c, out);
        }
        Expr::Str(_) | Expr::Num(_) | Expr::Bool(_) | Expr::Prop(..) => {}
    }
}

/// The net groups (in file order) that hold `net`: as a net member, or through the differential
/// pair the net is in. A pin pair member is not a net member, so it does not match here; pin
/// pairs are targeted by `A.inPinPair` (see `Resolver::pin_pair_limits`).
fn net_groups_of(b: &Board, net: NetId) -> impl Iterator<Item = &ticad_model::netgroup::NetGroup> {
    use ticad_model::netgroup::Member;
    let pair = crate::diffpair::pair_name_of(b, net);
    b.net_groups.groups.iter().filter(move |g| {
        g.members.iter().any(|m| match m {
            Member::Net(n) => b.net(n) == Some(net),
            Member::DiffPair(n) => pair.as_deref() == Some(n.as_str()),
            Member::PinPair { .. } => false,
        })
    })
}

fn item_uuid(b: &Board, item: ItemRef) -> Option<&str> {
    match item {
        ItemRef::Track(i) => b.tracks.nth(i as usize).map(|t| t.uuid.as_str()),
        ItemRef::Via(i) => b.vias.nth(i as usize).map(|v| v.uuid.as_str()),
        ItemRef::Pad { fp, pad } => b.footprints.nth(fp as usize).and_then(|f| f.pads.get(pad as usize)).map(|p| p.uuid.as_str()),
        ItemRef::ZoneFill { zone, .. } => b.zones.nth(zone as usize).map(|z| z.uuid.as_str()),
        ItemRef::Graphic(i) => b.graphics.nth(i as usize).map(|g| g.uuid.as_str()),
        ItemRef::FpGraphic { fp, idx } => b.footprints.nth(fp as usize).and_then(|f| f.graphics.get(idx as usize)).map(|g| g.uuid.as_str()),
        ItemRef::Text(i) => b.texts.nth(i as usize).map(|t| t.uuid.as_str()),
        ItemRef::Barcode(i) => b.barcodes.nth(i as usize).map(|bc| bc.uuid.as_str()),
        ItemRef::FpBarcode { fp, idx } => b.footprints.nth(fp as usize).and_then(|f| f.barcodes.get(idx as usize)).map(|bc| bc.uuid.as_str()),
        ItemRef::Footprint(i) => b.footprints.nth(i as usize).map(|f| f.uuid.as_str()),
    }
}

fn uuid_in_matching_group<'a>(b: &'a Board, mut cur_uuid: &'a str, pat: &str) -> bool {
    for _ in 0..b.groups.len() {
        let Some(gi) = b.group_of_uuid(cur_uuid) else {
            return false;
        };
        let g = &b.groups[gi];
        if wild_eq(pat, &g.name) {
            return true;
        }
        cur_uuid = g.uuid.as_str();
    }
    false
}

fn item_in_matching_group(b: &Board, item: ItemRef, pat: &str) -> bool {
    if item_uuid(b, item).is_some_and(|u| uuid_in_matching_group(b, u, pat)) {
        return true;
    }
    match item {
        ItemRef::Pad { fp, .. } | ItemRef::FpGraphic { fp, .. } | ItemRef::FpBarcode { fp, .. } => {
            b.footprints.nth(fp as usize).is_some_and(|f| uuid_in_matching_group(b, &f.uuid, pat))
        }
        _ => false,
    }
}

/// Does the condition target the net group `group`? True when it names the group with
/// `A.inNetGroup(pattern)` or `A.NetGroup == pattern`, or when one side of an `&&` does. Such a
/// rule is a group rule: `Resolver::group_limits` reads it.
pub fn targets_net_group(e: &Expr, group: &str) -> bool {
    match e {
        Expr::Call('A', n, args) if n == "inNetGroup" => matches!(args.first(), Some(Expr::Str(p)) if wild_eq(p, group)),
        Expr::Bin(l, op, r) if op == "==" => match (&**l, &**r) {
            (Expr::Prop('A', n), Expr::Str(p)) | (Expr::Str(p), Expr::Prop('A', n)) if n == "NetGroup" => wild_eq(p, group),
            _ => false,
        },
        Expr::Bin(l, op, r) if op == "&&" => targets_net_group(l, group) || targets_net_group(r, group),
        _ => false,
    }
}

/// The net group names a condition refers to with `inNetGroup` or `NetGroup ==` and a literal.
pub fn net_group_names(e: &Expr, out: &mut Vec<String>) {
    match e {
        Expr::Call(_, n, args) => {
            if n == "inNetGroup"
                && let Some(Expr::Str(s)) = args.first() {
                    out.push(s.clone());
                }
            for a in args {
                net_group_names(a, out);
            }
        }
        Expr::Bin(l, op, r) => {
            if op == "=="
                && let (Expr::Prop('A', n), Expr::Str(s)) | (Expr::Str(s), Expr::Prop('A', n)) = (&**l, &**r)
                    && n == "NetGroup" {
                        out.push(s.clone());
                    }
            net_group_names(l, out);
            net_group_names(r, out);
        }
        Expr::Not(x) => net_group_names(x, out),
        Expr::Str(_) | Expr::Num(_) | Expr::Bool(_) | Expr::Prop(..) => {}
    }
}

fn track_length(t: &Track) -> Nm {
    match t.geom {
        TrackGeom::Segment { a, b } => ((b.x - a.x) as f64).hypot((b.y - a.y) as f64).round() as Nm,
        TrackGeom::Arc { start, mid, end } => match ArcC::from_3pts(start.into(), mid.into(), end.into()) {
            Some(arc) => (arc.r * arc.sweep.abs()).round() as Nm,
            None => ((end.x - start.x) as f64).hypot((end.y - start.y) as f64).round() as Nm,
        },
    }
}

fn ring_area_nm2(pts: &[Point]) -> f64 {
    if pts.len() < 3 {
        return 0.0;
    }
    let mut sum = 0.0_f64;
    for i in 0..pts.len() {
        let a = pts[i];
        let b = pts[(i + 1) % pts.len()];
        sum += (a.x as f64) * (b.y as f64) - (b.x as f64) * (a.y as f64);
    }
    sum.abs() * 0.5
}

/// Zone area in nm² (`1 mm² = 1e12 nm²`), matching area literals (`mm2`, `mm²`, ...) and
/// bare-number `Area` comparisons.
fn zone_area_nm2(z: &Zone) -> f64 {
    if let Some((outer, holes)) = z.outline.split_first() {
        let hole_sum: f64 = holes.iter().map(|h| ring_area_nm2(h)).sum();
        return (ring_area_nm2(outer) - hole_sum).max(0.0);
    }
    z.fills.iter().map(|(_, pts)| ring_area_nm2(pts)).sum::<f64>()
}

/// Does the condition target the pin pair `pair`? True when it names the pair with
/// `A.inPinPair(pattern)`, or when one side of an `&&` does. Such a rule is a pin-pair rule:
/// `Resolver::pin_pair_limits` reads it, and it never applies to a net or an item.
pub fn targets_pin_pair(e: &Expr, pair: &str) -> bool {
    match e {
        Expr::Call('A', n, args) if n == "inPinPair" => matches!(args.first(), Some(Expr::Str(p)) if wild_eq(p, pair)),
        Expr::Bin(l, op, r) if op == "&&" => targets_pin_pair(l, pair) || targets_pin_pair(r, pair),
        _ => false,
    }
}

pub(crate) fn wild_eq(pat: &str, s: &str) -> bool {
    glob_match(&pat.to_lowercase(), &s.to_lowercase())
}

/// KiCad's via type from the copper span, by KiCad's own layer tests (`PCB_VIA::IsBlindVia`,
/// `IsBuriedVia`): "Through" when both ends are outer layers (the whole stack), "Blind" when
/// exactly one end is an outer layer, "Buried" when neither is.
///
/// Divergence, recorded in ARCH_RULE_002: KiCad's "Micro" is an explicit token in the board file
/// (`(via micro ...)`), not a layer test, and the model keeps no via type. So a micro via reads as
/// "Blind" here, `A.Via_Type == 'Micro'` never matches, and `isMicroVia()` is false.
fn via_type(b: &Board, v: &Via) -> &'static str {
    let stack = b.copper_stack();
    let at = |l: LayerId| stack.iter().position(|x| *x == l);
    match (at(v.layers.0), at(v.layers.1)) {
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

fn type_name(it: ItemRef) -> Option<&'static str> {
    Some(match it {
        // `Track(u32::MAX)` is the "no item" subject of a net rule: it has no type.
        ItemRef::Track(u32::MAX) => return None,
        ItemRef::Track(_) => "Track",
        ItemRef::Via(_) => "Via",
        ItemRef::Pad { .. } => "Pad",
        ItemRef::ZoneFill { .. } => "Zone",
        ItemRef::Graphic(_) | ItemRef::FpGraphic { .. } | ItemRef::Text(_) | ItemRef::Barcode(_) | ItemRef::FpBarcode { .. } => "Graphic",
        ItemRef::Footprint(_) => "Footprint",
    })
}

impl Ctx<'_> {
    fn subject(&self, t: char) -> Option<Subject<'_>> {
        match t {
            'A' => Some(self.a),
            'B' => self.bb,
            _ => Some(self.a),
        }
    }

    fn prop_with(&self, t: char, name: &str, resolver: Option<&crate::Resolver>) -> Val {
        if self.maybe == Some(t) {
            return Val::Unknown;
        }
        let Some(s) = self.subject(t) else { return Val::Null };
        let b = self.b;
        match name {
            "NetClass" => Val::S(b.netclass_for(s.net).map_or("Default".into(), |c| c.name.clone())),
            "NetName" => Val::S(b.net_name(s.net).to_owned()),
            "Type" => type_name(s.item).map_or(Val::Null, |t| Val::S(t.into())),
            // KiCad's `Layer` is the item's own (primary) layer, not the layer being tested.
            "Layer" => Val::S(match s.item {
                // A track being drawn is not on the board yet: its own layer is the one tested.
                ItemRef::Track(i) => match b.tracks.nth(i as usize) {
                    Some(t) => t.layer.name(),
                    None => match self.layer {
                        Some(l) => l.name(),
                        None => return Val::Null,
                    },
                },
                // Multi-layer items have no single layer in KiCad's expression system.
                ItemRef::Via(_) => return Val::Null,
                ItemRef::Pad { fp, .. } | ItemRef::Footprint(fp) => b.footprints[fp as usize].layer.name(),
                ItemRef::ZoneFill { zone, .. } => {
                    let z = &b.zones[zone as usize];
                    // ZONE::GetLayer(): first layer of its set in layer-id order (F.Cu, B.Cu, In1..).
                    z.layers.iter().next().map_or(String::new(), |l| l.name())
                }
                ItemRef::Graphic(i) => b.graphics[i as usize].layer.name(),
                ItemRef::FpGraphic { fp, idx } => b.footprints[fp as usize].graphics[idx as usize].layer.name(),
                ItemRef::Text(t) => b.texts[t as usize].layer.name(),
                ItemRef::Barcode(i) => b.barcodes[i as usize].layer.name(),
                ItemRef::FpBarcode { fp, idx } => b.footprints[fp as usize].barcodes[idx as usize].layer.name(),
            }),
            // The footprint's reference designator and library id (`Reference` in its table).
            "Reference" | "Component" | "Footprint" => match s.item {
                ItemRef::Footprint(fp) | ItemRef::Pad { fp, .. } | ItemRef::FpGraphic { fp, .. } => {
                    let key = if name == "Footprint" { "Library_Id" } else { "Reference" };
                    b.footprints.nth(fp as usize).and_then(|f| f.get(key).ok()).map_or(Val::Null, |v| self.value(v))
                }
                _ => Val::Null,
            },
            // The footprint's component classes, joined with commas; `==` tests membership (see eval).
            "ComponentClass" => match s.item {
                ItemRef::Footprint(fp) | ItemRef::Pad { fp, .. } | ItemRef::FpGraphic { fp, .. } => match b.footprints.nth(fp as usize) {
                    Some(f) if !f.component_class.is_empty() => Val::S(f.component_class.join(",")),
                    _ => Val::Null,
                },
                _ => Val::Null,
            },
            // Held by the board, by UUID; a pad has no flag of its own.
            "Mechanical_Owner" => {
                let uuid = match s.item {
                    ItemRef::Track(i) => b.tracks.nth(i as usize).map(|t| &t.uuid),
                    ItemRef::Via(i) => b.vias.nth(i as usize).map(|v| &v.uuid),
                    ItemRef::Footprint(fp) => b.footprints.nth(fp as usize).map(|f| &f.uuid),
                    ItemRef::ZoneFill { zone, .. } => b.zones.nth(zone as usize).map(|z| &z.uuid),
                    ItemRef::Graphic(i) => b.graphics.nth(i as usize).map(|g| &g.uuid),
                    ItemRef::Text(i) => b.texts.nth(i as usize).map(|t| &t.uuid),
                    ItemRef::Barcode(i) => b.barcodes.nth(i as usize).map(|c| &c.uuid),
                    ItemRef::Pad { .. } | ItemRef::FpGraphic { .. } | ItemRef::FpBarcode { .. } => None,
                };
                uuid.map_or(Val::Null, |u| Val::B(b.mechanical_owner.contains(u)))
            }
            // Held by the board: a footprint's 3D model settings, one entry per model.
            "Model_Offset" | "Model_Rotation" | "Model_Scale" | "Model_Opacity" | "Model_Visible" => match s.item {
                ItemRef::Footprint(fp) => b
                    .footprints
                    .nth(fp as usize)
                    .and_then(|f| ticad_model::model_pose::text(name, &ticad_model::model_pose::of_footprint(b, &f.uuid)))
                    .map_or(Val::Null, Val::S),
                _ => Val::Null,
            },
            "Via_Type" => self.via_kind(s.item).map_or(Val::Null, |t| Val::S(t.into())),
            // The differential pair of the net (its name, the positive net's name when inferred)
            // and the pair class (the net class of the pair's nets); null when the net is in no pair.
            "DiffPair" => crate::diffpair::pair_name_of(b, s.net).map_or(Val::Null, Val::S),
            "DiffPairClass" => crate::diffpair::pair_class_of(b, s.net).map_or(Val::Null, Val::S),
            // The first net group (in file order) that holds the net; null when none does.
            "NetGroup" => net_groups_of(b, s.net).next().map_or(Val::Null, |g| Val::S(g.name.clone())),
            "Length" => match s.item {
                ItemRef::Track(i) => b.tracks.nth(i as usize).map_or(Val::Null, |t| Val::N(track_length(t) as f64)),
                _ => Val::Null,
            },
            "Area" => match s.item {
                ItemRef::ZoneFill { zone, .. } => b.zones.nth(zone as usize).map_or(Val::Null, |z| Val::N(zone_area_nm2(z))),
                _ => Val::Null,
            },
            "Resolved_Clearance" => match (resolver, s.item) {
                (Some(r), item)
                    if !matches!(
                        item,
                        ItemRef::Track(u32::MAX) | ItemRef::Text(_) | ItemRef::Barcode(_) | ItemRef::FpBarcode { .. } | ItemRef::Footprint(_)
                    ) =>
                {
                    Val::N(r.clearance_bound(b, s) as f64)
                }
                _ => Val::Null,
            },
            _ => self.reflected(s.item, name).map_or(Val::Null, |v| self.value(v)),
        }
    }

    /// The via type of a via item (see `via_type`); `None` for other items.
    fn via_kind(&self, it: ItemRef) -> Option<&'static str> {
        match it {
            ItemRef::Via(i) => self.b.vias.nth(i as usize).map(|v| via_type(self.b, v)),
            _ => None,
        }
    }

    /// The `Reflect` value of property `name` of the item. A pad reads its own table only: the
    /// footprint's properties that a pad can be asked for (`Reference`, `Component`, `Footprint`)
    /// are handled in `prop`, so `Value`, `Locked`, `UUID` and the rest are the pad's own or null.
    fn reflected(&self, it: ItemRef, name: &str) -> Option<Value> {
        let b = self.b;
        match it {
            ItemRef::Track(i) => b.tracks.nth(i as usize)?.get(name).ok(),
            ItemRef::Via(i) => b.vias.nth(i as usize)?.get(name).ok(),
            ItemRef::Pad { fp, pad } => b.footprints.nth(fp as usize)?.pads.get(pad as usize)?.get(name).ok(),
            ItemRef::FpGraphic { fp, idx } => b.footprints.nth(fp as usize)?.graphics.get(idx as usize)?.get(name).ok(),
            ItemRef::ZoneFill { zone, .. } => b.zones.nth(zone as usize)?.get(name).ok(),
            ItemRef::Graphic(i) => b.graphics.nth(i as usize)?.get(name).ok(),
            ItemRef::Footprint(fp) => b.footprints.nth(fp as usize)?.get(name).ok(),
            // Board text and barcodes have no `Reflect` table: only the board-aware properties apply.
            ItemRef::Text(_) | ItemRef::Barcode(_) | ItemRef::FpBarcode { .. } => None,
        }
    }

    /// A `Reflect` value as a condition value.
    fn value(&self, v: Value) -> Val {
        match v {
            Value::Bool(x) => Val::B(x),
            Value::Int(n) => Val::N(n as f64),
            Value::Float(x) | Value::Angle(x) => Val::N(x),
            Value::Str(s) => Val::S(s),
            Value::Length(n) => Val::N(n as f64),
            Value::OptLength(n) => n.map_or(Val::Null, |n| Val::N(n as f64)),
            Value::OptAngle(a) => a.map_or(Val::Null, Val::N),
            Value::OptFloat(f) => f.map_or(Val::Null, Val::N),
            Value::Net(n) => Val::S(self.b.net_name(n).to_owned()),
            Value::Layer(l) => Val::S(l.name()),
            Value::Layers(set) => Val::S(set.iter().map(|l| l.name()).collect::<Vec<_>>().join(",")),
            Value::Point(_) | Value::Size(..) => Val::Null,
        }
    }

    fn call(&self, t: char, name: &str, args: &[Val]) -> Val {
        if self.maybe.is_some() && (self.maybe == Some(t) || t == 'X') {
            return Val::Unknown;
        }
        let arg = |i: usize| match args.get(i) {
            Some(Val::S(s)) => s.clone(),
            _ => String::new(),
        };
        let b = self.b;
        if t == 'X' {
            // AB.isCoupledDiffPair()
            return Val::B(name == "isCoupledDiffPair" && self.bb.is_some_and(|bb| b.is_coupled_pair(self.a.net, bb.net)));
        }
        let Some(s) = self.subject(t) else { return Val::B(false) };
        match name {
            "intersectsArea" | "enclosedByArea" | "insideArea" => {
                let area = arg(0);
                let cacheable = !s.prims.is_empty() && !matches!(s.item, ItemRef::Track(u32::MAX));
                let cached = match (cacheable, self.cache) {
                    (true, Some(c)) => c.get(&(s.item, area.clone())).copied(),
                    _ => None,
                };
                let m = cached.unwrap_or_else(|| membership(b, &area, s.prims));
                // KiCad: `insideArea` is the deprecated alias of `intersectsArea` (any part of the item
                // in the area); `enclosedByArea` needs the whole item inside. Both are per context layer.
                Val::B(if name == "enclosedByArea" { m.enclosed_on(self.layer) } else { m.intersects_on(self.layer) })
            }
            // `A.hasComponentClass('X')`: KiCad's scope function; some class of the footprint matches.
            "hasComponentClass" => {
                let pat = arg(0);
                let classes: &[String] = match s.item {
                    ItemRef::Pad { fp, .. } | ItemRef::FpGraphic { fp, .. } => b.footprints.nth(fp as usize).map_or(&[], |f| f.component_class.as_slice()),
                    _ => &[],
                };
                Val::B(classes.iter().any(|c| wild_eq(&pat, c)))
            }
            "inDiffPair" => {
                let pat = arg(0);
                let name = b.net_name(s.net);
                Val::B(dp_complement(name).is_some_and(|c| b.net(&c).is_some()) && {
                    // Pattern applies to the pair's base name.
                    let base = name.trim_end_matches(|c: char| c.is_ascii_digit() || c == '_');
                    let base = &base[..base.len().saturating_sub(1)];
                    pat == "*" || wild_eq(&pat, base) || wild_eq(&pat, name)
                })
            }
            "isCoupledDiffPair" => Val::B(self.bb.is_some_and(|bb| b.is_coupled_pair(self.a.net, bb.net))),
            // `A.inNetGroup('BUS')`: some group whose name matches the pattern holds the net.
            "inNetGroup" => {
                let pat = arg(0);
                Val::B(net_groups_of(b, s.net).any(|g| wild_eq(&pat, &g.name)))
            }
            // `A.inPinPair('near')`: a pin-pair rule. No net or item is a pin pair as a whole, so
            // the condition is false here and the rule is read by `Resolver::pin_pair_limits`.
            "inPinPair" => Val::B(false),
            "hasNetclass" | "hasExactNetclass" => {
                let c = b.netclass_for(s.net).map_or("Default".to_owned(), |c| c.name.clone());
                Val::B(if name == "hasNetclass" { wild_eq(&arg(0), &c) } else { arg(0) == c })
            }
            "isPlated" => Val::B(matches!(s.item, ItemRef::Via(_)) || matches!(s.item, ItemRef::Pad { fp, pad } if b.footprints[fp as usize].pads[pad as usize].kind == PadKind::ThruHole)),
            "memberOf" | "memberOfGroup" => {
                let r = arg(0);
                let in_fp = match s.item {
                    ItemRef::Pad { fp, .. } | ItemRef::FpGraphic { fp, .. } => {
                        wild_eq(&r, &b.footprints[fp as usize].reference)
                    }
                    _ => false,
                };
                if in_fp {
                    return Val::B(true);
                }
                Val::B(!b.groups.is_empty() && item_in_matching_group(b, s.item, &r))
            }
            "memberOfFootprint" => {
                let r = arg(0);
                Val::B(match s.item {
                    ItemRef::Pad { fp, .. } | ItemRef::FpGraphic { fp, .. } => wild_eq(&r, &b.footprints[fp as usize].reference),
                    _ => false,
                })
            }
            // A custom footprint field by name (`Reference` and `Value` are the footprint's own).
            "getField" => {
                let (ItemRef::Pad { fp, .. } | ItemRef::FpGraphic { fp, .. }) = s.item else { return Val::Null };
                let f = &b.footprints[fp as usize];
                let key = arg(0);
                match key.to_lowercase().as_str() {
                    "reference" => Val::S(f.reference.clone()),
                    "value" => Val::S(f.value.clone()),
                    _ => f.fields.iter().find(|x| wild_eq(&key, &x.name)).map_or(Val::Null, |x| Val::S(x.text.clone())),
                }
            }
            // KiCad's via predicates on the via type. `isMicroVia()` is not mapped: see `via_type`.
            "isBlindVia" | "isBuriedVia" | "isBlindBuriedVia" => {
                let kind = self.via_kind(s.item);
                Val::B(match name {
                    "isBlindVia" => kind == Some("Blind"),
                    "isBuriedVia" => kind == Some("Buried"),
                    _ => matches!(kind, Some("Blind" | "Buried")),
                })
            }
            "existsOnLayer" => {
                let l = arg(0);
                Val::B(self.layer.is_some_and(|x| wild_eq(&l, &x.name())))
            }
            // Length / topology functions are not evaluated (constraints they gate are not checked).
            _ => Val::B(false),
        }
    }

    fn eval(&self, e: &Expr) -> Val {
        self.eval_with(e, None)
    }

    fn eval_with(&self, e: &Expr, resolver: Option<&crate::Resolver>) -> Val {
        match e {
            Expr::Str(s) => Val::S(s.clone()),
            Expr::Num(n) => Val::N(*n),
            Expr::Bool(b) => Val::B(*b),
            Expr::Prop(t, n) => self.prop_with(*t, n, resolver),
            Expr::Call(t, n, args) => {
                let a: Vec<Val> = args.iter().map(|x| self.eval_with(x, resolver)).collect();
                self.call(*t, n, &a)
            }
            Expr::Not(x) => match self.eval_with(x, resolver) {
                Val::Unknown => Val::Unknown,
                v => Val::B(!v.truthy()),
            },
            Expr::Bin(l, op, r) => {
                if op == "&&" || op == "||" {
                    let (a, c) = (self.eval_with(l, resolver), self.eval_with(r, resolver));
                    let tri = |v: &Val| if *v == Val::Unknown { None } else { Some(v.truthy()) };
                    return match (op.as_str(), tri(&a), tri(&c)) {
                        ("&&", Some(false), _) | ("&&", _, Some(false)) => Val::B(false),
                        ("&&", Some(true), Some(true)) => Val::B(true),
                        ("||", Some(true), _) | ("||", _, Some(true)) => Val::B(true),
                        ("||", Some(false), Some(false)) => Val::B(false),
                        _ => Val::Unknown,
                    };
                }
                // `A.ComponentClass == 'pattern'` holds when one of the classes matches.
                if (op == "==" || op == "!=") && matches!(&**l, Expr::Prop(_, n) if n == "ComponentClass") {
                    return match (self.eval_with(l, resolver), self.eval_with(r, resolver)) {
                        (Val::Unknown, _) | (_, Val::Unknown) => Val::Unknown,
                        (Val::S(list), Val::S(pat)) => {
                            let hit = list.split(',').any(|c| wild_eq(&pat, c));
                            Val::B(if op == "==" { hit } else { !hit })
                        }
                        // No classes: neither equal nor different (as for any missing property).
                        _ => Val::B(false),
                    };
                }
                let (a, c) = (self.eval_with(l, resolver), self.eval_with(r, resolver));
                if a == Val::Unknown || c == Val::Unknown {
                    return Val::Unknown;
                }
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
                        let (Val::N(x), Val::N(y)) = (a, c) else { return Val::B(false) };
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

    /// Could the rule's condition be true with item `a` in role A (other side unknown)?
    pub fn could_be_a(&self, e: &Expr) -> bool {
        Ctx { b: self.b, a: self.a, bb: Some(self.a), layer: self.layer, cache: self.cache, maybe: Some('B') }.eval(e).truthy()
    }
    /// Could the rule's condition be true with item `a` in role B (other side unknown)?
    pub fn could_be_b(&self, e: &Expr) -> bool {
        self.eval_swapped(e).truthy()
    }

    /// Could the rule match item `a` paired with *some* other item (either role)?
    pub fn could_match(&self, e: &Expr) -> bool {
        let as_a = Ctx { b: self.b, a: self.a, bb: Some(self.a), layer: self.layer, cache: self.cache, maybe: Some('B') };
        let as_b = Ctx { b: self.b, a: self.a, bb: Some(self.a), layer: self.layer, cache: self.cache, maybe: Some('A') };
        // In the second evaluation `B` is our item: swap roles by evaluating with A unknown.
        let sw = Ctx { b: self.b, a: self.a, bb: Some(self.a), layer: self.layer, cache: self.cache, maybe: Some('A') };
        let _ = as_b;
        as_a.eval(e).truthy() || sw.eval_swapped(e).truthy()
    }

    fn eval_swapped(&self, e: &Expr) -> Val {
        // Treat references to B as our item and A as unknown.
        fn swap(e: &Expr) -> Expr {
            match e {
                Expr::Prop(t, n) => Expr::Prop(if *t == 'A' { 'B' } else if *t == 'B' { 'A' } else { *t }, n.clone()),
                Expr::Call(t, n, a) => Expr::Call(if *t == 'A' { 'B' } else if *t == 'B' { 'A' } else { *t }, n.clone(), a.iter().map(swap).collect()),
                Expr::Not(x) => Expr::Not(Box::new(swap(x))),
                Expr::Bin(l, o, r) => Expr::Bin(Box::new(swap(l)), o.clone(), Box::new(swap(r))),
                x => x.clone(),
            }
        }
        let c = Ctx { b: self.b, a: self.a, bb: Some(self.a), layer: self.layer, cache: self.cache, maybe: Some('B') };
        c.eval(&swap(e))
    }

    /// KiCad evaluates two-item conditions for (A,B) and then (B,A).
    pub fn matches(&self, e: &Expr) -> bool {
        self.matches_query(e, None)
    }

    /// Evaluate a query expression with an optional shared [`crate::Resolver`] for `Resolved_Clearance`.
    pub fn matches_query(&self, e: &Expr, resolver: Option<&crate::Resolver>) -> bool {
        if self.eval_with(e, resolver).truthy() {
            return true;
        }
        if let Some(bb) = self.bb {
            let sw = Ctx { b: self.b, a: bb, bb: Some(self.a), layer: self.layer, cache: self.cache, maybe: None };
            return sw.eval_with(e, resolver).truthy();
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{parse_rules, LayerSel, RuleKind};
    #[test]
    fn parses_corpus_conditions() {
        for c in [
            "A.intersectsArea('underFPGA') || A.intersectsArea('underDDR')",
            "A.inDiffPair('*')",
            "A.NetClass == 'zse_50r' ",
            "A.NetClass == 'DDR4_CMD' && A.fromTo('IC14-*','IC13-*' )",
            "(A.NetClass == '*diff*')&&(B.Type == 'Zone')&&(A.Layer == B.Layer)&&(A.NetName != '*USB*')",
            "!A.isPlated() && A.Pad_Type == 'SMD'",
        ] {
            Expr::parse(c).unwrap_or_else(|e| panic!("{c}: {e}"));
        }
        let r = parse_rules("(version 1)\n(rule \"x\" (layer outer) (constraint clearance (min 0.1mm)) (condition \"A.NetClass == 'a'\"))");
        assert_eq!(r.len(), 1);
        assert_eq!(r[0].constraint(&RuleKind::Clearance).unwrap().min, Some(100_000));
        assert_eq!(r[0].kind, RuleKind::Clearance);
        assert_eq!(r[0].values.0[0].0, LayerSel::Outer);
    }
    #[test]
    fn unparsed_condition_drops_only_its_rule_and_is_reported() {
        let src = "(version 1)\n(rule \"bad\" (constraint clearance (min 0.1mm)) (condition \"A.Parent == 'x'\"))\n(rule \"ok\" (constraint clearance (min 0.2mm)))";
        let (rules, errors) = crate::file::parse_rules_checked(src);
        assert_eq!(rules.len(), 1);
        assert_eq!(rules[0].name, "ok");
        assert_eq!(errors.len(), 1);
        assert!(errors[0].contains("\"bad\"") && errors[0].contains("unknown property 'A.Parent'"), "{}", errors[0]);
    }
    #[test]
    fn resolved_clearance_is_rejected_in_rule_conditions_and_does_not_recurse() {
        let src = "(version 1)\n(rule \"r\" (constraint clearance (min 0.3mm)) (condition \"A.Resolved_Clearance > 0.1mm\"))";
        let (rules, errors) = crate::file::parse_rules_checked(src);
        assert!(rules.is_empty(), "rule reading Resolved_Clearance must be dropped");
        assert_eq!(errors.len(), 1);
        assert!(errors[0].contains("unknown property 'A.Resolved_Clearance'"), "{}", errors[0]);

        let mut b = Board::default();
        b.custom_rules = src.into();
        let r = crate::Resolver::new(&b);
        let sub = Subject { item: ItemRef::Track(0), net: NetId::NONE, prims: &[] };
        assert_eq!(r.clearance_bound(&b, sub), b.rules.clearance.max(b.rules.min_clearance).max(b.rules.min_hole_clearance));

        // Query parser accepts Resolved_Clearance.
        assert!(Expr::parse_query_located("A.Resolved_Clearance > 0.1mm").is_ok());
    }

    #[test]
    fn bare_numbers_round_to_whole_nanometres_and_round_trip() {
        // 1.001 * 1_000_000.0 == 1000999.9999999999 in f64; must round to exact 1_001_000.
        assert_eq!(Expr::parse("A.Width > 1.001").unwrap(), Expr::Bin(Box::new(Expr::Prop('A', "Width".into())), ">".into(), Box::new(Expr::Num(1_001_000.0))));
        assert_eq!(Expr::parse("A.Width > 1.005").unwrap(), Expr::Bin(Box::new(Expr::Prop('A', "Width".into())), ">".into(), Box::new(Expr::Num(1_005_000.0))));
        // Parenthesized bare number goes through `unary`.
        assert_eq!(Expr::parse("(1.001)").unwrap(), Expr::Num(1_001_000.0));
        // Bare number compared to Area scales to whole nm².
        assert_eq!(Expr::parse("A.Area > 1.001").unwrap(), Expr::Bin(Box::new(Expr::Prop('A', "Area".into())), ">".into(), Box::new(Expr::Num(1_001_000_000_000.0))));

        // Strict boundary: a 1.001 mm track must NOT match `A.Width > 1.001`.
        let expr = Expr::parse("A.Width > 1.001").unwrap();
        let mut b = Board::default();
        let tr = Track {
            geom: TrackGeom::Segment { a: Point { x: 0, y: 0 }, b: Point { x: 1_000_000, y: 0 } },
            width: 1_001_000,
            layer: LayerId::F_CU,
            net: NetId::NONE,
            locked: false,
            uuid: "t-1".into(),
        };
        b.tracks.push(tr);
        let sub = Subject { item: ItemRef::Track(0), net: NetId::NONE, prims: &[] };
        let ctx = Ctx { b: &b, a: sub, bb: None, layer: Some(LayerId::F_CU), cache: None, maybe: None };
        assert!(!ctx.matches(&expr));

        // Round-trip through write_rules and parse_rules preserves 1.001mm (not 1000999.9999999999).
        let src = "(version 1)\n(rule \"r\" (constraint clearance (min 0.1mm)) (condition \"A.Width > 1.001\"))";
        let rules = parse_rules(src);
        let written = crate::write_rules(&crate::RuleSet(rules.clone(), crate::model::Layout::default()));
        assert!(written.contains("1.001mm"), "expected 1.001mm in:\n{written}");
        assert_eq!(parse_rules(&written), rules);
    }

    #[test]
    fn area_rejects_length_literals() {
        let err = Expr::parse_located("A.Area > 100mm").unwrap_err();
        assert_eq!(err.position, 9);
        assert!(err.message.contains("Area"), "{}", err.message);

        let err = Expr::parse_located("100mm < A.Area").unwrap_err();
        assert_eq!(err.position, 0);
        assert!(err.message.contains("Area"), "{}", err.message);

        // Area literals and bare numbers remain valid.
        assert!(Expr::parse("A.Area > 100mm2").is_ok());
        assert!(Expr::parse("A.Area > 100").is_ok());
    }

    #[test]
    fn member_of_group_matches_direct_and_nested_group_names() {
        let mut b = Board::default();
        let via_in_nested = Via {
            pos: Point { x: 0, y: 0 },
            size: 800_000,
            drill: 400_000,
            layers: (LayerId::F_CU, LayerId::B_CU),
            net: NetId::NONE,
            locked: false,
            unused: Default::default(),
            padstack: Default::default(),
            uuid: "via-1".into(),
            drill_info: Default::default(),
        };
        let via_ungrouped = Via {
            uuid: "via-2".into(),
            ..via_in_nested.clone()
        };
        b.vias.push(via_in_nested);
        b.vias.push(via_ungrouped);

        b.groups.push(ticad_model::group::Group {
            name: "inner_chain".into(),
            uuid: "grp-inner".into(),
            members: vec!["via-1".into()],
        });
        b.groups.push(ticad_model::group::Group {
            name: "stitch_GND_1".into(),
            uuid: "grp-outer".into(),
            members: vec!["grp-inner".into()],
        });

        let expr_wild = Expr::parse("A.memberOfGroup('stitch_*')").unwrap();
        let expr_inner = Expr::parse("A.memberOf('inner_chain')").unwrap();
        let expr_other = Expr::parse("A.memberOfGroup('other_*')").unwrap();

        let sub1 = Subject { item: ItemRef::Via(0), net: NetId::NONE, prims: &[] };
        let ctx1 = Ctx { b: &b, a: sub1, bb: None, layer: Some(LayerId::F_CU), cache: None, maybe: None };
        assert!(ctx1.matches(&expr_wild), "nested member should match outer group name");
        assert!(ctx1.matches(&expr_inner), "direct member should match inner group name");
        assert!(!ctx1.matches(&expr_other), "unrelated group name should not match");

        let sub2 = Subject { item: ItemRef::Via(1), net: NetId::NONE, prims: &[] };
        let ctx2 = Ctx { b: &b, a: sub2, bb: None, layer: Some(LayerId::F_CU), cache: None, maybe: None };
        assert!(!ctx2.matches(&expr_wild), "ungrouped via should not match");
    }

    #[test]
    fn member_of_group_matches_pad_and_graphic_in_grouped_footprint() {
        use ticad_model::board::{Attrs, Footprint, Graphic, GraphicGeom, Pad, PadKind, PadShape};
        use ticad_model::layer::LayerSet;
        use ticad_model::UnusedLayers;
        let mut b = Board::default();
        let pad = Pad {
            mask_paste: Default::default(),
            number: "1".into(),
            kind: PadKind::Smd,
            shape: PadShape::Rect,
            pos: Point { x: 0, y: 0 },
            angle: 0.0,
            size: (800_000, 600_000),
            drill: None,
            layers: LayerSet::single(LayerId::F_CU),
            net: NetId::NONE,
            clearance: None,
            mask_margin: None,
            unused: UnusedLayers::default(),
            padstack: Default::default(),
            zone_connect: None,
            thermal_gap: None,
            thermal_bridge_width: None,
            thermal_bridge_angle: None,
            pin_function: None,
            pin_type: None,
            pad_to_die: None,
            pad_to_die_delay: None,
            fab_property: Default::default(),
            uuid: "pad-1".into(),
        };
        let gfx = Graphic {
            geom: GraphicGeom::Poly(vec![Point { x: 0, y: 0 }, Point { x: 1_000_000, y: 0 }]),
            layer: LayerId::F_SILKS,
            width: 120_000,
            filled: false,
            net: NetId::NONE,
            uuid: "gfx-1".into(),
        };
        let fp = Footprint {
            barcodes: Vec::new(),
            overrides: Default::default(),
            mask_paste: Default::default(),
            zones: Vec::new(),
            heights: Default::default(),
            embed_orientation: None,
            sheet_path: String::new(),
            symbol_path: String::new(),
            lib_id: "Resistor_SMD:R_0603".into(),
            reference: "U1".into(),
            value: "10k".into(),
            pos: Point { x: 0, y: 0 },
            angle: 0.0,
            layer: LayerId::F_CU,
            locked: false,
            pads: vec![pad],
            graphics: vec![gfx],
            private_layers: Vec::new(),
            net_tie_groups: vec![],
            jumper_groups: vec![],
            attrs: Attrs::default(),
            description: String::new(),
            keywords: String::new(),
            datasheet: String::new(),
            fields: vec![],
            uuid: "fp-1".into(),
            component_class: vec![],
        };
        b.footprints.push(fp);

        b.groups.push(ticad_model::group::Group {
            name: "fp_group".into(),
            uuid: "grp-fp".into(),
            members: vec!["fp-1".into()],
        });

        let expr = Expr::parse("A.memberOfGroup('fp_group')").unwrap();
        let pad_sub = Subject { item: ItemRef::Pad { fp: 0, pad: 0 }, net: NetId::NONE, prims: &[] };
        let pad_ctx = Ctx { b: &b, a: pad_sub, bb: None, layer: Some(LayerId::F_CU), cache: None, maybe: None };
        assert!(pad_ctx.matches(&expr), "pad inside grouped footprint should match footprint's group");

        let gfx_sub = Subject { item: ItemRef::FpGraphic { fp: 0, idx: 0 }, net: NetId::NONE, prims: &[] };
        let gfx_ctx = Ctx { b: &b, a: gfx_sub, bb: None, layer: Some(LayerId::F_CU), cache: None, maybe: None };
        assert!(gfx_ctx.matches(&expr), "graphic inside grouped footprint should match footprint's group");
    }
}
