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
/// Board extension property: a map from pad or via uuid to that padstack's `drill_to_value`
/// (back-drill and post-machining). Layers are named in the file and resolved by identity on read.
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

/// Which face(s) a back-drill cuts from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BackDrillSide {
    Top,
    Bottom,
    Both,
}

/// How far a back-drill goes from its face.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BackDrillStop {
    /// Down to the layer's depth. The stop layer keeps its copper; it is referenced by stack
    /// identity, so it survives renaming and reordering of the other layers.
    Layer(LayerUid),
    /// Down to a depth that leaves a stub of this length (copper beyond the drill end, measured
    /// from the far face) on the barrel.
    Stub(Nm),
}

/// A back-drill of the barrel from one or both faces, with its own diameter.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BackDrill {
    pub side: BackDrillSide,
    pub stop: BackDrillStop,
    pub size: Nm,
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
/// `back_drill` and `post_machining` are stored with the board (see `drill_to_value`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Padstack {
    pub uuid: String,
    pub mode: PadstackMode,
    pub layers: Vec<(LayerId, LayerShape)>,
    pub extra: Vec<(LayerId, LayerExtra)>,
    pub back_drill: Option<BackDrill>,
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

    /// The copper layers that keep the barrel after the back-drill, top to bottom. Without a
    /// back-drill that is every copper layer of `stack`. Depths are measured from the top face.
    /// A layer stop names a layer whose identity is not in `stack` and cuts nothing.
    pub fn copper_span_after_backdrill(&self, stack: &LayerStack) -> Vec<LayerId> {
        let copper = copper_depths(stack);
        let Some(bd) = &self.back_drill else { return copper.iter().map(|c| c.1).collect() };
        let total = stack.total_thickness();
        // Depth of the end of the cut from the top face, and from the bottom face.
        let end = |uid: &LayerUid| copper.iter().find(|c| c.0 == *uid).map(|c| c.2);
        let (from_top, from_bottom) = match (&bd.stop, bd.side) {
            (BackDrillStop::Layer(uid), BackDrillSide::Top) => (end(uid), None),
            (BackDrillStop::Layer(uid), BackDrillSide::Bottom) => (None, end(uid)),
            (BackDrillStop::Layer(uid), BackDrillSide::Both) => (end(uid), end(uid)),
            (BackDrillStop::Stub(l), BackDrillSide::Top) => (Some(total - l), None),
            (BackDrillStop::Stub(l), BackDrillSide::Bottom) => (None, Some(*l)),
            (BackDrillStop::Stub(l), BackDrillSide::Both) => (Some(total - l), Some(*l)),
        };
        // From the top, copper above the end goes; from the bottom, copper below the end goes.
        copper
            .iter()
            .filter(|(_, _, d)| !(from_top.is_some_and(|e| *d < e) || from_bottom.is_some_and(|e| *d > e)))
            .map(|c| c.1)
            .collect()
    }

    /// Set the back-drill and post-machining from the board value `v` (see `drill_to_value`).
    /// Parts that do not parse are dropped.
    pub fn set_drill_from_value(&mut self, v: &Value, stack: &LayerStack) {
        let Value::Map(m) = v else { return };
        self.back_drill = m.get("back_drill").and_then(|x| back_drill_from_value(x, stack));
        self.post_machining = match m.get("post_machining") {
            Some(Value::List(items)) => items.iter().filter_map(post_machining_from_value).collect(),
            _ => Vec::new(),
        };
    }

    /// The board extension value holding the back-drill and post-machining, or `None` when
    /// neither is set. Layers are written by name.
    pub fn drill_to_value(&self, stack: &LayerStack) -> Option<Value> {
        let mut m = BTreeMap::new();
        if let Some(v) = self.back_drill.as_ref().and_then(|bd| back_drill_value(bd, stack)) {
            m.insert("back_drill".to_owned(), v);
        }
        if !self.post_machining.is_empty() {
            m.insert("post_machining".to_owned(), Value::List(self.post_machining.iter().map(post_machining_value).collect()));
        }
        (!m.is_empty()).then_some(Value::Map(m))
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

/// The copper layers of `stack`, top to bottom, each with the depth of its top face.
fn copper_depths(stack: &LayerStack) -> Vec<(LayerUid, LayerId, Nm)> {
    let mut depth = 0;
    let mut out = Vec::new();
    for l in &stack.layers {
        if l.kind == StackKind::Copper {
            if let Some(id) = LayerId::from_name(&l.name) {
                out.push((l.uid, id, depth));
            }
        }
        if matches!(l.kind, StackKind::Copper | StackKind::Dielectric | StackKind::SolderMask) {
            depth += l.thickness();
        }
    }
    out
}

fn back_drill_value(bd: &BackDrill, stack: &LayerStack) -> Option<Value> {
    let side = match bd.side {
        BackDrillSide::Top => "top",
        BackDrillSide::Bottom => "bottom",
        BackDrillSide::Both => "both",
    };
    let mut m = BTreeMap::from([("side".to_owned(), Value::Str(side.to_owned())), ("size".to_owned(), Value::Length(bd.size))]);
    match &bd.stop {
        BackDrillStop::Layer(uid) => {
            // An unknown identity is written as an empty name, which reads back as no layer.
            let name = stack.layer_by_uid(*uid).map_or_else(String::new, |l| l.name.clone());
            m.insert("stop".to_owned(), Value::Str(name));
        }
        BackDrillStop::Stub(l) => {
            m.insert("stub".to_owned(), Value::Length(*l));
        }
    }
    Some(Value::Map(m))
}

fn back_drill_from_value(v: &Value, stack: &LayerStack) -> Option<BackDrill> {
    let Value::Map(m) = v else { return None };
    let side = match m.get("side") {
        Some(Value::Str(s)) if s == "top" => BackDrillSide::Top,
        Some(Value::Str(s)) if s == "bottom" => BackDrillSide::Bottom,
        Some(Value::Str(s)) if s == "both" => BackDrillSide::Both,
        _ => return None,
    };
    let Some(Value::Length(size)) = m.get("size") else { return None };
    let stop = match (m.get("stop"), m.get("stub")) {
        (Some(Value::Str(name)), _) => BackDrillStop::Layer(stack.layer(name).map_or(LayerUid(0), |l| l.uid)),
        (None, Some(Value::Length(l))) => BackDrillStop::Stub(*l),
        _ => return None,
    };
    Some(BackDrill { side, stop, size: *size })
}

fn post_machining_value(p: &PostMachining) -> Value {
    let face = match p.face {
        Face::Top => "top",
        Face::Bottom => "bottom",
    };
    let mode = match p.mode {
        PostMachiningMode::Counterbore => "counterbore",
        PostMachiningMode::Countersink => "countersink",
    };
    Value::Map(BTreeMap::from([
        ("face".to_owned(), Value::Str(face.to_owned())),
        ("mode".to_owned(), Value::Str(mode.to_owned())),
        ("size".to_owned(), Value::Length(p.size)),
        ("depth".to_owned(), Value::Length(p.depth)),
        ("angle".to_owned(), Value::Str(p.angle.to_string())),
    ]))
}

fn post_machining_from_value(v: &Value) -> Option<PostMachining> {
    let Value::Map(m) = v else { return None };
    let face = match m.get("face") {
        Some(Value::Str(s)) if s == "top" => Face::Top,
        Some(Value::Str(s)) if s == "bottom" => Face::Bottom,
        _ => return None,
    };
    let mode = match m.get("mode") {
        Some(Value::Str(s)) if s == "counterbore" => PostMachiningMode::Counterbore,
        Some(Value::Str(s)) if s == "countersink" => PostMachiningMode::Countersink,
        _ => return None,
    };
    let (Some(Value::Length(size)), Some(Value::Length(depth))) = (m.get("size"), m.get("depth")) else { return None };
    let angle = match m.get("angle") {
        Some(Value::Str(s)) => s.parse::<f64>().ok()?,
        _ => return None,
    };
    Some(PostMachining { face, mode, size: *size, depth: *depth, angle })
}

/// Load the back-drills and post-machining of the pads and vias of `b` from the board node
/// `root`. Runs after the stack is read, so the stop layers resolve to their identities.
pub fn read_drills(b: &mut Board, root: &Sexpr) {
    let Some(Value::Map(m)) = ext::get_value(root, DRILL_KEY) else { return };
    let stack = &b.stack;
    for f in b.footprints.iter_mut() {
        for p in f.pads.iter_mut() {
            if let Some(v) = m.get(&p.uuid) {
                p.padstack.set_drill_from_value(v, stack);
            }
        }
    }
    for v in b.vias.iter_mut() {
        if let Some(x) = m.get(&v.uuid) {
            v.padstack.set_drill_from_value(x, stack);
        }
    }
}

/// Write the back-drills and post-machining of the pads and vias of `b` into the board node
/// `root`. The property is removed when none is set.
pub fn write_drills(b: &Board, root: &mut Sexpr) -> Result<(), ExtError> {
    let stack = &b.stack;
    let mut m: BTreeMap<String, Value> = BTreeMap::new();
    for f in b.footprints.iter() {
        for p in &f.pads {
            if let Some(v) = p.padstack.drill_to_value(stack) {
                m.insert(p.uuid.clone(), v);
            }
        }
    }
    for v in b.vias.iter() {
        if let Some(x) = v.padstack.drill_to_value(stack) {
            m.insert(v.uuid.clone(), x);
        }
    }
    if m.is_empty() {
        ext::remove(root, DRILL_KEY);
        return Ok(());
    }
    ext::set_value(root, DRILL_KEY, &Value::Map(m))
}

/// True if the back-drill or post-machining of any pad or via differs between `a` and `b`.
pub fn drills_changed(a: &Board, b: &Board) -> bool {
    let drills = |x: &Board| -> Vec<(String, Option<BackDrill>, Vec<PostMachining>)> {
        let pads = x.footprints.iter().flat_map(|f| f.pads.iter()).map(|p| (p.uuid.clone(), p.padstack.back_drill.clone(), p.padstack.post_machining.clone()));
        let vias = x.vias.iter().map(|v| (v.uuid.clone(), v.padstack.back_drill.clone(), v.padstack.post_machining.clone()));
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
