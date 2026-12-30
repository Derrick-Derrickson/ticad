//! Padstack definition: the copper shape and size of a pad or via on each copper layer.
//!
//! KiCad's `(padstack ...)` node has three modes. In `normal` mode the pad's own shape and
//! size apply on every copper layer and no node is written. In `front_inner_back` mode the
//! stack lists the top, one shared inner and the bottom layer. In `custom` mode every copper
//! layer is listed. One definition serves pads and vias.

use std::collections::BTreeMap;

use crate::board::{Board, PadShape, Via};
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
    let protection: BTreeMap<String, Value> = f.pads.iter().filter_map(|p| Some((p.uuid.clone(), p.padstack.protection_to_value(p.stored_test_point())?))).collect();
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
    let protection: BTreeMap<String, Value> = b.vias.iter().filter_map(|v| Some((v.uuid.clone(), v.padstack.protection_to_value(v.padstack.test_point)?))).collect();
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

/// True if the shapes, the protection, the test point, the library name, the slot or the sizing
/// expressions of the vias differ between `a` and `b`.
pub fn vias_changed(a: &Board, b: &Board) -> bool {
    let of = |v: &Via| {
        let p = &v.padstack;
        (p.extra_to_value(), p.protection_to_value(p.test_point), p.protection, p.test_point)
    };
    let shapes = |x: &Board| -> BTreeMap<String, _> { x.vias.iter().map(|v| (v.uuid.clone(), of(v))).collect() };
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
/// for a counterbore). A countersink may have a zero depth: its diameter and angle then give it
/// (see [`PostMachining::machined_depth`]).
#[derive(Clone, Debug, PartialEq)]
pub struct PostMachining {
    pub face: Face,
    pub mode: PostMachiningMode,
    pub size: Nm,
    pub depth: Nm,
    pub angle: f64,
}

impl PostMachining {
    /// The depth to machine in a finished hole of diameter `hole`: the stated depth, or for a
    /// countersink without one the depth at which its cone narrows to the hole. `None` if the
    /// feature does not give a positive depth.
    pub fn machined_depth(&self, hole: Nm) -> Option<Nm> {
        if self.depth != 0 {
            return (self.depth > 0).then_some(self.depth);
        }
        let cone = self.mode == PostMachiningMode::Countersink && self.angle > 0.0 && self.angle < 180.0;
        if !cone || hole <= 0 || self.size <= hole {
            return None;
        }
        let depth = ((self.size - hole) as f64 / 2.0 / (self.angle / 2.0).to_radians().tan()).round() as Nm;
        (depth > 0).then_some(depth)
    }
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

impl Protection {
    /// Read the KiCad protection nodes of a pad or via node `e`: `tenting`, `covering` and
    /// `plugging` per side (`(front yes)`, `(back no)`, ...), and `capping` and `filling` with one
    /// value for both sides. A value is `yes` or `no`; `none` leaves it unset. A side is set when
    /// its tenting is `yes` or `no`, or its covering or plugging is `yes`. The capping and filling
    /// apply to the set sides, and set both sides (tented) when no side is set.
    pub fn from_node(e: &Sexpr) -> Protection {
        let flag = |head: &str, side: Option<&str>| -> Option<bool> {
            let c = e.child(head)?;
            let v = match side {
                Some(s) => c.child_str(s)?,
                None => c.arg(0)?.as_str()?,
            };
            match v {
                "yes" => Some(true),
                "no" => Some(false),
                _ => None,
            }
        };
        let side = |s: &str| {
            let tented = flag("tenting", Some(s));
            let covered = flag("covering", Some(s)) == Some(true);
            let plugged = flag("plugging", Some(s)) == Some(true);
            (tented.is_some() || covered || plugged).then_some(SideProtection { open: tented == Some(false), covered, plugged, ..Default::default() })
        };
        let capped = flag("capping", None) == Some(true);
        let filled = flag("filling", None) == Some(true);
        let mut p = Protection { top: side("front"), bottom: side("back") };
        if (capped || filled) && p.top.is_none() && p.bottom.is_none() {
            p.top = Some(SideProtection::default());
            p.bottom = Some(SideProtection::default());
        }
        for s in [&mut p.top, &mut p.bottom].into_iter().flatten() {
            s.capped = capped;
            s.filled = filled;
        }
        p
    }

    /// The KiCad protection nodes that express this protection, in the order KiCad writes them.
    /// Empty when no side is set. `tenting`, `covering` and `plugging` are `yes`, `no` or `none`
    /// per side; `capping` and `filling` are `yes` when any set side has them, else `no`.
    pub fn to_nodes(&self) -> Vec<Sexpr> {
        let sides = [self.top, self.bottom];
        if sides.iter().all(Option::is_none) {
            return Vec::new();
        }
        let a = |s: &str| Sexpr::Atom(s.to_owned());
        let per_side = |head: &str, f: fn(&SideProtection) -> bool| {
            let v = |s: &Option<SideProtection>| match s {
                None => "none",
                Some(x) if f(x) => "yes",
                Some(_) => "no",
            };
            Sexpr::List(vec![
                a(head),
                Sexpr::List(vec![a("front"), a(v(&self.top))]),
                Sexpr::List(vec![a("back"), a(v(&self.bottom))]),
            ])
        };
        let whole = |head: &str, f: fn(&SideProtection) -> bool| {
            let on = sides.iter().flatten().any(&f);
            Sexpr::List(vec![a(head), a(if on { "yes" } else { "no" })])
        };
        vec![
            per_side("tenting", |x| !x.open),
            per_side("covering", |x| x.covered),
            per_side("plugging", |x| x.plugged),
            whole("capping", |x| x.capped),
            whole("filling", |x| x.filled),
        ]
    }

    /// Can KiCad's nodes express this protection exactly? When not, the extension value keeps it.
    pub fn is_native(&self) -> bool {
        let mut nodes = vec![Sexpr::Atom("pad".to_owned())];
        nodes.extend(self.to_nodes());
        Protection::from_node(&Sexpr::List(nodes)) == *self
    }
}

/// The IPC-4761 via protection types. Each type is its two-sided form: the same protection on
/// both sides, except type III (plugged on the top, tented on the bottom). The single-sided
/// variants (Ia, IIa, IIIa, IVa, VIa) are not separate types here; a side is set on a `Protection`
/// directly.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IpcType {
    /// Type I: tented on both sides.
    I,
    /// Type II: tented and covered on both sides.
    II,
    /// Type III: plugged on the top, tented on the bottom.
    III,
    /// Type IV: plugged and covered on both sides.
    IV,
    /// Type V: filled on both sides, not capped.
    V,
    /// Type VI: filled and covered on both sides, not capped.
    VI,
    /// Type VII: filled and capped on both sides.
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
        let filled = SideProtection { filled: true, ..tent };
        let filled_covered = SideProtection { covered: true, ..filled };
        let capped = SideProtection { filled: true, capped: true, ..tent };
        let (top, bottom) = match self {
            IpcType::I => (tent, tent),
            IpcType::II => (covered, covered),
            IpcType::III => (plugged, tent),
            IpcType::IV => (plug_covered, plug_covered),
            IpcType::V => (filled, filled),
            IpcType::VI => (filled_covered, filled_covered),
            IpcType::VII => (capped, capped),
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

/// A test point mark. On a pad the mark itself is the pad's `FabProperty::TestPoint`; this value
/// holds only its details (kind and side), which KiCad has no node for. On a via it is the mark.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TestPoint {
    pub kind: TestPointKind,
    /// The copper side the mark sits on: `F.Cu` or `B.Cu` only (`from_value` rejects others).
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
        // A mark sits on a copper side only; any other layer name is rejected.
        let layer = LayerId::from_name(layer).filter(|l| *l == LayerId::F_CU || *l == LayerId::B_CU)?;
        Some(TestPoint { kind, layer })
    }
}

/// A dimension of a pad or via that may follow an expression over the base size and drill
/// (REQ_LIB_035).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Dependent {
    /// The solder mask expansion.
    Mask,
    /// The paste margin.
    Paste,
    ThermalGap,
    /// The anti-pad size on a layer.
    AntiPad(LayerId),
    /// The copper size on a layer, such as an inner pad's.
    LayerSize(LayerId),
}

impl Dependent {
    /// The name it is stored under: `mask`, `anti_pad:In1.Cu`.
    pub fn key(self) -> String {
        match self {
            Dependent::Mask => "mask".to_owned(),
            Dependent::Paste => "paste".to_owned(),
            Dependent::ThermalGap => "thermal_gap".to_owned(),
            Dependent::AntiPad(l) => format!("anti_pad:{}", l.name()),
            Dependent::LayerSize(l) => format!("layer_size:{}", l.name()),
        }
    }

    /// The same dimension with its layer, when it has one, mapped by `f`.
    pub fn on_layer(self, f: impl Fn(LayerId) -> LayerId) -> Self {
        match self {
            Dependent::AntiPad(l) => Dependent::AntiPad(f(l)),
            Dependent::LayerSize(l) => Dependent::LayerSize(f(l)),
            other => other,
        }
    }

    pub fn from_key(s: &str) -> Option<Self> {
        Some(match s.split_once(':') {
            Some(("anti_pad", l)) => Dependent::AntiPad(LayerId::from_name(l)?),
            Some(("layer_size", l)) => Dependent::LayerSize(LayerId::from_name(l)?),
            Some(_) => return None,
            None => match s {
                "mask" => Dependent::Mask,
                "paste" => Dependent::Paste,
                "thermal_gap" => Dependent::ThermalGap,
                _ => return None,
            },
        })
    }
}

/// The outline of a slotted hole.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SlotShape {
    /// Straight sides and round ends.
    Oval,
    /// Square corners.
    Rect,
}

impl SlotShape {
    pub fn name(self) -> &'static str {
        match self {
            SlotShape::Oval => "oval",
            SlotShape::Rect => "rect",
        }
    }
    pub fn from_name(s: &str) -> Option<Self> {
        match s {
            "oval" => Some(SlotShape::Oval),
            "rect" => Some(SlotShape::Rect),
            _ => None,
        }
    }
}

/// A via hole that is a slot, not a round drill (REQ_LIB_038): `length` along the direction
/// `rotation` (degrees, as a pad angle; 0 is +x) and `width` across it. The via's `drill` holds
/// the width, the size of the tool that cuts it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HoleSlot {
    pub shape: SlotShape,
    pub length: Nm,
    pub width: Nm,
    pub rotation: f64,
}

impl HoleSlot {
    fn to_value(self) -> Value {
        Value::Map(BTreeMap::from([
            ("shape".to_owned(), Value::Str(self.shape.name().to_owned())),
            ("length".to_owned(), Value::Length(self.length)),
            ("width".to_owned(), Value::Length(self.width)),
            ("rotation".to_owned(), Value::Str(self.rotation.to_string())),
        ]))
    }

    fn from_value(v: &Value) -> Option<HoleSlot> {
        let Value::Map(m) = v else { return None };
        let (Some(Value::Str(shape)), Some(Value::Length(length)), Some(Value::Length(width)), Some(Value::Str(rotation))) =
            (m.get("shape"), m.get("length"), m.get("width"), m.get("rotation"))
        else {
            return None;
        };
        let rotation = rotation.parse::<f64>().ok().filter(|r| r.is_finite())?;
        Some(HoleSlot { shape: SlotShape::from_name(shape)?, length: *length, width: *width, rotation })
    }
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
    /// Via protection per side (tenting, covering, plugging, filling, capping).
    pub protection: Protection,
    /// The test point details (kind and side). A via's mark is this value; a pad's mark is its
    /// `FabProperty::TestPoint`, and this holds only the details (see `Pad::test_point`).
    pub test_point: Option<TestPoint>,
    /// Name of the library padstack this pad or via took its definition from (REQ_LIB_032);
    /// empty when none.
    pub library: String,
    /// The library definition the pad or via was last given, as the text of its file on one line;
    /// empty when not recorded. A setting that differs from what it gives was changed on the item
    /// (REQ_LIB_033, see `ticad_lib::padstack_update`).
    pub applied: String,
    /// A via's hole when it is a slot (REQ_LIB_038). A pad's slot is its drill size instead.
    pub slot: Option<HoleSlot>,
    /// The dimensions that follow an expression, as the text typed. The number each gives is
    /// held where a fixed number would be; `ticad_lib::padstack_expr` recomputes it.
    pub sizing: BTreeMap<Dependent, String>,
}

impl Padstack {
    /// Move the per-layer expressions with their shapes when layers are remapped.
    pub fn map_sizing_layers(&mut self, f: impl Fn(Dependent) -> Dependent) {
        self.sizing = std::mem::take(&mut self.sizing).into_iter().map(|(d, e)| (f(d), e)).collect();
    }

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

    /// The extension value holding what KiCad's nodes cannot express: the protection when it is
    /// not `is_native` (a map with `top` and `bottom`, each the list of its set flags, absent when
    /// unset), `test_point` when given, the `library` name and the `applied` definition, the hole
    /// `slot` and the `sizing` expressions. `None` when none of them is needed.
    pub fn protection_to_value(&self, test_point: Option<TestPoint>) -> Option<Value> {
        let mut m = BTreeMap::new();
        if !self.protection.is_native() {
            if let Some(s) = self.protection.top {
                m.insert("top".to_owned(), s.to_value());
            }
            if let Some(s) = self.protection.bottom {
                m.insert("bottom".to_owned(), s.to_value());
            }
        }
        if let Some(t) = test_point {
            m.insert("test_point".to_owned(), t.to_value());
        }
        if !self.library.is_empty() {
            m.insert("library".to_owned(), Value::Str(self.library.clone()));
        }
        if !self.applied.is_empty() {
            m.insert("applied".to_owned(), Value::Str(self.applied.clone()));
        }
        if let Some(s) = self.slot {
            m.insert("slot".to_owned(), s.to_value());
        }
        if !self.sizing.is_empty() {
            let exprs = self.sizing.iter().map(|(d, e)| (d.key(), Value::Str(e.clone()))).collect();
            m.insert("sizing".to_owned(), Value::Map(exprs));
        }
        (!m.is_empty()).then_some(Value::Map(m))
    }

    /// Set what the extension value of `protection_to_value` holds. Protection is replaced only
    /// when the value has a side; the native nodes give it otherwise.
    pub fn set_protection_from_value(&mut self, v: &Value) {
        let Value::Map(m) = v else { return };
        if m.contains_key("top") || m.contains_key("bottom") {
            self.protection = Protection {
                top: m.get("top").and_then(SideProtection::from_value),
                bottom: m.get("bottom").and_then(SideProtection::from_value),
            };
        }
        self.test_point = m.get("test_point").and_then(TestPoint::from_value);
        self.library = match m.get("library") {
            Some(Value::Str(n)) => n.clone(),
            _ => String::new(),
        };
        self.applied = match m.get("applied") {
            Some(Value::Str(t)) => t.clone(),
            _ => String::new(),
        };
        self.slot = m.get("slot").and_then(HoleSlot::from_value);
        self.sizing = match m.get("sizing") {
            Some(Value::Map(exprs)) => exprs
                .iter()
                .filter_map(|(k, v)| match v {
                    Value::Str(e) => Some((Dependent::from_key(k)?, e.clone())),
                    _ => None,
                })
                .collect(),
            _ => BTreeMap::new(),
        };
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
                // only there for a countersink, and a countersink may have no depth.
                let mut v = vec![a(head), a(mode), l(vec![a("size"), a(&fmt_mm(p.size))])];
                if p.depth != 0 || p.mode == PostMachiningMode::Counterbore {
                    v.push(l(vec![a("depth"), a(&fmt_mm(p.depth))]));
                }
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
        // A non-normal mode is kept even without layer entries, so it survives a save and reload.
        if self.mode == PadstackMode::Normal {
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
        if l.kind == StackKind::Copper
            && let Some(id) = LayerId::from_name(&l.name) {
                out.push((l.uid, id, depth));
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
        ["F.Cu", s] => (Face::Top, s),
        ["B.Cu", s] => (Face::Bottom, s),
        [s, "F.Cu"] => (Face::Top, s),
        [s, "B.Cu"] => (Face::Bottom, s),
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
    // KiCad writes no depth for a countersink given by its diameter and angle.
    let depth = match length("depth") {
        Some(d) => d,
        None if mode == PostMachiningMode::Countersink && c.child("depth").is_none() => 0,
        None => return None,
    };
    Some(PostMachining { face, mode, size: length("size")?, depth, angle: c.child_f64("angle").unwrap_or(0.0) })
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
