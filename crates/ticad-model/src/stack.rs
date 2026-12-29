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
//!
//! Via spans (the permitted layer pairs, see [`ViaSpan`]) are stored in the same property under
//! `spans`, by layer name. In memory they name layers by [`LayerUid`], so a reorder or rename
//! keeps them valid.

use crate::board::Board;
use crate::ext::{self, Value};
use crate::impedance_profile::ImpedanceProfile;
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

/// Identity of a stack layer. Assigned when the layer is created or read, unique within its stack,
/// and kept through reordering and renaming. Zero means not yet assigned.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct LayerUid(pub u32);

/// Kind of a via span: which copper layers the vias of that kind join.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ViaKind {
    /// Outermost copper to outermost copper.
    Through,
    /// One outer layer to one inner layer.
    Blind,
    /// Two inner layers.
    Buried,
    /// One outer layer to the adjacent inner layer.
    Micro,
    /// One outer layer to the layer two below, made of stacked micro vias.
    StackedMicro,
    /// One outer layer to the layer two below, with the micro vias staggered.
    StaggeredMicro,
}

impl ViaKind {
    pub fn as_str(self) -> &'static str {
        match self {
            ViaKind::Through => "through",
            ViaKind::Blind => "blind",
            ViaKind::Buried => "buried",
            ViaKind::Micro => "micro",
            ViaKind::StackedMicro => "stacked_micro",
            ViaKind::StaggeredMicro => "staggered_micro",
        }
    }
    pub fn parse(s: &str) -> Option<Self> {
        const ALL: [ViaKind; 6] = [ViaKind::Through, ViaKind::Blind, ViaKind::Buried, ViaKind::Micro, ViaKind::StackedMicro, ViaKind::StaggeredMicro];
        ALL.into_iter().find(|k| k.as_str() == s)
    }
}

/// A permitted via span: a named pair of copper layers joined by vias of one kind.
#[derive(Clone, Debug, PartialEq)]
pub struct ViaSpan {
    pub name: String,
    pub kind: ViaKind,
    pub from: LayerUid,
    pub to: LayerUid,
}

/// Why [`LayerStack::add_span`] refused a span.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SpanError {
    /// A layer of the span is not in the stack.
    MissingLayer,
    /// A layer of the span is not a copper layer.
    NotCopper,
    /// Both ends are the same layer.
    SameLayer,
    /// The layers are not where the kind allows (see [`ViaKind`]).
    Geometry,
    /// Another span has this name.
    DuplicateName,
}

/// A layer is compared by content: its identity ([`StackLayer::uid`]) is not part of equality,
/// since a reload hands out fresh identities for the same file contents.
#[derive(Clone, Debug)]
pub struct StackLayer {
    /// Identity, see [`LayerUid`]. Not compared by `==`.
    pub uid: LayerUid,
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
    /// Optional cavity height in nanometres for embedded components on this layer (REQ_BRD_046).
    pub cavity_height: Option<Nm>,
}

impl PartialEq for StackLayer {
    fn eq(&self, o: &Self) -> bool {
        self.name == o.name
            && self.kind == o.kind
            && self.sub_type == o.sub_type
            && self.slab == o.slab
            && self.sublayers == o.sublayers
            && self.weight == o.weight
            && self.roughness == o.roughness
            && self.cavity_height == o.cavity_height
    }
}

/// Copper thickness of 1 oz/ft^2 in nanometres.
const OZ_NM: f64 = 34_798.0;

impl StackLayer {
    pub fn new(name: &str, kind: StackKind, thickness: Nm) -> StackLayer {
        StackLayer {
            uid: LayerUid(0),
            name: name.to_owned(),
            kind,
            sub_type: String::new(),
            slab: Slab { thickness, ..Slab::default() },
            sublayers: Vec::new(),
            weight: None,
            roughness: Roughness::default(),
            cavity_height: None,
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

/// A span read from the file that cannot be held in memory: its kind is unknown or a layer it
/// names is not in the stack. Kept as read and written back unchanged, so a load never loses it.
#[derive(Clone, Debug, PartialEq)]
pub struct UnresolvedSpan {
    pub name: String,
    pub kind: String,
    pub from: String,
    pub to: String,
}

/// The override value that says a layer has no reference plane on that side.
pub const NO_REFERENCE: &str = "none";

/// The user's choice of reference layers for one copper layer (REQ_RTE_171). A side holds a copper
/// layer name or [`NO_REFERENCE`]; a side left `None` is derived from the stack.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ReferenceOverride {
    pub above: Option<String>,
    pub below: Option<String>,
}

#[derive(Clone, Debug)]
pub struct LayerStack {
    /// Top to bottom.
    pub layers: Vec<StackLayer>,
    /// Via barrel plating thickness.
    pub via_plating: Nm,
    /// KiCad `copper_finish` ("ENIG", "None", ...).
    pub copper_finish: String,
    pub dielectric_constraints: bool,
    /// Permitted via spans; see [`LayerStack::add_span`]. A span whose geometry no longer fits
    /// the layers is kept and reported by [`LayerStack::invalid_spans`].
    pub spans: Vec<ViaSpan>,
    /// Spans read from the file that could not be resolved; see [`UnresolvedSpan`].
    pub unresolved_spans: Vec<UnresolvedSpan>,
    /// Last layer identity handed out.
    uid_next: u32,
    /// When true, stack edits mirror to the symmetric layer about the stack centre.
    pub symmetric: bool,
    /// Whether the via barrel (z-axis) length and delay count in net totals (REQ_RTE_071). On
    /// unless switched off; stored in the `ticad:stack` property only when off.
    pub via_length_in_totals: bool,
    /// Per-layer override of the effective dielectric constant used for propagation velocity,
    /// by copper layer name (REQ_RTE_071); a layer without an entry derives it from the stack.
    pub er_eff_override: BTreeMap<String, f64>,
    /// Effective dielectric constant of the pad-to-die (package) path, used to turn a pad's
    /// package length into a delay where the pad gives no delay of its own (REQ_RTE_072). `None`
    /// takes the default FR4 value.
    pub package_er_eff: Option<f64>,
    /// Per-layer override of the reference planes, by copper layer name (REQ_RTE_171). The planes
    /// themselves are derived, never stored.
    pub reference_override: BTreeMap<String, ReferenceOverride>,
    /// Named impedance targets (REQ_BRD_038), in the order they were added.
    pub impedance_profiles: Vec<ImpedanceProfile>,
}

impl PartialEq for LayerStack {
    /// Equal when the file would record the same stack. Layer identities are not compared; a
    /// span is compared by the names of its layers, so spans differ only when they name
    /// different layers or kinds.
    fn eq(&self, o: &Self) -> bool {
        self.via_plating == o.via_plating
            && self.copper_finish == o.copper_finish
            && self.dielectric_constraints == o.dielectric_constraints
            && self.symmetric == o.symmetric
            && self.via_length_in_totals == o.via_length_in_totals
            && self.er_eff_override == o.er_eff_override
            && self.package_er_eff == o.package_er_eff
            && self.reference_override == o.reference_override
            && self.impedance_profiles == o.impedance_profiles
            && self.layers == o.layers
            && self.unresolved_spans == o.unresolved_spans
            && self.span_keys() == o.span_keys()
    }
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
        let mut st = LayerStack {
            layers,
            via_plating: DEFAULT_PLATING_NM,
            copper_finish: "None".into(),
            dielectric_constraints: false,
            spans: Vec::new(),
            unresolved_spans: Vec::new(),
            uid_next: 0,
            symmetric: false,
            via_length_in_totals: true,
            er_eff_override: BTreeMap::new(),
            package_er_eff: None,
            reference_override: BTreeMap::new(),
            impedance_profiles: Vec::new(),
        };
        st.assign_uids();
        st
    }

    /// Give every layer without an identity a new one.
    pub fn assign_uids(&mut self) {
        for l in self.layers.iter_mut().filter(|l| l.uid == LayerUid(0)) {
            self.uid_next += 1;
            l.uid = LayerUid(self.uid_next);
        }
    }

    /// Insert a layer at position `at` (top to bottom, clamped to the stack) and give it a new
    /// identity, which is returned. Use this rather than pushing onto `layers`, which leaves the
    /// layer without one.
    pub fn insert_layer(&mut self, at: usize, mut layer: StackLayer) -> LayerUid {
        self.uid_next += 1;
        layer.uid = LayerUid(self.uid_next);
        let uid = layer.uid;
        self.layers.insert(at.min(self.layers.len()), layer);
        uid
    }

    /// The layer with this identity. Zero, the unassigned identity, names no layer.
    pub fn layer_by_uid(&self, uid: LayerUid) -> Option<&StackLayer> {
        if uid == LayerUid(0) {
            return None;
        }
        self.layers.iter().find(|l| l.uid == uid)
    }

    /// Position of a copper layer among the copper layers, top to bottom.
    fn copper_pos(&self, uid: LayerUid) -> Result<usize, SpanError> {
        let l = self.layer_by_uid(uid).ok_or(SpanError::MissingLayer)?;
        if l.kind != StackKind::Copper {
            return Err(SpanError::NotCopper);
        }
        self.layers.iter().filter(|c| c.kind == StackKind::Copper).position(|c| c.uid == uid).ok_or(SpanError::MissingLayer)
    }

    /// Whether a span's layers and kind fit the stack as it is now. Does not check the name.
    fn check_geometry(&self, span: &ViaSpan) -> Result<(), SpanError> {
        let a = self.copper_pos(span.from)?;
        let b = self.copper_pos(span.to)?;
        if a == b {
            return Err(SpanError::SameLayer);
        }
        let n = self.layers.iter().filter(|c| c.kind == StackKind::Copper).count();
        if !geometry_ok(span.kind, a, b, n) {
            return Err(SpanError::Geometry);
        }
        Ok(())
    }

    /// Add a permitted via span. Both layers must be copper layers of this stack, distinct, with
    /// the name unused, and placed as the kind requires: through spans the outermost pair; blind
    /// spans exactly one outer layer; buried spans no outer layer; micro spans one outer layer
    /// and the adjacent layer; stacked and staggered micro spans one outer layer and the layer
    /// two below it.
    pub fn add_span(&mut self, span: ViaSpan) -> Result<(), SpanError> {
        if self.spans.iter().any(|s| s.name == span.name) {
            return Err(SpanError::DuplicateName);
        }
        self.check_geometry(&span)?;
        self.spans.push(span);
        Ok(())
    }

    /// Spans whose layers or positions no longer fit the stack, with the reason. Such a span
    /// stays in `spans` (so it is saved and reloaded) but answers for nothing; see
    /// [`LayerStack::spans_between`].
    pub fn invalid_spans(&self) -> Vec<(&ViaSpan, SpanError)> {
        self.spans.iter().filter_map(|s| self.check_geometry(s).err().map(|e| (s, e))).collect()
    }

    /// Whether a defined, still valid via span joins these two layers, in either order.
    pub fn span_allowed(&self, from: LayerUid, to: LayerUid) -> bool {
        !self.spans_between(from, to).is_empty()
    }

    /// The defined via spans joining these two layers, in either order, that the stack still
    /// permits (see [`LayerStack::invalid_spans`]).
    pub fn spans_between(&self, a: LayerUid, b: LayerUid) -> Vec<&ViaSpan> {
        self.spans.iter().filter(|s| ((s.from == a && s.to == b) || (s.from == b && s.to == a)) && self.check_geometry(s).is_ok()).collect()
    }

    /// Each span by its name and kind and the names of its layers, for comparing stacks.
    fn span_keys(&self) -> Vec<(&str, ViaKind, Option<&str>, Option<&str>)> {
        let name = |u| self.layer_by_uid(u).map(|l| l.name.as_str());
        self.spans.iter().map(|s| (s.name.as_str(), s.kind, name(s.from), name(s.to))).collect()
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

/// Whether the copper positions `a` and `b` (top to bottom, of `n` copper layers) are where a
/// span of `kind` may join them. Assumes `a != b`.
fn geometry_ok(kind: ViaKind, a: usize, b: usize, n: usize) -> bool {
    let (lo, hi) = (a.min(b), a.max(b));
    let outer = |i: usize| i == 0 || i + 1 == n;
    let outer_ends = outer(lo) as u8 + outer(hi) as u8;
    match kind {
        ViaKind::Through => lo == 0 && hi + 1 == n,
        ViaKind::Blind => outer_ends == 1,
        ViaKind::Buried => outer_ends == 0,
        ViaKind::Micro => outer_ends == 1 && hi - lo == 1,
        ViaKind::StackedMicro | ViaKind::StaggeredMicro => outer_ends == 1 && hi - lo == 2,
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

fn span_value(name: &str, kind: &str, from: &str, to: &str) -> Value {
    let mut e = BTreeMap::new();
    e.insert("name".to_string(), Value::Str(name.to_owned()));
    e.insert("kind".to_string(), Value::Str(kind.to_owned()));
    e.insert("from".to_string(), Value::Str(from.to_owned()));
    e.insert("to".to_string(), Value::Str(to.to_owned()));
    Value::Map(e)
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
        if let Some(Value::Bool(sym)) = m.get("symmetric") {
            st.symmetric = *sym;
        }
        if let Some(Value::Bool(on)) = m.get("via_length") {
            st.via_length_in_totals = *on;
        }
        if let Some(e) = getf(&m, "package_er").filter(|e| e.is_finite()) {
            st.package_er_eff = Some(e);
        }
        if let Some(Value::Map(o)) = m.get("er_eff") {
            for (name, v) in o {
                if let Value::Str(t) = v
                    && let Ok(e) = t.parse::<f64>()
                    && e.is_finite()
                {
                    st.er_eff_override.insert(name.clone(), e);
                }
            }
        }
        if let Some(Value::Map(o)) = m.get("reference") {
            for (name, v) in o {
                let Value::Map(v) = v else { continue };
                let side = |k: &str| match v.get(k) {
                    Some(Value::Str(s)) => Some(s.clone()),
                    _ => None,
                };
                let chosen = ReferenceOverride { above: side("above"), below: side("below") };
                if chosen != ReferenceOverride::default() {
                    st.reference_override.insert(name.clone(), chosen);
                }
            }
        }
        if let Some(Value::List(ps)) = m.get("impedance") {
            st.impedance_profiles = ps.iter().filter_map(ImpedanceProfile::from_value).collect();
        }
        if let Some(Value::List(ls)) = m.get("layers") {
            for e in ls {
                let Value::Map(e) = e else { continue };
                let Some(Value::Str(name)) = e.get("name") else { continue };
                let Some(l) = st.layer_mut(name) else { continue };
                l.weight = getf(e, "weight");
                if let Some(Value::Length(c)) = e.get("cavity_height") {
                    l.cavity_height = Some(*c);
                }
                if let (Some(Value::Str(r)), Some(f)) = (e.get("roughness"), getf(e, "factor"))
                    && let Some(model) = RoughnessModel::parse(r) {
                        l.roughness = Roughness { model, factor: f };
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
    st.assign_uids();
    if let Some(Value::Map(m)) = ext::get_value(root, "stack")
        && let Some(Value::List(ss)) = m.get("spans") {
            for e in ss {
                if let Value::Map(e) = e {
                    read_span(&mut st, e);
                }
            }
        }
    b.stack = st;
}

/// Read one span by layer name. A span whose kind is unknown or whose layer is missing cannot be
/// held in memory and is kept as an [`UnresolvedSpan`]. A span whose geometry the stack does not
/// permit is kept in `spans` and reported by [`LayerStack::invalid_spans`]. Nothing is dropped.
fn read_span(st: &mut LayerStack, e: &BTreeMap<String, Value>) {
    let (Some(Value::Str(name)), Some(Value::Str(kind)), Some(Value::Str(from)), Some(Value::Str(to))) = (e.get("name"), e.get("kind"), e.get("from"), e.get("to")) else {
        return;
    };
    let resolved = match (ViaKind::parse(kind), st.layer(from).map(|l| l.uid), st.layer(to).map(|l| l.uid)) {
        (Some(kind), Some(from), Some(to)) if !st.spans.iter().any(|s| &s.name == name) => Some(ViaSpan { name: name.clone(), kind, from, to }),
        _ => None,
    };
    match resolved {
        Some(span) => st.spans.push(span),
        None => st.unresolved_spans.push(UnresolvedSpan { name: name.clone(), kind: kind.clone(), from: from.clone(), to: to.clone() }),
    }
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
    if st.symmetric {
        m.insert("symmetric".to_string(), Value::Bool(true));
    }
    if !st.via_length_in_totals {
        m.insert("via_length".to_string(), Value::Bool(false));
    }
    if let Some(e) = st.package_er_eff {
        m.insert("package_er".to_string(), fval(e));
    }
    if !st.er_eff_override.is_empty() {
        let o = st.er_eff_override.iter().map(|(k, v)| (k.clone(), fval(*v))).collect();
        m.insert("er_eff".to_string(), Value::Map(o));
    }
    if !st.reference_override.is_empty() {
        let o = st.reference_override.iter().map(|(name, r)| {
            let sides = [("above", &r.above), ("below", &r.below)];
            let v = sides.into_iter().filter_map(|(k, s)| s.as_ref().map(|s| (k.to_string(), Value::Str(s.clone())))).collect();
            (name.clone(), Value::Map(v))
        });
        m.insert("reference".to_string(), Value::Map(o.collect()));
    }
    if !st.impedance_profiles.is_empty() {
        m.insert("impedance".to_string(), Value::List(st.impedance_profiles.iter().map(ImpedanceProfile::to_value).collect()));
    }
    let mut extras = Vec::new();
    for l in &st.layers {
        if l.weight.is_none() && l.roughness.model == RoughnessModel::None && l.cavity_height.is_none() {
            continue;
        }
        let mut e = BTreeMap::new();
        e.insert("name".to_string(), Value::Str(l.name.clone()));
        if let Some(w) = l.weight {
            e.insert("weight".to_string(), fval(w));
        }
        if let Some(c) = l.cavity_height {
            e.insert("cavity_height".to_string(), Value::Length(c));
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
    if !st.spans.is_empty() || !st.unresolved_spans.is_empty() {
        // A span names its layers by identity; written by name. A span whose layer has no
        // identity (it was never assigned) is written as unresolved, so it is not lost.
        let mut spans: Vec<Value> = st
            .spans
            .iter()
            .map(|s| {
                let from = st.layer_by_uid(s.from).map(|l| l.name.clone()).unwrap_or_default();
                let to = st.layer_by_uid(s.to).map(|l| l.name.clone()).unwrap_or_default();
                span_value(&s.name, s.kind.as_str(), &from, &to)
            })
            .collect();
        spans.extend(st.unresolved_spans.iter().map(|u| span_value(&u.name, &u.kind, &u.from, &u.to)));
        m.insert("spans".to_string(), Value::List(spans));
    }
    ext::set_value(root, "stack", &Value::Map(m))
}
