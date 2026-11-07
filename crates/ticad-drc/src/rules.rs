//! KiCad custom design rules (`.kicad_dru`): parser, layer selectors and a condition-expression
//! evaluator covering the commonly used subset of KiCad's rule language.

use ticad_geom::prim::{gap, P};
use ticad_geom::{ItemRef, Prim};
use ticad_model::*;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct MinOptMax {
    pub min: Option<Nm>,
    pub opt: Option<Nm>,
    pub max: Option<Nm>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum LayerSel {
    Any,
    Outer,
    Inner,
    One(LayerId),
}

#[derive(Clone, Debug)]
pub struct Rule {
    pub name: String,
    pub layer: LayerSel,
    pub condition: Option<Expr>,
    /// constraint type -> values (clearance, track_width, hole_size, via_diameter, diff_pair_gap, ...)
    pub constraints: Vec<(String, MinOptMax)>,
}

impl Rule {
    pub fn constraint(&self, kind: &str) -> Option<&MinOptMax> {
        self.constraints.iter().find(|(k, _)| k == kind).map(|(_, v)| v)
    }
    pub fn layer_ok(&self, l: Option<LayerId>, b: &Board) -> bool {
        let Some(l) = l else { return true };
        match &self.layer {
            LayerSel::Any => true,
            LayerSel::Outer => l == LayerId::F_CU || l == LayerId::B_CU,
            LayerSel::Inner => l.is_copper() && l != LayerId::F_CU && l != LayerId::B_CU && b.copper_layers().contains(l),
            LayerSel::One(x) => *x == l,
        }
    }
}

fn parse_len(s: &str) -> Option<Nm> {
    if let Some(v) = s.strip_suffix("mm") {
        return parse_mm(v);
    }
    if let Some(v) = s.strip_suffix("mil") {
        return v.parse::<f64>().ok().map(|m| (m * 25_400.0).round() as Nm);
    }
    if let Some(v) = s.strip_suffix("in") {
        return v.parse::<f64>().ok().map(|m| (m * 25_400_000.0).round() as Nm);
    }
    if let Some(v) = s.strip_suffix("um") {
        return v.parse::<f64>().ok().map(|m| (m * 1000.0).round() as Nm);
    }
    parse_mm(s)
}

pub fn parse_rules(src: &str) -> Vec<Rule> {
    // A rules file is a sequence of top-level lists; wrap to parse as one expression.
    let Ok(root) = ticad_sexpr::parse(&format!("(rules {src})")) else { return Vec::new() };
    let mut out = Vec::new();
    for r in root.children("rule") {
        let name = r.arg(0).and_then(|a| a.as_str()).unwrap_or("").to_owned();
        let layer = match r.child_str("layer") {
            None => LayerSel::Any,
            Some("outer") => LayerSel::Outer,
            Some("inner") => LayerSel::Inner,
            Some(l) => LayerId::from_name(l).map_or(LayerSel::Any, LayerSel::One),
        };
        let condition = r.child_str("condition").and_then(|c| Expr::parse(c).ok());
        let mut constraints = Vec::new();
        for c in r.children("constraint") {
            let kind = c.arg(0).and_then(|a| a.as_str()).unwrap_or("").to_owned();
            let mut v = MinOptMax::default();
            for x in c.args().iter().skip(1) {
                let val = x.arg(0).and_then(|a| a.as_str()).and_then(parse_len);
                match x.head() {
                    Some("min") => v.min = val,
                    Some("opt") => v.opt = val,
                    Some("max") => v.max = val,
                    _ => {}
                }
            }
            constraints.push((kind, v));
        }
        out.push(Rule { name, layer, condition, constraints });
    }
    out
}

// ------------------------------------------------------------------ expressions

#[derive(Clone, Debug, PartialEq)]
pub enum Expr {
    Str(String),
    Num(f64),
    /// `A.Prop` / `B.Prop` / `AB.fn` target + property name
    Prop(char, String),
    Call(char, String, Vec<Expr>),
    Not(Box<Expr>),
    Bin(Box<Expr>, String, Box<Expr>),
}

#[derive(Clone, Debug, PartialEq)]
enum Tok {
    Str(String),
    Num(f64),
    Ident(String),
    Op(String),
    LParen,
    RParen,
    Comma,
}

fn lex(s: &str) -> Result<Vec<Tok>, String> {
    let c: Vec<char> = s.chars().collect();
    let mut i = 0;
    let mut out = Vec::new();
    while i < c.len() {
        let ch = c[i];
        if ch.is_whitespace() {
            i += 1;
        } else if ch == '\'' || ch == '"' {
            let q = ch;
            let mut j = i + 1;
            while j < c.len() && c[j] != q {
                j += 1;
            }
            out.push(Tok::Str(c[i + 1..j.min(c.len())].iter().collect()));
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
            while j < c.len() && (c[j].is_ascii_alphanumeric() || c[j] == '.') {
                j += 1;
            }
            let t: String = c[i..j].iter().collect();
            let v = parse_len(&t).map(|n| n as f64).or_else(|| t.parse().ok()).ok_or("bad number")?;
            out.push(Tok::Num(v));
            i = j;
        } else if ch.is_alphabetic() || ch == '_' {
            let mut j = i;
            while j < c.len() && (c[j].is_alphanumeric() || c[j] == '_' || c[j] == '.') {
                j += 1;
            }
            out.push(Tok::Ident(c[i..j].iter().collect()));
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
                return Err(format!("unexpected '{ch}'"));
            }
        }
    }
    Ok(out)
}

struct Parser {
    t: Vec<Tok>,
    i: usize,
}

impl Parser {
    fn peek(&self) -> Option<&Tok> {
        self.t.get(self.i)
    }
    fn next(&mut self) -> Option<Tok> {
        let t = self.t.get(self.i).cloned();
        self.i += 1;
        t
    }
    fn or(&mut self) -> Result<Expr, String> {
        let mut l = self.and()?;
        while self.peek() == Some(&Tok::Op("||".into())) {
            self.i += 1;
            l = Expr::Bin(Box::new(l), "||".into(), Box::new(self.and()?));
        }
        Ok(l)
    }
    fn and(&mut self) -> Result<Expr, String> {
        let mut l = self.cmp()?;
        while self.peek() == Some(&Tok::Op("&&".into())) {
            self.i += 1;
            l = Expr::Bin(Box::new(l), "&&".into(), Box::new(self.cmp()?));
        }
        Ok(l)
    }
    fn cmp(&mut self) -> Result<Expr, String> {
        let l = self.unary()?;
        if let Some(Tok::Op(op)) = self.peek().cloned() {
            if ["==", "!=", "<", ">", "<=", ">="].contains(&op.as_str()) {
                self.i += 1;
                return Ok(Expr::Bin(Box::new(l), op, Box::new(self.unary()?)));
            }
        }
        Ok(l)
    }
    fn unary(&mut self) -> Result<Expr, String> {
        match self.next() {
            Some(Tok::Op(o)) if o == "!" => Ok(Expr::Not(Box::new(self.unary()?))),
            Some(Tok::LParen) => {
                let e = self.or()?;
                if self.next() != Some(Tok::RParen) {
                    return Err("expected )".into());
                }
                Ok(e)
            }
            Some(Tok::Str(s)) => Ok(Expr::Str(s)),
            Some(Tok::Num(n)) => Ok(Expr::Num(n)),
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
                        return Err("expected ) after args".into());
                    }
                    Ok(Expr::Call(target, name, args))
                } else {
                    Ok(Expr::Prop(target, name))
                }
            }
            t => Err(format!("unexpected token {t:?}")),
        }
    }
}

impl Expr {
    pub fn parse(s: &str) -> Result<Expr, String> {
        let mut p = Parser { t: lex(s)?, i: 0 };
        let e = p.or()?;
        if p.i < p.t.len() {
            return Err("trailing tokens".into());
        }
        Ok(e)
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
    /// Per-run memo of (item, area pattern) -> intersects (owned by the caller, e.g. a
    /// `Resolver` for one DRC pass, so edits between runs can never see stale entries).
    pub cache: Option<&'a AreaCache>,
}

pub type AreaCache = std::sync::RwLock<std::collections::HashMap<(ItemRef, String), bool>>;

fn wild_eq(pat: &str, s: &str) -> bool {
    glob_match(&pat.to_lowercase(), &s.to_lowercase())
}

fn type_name(it: ItemRef) -> &'static str {
    match it {
        ItemRef::Track(_) => "Track",
        ItemRef::Via(_) => "Via",
        ItemRef::Pad { .. } => "Pad",
        ItemRef::ZoneFill { .. } => "Zone",
        ItemRef::Graphic(_) | ItemRef::FpGraphic { .. } => "Graphic",
    }
}

impl Ctx<'_> {
    fn subject(&self, t: char) -> Option<Subject<'_>> {
        match t {
            'A' => Some(self.a),
            'B' => self.bb,
            _ => Some(self.a),
        }
    }

    fn prop(&self, t: char, name: &str) -> Val {
        let Some(s) = self.subject(t) else { return Val::Null };
        let b = self.b;
        match name {
            "NetClass" => Val::S(b.netclass_for(s.net).map_or("Default".into(), |c| c.name.clone())),
            "NetName" => Val::S(b.net_name(s.net).to_owned()),
            "Type" => Val::S(type_name(s.item).into()),
            // KiCad's `Layer` is the item's own (primary) layer, not the layer being tested.
            "Layer" => Val::S(match s.item {
                ItemRef::Track(i) => b.tracks[i as usize].layer.name(),
                // Multi-layer items have no single layer in KiCad's expression system.
                ItemRef::Via(_) => return Val::Null,
                ItemRef::Pad { fp, .. } => b.footprints[fp as usize].layer.name(),
                ItemRef::ZoneFill { zone, .. } => {
                    let z = &b.zones[zone as usize];
                    // ZONE::GetLayer(): first layer of its set in layer-id order (F.Cu, B.Cu, In1..).
                    z.layers.iter().next().map_or(String::new(), |l| l.name())
                }
                ItemRef::Graphic(i) => b.graphics[i as usize].layer.name(),
                ItemRef::FpGraphic { fp, idx } => b.footprints[fp as usize].graphics[idx as usize].layer.name(),
            }),
            "Reference" => match s.item {
                ItemRef::Pad { fp, .. } | ItemRef::FpGraphic { fp, .. } => Val::S(b.footprints[fp as usize].reference.clone()),
                _ => Val::Null,
            },
            "Pad_Type" => match s.item {
                ItemRef::Pad { fp, pad } => Val::S(
                    match b.footprints[fp as usize].pads[pad as usize].kind {
                        PadKind::ThruHole => "Through-hole",
                        PadKind::Smd => "SMD",
                        PadKind::Connect => "Edge connector",
                        PadKind::NpThruHole => "NPTH, mechanical",
                    }
                    .into(),
                ),
                _ => Val::Null,
            },
            "Via_Type" => match s.item {
                ItemRef::Via(_) => Val::S("Through".into()),
                _ => Val::Null,
            },
            _ => Val::Null,
        }
    }

    fn call(&self, t: char, name: &str, args: &[Val]) -> Val {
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
                let key = (s.item, area.clone());
                let cacheable = !s.prims.is_empty() && !matches!(s.item, ItemRef::Track(u32::MAX));
                if let (true, Some(c)) = (cacheable, self.cache) {
                    if let Some(v) = c.read().unwrap().get(&key) {
                        return Val::B(*v);
                    }
                }
                let v = b.zones.iter().filter(|z| wild_eq(&area, &z.name)).any(|z| {
                    z.outline.iter().any(|ring| {
                        let poly = Prim::Poly { pts: ring.iter().map(|p| P::from(*p)).collect() };
                        s.prims.iter().any(|p| gap(p, &poly) <= 0.0)
                    })
                });
                if let (true, Some(c)) = (cacheable, self.cache) {
                    c.write().unwrap().insert(key, v);
                }
                Val::B(v)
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
            "hasNetclass" | "hasExactNetclass" => {
                let c = b.netclass_for(s.net).map_or("Default".to_owned(), |c| c.name.clone());
                Val::B(if name == "hasNetclass" { wild_eq(&arg(0), &c) } else { arg(0) == c })
            }
            "isPlated" => Val::B(matches!(s.item, ItemRef::Via(_)) || matches!(s.item, ItemRef::Pad { fp, pad } if b.footprints[fp as usize].pads[pad as usize].kind == PadKind::ThruHole)),
            "memberOf" | "memberOfGroup" | "memberOfFootprint" => {
                let r = arg(0);
                Val::B(match s.item {
                    ItemRef::Pad { fp, .. } | ItemRef::FpGraphic { fp, .. } => wild_eq(&r, &b.footprints[fp as usize].reference),
                    _ => false,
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
        match e {
            Expr::Str(s) => Val::S(s.clone()),
            Expr::Num(n) => Val::N(*n),
            Expr::Prop(t, n) => self.prop(*t, n),
            Expr::Call(t, n, args) => {
                let a: Vec<Val> = args.iter().map(|x| self.eval(x)).collect();
                self.call(*t, n, &a)
            }
            Expr::Not(x) => Val::B(!self.eval(x).truthy()),
            Expr::Bin(l, op, r) => {
                if op == "&&" {
                    return Val::B(self.eval(l).truthy() && self.eval(r).truthy());
                }
                if op == "||" {
                    return Val::B(self.eval(l).truthy() || self.eval(r).truthy());
                }
                let (a, c) = (self.eval(l), self.eval(r));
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

    /// KiCad evaluates two-item conditions for (A,B) and then (B,A).
    pub fn matches(&self, e: &Expr) -> bool {
        if self.eval(e).truthy() {
            return true;
        }
        if let Some(bb) = self.bb {
            let sw = Ctx { b: self.b, a: bb, bb: Some(self.a), layer: self.layer, cache: self.cache };
            return sw.eval(e).truthy();
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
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
        assert_eq!(r[0].constraint("clearance").unwrap().min, Some(100_000));
        assert_eq!(r[0].layer, LayerSel::Outer);
    }
}
