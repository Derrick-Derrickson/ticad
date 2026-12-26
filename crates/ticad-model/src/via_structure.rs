//! Reusable via structures (T2.543, groundwork for REQ_RTE_115):
//! a named unit of a signal via or via pair with return-path vias, short tracks
//! and anti-pad voids, stored with the board as `ticad:via_structures`.

use std::collections::BTreeMap;

use crate::board::{Board, Keepout, UnusedLayers};
use crate::ext::{self, ExtError, Value};
use crate::layer::{LayerId, LayerSet};
use crate::padstack::Padstack;
use crate::units::{Nm, Point};
use ticad_sexpr::Sexpr;

const EXT_KEY: &str = "via_structures";

/// Whether a via structure is for a single signal via or a differential via pair.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ViaStructureKind {
    Single,
    Pair,
}

/// Template for a signal via (relative to the structure origin).
#[derive(Clone, Debug, PartialEq)]
pub struct SignalViaTemplate {
    pub offset: Point,
    pub size: Nm,
    pub drill: Nm,
    pub layers: (LayerId, LayerId),
    pub unused: UnusedLayers,
    pub padstack: Padstack,
}

/// Template for a return-path via (relative to the structure origin).
#[derive(Clone, Debug, PartialEq)]
pub struct ReturnViaTemplate {
    pub offset: Point,
    pub size: Nm,
    pub drill: Nm,
    pub layers: (LayerId, LayerId),
    pub net_name: String,
    pub unused: UnusedLayers,
    pub padstack: Padstack,
}

/// Template for a short track segment or arc inside a via structure.
#[derive(Clone, Debug, PartialEq)]
pub struct TrackTemplate {
    pub start: Point,
    pub end: Point,
    pub mid: Option<Point>,
    pub width: Nm,
    pub layer: LayerId,
    /// True when the track belongs to the routed signal net (uses the active route's net on
    /// placement); false when it belongs to a return/reference net (`net_name`).
    pub is_signal: bool,
    pub net_name: String,
}

/// Template for an anti-pad keepout void polygon inside a via structure.
#[derive(Clone, Debug, PartialEq)]
pub struct VoidTemplate {
    pub outline: Vec<Point>,
    pub layers: LayerSet,
    pub keepout: Keepout,
}

/// A named reusable via structure stored with the board.
#[derive(Clone, Debug, PartialEq)]
pub struct ViaStructure {
    pub name: String,
    pub signal_vias: Vec<SignalViaTemplate>,
    pub return_vias: Vec<ReturnViaTemplate>,
    pub tracks: Vec<TrackTemplate>,
    pub voids: Vec<VoidTemplate>,
}

impl ViaStructure {
    /// Whether this is a single-via or via-pair structure.
    pub fn kind(&self) -> ViaStructureKind {
        if self.signal_vias.len() == 2 {
            ViaStructureKind::Pair
        } else {
            ViaStructureKind::Single
        }
    }
}

/// All named via structures stored with a board.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ViaStructureSet {
    pub items: BTreeMap<String, ViaStructure>,
}

impl ViaStructureSet {
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    pub fn get(&self, name: &str) -> Option<&ViaStructure> {
        self.items.get(name)
    }

    pub fn insert(&mut self, structure: ViaStructure) {
        self.items.insert(structure.name.clone(), structure);
    }

    pub fn remove(&mut self, name: &str) -> Option<ViaStructure> {
        self.items.remove(name)
    }
}

fn pt_to_val(p: Point) -> Value {
    Value::List(vec![Value::Length(p.x), Value::Length(p.y)])
}

fn pt_from_val(v: &Value) -> Option<Point> {
    let Value::List(items) = v else { return None };
    if items.len() != 2 {
        return None;
    }
    let x = match items[0] {
        Value::Length(n) | Value::Int(n) => n,
        _ => return None,
    };
    let y = match items[1] {
        Value::Length(n) | Value::Int(n) => n,
        _ => return None,
    };
    Some(Point::new(x, y))
}

fn nm_from_val(v: &Value) -> Option<Nm> {
    match v {
        Value::Length(n) | Value::Int(n) => Some(*n),
        _ => None,
    }
}

fn layers_to_val(layers: (LayerId, LayerId)) -> Value {
    Value::List(vec![
        Value::Str(layers.0.name()),
        Value::Str(layers.1.name()),
    ])
}

fn layers_from_val(v: &Value) -> Option<(LayerId, LayerId)> {
    let Value::List(items) = v else { return None };
    if items.len() != 2 {
        return None;
    }
    let Value::Str(a) = &items[0] else { return None };
    let Value::Str(b) = &items[1] else { return None };
    Some((LayerId::from_name(a)?, LayerId::from_name(b)?))
}

fn unused_to_value(u: &UnusedLayers) -> Value {
    let mut m = BTreeMap::new();
    if u.remove {
        m.insert("remove".into(), Value::Bool(true));
    }
    if u.keep_end_layers {
        m.insert("keep_end_layers".into(), Value::Bool(true));
    }
    Value::Map(m)
}

fn unused_from_value(v: &Value) -> UnusedLayers {
    let Value::Map(m) = v else {
        return UnusedLayers::default();
    };
    UnusedLayers {
        remove: matches!(m.get("remove"), Some(Value::Bool(true))),
        keep_end_layers: matches!(m.get("keep_end_layers"), Some(Value::Bool(true))),
        zone_connections: LayerSet(0),
    }
}

fn via_map(
    offset: Point,
    size: Nm,
    drill: Nm,
    layers: (LayerId, LayerId),
    unused: &UnusedLayers,
    padstack: &Padstack,
) -> BTreeMap<String, Value> {
    let mut m = BTreeMap::new();
    m.insert("offset".into(), pt_to_val(offset));
    m.insert("size".into(), Value::Length(size));
    m.insert("drill".into(), Value::Length(drill));
    m.insert("layers".into(), layers_to_val(layers));
    if unused.remove || unused.keep_end_layers {
        m.insert("unused".into(), unused_to_value(unused));
    }
    if let Some(extra) = padstack.extra_to_value() {
        m.insert("padstack_extra".into(), extra);
    }
    m
}

fn read_via_common(m: &BTreeMap<String, Value>) -> Option<SignalViaTemplate> {
    let offset = pt_from_val(m.get("offset")?)?;
    let size = nm_from_val(m.get("size")?)?;
    let drill = nm_from_val(m.get("drill")?)?;
    let layers = layers_from_val(m.get("layers")?)?;
    let unused = m
        .get("unused")
        .map(unused_from_value)
        .unwrap_or_default();
    let mut padstack = Padstack::default();
    if let Some(extra) = m.get("padstack_extra") {
        padstack.extra = Padstack::extra_from_value(extra);
    }
    Some(SignalViaTemplate {
        offset,
        size,
        drill,
        layers,
        unused,
        padstack,
    })
}

impl ViaStructure {
    pub fn to_value(&self) -> Value {
        let mut m = BTreeMap::new();
        m.insert("name".into(), Value::Str(self.name.clone()));
        m.insert(
            "signal_vias".into(),
            Value::List(
                self.signal_vias
                    .iter()
                    .map(|v| Value::Map(via_map(v.offset, v.size, v.drill, v.layers, &v.unused, &v.padstack)))
                    .collect(),
            ),
        );
        if !self.return_vias.is_empty() {
            m.insert(
                "return_vias".into(),
                Value::List(
                    self.return_vias
                        .iter()
                        .map(|v| {
                            let mut vm = via_map(v.offset, v.size, v.drill, v.layers, &v.unused, &v.padstack);
                            if !v.net_name.is_empty() {
                                vm.insert("net".into(), Value::Str(v.net_name.clone()));
                            }
                            Value::Map(vm)
                        })
                        .collect(),
                ),
            );
        }
        if !self.tracks.is_empty() {
            m.insert(
                "tracks".into(),
                Value::List(
                    self.tracks
                        .iter()
                        .map(|t| {
                            let mut tm = BTreeMap::new();
                            tm.insert("start".into(), pt_to_val(t.start));
                            tm.insert("end".into(), pt_to_val(t.end));
                            if let Some(mid) = t.mid {
                                tm.insert("mid".into(), pt_to_val(mid));
                            }
                            tm.insert("width".into(), Value::Length(t.width));
                            tm.insert("layer".into(), Value::Str(t.layer.name()));
                            tm.insert("is_signal".into(), Value::Bool(t.is_signal));
                            if !t.net_name.is_empty() {
                                tm.insert("net".into(), Value::Str(t.net_name.clone()));
                            }
                            Value::Map(tm)
                        })
                        .collect(),
                ),
            );
        }
        if !self.voids.is_empty() {
            m.insert(
                "voids".into(),
                Value::List(
                    self.voids
                        .iter()
                        .map(|v| {
                            let mut vm = BTreeMap::new();
                            vm.insert(
                                "outline".into(),
                                Value::List(v.outline.iter().copied().map(pt_to_val).collect()),
                            );
                            vm.insert(
                                "layers".into(),
                                Value::List(
                                    v.layers
                                        .iter()
                                        .map(|l| Value::Str(l.name()))
                                        .collect(),
                                ),
                            );
                            vm.insert("tracks".into(), Value::Bool(v.keepout.tracks));
                            vm.insert("vias".into(), Value::Bool(v.keepout.vias));
                            vm.insert("pads".into(), Value::Bool(v.keepout.pads));
                            vm.insert("copperpour".into(), Value::Bool(v.keepout.copperpour));
                            vm.insert("footprints".into(), Value::Bool(v.keepout.footprints));
                            Value::Map(vm)
                        })
                        .collect(),
                ),
            );
        }
        Value::Map(m)
    }

    pub fn from_value(v: &Value) -> Option<Self> {
        let Value::Map(m) = v else { return None };
        let Value::Str(name) = m.get("name")? else { return None };
        let Value::List(sig_list) = m.get("signal_vias")? else { return None };
        let mut signal_vias = Vec::with_capacity(sig_list.len());
        for item in sig_list {
            let Value::Map(vm) = item else { return None };
            signal_vias.push(read_via_common(vm)?);
        }
        if signal_vias.is_empty() {
            return None;
        }

        let mut return_vias = Vec::new();
        if let Some(Value::List(ret_list)) = m.get("return_vias") {
            for item in ret_list {
                let Value::Map(vm) = item else { return None };
                let base = read_via_common(vm)?;
                let net_name = match vm.get("net") {
                    Some(Value::Str(s)) => s.clone(),
                    _ => String::new(),
                };
                return_vias.push(ReturnViaTemplate {
                    offset: base.offset,
                    size: base.size,
                    drill: base.drill,
                    layers: base.layers,
                    net_name,
                    unused: base.unused,
                    padstack: base.padstack,
                });
            }
        }

        let mut tracks = Vec::new();
        if let Some(Value::List(trk_list)) = m.get("tracks") {
            for item in trk_list {
                let Value::Map(tm) = item else { return None };
                let start = pt_from_val(tm.get("start")?)?;
                let end = pt_from_val(tm.get("end")?)?;
                let mid = tm.get("mid").and_then(pt_from_val);
                let width = nm_from_val(tm.get("width")?)?;
                let Value::Str(lname) = tm.get("layer")? else { return None };
                let layer = LayerId::from_name(lname)?;
                let is_signal = matches!(tm.get("is_signal"), Some(Value::Bool(true)));
                let net_name = match tm.get("net") {
                    Some(Value::Str(s)) => s.clone(),
                    _ => String::new(),
                };
                tracks.push(TrackTemplate {
                    start,
                    end,
                    mid,
                    width,
                    layer,
                    is_signal,
                    net_name,
                });
            }
        }

        let mut voids = Vec::new();
        if let Some(Value::List(void_list)) = m.get("voids") {
            for item in void_list {
                let Value::Map(vm) = item else { return None };
                let Value::List(pts) = vm.get("outline")? else { return None };
                let mut outline = Vec::with_capacity(pts.len());
                for p in pts {
                    outline.push(pt_from_val(p)?);
                }
                let Value::List(l_list) = vm.get("layers")? else { return None };
                let mut layers = LayerSet(0);
                for lv in l_list {
                    let Value::Str(lname) = lv else { return None };
                    if let Some(lid) = LayerId::from_name(lname) {
                        layers.insert(lid);
                    }
                }
                let flag = |k: &str| matches!(vm.get(k), Some(Value::Bool(true)));
                let keepout = Keepout {
                    tracks: flag("tracks"),
                    vias: flag("vias"),
                    pads: flag("pads"),
                    copperpour: flag("copperpour"),
                    footprints: flag("footprints"),
                    keep_in: None,
                    height: None,
                    stencil: None,
                };
                voids.push(VoidTemplate {
                    outline,
                    layers,
                    keepout,
                });
            }
        }

        Some(ViaStructure {
            name: name.clone(),
            signal_vias,
            return_vias,
            tracks,
            voids,
        })
    }
}

impl ViaStructureSet {
    pub fn to_value(&self) -> Value {
        Value::List(self.items.values().map(ViaStructure::to_value).collect())
    }

    pub fn from_value(v: &Value) -> Option<Self> {
        let Value::List(list) = v else { return None };
        let mut items = BTreeMap::new();
        for item in list {
            let st = ViaStructure::from_value(item)?;
            items.insert(st.name.clone(), st);
        }
        Some(Self { items })
    }
}

/// True if the via structure sets differ, so a save must rewrite them.
pub fn changed(a: &Board, b: &Board) -> bool {
    a.via_structures != b.via_structures
}

/// Read `ticad:via_structures` from `root` into `b.via_structures`.
pub fn read(b: &mut Board, root: &Sexpr) {
    if let Some(v) = ext::get_value(root, EXT_KEY)
        && let Some(set) = ViaStructureSet::from_value(&v)
    {
        b.via_structures = set;
    }
}

/// Write `b.via_structures` to `root` as `ticad:via_structures` (or remove it when empty).
pub fn write(b: &Board, root: &mut Sexpr) -> Result<(), ExtError> {
    if b.via_structures.is_empty() {
        ext::remove(root, EXT_KEY);
        return Ok(());
    }
    ext::set_value(root, EXT_KEY, &b.via_structures.to_value())
}
