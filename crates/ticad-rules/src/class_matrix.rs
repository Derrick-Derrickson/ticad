//! The class-to-class clearance matrix as a view of the rules (REQ_RUL_030).
//!
//! A cell is a clearance rule whose scope names one net class on each side, and optionally one
//! object type on each side, with nothing else:
//!
//! ```text
//! (rule "clearance_Power_Default" (layer "F.Cu")
//!   (constraint clearance (min 0.3mm))
//!   (condition "A.NetClass == 'Power' && B.NetClass == 'Default'"))
//! ```
//!
//! The matrix keeps nothing of its own: [`cells`] reads the cells from the rules, so a rule
//! written by hand in this form shows in the matrix, and [`set_cell`] writes a cell by changing
//! the rule that holds it, or by adding one. A cell is keyed by its two classes, its pair of
//! object types and its layer. The two sides of a clearance are not ordered, so a key is stored
//! with its sides in a fixed order: by object type, then by class.

use std::collections::BTreeMap;

use ticad_model::{LayerId, Nm};

use crate::model::{LayerSel, LayerValues, MinOptMax, Rule, RuleKind, RuleSet, Severity};
use crate::scope::Expr;

/// An object type a cell can name (`A.Type`), in the order sides are sorted by.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ObjType {
    Track,
    Via,
    Pad,
    Zone,
}

impl ObjType {
    pub const ALL: [ObjType; 4] = [ObjType::Track, ObjType::Via, ObjType::Pad, ObjType::Zone];

    /// The name in a scope (`A.Type == 'Track'`).
    pub fn scope_name(self) -> &'static str {
        match self {
            ObjType::Track => "Track",
            ObjType::Via => "Via",
            ObjType::Pad => "Pad",
            ObjType::Zone => "Zone",
        }
    }

    pub fn from_scope_name(s: &str) -> Option<ObjType> {
        ObjType::ALL.into_iter().find(|t| t.scope_name().eq_ignore_ascii_case(s))
    }
}

/// The pair of object types a cell applies to: any objects, or one type on each side.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum PairType {
    Any,
    Pair(ObjType, ObjType),
}

impl PairType {
    /// Every pair type, `Any` first, then the type pairs in order.
    pub fn all() -> Vec<PairType> {
        let mut v = vec![PairType::Any];
        for (i, a) in ObjType::ALL.into_iter().enumerate() {
            for c in ObjType::ALL.into_iter().skip(i) {
                v.push(PairType::Pair(a, c));
            }
        }
        v
    }

    /// `any`, or the two types joined with `-` (`track-pad`).
    pub fn name(self) -> String {
        match self {
            PairType::Any => "any".into(),
            PairType::Pair(a, c) => format!("{}-{}", a.scope_name().to_lowercase(), c.scope_name().to_lowercase()),
        }
    }

    /// Reads [`PairType::name`]; the two types in either order.
    pub fn parse(s: &str) -> Option<PairType> {
        if s.eq_ignore_ascii_case("any") || s.is_empty() {
            return Some(PairType::Any);
        }
        let (a, c) = s.split_once(['-', '/'])?;
        let (a, c) = (ObjType::from_scope_name(a)?, ObjType::from_scope_name(c)?);
        Some(PairType::Pair(a.min(c), a.max(c)))
    }
}

/// A cell: the classes of the two sides, their object types and the layer (`None` for every
/// layer). `row` is the class of the first type of the pair (both are the same type for `Any`
/// and `track-track`). A rule entry for the outer or inner layers is not a matrix cell.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct CellKey {
    pub row: String,
    pub col: String,
    pub pair: PairType,
    pub layer: Option<LayerId>,
}

impl CellKey {
    /// The key with its sides in the stored order: for a pair of one type (or any type) the
    /// classes are sorted, since the cell is the same either way round.
    pub fn new(row: &str, col: &str, pair: PairType, layer: Option<LayerId>) -> CellKey {
        let symmetric = match pair {
            PairType::Any => true,
            PairType::Pair(a, c) => a == c,
        };
        let (row, col) = if symmetric && col < row { (col, row) } else { (row, col) };
        CellKey { row: row.to_owned(), col: col.to_owned(), pair, layer }
    }
}

/// A cell's value, the rule that holds it and that rule's place in the rule order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cell {
    pub clearance: Nm,
    pub rule: String,
    pub index: usize,
}

/// The `Side.Field == 'value'` terms of a condition joined with `&&`, or `None` when it has any
/// other kind of term.
fn terms(e: &Expr, out: &mut Vec<(char, String, String)>) -> Option<()> {
    match e {
        Expr::Bin(l, op, r) if op == "&&" => {
            terms(l, out)?;
            terms(r, out)
        }
        Expr::Bin(l, op, r) if op == "==" => {
            let (side, field, value) = match (&**l, &**r) {
                (Expr::Prop(s, f), Expr::Str(v)) | (Expr::Str(v), Expr::Prop(s, f)) => (*s, f.clone(), v.clone()),
                _ => return None,
            };
            out.push((side, field, value));
            Some(())
        }
        _ => None,
    }
}

/// The cell a rule's condition names, without its layer: `(class, type)` for each side.
fn sides(r: &Rule) -> Option<[(String, Option<ObjType>); 2]> {
    if r.kind != RuleKind::Clearance || !r.choices.is_empty() {
        return None;
    }
    let mut t = Vec::new();
    terms(r.condition.as_ref()?, &mut t)?;
    let mut side = [(None::<String>, None::<ObjType>), (None, None)];
    for (s, field, value) in t {
        let k = match s {
            'A' => 0,
            'B' => 1,
            _ => return None,
        };
        match field.as_str() {
            "NetClass" if side[k].0.is_none() => side[k].0 = Some(value),
            "Type" if side[k].1.is_none() => side[k].1 = Some(ObjType::from_scope_name(&value)?),
            _ => return None,
        }
    }
    let [(ca, ta), (cb, tb)] = side;
    if ta.is_some() != tb.is_some() {
        return None;
    }
    Some([(ca?, ta), (cb?, tb)])
}

/// The cell key of a rule's sides on `layer`.
fn key_of(s: &[(String, Option<ObjType>); 2], layer: Option<LayerId>) -> CellKey {
    let [(ca, ta), (cb, tb)] = s;
    match (ta, tb) {
        (Some(a), Some(c)) if c < a => CellKey::new(cb, ca, PairType::Pair(*c, *a), layer),
        (Some(a), Some(c)) => CellKey::new(ca, cb, PairType::Pair(*a, *c), layer),
        _ => CellKey::new(ca, cb, PairType::Any, layer),
    }
}

/// The cells the rules hold: each enabled clearance rule in the matrix form, one cell per layer
/// entry that sets a minimum. The last rule wins a cell, as the last matching rule wins in the
/// resolver.
pub fn cells(rs: &RuleSet) -> BTreeMap<CellKey, Cell> {
    let mut out = BTreeMap::new();
    for (index, r) in rs.iter().enumerate().filter(|(_, r)| r.enabled && r.severity != Severity::Ignore) {
        let Some(s) = sides(r) else { continue };
        for (layer, v) in &r.values.0 {
            if let (Some(layer), Some(min)) = (cell_layer(layer), v.min) {
                out.insert(key_of(&s, layer), Cell { clearance: min, rule: r.name.clone(), index });
            }
        }
    }
    out
}

/// The matrix cell that decides the clearance of `key`: of the cells that apply to it (its own,
/// and those for any pair type or for every layer), the one whose rule comes last, as the last
/// matching rule wins in the resolver. `None` when no matrix rule applies, so the net classes
/// decide.
pub fn resolved<'a>(cells: &'a BTreeMap<CellKey, Cell>, key: &CellKey) -> Option<&'a Cell> {
    let mut keys = vec![key.clone(), CellKey::new(&key.row, &key.col, PairType::Any, key.layer)];
    if key.layer.is_some() {
        keys.push(CellKey { layer: None, ..key.clone() });
        keys.push(CellKey::new(&key.row, &key.col, PairType::Any, None));
    }
    keys.iter().filter_map(|k| cells.get(k)).max_by_key(|c| c.index)
}

/// The scope of a cell, as the rule's condition.
pub fn condition_text(key: &CellKey) -> String {
    let mut s = format!("A.NetClass == '{}' && B.NetClass == '{}'", key.row, key.col);
    if let PairType::Pair(a, c) = key.pair {
        s += &format!(" && A.Type == '{}' && B.Type == '{}'", a.scope_name(), c.scope_name());
    }
    s
}

/// The layer of a matrix cell for a rule's layer entry: `Some(None)` for every layer,
/// `Some(Some(l))` for one layer, `None` for the outer or inner layers.
fn cell_layer(l: &LayerSel) -> Option<Option<LayerId>> {
    match l {
        LayerSel::Any => Some(None),
        LayerSel::One(id) => Some(Some(*id)),
        LayerSel::Outer | LayerSel::Inner => None,
    }
}

fn layer_part(l: Option<LayerId>) -> String {
    l.map_or_else(String::new, |id| format!("_{}", id.name().replace('.', "_")))
}

fn name_part(s: &str) -> String {
    s.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '_' }).collect()
}

/// Set a cell to `clearance`: the minimum of the last enabled rule that holds the cell is
/// changed, or, when no rule holds it, a rule in the matrix form is added at the end. Returns the
/// name of the rule written.
pub fn set_cell(rs: &mut RuleSet, key: &CellKey, clearance: Nm) -> Result<String, String> {
    if key.row.contains('\'') || key.col.contains('\'') {
        return Err(format!("a class name with a quote cannot be written in a scope: {} / {}", key.row, key.col));
    }
    for r in rs.0.iter_mut().rev() {
        if !r.enabled || r.severity == Severity::Ignore {
            continue;
        }
        let Some(s) = sides(r) else { continue };
        for (layer, v) in r.values.0.iter_mut() {
            if v.min.is_some() && cell_layer(layer).is_some_and(|l| key_of(&s, l) == *key) {
                v.min = Some(clearance);
                return Ok(r.name.clone());
            }
        }
    }
    let base = format!("clearance_{}_{}", name_part(&key.row), name_part(&key.col));
    let pair = match key.pair {
        PairType::Any => String::new(),
        p => format!("_{}", p.name().replace('-', "_")),
    };
    let mut name = format!("{base}{pair}{}", layer_part(key.layer));
    let mut n = 2;
    while rs.iter().any(|r| r.name == name) {
        name = format!("{base}{pair}{}_{n}", layer_part(key.layer));
        n += 1;
    }
    let condition = Expr::parse(&condition_text(key)).map_err(|e| format!("scope of {name}: {e}"))?;
    let priority = rs.len();
    rs.0.push(Rule {
        name: name.clone(),
        kind: RuleKind::Clearance,
        condition: Some(condition),
        values: LayerValues(vec![(key.layer.map_or(LayerSel::Any, LayerSel::One), MinOptMax { min: Some(clearance), ..Default::default() })]),
        choices: Vec::new(),
        message: None,
        severity: Severity::Error,
        enabled: true,
        priority,
    });
    Ok(name)
}
