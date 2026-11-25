//! Padstack definition: the copper shape and size of a pad or via on each copper layer.
//!
//! KiCad's `(padstack ...)` node has three modes. In `normal` mode the pad's own shape and
//! size apply on every copper layer and no node is written. In `front_inner_back` mode the
//! stack lists the top, one shared inner and the bottom layer. In `custom` mode every copper
//! layer is listed. One definition serves pads and vias.

use std::collections::BTreeMap;

use crate::board::{Board, PadShape};
use crate::ext::{self, ExtError, Value};
use crate::footprint::Footprint;
use crate::layer::LayerId;
use crate::units::{fmt_mm, parse_mm, Nm};
use ticad_sexpr::Sexpr;

/// Footprint extension property: a map from pad uuid to that pad's `extra_to_value`.
pub const PAD_KEY: &str = "padstack_extra";
/// Board extension property: a map from via uuid to that via's `extra_to_value`.
pub const VIA_KEY: &str = "via_padstack_extra";
/// Footprint extension property: a map from pad uuid to that pad's `protection_to_value`.
pub const PAD_PROTECTION_KEY: &str = "padstack_protection";
/// Board extension property: a map from via uuid to that via's `protection_to_value`.
pub const VIA_PROTECTION_KEY: &str = "via_padstack_protection";

/// Load the per-layer shapes and the protection of the pads of footprint `f` (`e` is its node).
pub fn read_footprint(e: &Sexpr, f: &mut Footprint) {
    let shapes = match ext::get_value(e, PAD_KEY) {
        Some(Value::Map(m)) => m,
        _ => BTreeMap::new(),
    };
    let protection = match ext::get_value(e, PAD_PROTECTION_KEY) {
        Some(Value::Map(m)) => m,
        _ => BTreeMap::new(),
    };
    for p in f.pads.iter_mut() {
        if let Some(v) = shapes.get(&p.uuid) {
            p.padstack.extra = Padstack::extra_from_value(v);
        }
        if let Some(v) = protection.get(&p.uuid) {
            p.padstack.set_protection_from_value(v);
        }
    }
}

/// Write the per-layer shapes and the protection of the pads of `f` into its node `e`. Pads
/// without them are left out, and a property is removed when no pad has one.
pub fn write_footprint(e: &mut Sexpr, f: &Footprint) -> Result<(), ExtError> {
    let shapes: BTreeMap<String, Value> = f.pads.iter().filter_map(|p| Some((p.uuid.clone(), p.padstack.extra_to_value()?))).collect();
    write_map(e, PAD_KEY, shapes)?;
    let protection: BTreeMap<String, Value> = f.pads.iter().filter_map(|p| Some((p.uuid.clone(), p.padstack.protection_to_value()?))).collect();
    write_map(e, PAD_PROTECTION_KEY, protection)
}

/// Load the per-layer shapes and the protection of the vias of `b` from the board node `root`.
pub fn read_board(b: &mut Board, root: &Sexpr) {
    let shapes = match ext::get_value(root, VIA_KEY) {
        Some(Value::Map(m)) => m,
        _ => BTreeMap::new(),
    };
    let protection = match ext::get_value(root, VIA_PROTECTION_KEY) {
        Some(Value::Map(m)) => m,
        _ => BTreeMap::new(),
    };
    for v in b.vias.iter_mut() {
        if let Some(x) = shapes.get(&v.uuid) {
            v.padstack.extra = Padstack::extra_from_value(x);
        }
        if let Some(x) = protection.get(&v.uuid) {
            v.padstack.set_protection_from_value(x);
        }
    }
}

/// Write the per-layer shapes and the protection of the vias of `b` into the board node `root`.
pub fn write_board(b: &Board, root: &mut Sexpr) -> Result<(), ExtError> {
    let shapes: BTreeMap<String, Value> = b.vias.iter().filter_map(|v| Some((v.uuid.clone(), v.padstack.extra_to_value()?))).collect();
    write_map(root, VIA_KEY, shapes)?;
    let protection: BTreeMap<String, Value> = b.vias.iter().filter_map(|v| Some((v.uuid.clone(), v.padstack.protection_to_value()?))).collect();
    write_map(root, VIA_PROTECTION_KEY, protection)
}

/// Set extension property `key` to `m`, or remove it when `m` is empty.
fn write_map(e: &mut Sexpr, key: &str, m: BTreeMap<String, Value>) -> Result<(), ExtError> {
    if m.is_empty() {
        ext::remove(e, key);
        return Ok(());
    }
    ext::set_value(e, key, &Value::Map(m))
}

/// True if the shapes, the protection or the test point of the vias differ between `a` and `b`.
pub fn vias_changed(a: &Board, b: &Board) -> bool {
    let shapes = |x: &Board| -> BTreeMap<String, (Option<Value>, Option<Value>)> {
        x.vias.iter().map(|v| (v.uuid.clone(), (v.padstack.extra_to_value(), v.padstack.protection_to_value()))).collect()
    };
    shapes(a) != shapes(b)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PadstackMode {
    /// The same shape and size on all copper layers (the owner's own shape and size).
    #[default]
    Normal,
    /// Top, one shared inner shape, and bottom.
    FrontInnerBack,
    /// Fully per layer.
    Custom,
}

impl PadstackMode {
    pub fn name(self) -> &'static str {
        match self {
            PadstackMode::Normal => "normal",
            PadstackMode::FrontInnerBack => "front_inner_back",
            PadstackMode::Custom => "custom",
        }
    }
    pub fn from_name(s: &str) -> Option<Self> {
        match s {
            "normal" => Some(PadstackMode::Normal),
            "front_inner_back" => Some(PadstackMode::FrontInnerBack),
            "custom" => Some(PadstackMode::Custom),
            _ => None,
        }
    }
}

/// Copper shape and size on one layer.
#[derive(Clone, Debug, PartialEq)]
pub struct LayerShape {
    pub shape: PadShape,
    pub size: (Nm, Nm),
}

/// Shapes on one copper layer beyond the copper itself. Each one overrides the value the rules
/// would derive when it is set.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LayerExtra {
    /// The clearance cut out of a plane of another net around this pad or via.
    pub anti_pad: Option<LayerShape>,
    /// The cut-out around this pad where it joins a plane of its own net (replaces the
    /// rule-derived thermal gap ring; the spokes are unchanged).
    pub thermal: Option<LayerShape>,
    /// Where the router may not put copper on this layer.
    pub keepout: Option<LayerShape>,
}

/// How one side of a via is protected. Each flag is one KiCad node: `open` is the solder mask
/// opening over the via (unset is tenting), `covered` is KiCad's covering, `plugged` its
/// plugging, `filled` and `capped` its fill and cap.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SideProtection {
    pub open: bool,
    pub covered: bool,
    pub plugged: bool,
    pub filled: bool,
    pub capped: bool,
}

impl SideProtection {
    /// The flag names in the extension value, in a fixed order.
    fn flags(self) -> [(&'static str, bool); 5] {
        [("open", self.open), ("covered", self.covered), ("plugged", self.plugged), ("filled", self.filled), ("capped", self.capped)]
    }

    /// The side as a list of the names of its set flags (an empty list is a tented side).
    fn to_value(self) -> Value {
        Value::List(self.flags().into_iter().filter(|(_, on)| *on).map(|(n, _)| Value::Str(n.to_owned())).collect())
    }

    fn from_value(v: &Value) -> Option<SideProtection> {
        let Value::List(items) = v else { return None };
        let mut s = SideProtection::default();
        for it in items {
            let Value::Str(n) = it else { return None };
            match n.as_str() {
                "open" => s.open = true,
                "covered" => s.covered = true,
                "plugged" => s.plugged = true,
                "filled" => s.filled = true,
                "capped" => s.capped = true,
                _ => return None,
            }
        }
        Some(s)
    }
}

/// The protection of a via or pad on both sides. `None` on a side means it is not set there,
/// so the via rule of the rules text decides (T1.077); the resolver reads it in one place.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Protection {
    pub top: Option<SideProtection>,
    pub bottom: Option<SideProtection>,
}

/// The IPC-4761 via protection types. Each type is a fixed protection on the two sides. The
/// flag sets follow the standard's summary table as recalled here; check them against
/// IPC-4761 before a fabrication house relies on a type.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IpcType {
    /// Type I: tented on one or both sides.
    I,
    /// Type II: tented and covered on both sides.
    II,
    /// Type III: plugged from the top, tented on the bottom.
    III,
    /// Type IV: plugged and covered on both sides.
    IV,
    /// Type V: filled and capped on both sides.
    V,
    /// Type VI: filled, capped and covered on both sides.
    VI,
    /// Type VII: filled and capped, covered on the top only.
    VII,
}

impl IpcType {
    pub const ALL: [IpcType; 7] = [IpcType::I, IpcType::II, IpcType::III, IpcType::IV, IpcType::V, IpcType::VI, IpcType::VII];

    /// The protection of this type on both sides.
    pub fn protection(self) -> Protection {
        let tent = SideProtection::default();
        let covered = SideProtection { covered: true, ..tent };
        let plugged = SideProtection { plugged: true, ..tent };
        let plug_covered = SideProtection { plugged: true, covered: true, ..tent };
        let capped = SideProtection { filled: true, capped: true, ..tent };
        let capped_covered = SideProtection { covered: true, ..capped };
        let (top, bottom) = match self {
            IpcType::I => (tent, tent),
            IpcType::II => (covered, covered),
            IpcType::III => (plugged, tent),
            IpcType::IV => (plug_covered, plug_covered),
            IpcType::V => (capped, capped),
            IpcType::VI => (capped_covered, capped_covered),
            IpcType::VII => (capped_covered, capped),
        };
        Protection { top: Some(top), bottom: Some(bottom) }
    }
}

/// The fabrication or assembly test point mark of a pad or via, on one side.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TestPointKind {
    Fabrication,
    Assembly,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TestPoint {
    pub kind: TestPointKind,
    /// The copper side the mark sits on (`F.Cu` or `B.Cu`).
    pub layer: LayerId,
}

impl TestPoint {
    fn to_value(self) -> Value {
        let kind = match self.kind {
            TestPointKind::Fabrication => "fabrication",
            TestPointKind::Assembly => "assembly",
        };
        Value::Map(BTreeMap::from([("kind".to_owned(), Value::Str(kind.to_owned())), ("layer".to_owned(), Value::Str(self.layer.name()))]))
    }

    fn from_value(v: &Value) -> Option<TestPoint> {
        let Value::Map(m) = v else { return None };
        let Some(Value::Str(kind)) = m.get("kind") else { return None };
        let Some(Value::Str(layer)) = m.get("layer") else { return None };
        let kind = match kind.as_str() {
            "fabrication" => TestPointKind::Fabrication,
            "assembly" => TestPointKind::Assembly,
            _ => return None,
        };
        Some(TestPoint { kind, layer: LayerId::from_name(layer)? })
    }
}

/// Padstack definition. `layers` is empty in `Normal` mode; in `FrontInnerBack` mode it holds
/// entries keyed `F.Cu`, `In1.Cu` (standing for every inner layer) and `B.Cu`; in `Custom`
/// mode one entry per copper layer (a layer without an entry falls back to the owner's shape).
/// `extra` is keyed by the actual copper layer and holds anti-pad, thermal and keep-out shapes;
/// KiCad has no node for them, so they are stored as an extension value (see `extra_to_value`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Padstack {
    pub uuid: String,
    pub mode: PadstackMode,
    pub layers: Vec<(LayerId, LayerShape)>,
    pub extra: Vec<(LayerId, LayerExtra)>,
    /// Via protection per side (tenting, covering, plugging, filling, capping).
    pub protection: Protection,
    /// The fabrication or assembly test point mark, if the owner is one.
    pub test_point: Option<TestPoint>,
}

impl Padstack {
    /// The per-layer entry that applies on `layer`, or `None` when the owner's own shape does.
    pub fn layer_shape(&self, layer: LayerId) -> Option<&LayerShape> {
        let key = match self.mode {
            PadstackMode::Normal => return None,
            PadstackMode::Custom => layer,
            PadstackMode::FrontInnerBack => {
                if layer == LayerId::F_CU || layer == LayerId::B_CU {
                    layer
                } else {
                    LayerId::inner(1)
                }
            }
        };
        self.layers.iter().find(|(l, _)| *l == key).map(|(_, s)| s)
    }

    fn extra_on(&self, layer: LayerId) -> Option<&LayerExtra> {
        self.extra.iter().find(|(l, _)| *l == layer).map(|(_, e)| e)
    }

    /// The anti-pad shape on `layer`, when set.
    pub fn anti_pad_on(&self, layer: LayerId) -> Option<&LayerShape> {
        self.extra_on(layer).and_then(|e| e.anti_pad.as_ref())
    }

    /// The thermal relief shape on `layer`, when set.
    pub fn thermal_on(&self, layer: LayerId) -> Option<&LayerShape> {
        self.extra_on(layer).and_then(|e| e.thermal.as_ref())
    }

    /// The route keep-out shape on `layer`, when set.
    pub fn keepout_on(&self, layer: LayerId) -> Option<&LayerShape> {
        self.extra_on(layer).and_then(|e| e.keepout.as_ref())
    }

    /// The extension value holding `extra`: a list with one map per layer that has a shape,
    /// keys `layer`, `anti_pad`, `thermal` and `keepout`. `None` when no layer has a shape.
    /// Shapes other than circle, oval, rect, roundrect and chamfered rect are stored as their
    /// bounding rectangle.
    pub fn extra_to_value(&self) -> Option<Value> {
        let items: Vec<Value> = self
            .extra
            .iter()
            .filter(|(_, e)| *e != LayerExtra::default())
            .map(|(l, e)| {
                let mut m = BTreeMap::from([("layer".to_owned(), Value::Str(l.name()))]);
                for (k, s) in [("anti_pad", &e.anti_pad), ("thermal", &e.thermal), ("keepout", &e.keepout)] {
                    if let Some(s) = s {
                        m.insert(k.to_owned(), shape_value(s));
                    }
                }
                Value::Map(m)
            })
            .collect();
        (!items.is_empty()).then_some(Value::List(items))
    }

    /// The per-layer shapes of an extension value written by `extra_to_value`. Entries that do
    /// not parse are skipped.
    pub fn extra_from_value(v: &Value) -> Vec<(LayerId, LayerExtra)> {
        let Value::List(items) = v else { return Vec::new() };
        items
            .iter()
            .filter_map(|it| {
                let Value::Map(m) = it else { return None };
                let Some(Value::Str(name)) = m.get("layer") else { return None };
                let l = LayerId::from_name(name)?;
                let get = |k: &str| m.get(k).and_then(shape_from_value);
                Some((l, LayerExtra { anti_pad: get("anti_pad"), thermal: get("thermal"), keepout: get("keepout") }))
            })
            .collect()
    }

    /// The extension value holding the protection and the test point: a map with the keys
    /// `top` and `bottom` (a list of the set flags, present when the side is set) and
    /// `test_point`. `None` when neither is set.
    pub fn protection_to_value(&self) -> Option<Value> {
        let mut m = BTreeMap::new();
        if let Some(s) = self.protection.top {
            m.insert("top".to_owned(), s.to_value());
        }
        if let Some(s) = self.protection.bottom {
            m.insert("bottom".to_owned(), s.to_value());
        }
        if let Some(t) = self.test_point {
            m.insert("test_point".to_owned(), t.to_value());
        }
        (!m.is_empty()).then_some(Value::Map(m))
    }

    /// Set the protection and the test point from a value written by `protection_to_value`.
    pub fn set_protection_from_value(&mut self, v: &Value) {
        let Value::Map(m) = v else { return };
        self.protection = Protection {
            top: m.get("top").and_then(SideProtection::from_value),
            bottom: m.get("bottom").and_then(SideProtection::from_value),
        };
        self.test_point = m.get("test_point").and_then(TestPoint::from_value);
    }

    /// Is this a non-normal padstack with entries (so the owner's own shape is not used on
    /// every layer)? Entries equal to the owner's shape still count.
    pub fn is_per_layer(&self) -> bool {
        self.mode != PadstackMode::Normal && !self.layers.is_empty()
    }

    /// Read a KiCad `(padstack ...)` node.
    /// A missing `(shape)` falls back to the owner's shape, `fallback` (KiCad's via form has
    /// no shape; a pad entry may omit it too).
    pub fn from_node(e: &Sexpr, fallback: &PadShape) -> Padstack {
        let mode = e.child_str("mode").and_then(PadstackMode::from_name).unwrap_or_default();
        let mut layers = Vec::new();
        for c in e.children("layer") {
            let name = c.arg(0).and_then(|a| a.as_str()).unwrap_or("");
            let l = if name == "Inner" { Some(LayerId::inner(1)) } else { LayerId::from_name(name) };
            let Some(l) = l else { continue };
            let size = c.child("size").map_or((0, 0), |s| {
                let x = s.arg(0).and_then(|a| a.as_str()).and_then(parse_mm).unwrap_or(0);
                let y = s.arg(1).and_then(|a| a.as_str()).and_then(parse_mm).unwrap_or(x);
                (x, y)
            });
            let shape = match c.child_str("shape") {
                Some("circle") => PadShape::Circle,
                Some("oval") => PadShape::Oval,
                Some("roundrect") => PadShape::RoundRect { rratio: c.child_f64("roundrect_rratio").unwrap_or(0.25) },
                Some("chamfered_rect") => PadShape::ChamferedRect {
                    rratio: c.child_f64("roundrect_rratio").unwrap_or(0.0),
                    chamfer_ratio: c.child_f64("chamfer_ratio").unwrap_or(0.2),
                    corners: 0,
                },
                Some("rect") => PadShape::Rect,
                _ => fallback.clone(),
            };
            layers.push((l, LayerShape { shape, size }));
        }
        Padstack { uuid: String::new(), mode, layers, extra: Vec::new(), ..Default::default() }
    }

    /// The KiCad `(padstack ...)` node for a pad, or `None` in `Normal` mode (KiCad writes none).
    pub fn to_node(&self) -> Option<Sexpr> {
        self.node(false)
    }

    /// The KiCad `(padstack ...)` node for a via: one size per layer and no shape.
    pub fn to_via_node(&self) -> Option<Sexpr> {
        self.node(true)
    }

    fn node(&self, via: bool) -> Option<Sexpr> {
        if !self.is_per_layer() {
            return None;
        }
        let a = |s: &str| Sexpr::Atom(s.to_owned());
        let l = Sexpr::List;
        let mut v = vec![a("padstack"), l(vec![a("mode"), a(self.mode.name())])];
        for (layer, s) in &self.layers {
            let lname = if self.mode == PadstackMode::FrontInnerBack && *layer == LayerId::inner(1) { "Inner".to_owned() } else { layer.name() };
            if via {
                v.push(l(vec![a("layer"), Sexpr::Str(lname), l(vec![a("size"), a(&fmt_mm(s.size.0.max(s.size.1)))])]));
                continue;
            }
            let (name, extra) = match &s.shape {
                PadShape::Circle => ("circle", vec![]),
                PadShape::Oval => ("oval", vec![]),
                PadShape::RoundRect { rratio } => ("roundrect", vec![l(vec![a("roundrect_rratio"), a(&fmt_f(*rratio))])]),
                PadShape::ChamferedRect { rratio, chamfer_ratio, .. } => (
                    "chamfered_rect",
                    vec![l(vec![a("roundrect_rratio"), a(&fmt_f(*rratio))]), l(vec![a("chamfer_ratio"), a(&fmt_f(*chamfer_ratio))])],
                ),
                _ => ("rect", vec![]),
            };
            let mut n = vec![a("layer"), Sexpr::Str(lname), l(vec![a("shape"), a(name)]), l(vec![a("size"), a(&fmt_mm(s.size.0)), a(&fmt_mm(s.size.1))])];
            n.extend(extra);
            v.push(l(n));
        }
        Some(l(v))
    }
}

fn shape_value(s: &LayerShape) -> Value {
    let name = match &s.shape {
        PadShape::Circle => "circle",
        PadShape::Oval => "oval",
        PadShape::RoundRect { .. } => "roundrect",
        PadShape::ChamferedRect { .. } => "chamfered_rect",
        _ => "rect",
    };
    let mut m = BTreeMap::from([
        ("shape".to_owned(), Value::Str(name.to_owned())),
        ("size".to_owned(), Value::List(vec![Value::Length(s.size.0), Value::Length(s.size.1)])),
    ]);
    match &s.shape {
        PadShape::RoundRect { rratio } => {
            m.insert("rratio".to_owned(), Value::Str(rratio.to_string()));
        }
        PadShape::ChamferedRect { rratio, chamfer_ratio, corners } => {
            m.insert("rratio".to_owned(), Value::Str(rratio.to_string()));
            m.insert("chamfer_ratio".to_owned(), Value::Str(chamfer_ratio.to_string()));
            m.insert("corners".to_owned(), Value::Int(i64::from(*corners)));
        }
        _ => {}
    }
    Value::Map(m)
}

fn shape_from_value(v: &Value) -> Option<LayerShape> {
    let Value::Map(m) = v else { return None };
    let Some(Value::Str(name)) = m.get("shape") else { return None };
    let Some(Value::List(sz)) = m.get("size") else { return None };
    let size = match sz.as_slice() {
        [Value::Length(x), Value::Length(y)] => (*x, *y),
        _ => return None,
    };
    let ratio = |k: &str| match m.get(k) {
        Some(Value::Str(s)) => s.parse::<f64>().ok(),
        _ => None,
    };
    let shape = match name.as_str() {
        "circle" => PadShape::Circle,
        "oval" => PadShape::Oval,
        "rect" => PadShape::Rect,
        "roundrect" => PadShape::RoundRect { rratio: ratio("rratio")? },
        "chamfered_rect" => {
            let corners = match m.get("corners") {
                Some(Value::Int(c)) => u8::try_from(*c).ok()?,
                None => 0,
                _ => return None,
            };
            PadShape::ChamferedRect { rratio: ratio("rratio")?, chamfer_ratio: ratio("chamfer_ratio")?, corners }
        }
        _ => return None,
    };
    Some(LayerShape { shape, size })
}

/// A ratio the way KiCad writes it: up to six decimals, trailing zeros trimmed.
fn fmt_f(x: f64) -> String {
    let s = format!("{x:.6}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s.is_empty() || s == "-0" { "0".to_owned() } else { s.to_owned() }
}
