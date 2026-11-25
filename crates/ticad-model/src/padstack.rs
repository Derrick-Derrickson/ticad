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
use crate::stack::{LayerStack, LayerUid, StackKind};
use crate::units::{fmt_mm, parse_mm, Nm};
use ticad_sexpr::Sexpr;

/// Footprint extension property: a map from pad uuid to that pad's `extra_to_value`.
pub const PAD_KEY: &str = "padstack_extra";
/// Board extension property: a map from via uuid to that via's `extra_to_value`.
pub const VIA_KEY: &str = "via_padstack_extra";
/// Board extension property: a map from pad or via uuid to that padstack's `stub_to_value`
/// (the stub back-drill cuts, the only drill KiCad cannot express). Back-drills with a stop layer
/// and post-machining are KiCad nodes on the pad or via, read and written with it.
pub const DRILL_KEY: &str = "padstack_drill";

/// Load the per-layer shapes of the pads of footprint `f` (`e` is its node).
pub fn read_footprint(e: &Sexpr, f: &mut Footprint) {
    let Some(Value::Map(m)) = ext::get_value(e, PAD_KEY) else { return };
    for p in f.pads.iter_mut() {
        if let Some(v) = m.get(&p.uuid) {
            p.padstack.extra = Padstack::extra_from_value(v);
        }
    }
}

/// Write the per-layer shapes of the pads of `f` into its node `e`. Pads without shapes are
/// left out, and the property is removed when no pad has one.
pub fn write_footprint(e: &mut Sexpr, f: &Footprint) -> Result<(), ExtError> {
    let m: BTreeMap<String, Value> = f.pads.iter().filter_map(|p| Some((p.uuid.clone(), p.padstack.extra_to_value()?))).collect();
    if m.is_empty() {
        ext::remove(e, PAD_KEY);
        return Ok(());
    }
    ext::set_value(e, PAD_KEY, &Value::Map(m))
}

/// Load the per-layer shapes of the vias of `b` from the board node `root`.
pub fn read_board(b: &mut Board, root: &Sexpr) {
    let Some(Value::Map(m)) = ext::get_value(root, VIA_KEY) else { return };
    for v in b.vias.iter_mut() {
        if let Some(x) = m.get(&v.uuid) {
            v.padstack.extra = Padstack::extra_from_value(x);
        }
    }
}

/// Write the per-layer shapes of the vias of `b` into the board node `root`.
pub fn write_board(b: &Board, root: &mut Sexpr) -> Result<(), ExtError> {
    let m: BTreeMap<String, Value> = b.vias.iter().filter_map(|v| Some((v.uuid.clone(), v.padstack.extra_to_value()?))).collect();
    if m.is_empty() {
        ext::remove(root, VIA_KEY);
        return Ok(());
    }
    ext::set_value(root, VIA_KEY, &Value::Map(m))
}

/// True if the shapes of the vias differ between `a` and `b`.
pub fn vias_changed(a: &Board, b: &Board) -> bool {
    let shapes = |x: &Board| -> BTreeMap<String, Option<Value>> { x.vias.iter().map(|v| (v.uuid.clone(), v.padstack.extra_to_value())).collect() };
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

/// The face of the board a cut comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Face {
    Top,
    Bottom,
}

/// How far a back-drill goes from its face.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BackDrillStop {
    /// Down to the top face of this copper layer, which keeps its copper. The layer is referenced
    /// by stack identity, so it survives renaming and reordering of the other layers.
    Layer(LayerUid),
    /// Down to a depth that leaves a stub of this length on the barrel: the copper between the
    /// drill end and the far face. KiCad has no node for a stub, so it is kept in the board
    /// extension (see `stub_to_value`).
    Stub(Nm),
}

/// One back-drill cut from one face: how far it goes and its own diameter.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BackDrillCut {
    pub stop: BackDrillStop,
    pub size: Nm,
}

/// The back-drills of a barrel: at most one cut from the top and one from the bottom. Each face
/// has its own stop and diameter, so the two may differ (KiCad keeps them apart too).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BackDrill {
    pub top: Option<BackDrillCut>,
    pub bottom: Option<BackDrillCut>,
}

impl BackDrill {
    pub fn is_empty(&self) -> bool {
        self.top.is_none() && self.bottom.is_none()
    }

    /// Where the top cut ends and where the bottom cut starts, as depths from the top copper face
    /// (see `copper_depths`). A cut whose stop layer is not a copper layer of `stack` has no end
    /// here, so it cuts nothing; integrity reports it.
    pub fn ends(&self, stack: &LayerStack) -> (Option<Nm>, Option<Nm>) {
        let copper = copper_depths(stack);
        let total = barrel_length(stack);
        let end = |cut: &BackDrillCut, face: Face| match cut.stop {
            BackDrillStop::Layer(uid) => copper.iter().find(|c| c.0 == uid).map(|c| c.2),
            BackDrillStop::Stub(l) => Some(match face {
                Face::Top => total - l,
                Face::Bottom => l,
            }),
        };
        (self.top.as_ref().and_then(|c| end(c, Face::Top)), self.bottom.as_ref().and_then(|c| end(c, Face::Bottom)))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PostMachiningMode {
    Counterbore,
    Countersink,
}

/// A counterbore or countersink made from one face: diameter, depth and angle (degrees; zero
/// for a counterbore).
#[derive(Clone, Debug, PartialEq)]
pub struct PostMachining {
    pub face: Face,
    pub mode: PostMachiningMode,
    pub size: Nm,
    pub depth: Nm,
    pub angle: f64,
}

/// Padstack definition. `layers` is empty in `Normal` mode; in `FrontInnerBack` mode it holds
/// entries keyed `F.Cu`, `In1.Cu` (standing for every inner layer) and `B.Cu`; in `Custom`
/// mode one entry per copper layer (a layer without an entry falls back to the owner's shape).
/// `extra` is keyed by the actual copper layer and holds anti-pad, thermal and keep-out shapes;
/// KiCad has no node for them, so they are stored as an extension value (see `extra_to_value`).
/// `back_drill` is written as KiCad `backdrill` nodes for layer stops and as an extension value
/// for stubs; `post_machining` is written as KiCad `front_post_machining` and
/// `back_post_machining` nodes. A `backdrill` node names the last layer cut (KiCad's "must-cut"
/// layer); `BackDrillStop::Layer` is the layer next to it that keeps its copper.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Padstack {
    pub uuid: String,
    pub mode: PadstackMode,
    pub layers: Vec<(LayerId, LayerShape)>,
    pub extra: Vec<(LayerId, LayerExtra)>,
    pub back_drill: BackDrill,
    pub post_machining: Vec<PostMachining>,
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
        Padstack { uuid: String::new(), mode, layers, ..Default::default() }
    }

    /// The copper layers that keep the barrel after the back-drills, top to bottom. Without a
    /// back-drill that is every copper layer of `stack`. Depths are measured from the outer copper
    /// (solder mask is not counted; see `copper_depths`).
    pub fn copper_span_after_backdrill(&self, stack: &LayerStack) -> Vec<LayerId> {
        let (top, bottom) = self.back_drill.ends(stack);
        // Copper above the top cut's end goes; copper below the bottom cut's start goes.
        copper_depths(stack).into_iter().filter(|(_, _, d)| top.is_none_or(|e| *d >= e) && bottom.is_none_or(|e| *d <= e)).map(|c| c.1).collect()
    }

    /// Set the stub back-drill cuts from the board extension value `v` (see `stub_to_value`).
    /// Parts that do not parse are dropped. A face the value does not name keeps its cut.
    pub fn set_stub_from_value(&mut self, v: &Value) {
        let Value::Map(m) = v else { return };
        for (name, slot) in [("top", &mut self.back_drill.top), ("bottom", &mut self.back_drill.bottom)] {
            let Some(Value::Map(c)) = m.get(name) else { continue };
            if let (Some(Value::Length(size)), Some(Value::Length(stub))) = (c.get("size"), c.get("stub")) {
                *slot = Some(BackDrillCut { stop: BackDrillStop::Stub(*stub), size: *size });
            }
        }
    }

    /// The board extension value holding the stub back-drill cuts, or `None` when there are none.
    /// Layer-stop cuts are KiCad nodes (see `backdrill_nodes`) and are not repeated here.
    pub fn stub_to_value(&self) -> Option<Value> {
        let mut m = BTreeMap::new();
        for (name, cut) in [("top", &self.back_drill.top), ("bottom", &self.back_drill.bottom)] {
            if let Some(BackDrillCut { stop: BackDrillStop::Stub(stub), size }) = cut {
                let c = BTreeMap::from([("size".to_owned(), Value::Length(*size)), ("stub".to_owned(), Value::Length(*stub))]);
                m.insert(name.to_owned(), Value::Map(c));
            }
        }
        (!m.is_empty()).then_some(Value::Map(m))
    }

    /// The KiCad `backdrill` nodes of a pad or via: one per cut with a layer stop, naming the
    /// face's copper layer and the stop layer. A cut whose stop is not in `stack` has no node.
    pub fn backdrill_nodes(&self, stack: &LayerStack) -> Vec<Sexpr> {
        let a = |s: &str| Sexpr::Atom(s.to_owned());
        let l = Sexpr::List;
        let faces = [(&self.back_drill.top, LayerId::F_CU), (&self.back_drill.bottom, LayerId::B_CU)];
        faces
            .into_iter()
            .filter_map(|(cut, face)| {
                let cut = cut.as_ref()?;
                let BackDrillStop::Layer(uid) = cut.stop else { return None };
                // KiCad names the last layer the drill cuts; the stop layer keeps its copper, so
                // the named layer is the copper layer next to it on the face's side.
                let copper = copper_depths(stack);
                let i = copper.iter().position(|c| c.0 == uid)?;
                let named = if face == LayerId::F_CU { i.checked_sub(1)? } else { i + 1 };
                let stop = stack.layer_by_uid(copper.get(named)?.0)?;
                Some(l(vec![
                    a("backdrill"),
                    l(vec![a("size"), a(&fmt_mm(cut.size))]),
                    l(vec![a("layers"), Sexpr::Str(face.name()), Sexpr::Str(stop.name.clone())]),
                ]))
            })
            .collect()
    }

    /// The KiCad `front_post_machining` and `back_post_machining` nodes of a pad or via, in the
    /// order of `post_machining`.
    pub fn post_machining_nodes(&self) -> Vec<Sexpr> {
        let a = |s: &str| Sexpr::Atom(s.to_owned());
        let l = Sexpr::List;
        self.post_machining
            .iter()
            .map(|p| {
                let head = match p.face {
                    Face::Top => "front_post_machining",
                    Face::Bottom => "back_post_machining",
                };
                let mode = match p.mode {
                    PostMachiningMode::Counterbore => "counterbore",
                    PostMachiningMode::Countersink => "countersink",
                };
                // KiCad 10: `(front_post_machining counterbore (size X) (depth Y))`; the angle is
                // only there for a countersink.
                let mut v = vec![a(head), a(mode), l(vec![a("size"), a(&fmt_mm(p.size))]), l(vec![a("depth"), a(&fmt_mm(p.depth))])];
                if p.mode == PostMachiningMode::Countersink {
                    v.push(l(vec![a("angle"), a(&fmt_f(p.angle))]));
                }
                l(v)
            })
            .collect()
    }

    /// Read the KiCad `backdrill`, `front_post_machining` and `back_post_machining` children of a
    /// pad or via node `e`, in file order. Layers are resolved against `stack`, so this needs the
    /// stack read first (`LayerUid(0)` marks a stop name the stack does not have).
    pub fn read_drill_nodes(&mut self, e: &Sexpr, stack: &LayerStack) {
        for c in e.args() {
            match c.head() {
                Some("backdrill") => {
                    if let Some((face, cut)) = backdrill_from_node(c, stack) {
                        match face {
                            Face::Top => self.back_drill.top = Some(cut),
                            Face::Bottom => self.back_drill.bottom = Some(cut),
                        }
                    }
                }
                Some(h @ ("front_post_machining" | "back_post_machining")) => {
                    if let Some(p) = post_machining_from_node(c, h) {
                        self.post_machining.push(p);
                    }
                }
                _ => {}
            }
        }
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

/// The copper layers of `stack`, top to bottom, each with the depth of its top face. Depths are
/// measured from the outer copper: solder mask is not counted, so a stub is measured from the
/// copper face, not from the outside of the mask.
fn copper_depths(stack: &LayerStack) -> Vec<(LayerUid, LayerId, Nm)> {
    let mut depth = 0;
    let mut out = Vec::new();
    for l in &stack.layers {
        if l.kind == StackKind::Copper {
            if let Some(id) = LayerId::from_name(&l.name) {
                out.push((l.uid, id, depth));
            }
        }
        if matches!(l.kind, StackKind::Copper | StackKind::Dielectric) {
            depth += l.thickness();
        }
    }
    out
}

/// The barrel length of `stack`: the copper and dielectric from the top copper face to the
/// bottom one (solder mask excluded, as in `copper_depths`).
pub fn barrel_length(stack: &LayerStack) -> Nm {
    stack.layers.iter().filter(|l| matches!(l.kind, StackKind::Copper | StackKind::Dielectric)).map(|l| l.thickness()).sum()
}

/// Read a KiCad `backdrill` node: the face is the copper layer among its two layers that is
/// `F.Cu` or `B.Cu`, and the other one is the stop.
fn backdrill_from_node(c: &Sexpr, stack: &LayerStack) -> Option<(Face, BackDrillCut)> {
    let size = c.child("size").and_then(|s| s.arg(0)).and_then(|a| a.as_str()).and_then(parse_mm)?;
    let names: Vec<&str> = c.child("layers")?.args().iter().filter_map(|a| a.as_str()).collect();
    let (face, stop) = match names[..] {
        [f, s] if f == "F.Cu" => (Face::Top, s),
        [f, s] if f == "B.Cu" => (Face::Bottom, s),
        [s, f] if f == "F.Cu" => (Face::Top, s),
        [s, f] if f == "B.Cu" => (Face::Bottom, s),
        _ => return None,
    };
    // KiCad's layer is the last one cut; the stop keeps its copper, one copper layer further in.
    let copper = copper_depths(stack);
    let uid = copper
        .iter()
        .position(|c| c.1.name() == stop)
        .and_then(|i| match face {
            Face::Top => copper.get(i + 1),
            Face::Bottom => i.checked_sub(1).and_then(|j| copper.get(j)),
        })
        .map_or(LayerUid(0), |c| c.0);
    Some((face, BackDrillCut { stop: BackDrillStop::Layer(uid), size }))
}

/// Read a KiCad `front_post_machining` or `back_post_machining` node.
fn post_machining_from_node(c: &Sexpr, head: &str) -> Option<PostMachining> {
    let face = if head == "front_post_machining" { Face::Top } else { Face::Bottom };
    let mode = match c.arg(0).and_then(|a| a.as_str())? {
        "counterbore" => PostMachiningMode::Counterbore,
        "countersink" => PostMachiningMode::Countersink,
        _ => return None,
    };
    let length = |h: &str| c.child(h).and_then(|s| s.arg(0)).and_then(|a| a.as_str()).and_then(parse_mm);
    Some(PostMachining { face, mode, size: length("size")?, depth: length("depth")?, angle: c.child_f64("angle").unwrap_or(0.0) })
}

/// Load the stub back-drill cuts of the pads and vias of `b` from the board node `root`.
pub fn read_drills(b: &mut Board, root: &Sexpr) {
    let Some(Value::Map(m)) = ext::get_value(root, DRILL_KEY) else { return };
    for f in b.footprints.iter_mut() {
        for p in f.pads.iter_mut() {
            if let Some(v) = m.get(&p.uuid) {
                p.padstack.set_stub_from_value(v);
            }
        }
    }
    for v in b.vias.iter_mut() {
        if let Some(x) = m.get(&v.uuid) {
            v.padstack.set_stub_from_value(x);
        }
    }
}

/// Write the stub back-drill cuts of the pads and vias of `b` into the board node `root`. The
/// property is removed when there is none. Layer-stop cuts and post-machining are KiCad nodes on
/// the pad or via (see `Padstack::backdrill_nodes`).
pub fn write_drills(b: &Board, root: &mut Sexpr) -> Result<(), ExtError> {
    let mut m: BTreeMap<String, Value> = BTreeMap::new();
    for f in b.footprints.iter() {
        for p in &f.pads {
            if let Some(v) = p.padstack.stub_to_value() {
                m.insert(p.uuid.clone(), v);
            }
        }
    }
    for v in b.vias.iter() {
        if let Some(x) = v.padstack.stub_to_value() {
            m.insert(v.uuid.clone(), x);
        }
    }
    if m.is_empty() {
        ext::remove(root, DRILL_KEY);
        return Ok(());
    }
    ext::set_value(root, DRILL_KEY, &Value::Map(m))
}

/// True if the back-drill of any pad or via differs between `a` and `b`.
pub fn drills_changed(a: &Board, b: &Board) -> bool {
    let drills = |x: &Board| -> Vec<(String, BackDrill)> {
        let pads = x.footprints.iter().flat_map(|f| f.pads.iter()).map(|p| (p.uuid.clone(), p.padstack.back_drill.clone()));
        let vias = x.vias.iter().map(|v| (v.uuid.clone(), v.padstack.back_drill.clone()));
        pads.chain(vias).collect()
    };
    drills(a) != drills(b)
}

/// A ratio the way KiCad writes it: up to six decimals, trailing zeros trimmed.
fn fmt_f(x: f64) -> String {
    let s = format!("{x:.6}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s.is_empty() || s == "-0" { "0".to_owned() } else { s.to_owned() }
}
