//! Layer stack: the ordered physical layers of the board, and the layer stackup item kind.
//!
//! Storage: everything KiCad has a place for lives in the `(setup (stackup ..))` node: layer
//! name, type, colour, thickness, material, epsilon_r, loss_tangent, sublayers, `copper_finish`
//! and `dielectric_constraints`; the board thickness is `(general (thickness ..))`. What KiCad
//! lacks goes in the `ticad:stack` extension property: via plating thickness, copper weight and
//! roughness model per layer, and surface finish layers (which have no KiCad node).
//!
//! The board thickness is not stored: [`LayerStack::total_thickness`] derives it. A board with no
//! stackup node reads as a default stack whose dielectrics make up the `general` thickness; the
//! file is rewritten only when the stack differs from what was read ([`changed`]). Once it is
//! rewritten, untouched layers may be reformatted (`4.50` becomes `4.5`, an explicit
//! `(thickness 0)` is dropped); the values are unchanged.

use crate::board::Board;
use crate::ext::{self, Value};
use crate::units::{fmt_mm, parse_mm, Nm};
use std::collections::BTreeMap;
use ticad_project::materials::{MaterialKind, Selection};
use ticad_sexpr::Sexpr;

/// Layer stackup item kind. Empty for now; the stack itself is [`LayerStack`] on the board.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Stackup {
    pub uuid: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StackKind {
    Copper,
    Dielectric,
    SolderMask,
    Silkscreen,
    Paste,
    SurfaceFinish,
    /// Flex-only layer types, in the stack of a flex board region (see `region`).
    Coverlay,
    Stiffener,
    Adhesive,
    BendArea,
    PressureSensitiveAdhesive,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RoughnessModel {
    None,
    Hammerstad,
    Huray,
    Groiss,
}

impl RoughnessModel {
    pub fn as_str(self) -> &'static str {
        match self {
            RoughnessModel::None => "none",
            RoughnessModel::Hammerstad => "hammerstad",
            RoughnessModel::Huray => "huray",
            RoughnessModel::Groiss => "groiss",
        }
    }
    pub fn parse(s: &str) -> Option<Self> {
        [RoughnessModel::None, RoughnessModel::Hammerstad, RoughnessModel::Huray, RoughnessModel::Groiss].into_iter().find(|m| m.as_str() == s)
    }
}

/// Surface roughness model of a copper surface: model and its factor (RMS roughness in
/// millimetres for Hammerstad and Groiss, nodule ratio for Huray).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Roughness {
    pub model: RoughnessModel,
    pub factor: f64,
}

impl Default for Roughness {
    fn default() -> Self {
        Roughness { model: RoughnessModel::None, factor: 0.0 }
    }
}

/// One homogeneous slab: a layer's own body, or one KiCad `addsublayer` part of a dielectric.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Slab {
    pub thickness: Nm,
    pub thickness_locked: bool,
    pub material: String,
    pub color: String,
    pub epsilon_r: Option<f64>,
    pub loss_tangent: Option<f64>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct StackLayer {
    /// KiCad layer name ("F.Cu", "dielectric 1", "F.Mask") or the name of a finish layer.
    pub name: String,
    pub kind: StackKind,
    /// "core" or "prepreg" for a dielectric; empty for other kinds.
    pub sub_type: String,
    pub slab: Slab,
    /// Further dielectric parts of this layer (KiCad `addsublayer`).
    pub sublayers: Vec<Slab>,
    /// Nominal copper weight in oz/ft^2 when set; see [`StackLayer::weight_oz`].
    pub weight: Option<f64>,
    pub roughness: Roughness,
}

/// Copper thickness of 1 oz/ft^2 in nanometres.
const OZ_NM: f64 = 34_798.0;

impl StackLayer {
    pub fn new(name: &str, kind: StackKind, thickness: Nm) -> StackLayer {
        StackLayer {
            name: name.to_owned(),
            kind,
            sub_type: String::new(),
            slab: Slab { thickness, ..Slab::default() },
            sublayers: Vec::new(),
            weight: None,
            roughness: Roughness::default(),
        }
    }

    /// Thickness of the whole layer including sublayers.
    pub fn thickness(&self) -> Nm {
        self.slab.thickness + self.sublayers.iter().map(|s| s.thickness).sum::<Nm>()
    }

    /// Copper weight in oz/ft^2: the set value, else derived from the thickness.
    pub fn weight_oz(&self) -> f64 {
        self.weight.unwrap_or(self.slab.thickness as f64 / OZ_NM)
    }

    /// Copies a material chosen from the library into this layer (REQ_BRD_033): the name and the
    /// nominal `epsilon_r` and `loss_tangent`. A copper selection sets `weight` from its
    /// `weight_oz`; any other selection leaves the weight alone.
    pub fn apply_material(&mut self, sel: &Selection) {
        self.slab.material = sel.name.clone();
        self.slab.epsilon_r = sel.values.get("epsilon_r").copied();
        self.slab.loss_tangent = sel.values.get("loss_tangent").copied();
        if sel.kind == MaterialKind::Copper {
            self.weight = sel.values.get("weight_oz").copied();
        }
    }

    fn kicad_type(&self) -> String {
        let side = if self.name.starts_with("B.") { "Bottom" } else { "Top" };
        match self.kind {
            StackKind::Copper => "copper".into(),
            StackKind::Dielectric => self.sub_type.clone(),
            StackKind::SolderMask => format!("{side} Solder Mask"),
            StackKind::Silkscreen => format!("{side} Silk Screen"),
            StackKind::Paste => format!("{side} Solder Paste"),
            StackKind::SurfaceFinish | StackKind::Coverlay | StackKind::Stiffener | StackKind::Adhesive | StackKind::BendArea | StackKind::PressureSensitiveAdhesive => String::new(),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct LayerStack {
    /// Top to bottom.
    pub layers: Vec<StackLayer>,
    /// Via barrel plating thickness.
    pub via_plating: Nm,
    /// KiCad `copper_finish` ("ENIG", "None", ...).
    pub copper_finish: String,
    pub dielectric_constraints: bool,
}

impl Default for LayerStack {
    fn default() -> Self {
        LayerStack::default_for(&["F.Cu".to_owned(), "B.Cu".to_owned()], 1_600_000)
    }
}

const COPPER_NM: Nm = 35_000;
const MASK_NM: Nm = 10_000;
const DEFAULT_PLATING_NM: Nm = 25_000;

impl LayerStack {
    /// The stack a board without a stackup node gets: silk, paste and mask outside, 35 um
    /// copper, and FR4 dielectrics that make up `total`.
    pub fn default_for(copper: &[String], total: Nm) -> LayerStack {
        let n = copper.len().max(1);
        let gaps = (n - 1).max(1) as Nm;
        // A total below the copper and mask is met by scaling those down, so the derived
        // thickness always equals `total`.
        let want = n as Nm * COPPER_NM + 2 * MASK_NM;
        let fill = (total - want).max(0);
        let (copper_nm, mask_nm) = if total >= want || want == 0 {
            (COPPER_NM, MASK_NM)
        } else {
            let k = total.max(0) as f64 / want as f64;
            ((COPPER_NM as f64 * k) as Nm, (MASK_NM as f64 * k) as Nm)
        };
        let short = if total >= want { 0 } else { total.max(0) - (n as Nm * copper_nm + 2 * mask_nm) };
        let mk = |name: &str, kind, t, color: &str| {
            let mut l = StackLayer::new(name, kind, t);
            l.slab.color = color.to_owned();
            l
        };
        let mut layers = vec![mk("F.SilkS", StackKind::Silkscreen, 0, "White"), mk("F.Paste", StackKind::Paste, 0, ""), mk("F.Mask", StackKind::SolderMask, mask_nm, "Green")];
        for (i, name) in copper.iter().enumerate() {
            layers.push(StackLayer::new(name, StackKind::Copper, copper_nm + if i == 0 { short } else { 0 }));
            if i + 1 < n || n == 1 {
                let mut d = StackLayer::new(&format!("dielectric {}", i + 1), StackKind::Dielectric, fill / gaps + if i == 0 { fill % gaps } else { 0 });
                d.sub_type = if n <= 2 || i % 2 == 1 { "core" } else { "prepreg" }.to_owned();
                d.slab.material = "FR4".into();
                d.slab.epsilon_r = Some(4.5);
                d.slab.loss_tangent = Some(0.02);
                layers.push(d);
            }
        }
        layers.extend([mk("B.Mask", StackKind::SolderMask, mask_nm, "Green"), mk("B.Paste", StackKind::Paste, 0, ""), mk("B.SilkS", StackKind::Silkscreen, 0, "White")]);
        LayerStack { layers, via_plating: DEFAULT_PLATING_NM, copper_finish: "None".into(), dielectric_constraints: false }
    }

    /// Board thickness: copper, dielectric and solder mask. Derived, never stored.
    pub fn total_thickness(&self) -> Nm {
        self.layers.iter().filter(|l| matches!(l.kind, StackKind::Copper | StackKind::Dielectric | StackKind::SolderMask)).map(StackLayer::thickness).sum()
    }

    /// Make the board `total` thick by resizing the main slab of the first dielectric; its
    /// sublayers are kept, so resizing back to the old total restores the exact prior stack.
    /// Returns false, changing nothing, if there is no dielectric, its thickness is locked, or
    /// `total` is below everything else.
    pub fn set_total_thickness(&mut self, total: Nm) -> bool {
        let Some(i) = self.layers.iter().position(|l| l.kind == StackKind::Dielectric) else { return false };
        if self.layers[i].slab.thickness_locked {
            return false;
        }
        let rest = self.total_thickness() - self.layers[i].slab.thickness;
        if total < rest {
            return false;
        }
        self.layers[i].slab.thickness = total - rest;
        true
    }

    pub fn layer(&self, name: &str) -> Option<&StackLayer> {
        self.layers.iter().find(|l| l.name == name)
    }

    pub fn layer_mut(&mut self, name: &str) -> Option<&mut StackLayer> {
        self.layers.iter_mut().find(|l| l.name == name)
    }
}

impl Board {
    /// Board thickness, derived from the layer stack.
    pub fn thickness(&self) -> Nm {
        self.stack.total_thickness()
    }
}

fn kind_of(type_: &str) -> StackKind {
    if type_ == "copper" {
        StackKind::Copper
    } else if type_.contains("Solder Mask") {
        StackKind::SolderMask
    } else if type_.contains("Silk Screen") {
        StackKind::Silkscreen
    } else if type_.contains("Solder Paste") {
        StackKind::Paste
    } else {
        StackKind::Dielectric
    }
}

fn num(n: &Sexpr) -> Option<f64> {
    n.arg(0)?.as_str()?.parse().ok()
}

fn read_field(s: &mut Slab, n: &Sexpr) {
    let Some(a) = n.arg(0).and_then(Sexpr::as_str) else { return };
    if n.is("thickness") {
        s.thickness = parse_mm(a).unwrap_or(0);
        s.thickness_locked = n.arg(1).and_then(Sexpr::as_str) == Some("locked");
    } else if n.is("material") {
        s.material = a.to_owned();
    } else if n.is("color") {
        s.color = a.to_owned();
    } else if n.is("epsilon_r") {
        s.epsilon_r = num(n);
    } else if n.is("loss_tangent") {
        s.loss_tangent = num(n);
    }
}

fn read_layer(n: &Sexpr) -> Option<StackLayer> {
    let name = n.arg(0)?.as_str()?.to_owned();
    let mut l = StackLayer::new(&name, StackKind::Dielectric, 0);
    let mut sub: Option<Slab> = None;
    for c in n.args().iter().skip(1) {
        if c.as_str() == Some("addsublayer") {
            l.sublayers.extend(sub.take());
            sub = Some(Slab::default());
        } else if c.is("type") && sub.is_none() {
            let t = c.arg(0).and_then(Sexpr::as_str).unwrap_or("");
            l.kind = kind_of(t);
            if l.kind == StackKind::Dielectric {
                l.sub_type = t.to_owned();
            }
        } else {
            read_field(sub.as_mut().unwrap_or(&mut l.slab), c);
        }
    }
    l.sublayers.extend(sub);
    Some(l)
}

fn fval(f: f64) -> Value {
    Value::Str(f.to_string())
}

fn getf(m: &BTreeMap<String, Value>, k: &str) -> Option<f64> {
    match m.get(k) {
        Some(Value::Str(s)) => s.parse().ok(),
        _ => None,
    }
}

/// Read the stack into `b`, whose copper layers are known. `general` is the `(general
/// (thickness ..))` value, used only to size the default stack.
pub fn read(b: &mut Board, root: &Sexpr, general: Nm) {
    let copper: Vec<String> = b.copper_stack().iter().map(|l| l.name()).collect();
    let node = root.child("setup").and_then(|s| s.child("stackup"));
    let mut st = LayerStack::default_for(&copper, general);
    if let Some(node) = node {
        st.layers = node.children("layer").filter_map(read_layer).collect();
        st.copper_finish = node.child_str("copper_finish").unwrap_or("None").to_owned();
        st.dielectric_constraints = node.child_str("dielectric_constraints") == Some("yes");
    }
    if let Some(Value::Map(m)) = ext::get_value(root, "stack") {
        if let Some(Value::Length(p)) = m.get("via_plating") {
            st.via_plating = *p;
        }
        if let Some(Value::List(ls)) = m.get("layers") {
            for e in ls {
                let Value::Map(e) = e else { continue };
                let Some(Value::Str(name)) = e.get("name") else { continue };
                let Some(l) = st.layer_mut(name) else { continue };
                l.weight = getf(e, "weight");
                if let (Some(Value::Str(r)), Some(f)) = (e.get("roughness"), getf(e, "factor")) {
                    if let Some(model) = RoughnessModel::parse(r) {
                        l.roughness = Roughness { model, factor: f };
                    }
                }
            }
        }
        if let Some(Value::List(fs)) = m.get("finish") {
            for e in fs {
                let Value::Map(e) = e else { continue };
                let (Some(Value::Str(name)), Some(Value::Int(at)), Some(Value::Length(t))) = (e.get("name"), e.get("at"), e.get("thickness")) else { continue };
                let mut l = StackLayer::new(name, StackKind::SurfaceFinish, *t);
                if let Some(Value::Str(s)) = e.get("material") {
                    l.slab.material = s.clone();
                }
                if let Some(Value::Str(s)) = e.get("color") {
                    l.slab.color = s.clone();
                }
                l.slab.epsilon_r = getf(e, "epsilon_r");
                l.slab.loss_tangent = getf(e, "loss_tangent");
                l.slab.thickness_locked = matches!(e.get("locked"), Some(Value::Bool(true)));
                st.layers.insert((*at).clamp(0, st.layers.len() as i64) as usize, l);
            }
        }
    }
    b.stack = st;
}

/// True if the stack differs from what was read, so a save must rewrite it.
pub fn changed(a: &Board, b: &Board) -> bool {
    a.stack != b.stack
}

fn field(head: &str, v: &str, quote: bool) -> Sexpr {
    Sexpr::list(vec![Sexpr::atom(head), if quote { Sexpr::string(v) } else { Sexpr::atom(v) }])
}

fn slab_fields(s: &Slab, out: &mut Vec<Sexpr>) {
    if !s.color.is_empty() {
        out.push(field("color", &s.color, true));
    }
    if s.thickness != 0 || s.thickness_locked {
        let mut t = field("thickness", &fmt_mm(s.thickness), false);
        if s.thickness_locked {
            t.as_list_mut().unwrap().push(Sexpr::atom("locked"));
        }
        out.push(t);
    }
    if !s.material.is_empty() {
        out.push(field("material", &s.material, true));
    }
    if let Some(e) = s.epsilon_r {
        out.push(field("epsilon_r", &e.to_string(), false));
    }
    if let Some(e) = s.loss_tangent {
        out.push(field("loss_tangent", &e.to_string(), false));
    }
}

fn layer_node(l: &StackLayer) -> Sexpr {
    let mut v = vec![Sexpr::atom("layer"), Sexpr::string(&l.name), field("type", &l.kicad_type(), true)];
    slab_fields(&l.slab, &mut v);
    for s in &l.sublayers {
        v.push(Sexpr::atom("addsublayer"));
        slab_fields(s, &mut v);
    }
    Sexpr::list(v)
}

/// Write the stack into `root` (the `kicad_pcb` node): the `(stackup)` node, the board
/// thickness in `(general)`, and the extension property for what KiCad has no node for.
pub fn write(b: &Board, root: &mut Sexpr) -> Result<(), ext::ExtError> {
    let st = &b.stack;
    if root.child("setup").is_none() {
        root.as_list_mut().ok_or(ext::ExtError::NotAList)?.push(Sexpr::list(vec![Sexpr::atom("setup")]));
    }
    let setup = root.child_mut("setup").ok_or(ext::ExtError::NotAList)?;
    if setup.child("stackup").is_none() {
        let items = setup.as_list_mut().ok_or(ext::ExtError::NotAList)?;
        items.insert(1.min(items.len()), Sexpr::list(vec![Sexpr::atom("stackup")]));
    }
    let node = setup.child_mut("stackup").ok_or(ext::ExtError::NotAList)?;
    // Keep what we do not model (castellated_pads, edge_plating, ...) in place.
    let keep: Vec<Sexpr> = node.args().iter().filter(|c| !c.is("layer") && !c.is("copper_finish") && !c.is("dielectric_constraints")).cloned().collect();
    let mut items = vec![Sexpr::atom("stackup")];
    items.extend(st.layers.iter().filter(|l| l.kind != StackKind::SurfaceFinish).map(layer_node));
    items.push(field("copper_finish", &st.copper_finish, true));
    items.push(field("dielectric_constraints", if st.dielectric_constraints { "yes" } else { "no" }, false));
    items.extend(keep);
    *node = Sexpr::list(items);
    if let Some(items) = root.child_mut("general").and_then(Sexpr::as_list_mut) {
        let t = field("thickness", &fmt_mm(st.total_thickness()), false);
        match items.iter().position(|c| c.is("thickness")) {
            Some(i) => items[i] = t,
            None => items.push(t),
        }
    }
    let mut m = BTreeMap::new();
    m.insert("via_plating".to_string(), Value::Length(st.via_plating));
    let mut extras = Vec::new();
    for l in &st.layers {
        if l.weight.is_none() && l.roughness.model == RoughnessModel::None {
            continue;
        }
        let mut e = BTreeMap::new();
        e.insert("name".to_string(), Value::Str(l.name.clone()));
        if let Some(w) = l.weight {
            e.insert("weight".to_string(), fval(w));
        }
        if l.roughness.model != RoughnessModel::None {
            e.insert("roughness".to_string(), Value::Str(l.roughness.model.as_str().into()));
            e.insert("factor".to_string(), fval(l.roughness.factor));
        }
        extras.push(Value::Map(e));
    }
    m.insert("layers".to_string(), Value::List(extras));
    let finish = st
        .layers
        .iter()
        .enumerate()
        .filter(|(_, l)| l.kind == StackKind::SurfaceFinish)
        .map(|(i, l)| {
            let mut e = BTreeMap::new();
            e.insert("at".to_string(), Value::Int(i as i64));
            e.insert("name".to_string(), Value::Str(l.name.clone()));
            e.insert("thickness".to_string(), Value::Length(l.slab.thickness));
            e.insert("material".to_string(), Value::Str(l.slab.material.clone()));
            e.insert("color".to_string(), Value::Str(l.slab.color.clone()));
            if let Some(v) = l.slab.epsilon_r {
                e.insert("epsilon_r".to_string(), fval(v));
            }
            if let Some(v) = l.slab.loss_tangent {
                e.insert("loss_tangent".to_string(), fval(v));
            }
            if l.slab.thickness_locked {
                e.insert("locked".to_string(), Value::Bool(true));
            }
            Value::Map(e)
        })
        .collect();
    m.insert("finish".to_string(), Value::List(finish));
    ext::set_value(root, "stack", &Value::Map(m))
}
