//! KiCad 9/10 layer ids (see KiCad `include/layer_ids.h`) and layer sets.

use crate::board::{Board, LayerDef};
use crate::ext;
use crate::units::Point;
use std::collections::BTreeMap;
use std::fmt;
use ticad_sexpr::Sexpr;

/// The front/back pairs a new board starts with.
pub const DEFAULT_PAIRS: [(u8, u8); 7] = [(0, 2), (1, 3), (5, 7), (9, 11), (13, 15), (31, 29), (35, 33)];

/// A board layer, numbered exactly as KiCad's `PCB_LAYER_ID`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct LayerId(pub u8);

impl LayerId {
    pub const F_CU: LayerId = LayerId(0);
    pub const B_CU: LayerId = LayerId(2);
    pub const F_MASK: LayerId = LayerId(1);
    pub const B_MASK: LayerId = LayerId(3);
    pub const F_SILKS: LayerId = LayerId(5);
    pub const B_SILKS: LayerId = LayerId(7);
    pub const F_ADHES: LayerId = LayerId(9);
    pub const B_ADHES: LayerId = LayerId(11);
    pub const F_PASTE: LayerId = LayerId(13);
    pub const B_PASTE: LayerId = LayerId(15);
    pub const DWGS_USER: LayerId = LayerId(17);
    pub const CMTS_USER: LayerId = LayerId(19);
    pub const ECO1_USER: LayerId = LayerId(21);
    pub const ECO2_USER: LayerId = LayerId(23);
    pub const EDGE_CUTS: LayerId = LayerId(25);
    pub const MARGIN: LayerId = LayerId(27);
    pub const B_CRTYD: LayerId = LayerId(29);
    pub const F_CRTYD: LayerId = LayerId(31);
    pub const B_FAB: LayerId = LayerId(33);
    pub const F_FAB: LayerId = LayerId(35);
    pub const RESCUE: LayerId = LayerId(37);

    pub fn inner(n: u8) -> LayerId {
        LayerId(2 + 2 * n)
    }
    pub fn user(n: u8) -> LayerId {
        LayerId(37 + 2 * n)
    }
    pub fn is_copper(self) -> bool {
        self.0 % 2 == 0 && self.0 <= 62
    }
    pub fn is_front(self) -> bool {
        matches!(self, Self::F_CU | Self::F_MASK | Self::F_SILKS | Self::F_ADHES | Self::F_PASTE | Self::F_CRTYD | Self::F_FAB)
    }
    pub fn is_back(self) -> bool {
        matches!(self, Self::B_CU | Self::B_MASK | Self::B_SILKS | Self::B_ADHES | Self::B_PASTE | Self::B_CRTYD | Self::B_FAB)
    }
    /// Mirror front<->back (used when a footprint is flipped). Inner copper maps by the
    /// caller, since it depends on the copper layer count.
    pub fn flipped(self) -> LayerId {
        for (a, b) in DEFAULT_PAIRS {
            if self.0 == a {
                return LayerId(b);
            }
            if self.0 == b {
                return LayerId(a);
            }
        }
        self
    }

    /// Canonical file name ("F.Cu", "In3.Cu", "User.2", ...).
    pub fn name(self) -> String {
        match self.0 {
            0 => "F.Cu".into(),
            2 => "B.Cu".into(),
            n if n % 2 == 0 && n <= 62 => format!("In{}.Cu", n / 2 - 1),
            1 => "F.Mask".into(),
            3 => "B.Mask".into(),
            5 => "F.SilkS".into(),
            7 => "B.SilkS".into(),
            9 => "F.Adhes".into(),
            11 => "B.Adhes".into(),
            13 => "F.Paste".into(),
            15 => "B.Paste".into(),
            17 => "Dwgs.User".into(),
            19 => "Cmts.User".into(),
            21 => "Eco1.User".into(),
            23 => "Eco2.User".into(),
            25 => "Edge.Cuts".into(),
            27 => "Margin".into(),
            29 => "B.CrtYd".into(),
            31 => "F.CrtYd".into(),
            33 => "B.Fab".into(),
            35 => "F.Fab".into(),
            37 => "Rescue".into(),
            n => format!("User.{}", (n - 37) / 2),
        }
    }

    /// Parse a canonical name, also accepting KiCad's long-form aliases.
    pub fn from_name(s: &str) -> Option<LayerId> {
        Some(match s {
            "F.Cu" => Self::F_CU,
            "B.Cu" => Self::B_CU,
            "F.Mask" => Self::F_MASK,
            "B.Mask" => Self::B_MASK,
            "F.SilkS" | "F.Silkscreen" => Self::F_SILKS,
            "B.SilkS" | "B.Silkscreen" => Self::B_SILKS,
            "F.Adhes" | "F.Adhesive" => Self::F_ADHES,
            "B.Adhes" | "B.Adhesive" => Self::B_ADHES,
            "F.Paste" => Self::F_PASTE,
            "B.Paste" => Self::B_PASTE,
            "Dwgs.User" | "User.Drawings" => Self::DWGS_USER,
            "Cmts.User" | "User.Comments" => Self::CMTS_USER,
            "Eco1.User" | "User.Eco1" => Self::ECO1_USER,
            "Eco2.User" | "User.Eco2" => Self::ECO2_USER,
            "Edge.Cuts" => Self::EDGE_CUTS,
            "Margin" => Self::MARGIN,
            "B.CrtYd" | "B.Courtyard" => Self::B_CRTYD,
            "F.CrtYd" | "F.Courtyard" => Self::F_CRTYD,
            "B.Fab" => Self::B_FAB,
            "F.Fab" => Self::F_FAB,
            "Rescue" => Self::RESCUE,
            _ => {
                if let Some(n) = s.strip_prefix("In").and_then(|r| r.strip_suffix(".Cu")) {
                    let n: u8 = n.parse().ok()?;
                    if (1..=30).contains(&n) {
                        return Some(Self::inner(n));
                    }
                    return None;
                }
                if let Some(n) = s.strip_prefix("User.") {
                    let n: u8 = n.parse().ok()?;
                    if n >= 1 && 37 + 2 * (n as u16) < 128 {
                        return Some(Self::user(n));
                    }
                }
                return None;
            }
        })
    }
}

impl fmt::Display for LayerId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.name())
    }
}

/// Movable origins. The absolute origin is [`Origins::ABSOLUTE`], a constant: no field holds it and
/// no operation moves it, so stored coordinates never change when the others are set.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Origins {
    pub grid: Point,
    pub aux: Point,
    pub drill: Point,
}

impl Origins {
    pub const ABSOLUTE: Point = Point { x: 0, y: 0 };
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LayerError {
    NameInUse(String),
    NoFreeLayer,
    Unknown(String),
}

impl fmt::Display for LayerError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            LayerError::NameInUse(n) => write!(f, "layer name \"{n}\" is in use"),
            LayerError::NoFreeLayer => f.write_str("no free user layer"),
            LayerError::Unknown(n) => write!(f, "unknown layer \"{n}\""),
        }
    }
}

impl std::error::Error for LayerError {}

impl Board {
    fn layer_def(&self, id: LayerId) -> Option<&LayerDef> {
        self.layers.iter().find(|d| d.id == id)
    }

    /// Name of a layer for replies and outputs: the user name if set.
    pub fn layer_name(&self, id: LayerId) -> String {
        self.layer_def(id).map_or_else(|| id.name(), LayerDef::name)
    }

    /// Find a layer by user name or canonical name.
    pub fn layer_by_name(&self, name: &str) -> Option<LayerId> {
        self.layers.iter().find(|d| d.user_name.as_deref() == Some(name)).map(|d| d.id).or_else(|| LayerId::from_name(name))
    }

    /// Give a layer a user name (empty clears it).
    pub fn set_layer_name(&mut self, id: LayerId, name: &str) -> Result<(), LayerError> {
        if !name.is_empty() && self.layer_by_name(name).is_some_and(|l| l != id) {
            return Err(LayerError::NameInUse(name.to_owned()));
        }
        let user_name = (!name.is_empty()).then(|| name.to_owned());
        match self.layers.iter_mut().find(|d| d.id == id) {
            Some(d) => d.user_name = user_name,
            None => self.layers.push(LayerDef { id, kind: "user".into(), user_name, function: None }),
        }
        Ok(())
    }

    /// Add the next free user (mechanical) layer with a name and a function.
    pub fn add_user_layer(&mut self, name: &str, function: &str) -> Result<LayerId, LayerError> {
        let id = (1u8..).map(LayerId::user).take_while(|l| l.0 < 128).find(|l| self.layer_def(*l).is_none()).ok_or(LayerError::NoFreeLayer)?;
        self.set_layer_name(id, name)?;
        self.layers.iter_mut().find(|d| d.id == id).unwrap().function = Some(function.to_owned());
        Ok(id)
    }

    pub fn set_layer_function(&mut self, id: LayerId, function: &str) -> Result<(), LayerError> {
        let d = self.layers.iter_mut().find(|d| d.id == id).ok_or_else(|| LayerError::Unknown(id.name()))?;
        d.function = Some(function.to_owned());
        Ok(())
    }

    /// Pair two layers (replacing any pair either was in).
    pub fn set_layer_pair(&mut self, a: LayerId, b: LayerId) {
        self.layer_pairs.retain(|&(x, y)| x != a && x != b && y != a && y != b);
        self.layer_pairs.push((a, b));
    }

    /// The layer a given one swaps with when a footprint is flipped.
    pub fn flipped(&self, l: LayerId) -> LayerId {
        self.layer_pairs.iter().find_map(|&(a, b)| if a == l { Some(b) } else if b == l { Some(a) } else { None }).unwrap_or(l)
    }
}

fn layer_value(d: &LayerDef) -> ext::Value {
    let mut m = BTreeMap::new();
    m.insert("id".to_string(), ext::Value::Int(d.id.0 as i64));
    m.insert("kind".to_string(), ext::Value::Str(d.kind.clone()));
    if let Some(n) = &d.user_name {
        m.insert("name".to_string(), ext::Value::Str(n.clone()));
    }
    if let Some(f) = &d.function {
        m.insert("function".to_string(), ext::Value::Str(f.clone()));
    }
    ext::Value::Map(m)
}

/// Write the user layers, layer pairs and movable origins as extension properties on the
/// `kicad_pcb` node. KiCad's own layer numbering and `(layers)` list are untouched.
pub fn write_ext(b: &Board, root: &mut Sexpr) -> Result<(), ext::ExtError> {
    let defs = b.layers.iter().filter(|d| d.function.is_some() || d.user_name.is_some() || d.id.0 >= 37).map(layer_value).collect();
    ext::set_value(root, "layers", &ext::Value::List(defs))?;
    let pairs = b.layer_pairs.iter().map(|&(x, y)| ext::Value::List(vec![ext::Value::Int(x.0 as i64), ext::Value::Int(y.0 as i64)])).collect();
    ext::set_value(root, "layer_pairs", &ext::Value::List(pairs))?;
    let pt = |p: Point| ext::Value::List(vec![ext::Value::Length(p.x), ext::Value::Length(p.y)]);
    let mut o = BTreeMap::new();
    o.insert("grid".to_string(), pt(b.origins.grid));
    o.insert("aux".to_string(), pt(b.origins.aux));
    o.insert("drill".to_string(), pt(b.origins.drill));
    ext::set_value(root, "origins", &ext::Value::Map(o))
}

/// Read what [`write_ext`] wrote; absent properties leave the defaults.
pub fn read_ext(b: &mut Board, root: &Sexpr) {
    use ext::Value;
    if let Some(Value::List(defs)) = ext::get_value(root, "layers") {
        for d in defs {
            let Value::Map(m) = d else { continue };
            let Some(Value::Int(id)) = m.get("id") else { continue };
            if !(0..128).contains(id) {
                continue;
            }
            let id = LayerId(*id as u8);
            let s = |k: &str| match m.get(k) {
                Some(Value::Str(s)) => Some(s.clone()),
                _ => None,
            };
            let (user_name, function) = (s("name"), s("function"));
            match b.layers.iter_mut().find(|l| l.id == id) {
                Some(l) => {
                    l.user_name = user_name.or(l.user_name.take());
                    l.function = function;
                }
                None => b.layers.push(LayerDef { id, kind: s("kind").unwrap_or_else(|| "user".into()), user_name, function }),
            }
        }
    }
    if let Some(Value::List(pairs)) = ext::get_value(root, "layer_pairs") {
        b.layer_pairs = pairs
            .iter()
            .filter_map(|p| match p {
                Value::List(v) => match v.as_slice() {
                    [Value::Int(x), Value::Int(y)] if (0..128).contains(x) && (0..128).contains(y) => Some((LayerId(*x as u8), LayerId(*y as u8))),
                    _ => None,
                },
                _ => None,
            })
            .collect();
    }
    if let Some(Value::Map(o)) = ext::get_value(root, "origins") {
        let pt = |k: &str| match o.get(k) {
            Some(Value::List(v)) => match v.as_slice() {
                [Value::Length(x), Value::Length(y)] => Point { x: *x, y: *y },
                _ => Point::default(),
            },
            _ => Point::default(),
        };
        b.origins = Origins { grid: pt("grid"), aux: pt("aux"), drill: pt("drill") };
    }
}

/// Set of layers (bit i = LayerId(i)).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct LayerSet(pub u128);

impl LayerSet {
    pub const EMPTY: LayerSet = LayerSet(0);
    pub fn all_copper() -> LayerSet {
        let mut s = LayerSet::EMPTY;
        for i in (0..=62).step_by(2) {
            s.insert(LayerId(i));
        }
        s
    }
    pub fn single(l: LayerId) -> LayerSet {
        LayerSet(1u128 << l.0)
    }
    pub fn insert(&mut self, l: LayerId) {
        self.0 |= 1u128 << l.0;
    }
    pub fn remove(&mut self, l: LayerId) {
        self.0 &= !(1u128 << l.0);
    }
    pub fn contains(&self, l: LayerId) -> bool {
        self.0 & (1u128 << l.0) != 0
    }
    pub fn is_empty(&self) -> bool {
        self.0 == 0
    }
    pub fn intersect(&self, o: LayerSet) -> LayerSet {
        LayerSet(self.0 & o.0)
    }
    pub fn union(&self, o: LayerSet) -> LayerSet {
        LayerSet(self.0 | o.0)
    }
    pub fn copper(&self) -> LayerSet {
        self.intersect(Self::all_copper())
    }
    pub fn iter(&self) -> impl Iterator<Item = LayerId> + '_ {
        (0u8..128).filter(|&i| self.0 & (1u128 << i) != 0).map(LayerId)
    }
    /// Add a layer spec as written in pad/zone `(layers ...)`, expanding wildcards.
    /// `copper` is the board's copper layer set (for `*.Cu`).
    pub fn add_spec(&mut self, spec: &str, copper: LayerSet) {
        match spec {
            "*.Cu" => *self = self.union(copper),
            "F&B.Cu" => {
                self.insert(LayerId::F_CU);
                self.insert(LayerId::B_CU);
            }
            "*.Mask" => {
                self.insert(LayerId::F_MASK);
                self.insert(LayerId::B_MASK);
            }
            "*.Paste" => {
                self.insert(LayerId::F_PASTE);
                self.insert(LayerId::B_PASTE);
            }
            "*.SilkS" => {
                self.insert(LayerId::F_SILKS);
                self.insert(LayerId::B_SILKS);
            }
            "*.Adhes" => {
                self.insert(LayerId::F_ADHES);
                self.insert(LayerId::B_ADHES);
            }
            "*.CrtYd" => {
                self.insert(LayerId::F_CRTYD);
                self.insert(LayerId::B_CRTYD);
            }
            "*.Fab" => {
                self.insert(LayerId::F_FAB);
                self.insert(LayerId::B_FAB);
            }
            "*.In.Cu" => {
                let mut inner = copper;
                inner.remove(LayerId::F_CU);
                inner.remove(LayerId::B_CU);
                *self = self.union(inner);
            }
            _ => {
                if let Some(l) = LayerId::from_name(spec) {
                    self.insert(l);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn names_round_trip() {
        for i in (0u8..128).filter(|i| i % 2 == 1 || *i <= 62) {
            let l = LayerId(i);
            assert_eq!(LayerId::from_name(&l.name()), Some(l), "{}", l.name());
        }
    }
}
