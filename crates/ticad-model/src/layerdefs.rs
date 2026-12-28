//! Board layer definitions: user names, user layers with a function, front/back pairs as data,
//! the movable origins, and their reading and writing.
//!
//! Storage: the user name of a layer lives only in KiCad's `(layers (N "X" user "Name"))`
//! entry, and the grid and auxiliary origins in `(setup (grid_origin ..) (aux_axis_origin ..))`.
//! The `ticad:layers` (function by layer id), `ticad:layer_pairs` and `ticad:origins` (drill
//! origin) extension properties carry only what KiCad has no node for.

use crate::board::{Board, LayerDef};
use crate::ext::{self, Value};
use crate::layer::LayerId;
use crate::units::{fmt_mm, parse_mm, Point};
use std::collections::BTreeMap;
use std::fmt;
use ticad_sexpr::Sexpr;

/// The function of a Review Markup layer (REQ_RUL_202). Such a layer is not manufacturing data:
/// no output generator plots it.
pub const REVIEW_MARKUP_FUNCTION: &str = "review_markup";

/// The front/back pairs a new board starts with.
pub const DEFAULT_PAIRS: [(u8, u8); 7] = [(0, 2), (1, 3), (5, 7), (9, 11), (13, 15), (31, 29), (35, 33)];

/// Front/back layer pairs. `Default` seeds [`DEFAULT_PAIRS`], so every board has them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LayerPairs(pub Vec<(LayerId, LayerId)>);

impl LayerPairs {
    /// The layer paired with `l`, or `l` itself when it has no pair.
    pub fn partner(&self, l: LayerId) -> LayerId {
        self.0.iter().find_map(|&(a, b)| if a == l { Some(b) } else if b == l { Some(a) } else { None }).unwrap_or(l)
    }
}

impl Default for LayerPairs {
    fn default() -> Self {
        LayerPairs(DEFAULT_PAIRS.iter().map(|&(a, b)| (LayerId(a), LayerId(b))).collect())
    }
}

/// A named copper layer pair for quick via toggling during routing (REQ_RTE_021).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NamedLayerPair {
    pub name: String,
    pub a: LayerId,
    pub b: LayerId,
}

/// Named routing layer pairs and the currently active pair name (REQ_RTE_021).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RouteLayerPairs {
    pub pairs: Vec<NamedLayerPair>,
    pub active: Option<String>,
}

impl RouteLayerPairs {
    /// Define or update a named layer pair. Refuses empty names or pairing a layer with itself.
    pub fn define(&mut self, name: &str, a: LayerId, b: LayerId) -> Result<(), String> {
        let name = name.trim();
        if name.is_empty() {
            return Err("layer pair name must not be empty".into());
        }
        if a == b {
            return Err(format!("layer \"{}\" cannot be paired with itself", a.name()));
        }
        if let Some(existing) = self.pairs.iter_mut().find(|p| p.name == name) {
            existing.a = a;
            existing.b = b;
        } else {
            self.pairs.push(NamedLayerPair { name: name.to_owned(), a, b });
        }
        Ok(())
    }

    /// Look up a named pair.
    pub fn get(&self, name: &str) -> Option<&NamedLayerPair> {
        self.pairs.iter().find(|p| p.name == name)
    }

    /// Activate a defined named pair.
    pub fn use_pair(&mut self, name: &str) -> Result<(LayerId, LayerId), String> {
        let name = name.trim();
        let Some(p) = self.pairs.iter().find(|p| p.name == name) else {
            let known: Vec<&str> = self.pairs.iter().map(|p| p.name.as_str()).collect();
            let avail = if known.is_empty() { "none".to_owned() } else { known.join(", ") };
            return Err(format!("unknown layer pair '{name}' (defined: {avail})"));
        };
        let layers = (p.a, p.b);
        self.active = Some(name.to_owned());
        Ok(layers)
    }

    /// Clear the active layer pair.
    pub fn clear_active(&mut self) {
        self.active = None;
    }

    /// The currently active named layer pair, if any.
    pub fn active_pair(&self) -> Option<&NamedLayerPair> {
        let name = self.active.as_deref()?;
        self.get(name)
    }

    /// If a pair is active, return the target layer to toggle to from `current`.
    pub fn toggle_target(&self, current: LayerId) -> Option<LayerId> {
        let p = self.active_pair()?;
        Some(if current == p.a { p.b } else { p.a })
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
    /// A layer cannot be paired with itself.
    SelfPair(String),
}

impl fmt::Display for LayerError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            LayerError::NameInUse(n) => write!(f, "layer name \"{n}\" is in use"),
            LayerError::NoFreeLayer => f.write_str("no free user layer"),
            LayerError::Unknown(n) => write!(f, "unknown layer \"{n}\""),
            LayerError::SelfPair(n) => write!(f, "layer \"{n}\" cannot be paired with itself"),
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

    /// Whether `id` is a Review Markup layer. It is decided by the layer's function, not its
    /// name, and only a user layer can be one, so no copper or technical layer is ever left out
    /// of the outputs.
    pub fn is_review_markup(&self, id: LayerId) -> bool {
        id.0 > LayerId::RESCUE.0 && !id.is_copper() && self.layer_def(id).is_some_and(|d| d.function.as_deref() == Some(REVIEW_MARKUP_FUNCTION))
    }

    /// The Review Markup layer that markup is drawn on, if the board has one.
    pub fn review_markup_layer(&self) -> Option<LayerId> {
        self.layers.iter().map(|d| d.id).find(|&id| self.is_review_markup(id))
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
    pub fn set_layer_pair(&mut self, a: LayerId, b: LayerId) -> Result<(), LayerError> {
        if a == b {
            return Err(LayerError::SelfPair(a.name()));
        }
        self.layer_pairs.0.retain(|&(x, y)| x != a && x != b && y != a && y != b);
        self.layer_pairs.0.push((a, b));
        Ok(())
    }

    /// The layer a given one swaps with when a footprint is flipped.
    pub fn flipped(&self, l: LayerId) -> LayerId {
        self.layer_pairs.partner(l)
    }
}

/// True if the layer definitions, pairs or origins differ, so a save must rewrite them.
pub fn changed(a: &Board, b: &Board) -> bool {
    a.layers != b.layers
        || a.layer_pairs != b.layer_pairs
        || a.origins != b.origins
        || a.route_layer_pairs != b.route_layer_pairs
}

fn mm_pair(n: Option<&Sexpr>) -> Option<Point> {
    let n = n?;
    Some(Point { x: parse_mm(n.arg(0)?.as_str()?)?, y: parse_mm(n.arg(1)?.as_str()?)? })
}

fn set_child(parent: &mut Sexpr, head: &str, node: Sexpr) {
    let Some(items) = parent.as_list_mut() else { return };
    match items.iter().position(|c| c.is(head)) {
        Some(i) => items[i] = node,
        None => items.push(node),
    }
}

fn point_node(head: &str, p: Point) -> Sexpr {
    Sexpr::list(vec![Sexpr::atom(head), Sexpr::atom(fmt_mm(p.x)), Sexpr::atom(fmt_mm(p.y))])
}

/// Read the layer extras into `b`, whose `layers` already hold KiCad's `(layers)` entries
/// (including user names). Absent data leaves the defaults.
pub fn read(b: &mut Board, root: &Sexpr) {
    if let Some(setup) = root.child("setup") {
        if let Some(p) = mm_pair(setup.child("grid_origin")) {
            b.origins.grid = p;
        }
        if let Some(p) = mm_pair(setup.child("aux_axis_origin")) {
            b.origins.aux = p;
        }
    }
    if let Some(Value::List(defs)) = ext::get_value(root, "layers") {
        for d in defs {
            let Value::Map(m) = d else { continue };
            if let (Some(Value::Int(id)), Some(Value::Str(f))) = (m.get("id"), m.get("function"))
                && let Some(l) = b.layers.iter_mut().find(|l| l.id.0 as i64 == *id) {
                    l.function = Some(f.clone());
                }
        }
    }
    if let Some(Value::List(pairs)) = ext::get_value(root, "layer_pairs") {
        b.layer_pairs = LayerPairs(
            pairs
                .iter()
                .filter_map(|p| match p {
                    Value::List(v) => match v.as_slice() {
                        [Value::Int(x), Value::Int(y)] if (0..128).contains(x) && (0..128).contains(y) && x != y => Some((LayerId(*x as u8), LayerId(*y as u8))),
                        _ => None,
                    },
                    _ => None,
                })
                .collect(),
        );
    }
    if let Some(Value::Map(o)) = ext::get_value(root, "origins")
        && let Some(Value::List(v)) = o.get("drill")
            && let [Value::Length(x), Value::Length(y)] = v.as_slice() {
                b.origins.drill = Point { x: *x, y: *y };
            }
    if let Some(Value::Map(rp)) = ext::get_value(root, "route_layer_pairs") {
        let mut pairs = Vec::new();
        if let Some(Value::List(items)) = rp.get("pairs") {
            for item in items {
                let Value::Map(m) = item else { continue };
                if let (Some(Value::Str(name)), Some(Value::Int(a)), Some(Value::Int(c))) =
                    (m.get("name"), m.get("a"), m.get("b"))
                    && (0..128).contains(a)
                    && (0..128).contains(c)
                    && a != c
                {
                    pairs.push(NamedLayerPair {
                        name: name.clone(),
                        a: LayerId(*a as u8),
                        b: LayerId(*c as u8),
                    });
                }
            }
        }
        let active = match rp.get("active") {
            Some(Value::Str(name)) if pairs.iter().any(|p| p.name == *name) => Some(name.clone()),
            _ => None,
        };
        b.route_layer_pairs = RouteLayerPairs { pairs, active };
    }
}

/// The rank of a layer in KiCad's `(layers)` table: the copper layers from front to back, then
/// the technical layers in KiCad's own order, then the user layers.
fn file_order_key(id: LayerId) -> u16 {
    const TECH: [LayerId; 18] = [
        LayerId::F_ADHES,
        LayerId::B_ADHES,
        LayerId::F_PASTE,
        LayerId::B_PASTE,
        LayerId::F_SILKS,
        LayerId::B_SILKS,
        LayerId::F_MASK,
        LayerId::B_MASK,
        LayerId::DWGS_USER,
        LayerId::CMTS_USER,
        LayerId::ECO1_USER,
        LayerId::ECO2_USER,
        LayerId::EDGE_CUTS,
        LayerId::MARGIN,
        LayerId::F_CRTYD,
        LayerId::B_CRTYD,
        LayerId::F_FAB,
        LayerId::B_FAB,
    ];
    if id == LayerId::F_CU {
        0
    } else if id == LayerId::B_CU {
        100
    } else if id.is_copper() {
        u16::from(id.0)
    } else if let Some(i) = TECH.iter().position(|&t| t == id) {
        200 + i as u16
    } else {
        300 + u16::from(id.0)
    }
}

/// Write the layer definitions into `root` (the `kicad_pcb` node): user names and new layers in
/// `(layers)`, the grid and auxiliary origins in `(setup)`, and function, pairs and drill origin
/// as extension properties. KiCad's own layer numbering is untouched.
pub fn write(b: &Board, root: &mut Sexpr) -> Result<(), ext::ExtError> {
    if root.child("layers").is_none()
        && let Some(items) = root.as_list_mut() {
            items.push(Sexpr::list(vec![Sexpr::atom("layers")]));
        }
    if let Some(ls) = root.child_mut("layers").and_then(Sexpr::as_list_mut) {
        ls.retain(|e| {
            let Some(name) = e.arg(0).and_then(Sexpr::as_str) else {
                return true;
            };
            match LayerId::from_name(name) {
                Some(id) => b.layers.iter().any(|d| d.id == id),
                None => true,
            }
        });
        for d in &b.layers {
            let canon = d.id.name();
            let at = ls.iter().position(|e| e.arg(0).and_then(Sexpr::as_str) == Some(canon.as_str()));
            match at {
                Some(i) => {
                    if let Some(e) = ls[i].as_list_mut() {
                        if e.len() >= 3 {
                            e[2] = Sexpr::atom(d.kind.clone());
                        }
                        e.truncate(3);
                        if let Some(n) = d.user_name.as_deref().filter(|n| !n.is_empty()) {
                            e.push(Sexpr::string(n));
                        }
                    }
                }
                None => {
                    let mut e = vec![Sexpr::atom(d.id.0.to_string()), Sexpr::string(canon), Sexpr::atom(d.kind.clone())];
                    if let Some(n) = d.user_name.as_deref().filter(|n| !n.is_empty()) {
                        e.push(Sexpr::string(n));
                    }
                    // In KiCad's order, which KiCad needs: it counts the copper layers as the
                    // run of them that opens the table.
                    let key = file_order_key(d.id);
                    let entry_key = |e: &Sexpr| e.arg(0).and_then(Sexpr::as_str).and_then(LayerId::from_name).map(file_order_key);
                    let pos = ls.iter().rposition(|e| entry_key(e).is_some_and(|k| k <= key)).map_or_else(
                        || ls.iter().position(|e| entry_key(e).is_some()).unwrap_or(ls.len()),
                        |i| i + 1,
                    );
                    ls.insert(pos.max(1), Sexpr::list(e));
                }
            }
        }
    }
    if root.child("setup").is_none()
        && let Some(items) = root.as_list_mut() {
            items.push(Sexpr::list(vec![Sexpr::atom("setup")]));
        }
    if let Some(setup) = root.child_mut("setup") {
        set_child(setup, "aux_axis_origin", point_node("aux_axis_origin", b.origins.aux));
        set_child(setup, "grid_origin", point_node("grid_origin", b.origins.grid));
    }
    let funcs = b
        .layers
        .iter()
        .filter_map(|d| {
            let f = d.function.as_ref()?;
            let mut m = BTreeMap::new();
            m.insert("id".to_string(), Value::Int(d.id.0 as i64));
            m.insert("function".to_string(), Value::Str(f.clone()));
            Some(Value::Map(m))
        })
        .collect();
    ext::set_value(root, "layers", &Value::List(funcs))?;
    let pairs = b.layer_pairs.0.iter().map(|&(x, y)| Value::List(vec![Value::Int(x.0 as i64), Value::Int(y.0 as i64)])).collect();
    ext::set_value(root, "layer_pairs", &Value::List(pairs))?;
    let mut o = BTreeMap::new();
    o.insert("drill".to_string(), Value::List(vec![Value::Length(b.origins.drill.x), Value::Length(b.origins.drill.y)]));
    ext::set_value(root, "origins", &Value::Map(o))?;
    if b.route_layer_pairs == RouteLayerPairs::default() {
        ext::remove(root, "route_layer_pairs");
        Ok(())
    } else {
        let mut rp = BTreeMap::new();
        let pairs = b
            .route_layer_pairs
            .pairs
            .iter()
            .map(|p| {
                let mut m = BTreeMap::new();
                m.insert("name".to_string(), Value::Str(p.name.clone()));
                m.insert("a".to_string(), Value::Int(p.a.0 as i64));
                m.insert("b".to_string(), Value::Int(p.b.0 as i64));
                Value::Map(m)
            })
            .collect();
        rp.insert("pairs".to_string(), Value::List(pairs));
        if let Some(active) = &b.route_layer_pairs.active {
            rp.insert("active".to_string(), Value::Str(active.clone()));
        }
        ext::set_value(root, "route_layer_pairs", &Value::Map(rp))
    }
}
