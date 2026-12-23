//! Property reflection: a static table per item kind giving each property's name, type, unit,
//! getter and setter. Property names follow the rule scope language where both exist
//! (`Layer`, `Reference`, `Pad_Type`); lengths are `Nm`, never floats.

use std::collections::BTreeMap;

use crate::annot::dimstyle::{parse_tolerance, tolerance_text, Tolerance};
use crate::annot::{Barcode, Leader};
use crate::area::Area;
use crate::component;
use crate::board::{Drill, DrillInfo, FabProperty, Footprint, Graphic, NetId, Pad, PadKind, PadShape, Track, TrackGeom, Via, Zone, ZoneConnection};
use crate::fab::FabNote;
use crate::footprint::{Height, Heights};
use crate::group::{Generated, Group};
use crate::item::ItemKind;
use crate::layer::{LayerId, LayerSet};
use crate::numeric::{parse_length, LengthUnit};
use crate::padshape::PadShapeDef;
use crate::padstack::{BackDrillCut, BackDrillStop, Face, LayerExtra, LayerShape, Padstack, PadstackMode, PostMachining, PostMachiningMode, TestPoint, TestPointKind};
use crate::region::BoardRegion;
use crate::stack::{LayerUid, Stackup};
use crate::variant::Variant;
use crate::wire_bond::{format_points, parse_points, LoopProfile, WireBond};
use crate::units::{fmt_mm, Nm, Point};

#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Bool(bool),
    Int(i64),
    Float(f64),
    Str(String),
    Length(Nm),
    OptLength(Option<Nm>),
    Angle(f64),
    OptAngle(Option<f64>),
    /// A dimensionless number that may be absent (T1.099 tolerance).
    OptFloat(Option<f64>),
    Point(Point),
    Size(Nm, Nm),
    Net(NetId),
    Layer(LayerId),
    Layers(LayerSet),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ValueType {
    Bool,
    Int,
    Float,
    Str,
    Length,
    OptLength,
    Angle,
    OptAngle,
    OptFloat,
    Point,
    Size,
    Net,
    Layer,
    Layers,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unit {
    None,
    /// Stored as nanometres.
    Length,
    Degrees,
}

#[derive(Clone, Debug, PartialEq)]
pub enum ValueError {
    /// The value has the wrong type for the property.
    Type { property: &'static str, expected: ValueType },
    /// The value is not one of the property's allowed values.
    Invalid { property: &'static str, got: String },
    ReadOnly(&'static str),
    UnknownProperty(String),
}

impl std::fmt::Display for ValueError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ValueError::Type { property, expected } => write!(f, "{property}: expected {expected:?}"),
            ValueError::Invalid { property, got } => write!(f, "{property}: invalid value '{got}'"),
            ValueError::ReadOnly(p) => write!(f, "{p} is read-only"),
            ValueError::UnknownProperty(p) => write!(f, "unknown property '{p}'"),
        }
    }
}
impl std::error::Error for ValueError {}

pub type Setter<T> = fn(&mut T, Value) -> Result<(), ValueError>;

/// One entry of a kind's property table.
pub struct Property<T: 'static> {
    pub name: &'static str,
    pub ty: ValueType,
    pub unit: Unit,
    pub get: fn(&T) -> Value,
    /// None for read-only properties.
    pub set: Option<Setter<T>>,
}

pub trait Reflect: Sized + 'static {
    const KIND: ItemKind;
    fn properties() -> &'static [Property<Self>];

    fn property(name: &str) -> Option<&'static Property<Self>> {
        Self::properties().iter().find(|p| p.name == name)
    }
    fn get(&self, name: &str) -> Result<Value, ValueError> {
        Self::property(name).map(|p| (p.get)(self)).ok_or_else(|| ValueError::UnknownProperty(name.to_owned()))
    }
    fn set(&mut self, name: &str, v: Value) -> Result<(), ValueError> {
        let p = Self::property(name).ok_or_else(|| ValueError::UnknownProperty(name.to_owned()))?;
        match p.set {
            Some(s) => s(self, v),
            None => Err(ValueError::ReadOnly(p.name)),
        }
    }
}

// Deferred to later tasks (plain fields with no property yet): Pad `shape`, `unused`;
// Zone `teardrop`, `smoothing`, `keepout`; Footprint `attrs`, `props`;
// geometry-valued fields (outlines, fills, graphics).
//
// The rule scope language also has NetName, NetClass, Type and Via_Type. They need board context
// (net and class tables), so they are not in these per-item tables, and `Net` here is always the
// NetId. A later task must not add a string `Net` property to these tables; resolve names in the
// board-aware query layer instead.

/// A read-write property that is a plain field whose `Value` variant has the same name as its
/// `ValueType`.
macro_rules! rw {
    ($name:literal, $ty:ident, $unit:ident, $f:ident) => {
        Property {
            name: $name,
            ty: ValueType::$ty,
            unit: Unit::$unit,
            get: |t| Value::$ty(t.$f.clone()),
            set: Some(|t, v| match v {
                Value::$ty(x) => {
                    t.$f = x;
                    Ok(())
                }
                _ => Err(ValueError::Type { property: $name, expected: ValueType::$ty }),
            }),
        }
    };
}

/// A paste margin or ratio (`mask_paste`, REQ_LIB_016), read and written through that field.
macro_rules! paste_rw {
    ($name:literal, $ty:ident, $unit:ident, $f:ident) => {
        Property {
            name: $name,
            ty: ValueType::$ty,
            unit: Unit::$unit,
            get: |t| Value::$ty(t.mask_paste.$f.clone()),
            set: Some(|t, v| match v {
                Value::$ty(x) => {
                    t.mask_paste.$f = x;
                    Ok(())
                }
                _ => Err(ValueError::Type { property: $name, expected: ValueType::$ty }),
            }),
        }
    };
}

/// A footprint-level margin (`overrides`), read and written through that field.
macro_rules! override_rw {
    ($name:literal, $f:ident) => {
        Property {
            name: $name,
            ty: ValueType::OptLength,
            unit: Unit::Length,
            get: |t| Value::OptLength(t.overrides.$f),
            set: Some(|t, v| match v {
                Value::OptLength(x) => {
                    t.overrides.$f = x;
                    Ok(())
                }
                _ => Err(ValueError::Type { property: $name, expected: ValueType::OptLength }),
            }),
        }
    };
}

/// A text parameter of a footprint (T1.099), read and written through its field.
macro_rules! text_param {
    ($name:literal, $param:literal) => {
        Property {
            name: $name,
            ty: ValueType::Str,
            unit: Unit::None,
            get: |t| Value::Str(component::reflect_text(t, $param)),
            set: Some(|t, v| match v {
                Value::Str(s) => component::set_param(t, $param, component::ParamValue::Text(s))
                    .map_err(|e| ValueError::Invalid { property: $name, got: e.to_string() }),
                _ => Err(wrong($name, ValueType::Str)),
            }),
        }
    };
}

macro_rules! ro_uuid {
    () => {
        Property { name: "UUID", ty: ValueType::Str, unit: Unit::None, get: |t| Value::Str(t.uuid.clone()), set: None }
    };
}

fn invalid(property: &'static str, got: &str) -> ValueError {
    ValueError::Invalid { property, got: got.to_owned() }
}

fn wrong(property: &'static str, expected: ValueType) -> ValueError {
    ValueError::Type { property, expected }
}

const ZONE_CONNS: [(ZoneConnection, &str); 4] = [
    (ZoneConnection::Thermal, "thermal"),
    (ZoneConnection::Full, "full"),
    (ZoneConnection::None, "none"),
    (ZoneConnection::ThtThermal, "tht_thermal"),
];

/// A mask or paste side switch as text: empty when unset (the footprint's, then the board's, applies).
fn side_text(v: Option<bool>) -> &'static str {
    match v {
        None => "",
        Some(true) => "on",
        Some(false) => "off",
    }
}

fn side_parse(property: &'static str, s: &str) -> Result<Option<bool>, ValueError> {
    match s {
        "" => Ok(None),
        "on" => Ok(Some(true)),
        "off" => Ok(Some(false)),
        _ => Err(invalid(property, s)),
    }
}

/// A mask or paste side switch, read and written through `t.mask_paste` (REQ_LIB_016, REQ_BRD_078).
/// Empty means unset; `on` and `off` override the footprint's and the board's value.
macro_rules! side_param {
    ($name:literal, $field:ident, $side:ident) => {
        Property {
            name: $name,
            ty: ValueType::Str,
            unit: Unit::None,
            get: |t| Value::Str(side_text(t.mask_paste.$field.$side).to_owned()),
            set: Some(|t, v| {
                let Value::Str(s) = v else { return Err(wrong($name, ValueType::Str)) };
                t.mask_paste.$field.$side = side_parse($name, &s)?;
                Ok(())
            }),
        }
    };
}

fn zone_conn_name(c: ZoneConnection) -> &'static str {
    ZONE_CONNS.iter().find(|(k, _)| *k == c).map_or("", |(_, n)| n)
}

/// A length parsed with the default unit millimetres; `property` names it in the error.
fn len_parse(property: &'static str, s: &str) -> Result<Nm, ValueError> {
    parse_length(s, LengthUnit::Mm).map_err(|_| invalid(property, s))
}

/// The padstack mode (REQ_LIB_005), read and written through `$f` (`padstack` on a pad or via).
macro_rules! padstack_mode {
    ($f:ident) => {
        Property {
            name: "Padstack_Mode",
            ty: ValueType::Str,
            unit: Unit::None,
            get: |t| Value::Str(t.$f.mode.name().to_owned()),
            set: Some(|t, v| {
                let Value::Str(s) = v else { return Err(wrong("Padstack_Mode", ValueType::Str)) };
                t.$f.mode = PadstackMode::from_name(&s).ok_or_else(|| invalid("Padstack_Mode", &s))?;
                Ok(())
            }),
        }
    };
}

/// Per-layer copper sizes as `F.Cu:0.6mm,In1.Cu:0.5x0.4` (REQ_RTE_104, REQ_LIB_005). A size is one
/// length (round) or `WxH`. Needs a non-normal padstack mode, since normal ignores the layers.
fn layer_sizes_get(ps: &Padstack) -> String {
    let size = |s: &LayerShape| if s.size.0 == s.size.1 { fmt_mm(s.size.0) } else { format!("{}x{}", fmt_mm(s.size.0), fmt_mm(s.size.1)) };
    ps.layers.iter().map(|(l, s)| format!("{}:{}", l.name(), size(s))).collect::<Vec<_>>().join(",")
}

/// `round` is set for a via, which is always round: a size with two sides is an error there, since
/// the via form writes one size and would silently drop the other side.
fn layer_sizes_set(ps: &mut Padstack, default: PadShape, round: bool, s: &str) -> Result<(), ValueError> {
    const P: &str = "Layer_Size";
    if s.is_empty() {
        ps.layers.clear();
        return Ok(());
    }
    if ps.mode == PadstackMode::Normal {
        return Err(invalid(P, "needs Padstack_Mode front_inner_back or custom"));
    }
    // Parse every entry before changing anything, so a bad entry leaves the padstack as it was.
    let mut parsed = Vec::new();
    for part in s.split(',') {
        let (name, size) = part.split_once(':').ok_or_else(|| invalid(P, s))?;
        let layer = LayerId::from_name(name).filter(|l| l.is_copper()).ok_or_else(|| invalid(P, s))?;
        // In front_inner_back mode only F.Cu, In1.Cu and B.Cu hold a size: every other inner layer
        // uses In1.Cu's (see `Padstack::layer_shape`), so a size on them would never be used.
        if ps.mode == PadstackMode::FrontInnerBack && !matches!(layer, LayerId::F_CU | LayerId::B_CU) && layer != LayerId::inner(1) {
            return Err(invalid(P, s));
        }
        let dims = match size.split_once('x') {
            Some((w, h)) => (len_parse(P, w)?, len_parse(P, h)?),
            None => {
                let d = len_parse(P, size)?;
                (d, d)
            }
        };
        if round && dims.0 != dims.1 {
            return Err(invalid(P, s));
        }
        parsed.push((layer, dims));
    }
    for (layer, size) in parsed {
        let shape = ps.layers.iter().find(|(l, _)| *l == layer).map_or(default.clone(), |(_, sh)| sh.shape.clone());
        ps.layers.retain(|(l, _)| *l != layer);
        ps.layers.push((layer, LayerShape { shape, size }));
    }
    Ok(())
}

/// A back-drill cut as `stub:0.5mm,size:0.4mm` or `layer:In2.Cu,size:0.4mm`; empty when the face
/// has none (REQ_LIB_013). A layer stop is kept by stack identity, so the table reads it as
/// `layer:#N`; the command layer turns `#N` into the layer's name with `back_drill_name`, and a
/// name into `#N` on the way in with `back_drill_resolve`.
fn cut_get(cut: Option<&BackDrillCut>) -> String {
    match cut {
        None => String::new(),
        Some(c) => {
            let stop = match &c.stop {
                BackDrillStop::Stub(n) => format!("stub:{}", fmt_mm(*n)),
                BackDrillStop::Layer(uid) => format!("layer:#{}", uid.0),
            };
            format!("{stop},size:{}", fmt_mm(c.size))
        }
    }
}

/// A stack identity as `#N`, the form a layer stop takes once a name has been resolved.
fn stack_uid_parse(property: &'static str, s: &str) -> Result<LayerUid, ValueError> {
    s.strip_prefix('#').and_then(|n| n.parse::<u32>().ok()).filter(|&n| n != 0).map(LayerUid).ok_or_else(|| invalid(property, s))
}

fn cut_set(property: &'static str, cut: &mut Option<BackDrillCut>, s: &str) -> Result<(), ValueError> {
    if s.is_empty() {
        *cut = None;
        return Ok(());
    }
    let (mut stop, mut size) = (None, None);
    for part in s.split(',') {
        match part.split_once(':') {
            Some(("stub", v)) => stop = Some(BackDrillStop::Stub(len_parse(property, v)?)),
            Some(("layer", v)) => stop = Some(BackDrillStop::Layer(stack_uid_parse(property, v)?)),
            Some(("size", v)) => size = Some(len_parse(property, v)?),
            _ => return Err(invalid(property, s)),
        }
    }
    let (Some(stop), Some(size)) = (stop, size) else { return Err(invalid(property, s)) };
    *cut = Some(BackDrillCut { stop, size });
    Ok(())
}

/// Rewrite the layer names in a back-drill value to stack identities (`layer:In2.Cu,size:0.4mm`
/// becomes `layer:#7,size:0.4mm`), the form the table accepts. `uid_of` finds a copper layer by
/// name; a name it does not know is an error. The board's stack is needed, so the command layer
/// calls this before `object.set` (REQ_LIB_013).
pub fn back_drill_resolve(property: &'static str, s: &str, uid_of: impl Fn(&str) -> Option<LayerUid>) -> Result<String, ValueError> {
    let mut parts = Vec::new();
    for part in s.split(',') {
        match part.split_once(':') {
            Some(("layer", name)) => {
                let uid = uid_of(name).ok_or_else(|| invalid(property, s))?;
                parts.push(format!("layer:#{}", uid.0));
            }
            _ => parts.push(part.to_owned()),
        }
    }
    Ok(parts.join(","))
}

/// The reverse of `back_drill_resolve` for `Backdrill_*` text read from the table: a layer stop
/// becomes its layer name. A stop whose identity `name_of` does not know stays as `#N`.
pub fn back_drill_name(s: &str, name_of: impl Fn(LayerUid) -> Option<String>) -> String {
    s.split(',')
        .map(|part| match part.strip_prefix("layer:#").and_then(|n| n.parse::<u32>().ok()) {
            Some(n) => name_of(LayerUid(n)).map_or_else(|| part.to_owned(), |name| format!("layer:{name}")),
            None => part.to_owned(),
        })
        .collect::<Vec<_>>()
        .join(",")
}

/// A back-drill from one face (`Backdrill_Top`, `Backdrill_Bottom`), read and written through
/// `$f.back_drill.$face` (REQ_LIB_013).
macro_rules! backdrill {
    ($name:literal, $f:ident, $face:ident) => {
        Property {
            name: $name,
            ty: ValueType::Str,
            unit: Unit::None,
            get: |t| Value::Str(cut_get(t.$f.back_drill.$face.as_ref())),
            set: Some(|t, v| {
                let Value::Str(s) = v else { return Err(wrong($name, ValueType::Str)) };
                cut_set($name, &mut t.$f.back_drill.$face, &s)
            }),
        }
    };
}

/// A counterbore or countersink made from one face: `counterbore,size:1mm,depth:0.5mm,angle:0`
/// (REQ_LIB_014). Angle is in degrees and optional (zero). Setting a face replaces its entry;
/// an empty value removes it.
fn post_get(ps: &Padstack, face: Face) -> String {
    ps.post_machining.iter().find(|p| p.face == face).map_or(String::new(), |p| {
        let mode = match p.mode {
            PostMachiningMode::Counterbore => "counterbore",
            PostMachiningMode::Countersink => "countersink",
        };
        format!("{mode},size:{},depth:{},angle:{}", fmt_mm(p.size), fmt_mm(p.depth), p.angle)
    })
}

fn post_set(property: &'static str, ps: &mut Padstack, face: Face, s: &str) -> Result<(), ValueError> {
    let entry = if s.is_empty() {
        None
    } else {
        let mut parts = s.split(',');
        let mode = match parts.next() {
            Some("counterbore") => PostMachiningMode::Counterbore,
            Some("countersink") => PostMachiningMode::Countersink,
            _ => return Err(invalid(property, s)),
        };
        let (mut size, mut depth, mut angle) = (None, None, 0.0);
        for part in parts {
            match part.split_once(':') {
                Some(("size", v)) => size = Some(len_parse(property, v)?),
                Some(("depth", v)) => depth = Some(len_parse(property, v)?),
                Some(("angle", v)) => angle = v.parse::<f64>().ok().filter(|a| a.is_finite()).ok_or_else(|| invalid(property, s))?,
                _ => return Err(invalid(property, s)),
            }
        }
        let (Some(size), Some(depth)) = (size, depth) else { return Err(invalid(property, s)) };
        Some(PostMachining { face, mode, size, depth, angle })
    };
    ps.post_machining.retain(|p| p.face != face);
    ps.post_machining.extend(entry);
    Ok(())
}

/// A counterbore or countersink from one face, read and written through `$f` (REQ_LIB_014).
macro_rules! post_machining {
    ($name:literal, $f:ident, $face:expr) => {
        Property {
            name: $name,
            ty: ValueType::Str,
            unit: Unit::None,
            get: |t| Value::Str(post_get(&t.$f, $face)),
            set: Some(|t, v| {
                let Value::Str(s) = v else { return Err(wrong($name, ValueType::Str)) };
                post_set($name, &mut t.$f, $face, &s)
            }),
        }
    };
}

/// A test point mark as `fabrication:F.Cu` or `assembly:B.Cu`; empty when there is none
/// (REQ_LIB_019). The side is a copper side of the outer layers only.
fn mark_text(m: Option<TestPoint>) -> String {
    m.map_or(String::new(), |m| {
        let kind = match m.kind {
            TestPointKind::Fabrication => "fabrication",
            TestPointKind::Assembly => "assembly",
        };
        format!("{kind}:{}", m.layer.name())
    })
}

fn mark_parse(property: &'static str, s: &str) -> Result<Option<TestPoint>, ValueError> {
    if s.is_empty() {
        return Ok(None);
    }
    let (kind, side) = s.split_once(':').ok_or_else(|| invalid(property, s))?;
    let kind = match kind {
        "fabrication" => TestPointKind::Fabrication,
        "assembly" => TestPointKind::Assembly,
        _ => return Err(invalid(property, s)),
    };
    let layer = LayerId::from_name(side).filter(|l| *l == LayerId::F_CU || *l == LayerId::B_CU).ok_or_else(|| invalid(property, s))?;
    Ok(Some(TestPoint { kind, layer }))
}

#[derive(Clone, Copy)]
enum ExtraKind {
    AntiPad,
    Thermal,
    Keepout,
}

fn extra_slot(e: &mut LayerExtra, kind: ExtraKind) -> &mut Option<LayerShape> {
    match kind {
        ExtraKind::AntiPad => &mut e.anti_pad,
        ExtraKind::Thermal => &mut e.thermal,
        ExtraKind::Keepout => &mut e.keepout,
    }
}

fn extra_slot_ref(e: &LayerExtra, kind: ExtraKind) -> Option<&LayerShape> {
    match kind {
        ExtraKind::AntiPad => e.anti_pad.as_ref(),
        ExtraKind::Thermal => e.thermal.as_ref(),
        ExtraKind::Keepout => e.keepout.as_ref(),
    }
}

/// Formats a corner or chamfer ratio to 6 decimal places (lossy compared to the file format's full `f64`).
fn fmt_ratio(x: f64) -> String {
    let s = format!("{x:.6}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s.is_empty() || s == "-0" { "0".to_owned() } else { s.to_owned() }
}

/// Formats a `LayerShape` for `object.get`.
///
/// Lossy for `Trapezoid`, `RoundRectAbs`, and `Custom` (which can only come from hand-edited files):
/// they read back as `rect:...` (matching `padstack::shape_value`), so writing that value back
/// turns them into a `rect`.
fn format_layer_shape(s: &LayerShape) -> String {
    let size = if s.size.0 == s.size.1 { fmt_mm(s.size.0) } else { format!("{}x{}", fmt_mm(s.size.0), fmt_mm(s.size.1)) };
    match &s.shape {
        PadShape::Circle => format!("circle:{size}"),
        PadShape::Oval => format!("oval:{size}"),
        PadShape::RoundRect { rratio } => format!("roundrect:{size}:{}", fmt_ratio(*rratio)),
        PadShape::ChamferedRect { rratio, chamfer_ratio, corners } => {
            format!("chamfered_rect:{size}:{}:{}:{corners}", fmt_ratio(*rratio), fmt_ratio(*chamfer_ratio))
        }
        _ => format!("rect:{size}"),
    }
}

/// Per-layer anti-pad, thermal or keep-out shapes as `F.Cu:circle:1.4,B.Cu:rect:1.6x1.2`
/// (REQ_LIB_006, REQ_LIB_007, REQ_LIB_008). Empty when unset.
fn extra_shapes_get(ps: &Padstack, kind: ExtraKind) -> String {
    ps.extra
        .iter()
        .filter_map(|(l, e)| extra_slot_ref(e, kind).map(|s| format!("{}:{}", l.name(), format_layer_shape(s))))
        .collect::<Vec<_>>()
        .join(",")
}

fn parse_shape_size(property: &'static str, s: &str) -> Result<(Nm, Nm), ValueError> {
    let dims = match s.split_once('x') {
        Some((w, h)) => (len_parse(property, w)?, len_parse(property, h)?),
        None => {
            let d = len_parse(property, s)?;
            (d, d)
        }
    };
    if dims.0 <= 0 || dims.1 <= 0 {
        return Err(invalid(property, s));
    }
    Ok(dims)
}

fn parse_ratio(property: &'static str, s: &str) -> Result<f64, ValueError> {
    s.parse::<f64>().ok().filter(|v| v.is_finite() && (0.0..=0.5).contains(v)).ok_or_else(|| invalid(property, s))
}

fn parse_layer_shape(property: &'static str, spec: &str) -> Result<LayerShape, ValueError> {
    let parts: Vec<&str> = spec.split(':').collect();
    let (shape, sz) = match parts.as_slice() {
        ["circle", sz] => (PadShape::Circle, sz),
        ["rect", sz] => (PadShape::Rect, sz),
        ["oval", sz] => (PadShape::Oval, sz),
        ["roundrect", sz] => (PadShape::RoundRect { rratio: 0.25 }, sz),
        ["roundrect", sz, rr] => (PadShape::RoundRect { rratio: parse_ratio(property, rr)? }, sz),
        ["chamfered_rect", sz, rr, cr] => {
            (PadShape::ChamferedRect { rratio: parse_ratio(property, rr)?, chamfer_ratio: parse_ratio(property, cr)?, corners: 0 }, sz)
        }
        ["chamfered_rect", sz, rr, cr, c] => {
            let corners = c.parse::<u8>().ok().filter(|&v| v <= 15).ok_or_else(|| invalid(property, spec))?;
            (PadShape::ChamferedRect { rratio: parse_ratio(property, rr)?, chamfer_ratio: parse_ratio(property, cr)?, corners }, sz)
        }
        _ => return Err(invalid(property, spec)),
    };
    let size = parse_shape_size(property, sz)?;
    if matches!(shape, PadShape::Circle) && size.0 != size.1 {
        return Err(invalid(property, spec));
    }
    Ok(LayerShape { shape, size })
}

fn extra_shapes_set(property: &'static str, ps: &mut Padstack, kind: ExtraKind, s: &str) -> Result<(), ValueError> {
    let mut parsed = Vec::new();
    if !s.is_empty() {
        for part in s.split(',') {
            let (name, spec) = part.split_once(':').ok_or_else(|| invalid(property, s))?;
            let layer = LayerId::from_name(name).filter(|l| l.is_copper()).ok_or_else(|| invalid(property, s))?;
            let shape = parse_layer_shape(property, spec)?;
            parsed.retain(|(l, _)| *l != layer);
            parsed.push((layer, shape));
        }
    }
    for (_, e) in &mut ps.extra {
        *extra_slot(e, kind) = None;
    }
    for (layer, shape) in parsed {
        if let Some((_, e)) = ps.extra.iter_mut().find(|(l, _)| *l == layer) {
            *extra_slot(e, kind) = Some(shape);
        } else {
            let mut e = LayerExtra::default();
            *extra_slot(&mut e, kind) = Some(shape);
            ps.extra.push((layer, e));
        }
    }
    ps.extra.retain(|(_, e)| *e != LayerExtra::default());
    Ok(())
}

/// Per-layer extra shape (`Anti_Pad`, `Thermal_Shape`, `Keepout_Shape`) on a pad or via.
macro_rules! extra_shape {
    ($name:literal, $f:ident, $kind:expr) => {
        Property {
            name: $name,
            ty: ValueType::Str,
            unit: Unit::None,
            get: |t| Value::Str(extra_shapes_get(&t.$f, $kind)),
            set: Some(|t, v| {
                let Value::Str(s) = v else { return Err(wrong($name, ValueType::Str)) };
                extra_shapes_set($name, &mut t.$f, $kind, &s)
            }),
        }
    };
}

/// Per-layer extra shape directly on `Padstack`.
macro_rules! padstack_extra_shape {
    ($name:literal, $kind:expr) => {
        Property {
            name: $name,
            ty: ValueType::Str,
            unit: Unit::None,
            get: |t| Value::Str(extra_shapes_get(t, $kind)),
            set: Some(|t, v| {
                let Value::Str(s) = v else { return Err(wrong($name, ValueType::Str)) };
                extra_shapes_set($name, t, $kind, &s)
            }),
        }
    };
}

impl Reflect for Track {
    const KIND: ItemKind = ItemKind::Track;
    fn properties() -> &'static [Property<Track>] {
        static P: [Property<Track>; 7] = [
            Property {
                name: "Start",
                ty: ValueType::Point,
                unit: Unit::Length,
                get: |t| Value::Point(t.endpoints().0),
                set: Some(|t, v| {
                    let Value::Point(p) = v else { return Err(wrong("Start", ValueType::Point)) };
                    match &mut t.geom {
                        TrackGeom::Segment { a, .. } => *a = p,
                        TrackGeom::Arc { start, .. } => *start = p,
                    }
                    Ok(())
                }),
            },
            Property {
                name: "End",
                ty: ValueType::Point,
                unit: Unit::Length,
                get: |t| Value::Point(t.endpoints().1),
                set: Some(|t, v| {
                    let Value::Point(p) = v else { return Err(wrong("End", ValueType::Point)) };
                    match &mut t.geom {
                        TrackGeom::Segment { b, .. } => *b = p,
                        TrackGeom::Arc { end, .. } => *end = p,
                    }
                    Ok(())
                }),
            },
            rw!("Width", Length, Length, width),
            rw!("Layer", Layer, None, layer),
            rw!("Net", Net, None, net),
            rw!("Locked", Bool, None, locked),
            ro_uuid!(),
        ];
        &P
    }
}

fn drill_tol_get(tol: Option<(Nm, Nm)>) -> String {
    match tol {
        None => "none".to_owned(),
        Some((p, m)) if p == m => tolerance_text(Tolerance::Symmetric(p)),
        Some((plus, minus)) => tolerance_text(Tolerance::Asymmetric { plus, minus }),
    }
}

fn drill_tol_set(property: &'static str, s: &str) -> Result<Option<(Nm, Nm)>, ValueError> {
    let trimmed = s.trim();
    if trimmed == "-" {
        return Ok(None);
    }
    let parsed = parse_tolerance(trimmed)
        .ok_or_else(|| invalid(property, "expected none, ±<mm>, or +<mm>/-<mm>"))?;
    Ok(match parsed {
        Tolerance::None => None,
        Tolerance::Symmetric(x) => Some((x, x)),
        Tolerance::Asymmetric { plus, minus } => Some((plus, minus)),
    })
}

impl Reflect for Via {
    const KIND: ItemKind = ItemKind::Via;
    fn properties() -> &'static [Property<Via>] {
        static P: [Property<Via>; 20] = [
            rw!("Position", Point, Length, pos),
            rw!("Diameter", Length, Length, size),
            rw!("Drill", Length, Length, drill),
            Property {
                name: "Start_Layer",
                ty: ValueType::Layer,
                unit: Unit::None,
                get: |t| Value::Layer(t.layers.0),
                set: Some(|t, v| match v {
                    Value::Layer(l) => {
                        t.layers.0 = l;
                        Ok(())
                    }
                    _ => Err(wrong("Start_Layer", ValueType::Layer)),
                }),
            },
            Property {
                name: "End_Layer",
                ty: ValueType::Layer,
                unit: Unit::None,
                get: |t| Value::Layer(t.layers.1),
                set: Some(|t, v| match v {
                    Value::Layer(l) => {
                        t.layers.1 = l;
                        Ok(())
                    }
                    _ => Err(wrong("End_Layer", ValueType::Layer)),
                }),
            },
            rw!("Net", Net, None, net),
            rw!("Locked", Bool, None, locked),
            ro_uuid!(),
            padstack_mode!(padstack),
            Property {
                name: "Layer_Size",
                ty: ValueType::Str,
                unit: Unit::None,
                get: |t| Value::Str(layer_sizes_get(&t.padstack)),
                set: Some(|t, v| {
                    let Value::Str(s) = v else { return Err(wrong("Layer_Size", ValueType::Str)) };
                    layer_sizes_set(&mut t.padstack, PadShape::Circle, true, &s)
                }),
            },
            backdrill!("Backdrill_Top", padstack, top),
            backdrill!("Backdrill_Bottom", padstack, bottom),
            post_machining!("Post_Machining_Top", padstack, Face::Top),
            post_machining!("Post_Machining_Bottom", padstack, Face::Bottom),
            extra_shape!("Anti_Pad", padstack, ExtraKind::AntiPad),
            extra_shape!("Thermal_Shape", padstack, ExtraKind::Thermal),
            extra_shape!("Keepout_Shape", padstack, ExtraKind::Keepout),
            Property {
                name: "Test_Point",
                ty: ValueType::Str,
                unit: Unit::None,
                get: |t| Value::Str(mark_text(t.padstack.test_point)),
                set: Some(|t, v| {
                    let Value::Str(s) = v else { return Err(wrong("Test_Point", ValueType::Str)) };
                    t.padstack.test_point = mark_parse("Test_Point", &s)?;
                    Ok(())
                }),
            },
            Property {
                name: "Drill_Tolerance",
                ty: ValueType::Str,
                unit: Unit::None,
                get: |t| Value::Str(drill_tol_get(t.drill_info.tolerance)),
                set: Some(|t, v| {
                    let Value::Str(s) = v else { return Err(wrong("Drill_Tolerance", ValueType::Str)) };
                    t.drill_info.tolerance = drill_tol_set("Drill_Tolerance", &s)?;
                    Ok(())
                }),
            },
            Property {
                name: "Drill_Symbol",
                ty: ValueType::Str,
                unit: Unit::None,
                get: |t| Value::Str(t.drill_info.symbol.clone()),
                set: Some(|t, v| {
                    let Value::Str(s) = v else { return Err(wrong("Drill_Symbol", ValueType::Str)) };
                    t.drill_info.symbol = s;
                    Ok(())
                }),
            },
        ];
        &P
    }
}

impl Reflect for Pad {
    const KIND: ItemKind = ItemKind::Pad;
    fn properties() -> &'static [Property<Pad>] {
        static P: [Property<Pad>; 35] = [
            rw!("Number", Str, None, number),
            Property {
                name: "Pad_Type",
                ty: ValueType::Str,
                unit: Unit::None,
                get: |t| Value::Str(t.kind.label().to_owned()),
                set: Some(|t, v| {
                    let Value::Str(s) = v else { return Err(wrong("Pad_Type", ValueType::Str)) };
                    t.kind = PadKind::ALL.into_iter().find(|k| k.label() == s).ok_or_else(|| invalid("Pad_Type", &s))?;
                    Ok(())
                }),
            },
            Property {
                name: "Fab_Property",
                ty: ValueType::Str,
                unit: Unit::None,
                get: |t| Value::Str(t.fab_property.label().to_owned()),
                set: Some(|t, v| {
                    let Value::Str(s) = v else { return Err(wrong("Fab_Property", ValueType::Str)) };
                    t.fab_property = FabProperty::from_label(&s).ok_or_else(|| invalid("Fab_Property", &s))?;
                    Ok(())
                }),
            },
            rw!("Position", Point, Length, pos),
            rw!("Orientation", Angle, Degrees, angle),
            Property {
                name: "Size",
                ty: ValueType::Size,
                unit: Unit::Length,
                get: |t| Value::Size(t.size.0, t.size.1),
                set: Some(|t, v| match v {
                    Value::Size(x, y) => {
                        t.size = (x, y);
                        Ok(())
                    }
                    _ => Err(wrong("Size", ValueType::Size)),
                }),
            },
            rw!("Layers", Layers, None, layers),
            rw!("Net", Net, None, net),
            rw!("Clearance", OptLength, Length, clearance),
            rw!("Mask_Margin", OptLength, Length, mask_margin),
            paste_rw!("Paste_Margin", OptLength, Length, paste_margin),
            paste_rw!("Paste_Ratio", OptFloat, None, paste_ratio),
            side_param!("Mask_Front", mask_on, front),
            side_param!("Mask_Back", mask_on, back),
            side_param!("Paste_Front", paste_on, front),
            side_param!("Paste_Back", paste_on, back),
            rw!("Thermal_Gap", OptLength, Length, thermal_gap),
            rw!("Thermal_Bridge_Width", OptLength, Length, thermal_bridge_width),
            rw!("Thermal_Bridge_Angle", OptAngle, Degrees, thermal_bridge_angle),
            Property {
                name: "Zone_Connection",
                ty: ValueType::Str,
                unit: Unit::None,
                // Empty string means unset (inherit the zone's setting).
                get: |t| Value::Str(t.zone_connect.map_or("", zone_conn_name).to_owned()),
                set: Some(|t, v| {
                    let Value::Str(s) = v else { return Err(wrong("Zone_Connection", ValueType::Str)) };
                    t.zone_connect = if s.is_empty() {
                        None
                    } else {
                        Some(ZONE_CONNS.iter().find(|(_, n)| *n == s).ok_or_else(|| invalid("Zone_Connection", &s))?.0)
                    };
                    Ok(())
                }),
            },
            ro_uuid!(),
            padstack_mode!(padstack),
            Property {
                name: "Layer_Size",
                ty: ValueType::Str,
                unit: Unit::None,
                get: |t| Value::Str(layer_sizes_get(&t.padstack)),
                set: Some(|t, v| {
                    let Value::Str(s) = v else { return Err(wrong("Layer_Size", ValueType::Str)) };
                    let default = t.shape.clone();
                    layer_sizes_set(&mut t.padstack, default, false, &s)
                }),
            },
            // The hole (REQ_LIB_011): its size (equal sides for a round hole, unequal for a slot)
            // and its offset from the copper centre. Setting a size makes the hole when there is none.
            Property {
                name: "Drill_Size",
                ty: ValueType::Size,
                unit: Unit::Length,
                get: |t| {
                    let (x, y) = t.drill.as_ref().map_or((0, 0), |d| d.size);
                    Value::Size(x, y)
                },
                set: Some(|t, v| match v {
                    Value::Size(x, y) => {
                        match &mut t.drill {
                            Some(d) => d.size = (x, y),
                            None if (x, y) == (0, 0) => {}
                            None => t.drill = Some(Drill { size: (x, y), offset: Point::new(0, 0), info: DrillInfo::default() }),
                        }
                        Ok(())
                    }
                    _ => Err(wrong("Drill_Size", ValueType::Size)),
                }),
            },
            Property {
                name: "Drill_Offset",
                ty: ValueType::Point,
                unit: Unit::Length,
                get: |t| Value::Point(t.drill.as_ref().map_or(Point::new(0, 0), |d| d.offset)),
                set: Some(|t, v| {
                    let Value::Point(p) = v else { return Err(wrong("Drill_Offset", ValueType::Point)) };
                    if t.drill.is_none() && p == Point::new(0, 0) {
                        return Ok(());
                    }
                    let d = t.drill.as_mut().ok_or_else(|| invalid("Drill_Offset", "the pad has no hole; set Drill_Size first"))?;
                    d.offset = p;
                    Ok(())
                }),
            },
            Property {
                name: "Drill_Tolerance",
                ty: ValueType::Str,
                unit: Unit::None,
                get: |t| Value::Str(drill_tol_get(t.drill.as_ref().and_then(|d| d.info.tolerance))),
                set: Some(|t, v| {
                    let Value::Str(s) = v else { return Err(wrong("Drill_Tolerance", ValueType::Str)) };
                    let tol = drill_tol_set("Drill_Tolerance", &s)?;
                    if t.drill.is_none() && tol.is_none() {
                        return Ok(());
                    }
                    let d = t.drill.as_mut().ok_or_else(|| invalid("Drill_Tolerance", "the pad has no hole; set Drill_Size first"))?;
                    d.info.tolerance = tol;
                    Ok(())
                }),
            },
            Property {
                name: "Drill_Symbol",
                ty: ValueType::Str,
                unit: Unit::None,
                get: |t| Value::Str(t.drill.as_ref().map_or_else(String::new, |d| d.info.symbol.clone())),
                set: Some(|t, v| {
                    let Value::Str(s) = v else { return Err(wrong("Drill_Symbol", ValueType::Str)) };
                    if t.drill.is_none() && s.is_empty() {
                        return Ok(());
                    }
                    let d = t.drill.as_mut().ok_or_else(|| invalid("Drill_Symbol", "the pad has no hole; set Drill_Size first"))?;
                    d.info.symbol = s;
                    Ok(())
                }),
            },
            backdrill!("Backdrill_Top", padstack, top),
            backdrill!("Backdrill_Bottom", padstack, bottom),
            post_machining!("Post_Machining_Top", padstack, Face::Top),
            post_machining!("Post_Machining_Bottom", padstack, Face::Bottom),
            extra_shape!("Anti_Pad", padstack, ExtraKind::AntiPad),
            extra_shape!("Thermal_Shape", padstack, ExtraKind::Thermal),
            extra_shape!("Keepout_Shape", padstack, ExtraKind::Keepout),
            // A pad's mark is its fab property (`test_point`); the padstack holds the side and kind.
            Property {
                name: "Test_Point",
                ty: ValueType::Str,
                unit: Unit::None,
                get: |t| Value::Str(mark_text(t.test_point())),
                set: Some(|t, v| {
                    let Value::Str(s) = v else { return Err(wrong("Test_Point", ValueType::Str)) };
                    let mark = mark_parse("Test_Point", &s)?;
                    t.fab_property = match (&mark, t.fab_property) {
                        (Some(_), _) => FabProperty::TestPoint,
                        (None, FabProperty::TestPoint) => FabProperty::None,
                        (None, other) => other,
                    };
                    t.padstack.test_point = mark;
                    Ok(())
                }),
            },
        ];
        &P
    }
}

impl Reflect for Footprint {
    const KIND: ItemKind = ItemKind::Footprint;
    fn properties() -> &'static [Property<Footprint>] {
        static P: [Property<Footprint>; 27] = [
            rw!("Reference", Str, None, reference),
            rw!("Value", Str, None, value),
            // The library identity is set by one function when a footprint is placed from a library
            // (T3.087), so the panel shows it and the revision but does not edit them.
            Property { name: "Library_Id", ty: ValueType::Str, unit: Unit::None, get: |t| Value::Str(t.lib_id.clone()), set: None },
            Property {
                name: "Library_Revision",
                ty: ValueType::Str,
                unit: Unit::None,
                get: |t| Value::Str(t.revision().unwrap_or("").to_owned()),
                set: None,
            },
            rw!("Position", Point, Length, pos),
            rw!("Orientation", Angle, Degrees, angle),
            rw!("Layer", Layer, None, layer),
            rw!("Locked", Bool, None, locked),
            ro_uuid!(),
            override_rw!("Mask_Margin", mask_margin),
            override_rw!("Paste_Margin", paste_margin),
            paste_rw!("Paste_Ratio", OptFloat, None, paste_ratio),
            side_param!("Mask_Front", mask_on, front),
            side_param!("Mask_Back", mask_on, back),
            side_param!("Paste_Front", paste_on, front),
            side_param!("Paste_Back", paste_on, back),
            // Typed parameters (T1.099): views of the footprint's fields, not copies.
            Property {
                name: "Tolerance",
                ty: ValueType::OptFloat,
                unit: Unit::None,
                get: |t| Value::OptFloat(component::reflect_number(t, "Tolerance")),
                set: Some(|t, v| match v {
                    Value::OptFloat(x) => component::reflect_set_number(t, "Tolerance", x)
                        .map_err(|e| ValueError::Invalid { property: "Tolerance", got: e.to_string() }),
                    _ => Err(wrong("Tolerance", ValueType::OptFloat)),
                }),
            },
            text_param!("Rating", "Rating"),
            text_param!("Manufacturer", "Manufacturer"),
            text_param!("Manufacturer_Part_Number", "Manufacturer Part Number"),
            // The bill-of-materials and placement-file flags (REQ_BRD_198, REQ_BRD_199), views of
            // the footprint's attributes; independent of the fitted state of every variant.
            Property {
                name: "Exclude_From_BOM",
                ty: ValueType::Bool,
                unit: Unit::None,
                get: |t| Value::Bool(t.attrs.exclude_from_bom),
                set: Some(|t, v| match v {
                    Value::Bool(x) => {
                        t.attrs.exclude_from_bom = x;
                        Ok(())
                    }
                    _ => Err(wrong("Exclude_From_BOM", ValueType::Bool)),
                }),
            },
            Property {
                name: "Exclude_From_Pos_Files",
                ty: ValueType::Bool,
                unit: Unit::None,
                get: |t| Value::Bool(t.attrs.exclude_from_pos_files),
                set: Some(|t, v| match v {
                    Value::Bool(x) => {
                        t.attrs.exclude_from_pos_files = x;
                        Ok(())
                    }
                    _ => Err(wrong("Exclude_From_Pos_Files", ValueType::Bool)),
                }),
            },
            // Net-tie and jumper pad groups (REQ_LIB_023): views of the footprint's group lists,
            // written as text: groups separated by `; `, pads inside a group by `, `.
            Property {
                name: "Net_Tie_Groups",
                ty: ValueType::Str,
                unit: Unit::None,
                get: |t| Value::Str(pad_groups_to_text(&t.net_tie_groups)),
                set: Some(|t, v| match v {
                    Value::Str(s) => {
                        t.net_tie_groups = pad_groups_from_text(&s);
                        Ok(())
                    }
                    _ => Err(wrong("Net_Tie_Groups", ValueType::Str)),
                }),
            },
            Property {
                name: "Jumper_Groups",
                ty: ValueType::Str,
                unit: Unit::None,
                get: |t| Value::Str(pad_groups_to_text(&t.jumper_groups)),
                set: Some(|t, v| match v {
                    Value::Str(s) => {
                        t.jumper_groups = pad_groups_from_text(&s);
                        Ok(())
                    }
                    _ => Err(wrong("Jumper_Groups", ValueType::Str)),
                }),
            },
            // Component heights (REQ_LIB_043): footprint min/max and per-region heights.
            Property {
                name: "Height_Min",
                ty: ValueType::OptLength,
                unit: Unit::Length,
                get: |t| footprint_height_get(&t.heights, false),
                set: Some(|t, v| footprint_height_set("Height_Min", &mut t.heights, false, v)),
            },
            Property {
                name: "Height_Max",
                ty: ValueType::OptLength,
                unit: Unit::Length,
                get: |t| footprint_height_get(&t.heights, true),
                set: Some(|t, v| footprint_height_set("Height_Max", &mut t.heights, true, v)),
            },
            Property {
                name: "Region_Heights",
                ty: ValueType::Str,
                unit: Unit::None,
                get: |t| Value::Str(region_heights_get(&t.heights)),
                set: Some(|t, v| match v {
                    Value::Str(s) => region_heights_set("Region_Heights", &mut t.heights, &s),
                    _ => Err(wrong("Region_Heights", ValueType::Str)),
                }),
            },
        ];
        &P
    }
}

fn footprint_height_get(h: &Heights, is_max: bool) -> Value {
    Value::OptLength(h.footprint.map(|x| if is_max { x.max } else { x.min }))
}

fn footprint_height_set(property: &'static str, h: &mut Heights, is_max: bool, v: Value) -> Result<(), ValueError> {
    let Value::OptLength(x) = v else {
        return Err(wrong(property, ValueType::OptLength));
    };
    match x {
        Some(len) => {
            if len < 0 {
                return Err(invalid(property, &fmt_mm(len)));
            }
            let mut cur = h.footprint.unwrap_or_default();
            if is_max { cur.max = len } else { cur.min = len }
            h.footprint = Some(cur);
        }
        None => {
            if let Some(mut cur) = h.footprint {
                let other = if is_max { cur.min } else { cur.max };
                if other == 0 {
                    h.footprint = None;
                } else {
                    if is_max { cur.max = 0 } else { cur.min = 0 }
                    h.footprint = Some(cur);
                }
            }
        }
    }
    Ok(())
}

/// Per-region component heights as `name:min:max,...` (REQ_LIB_043). Empty when unset.
fn region_heights_get(h: &Heights) -> String {
    h.regions
        .iter()
        .map(|(name, v)| format!("{name}:{}:{}", fmt_mm(v.min), fmt_mm(v.max)))
        .collect::<Vec<_>>()
        .join(",")
}

fn region_heights_set(property: &'static str, h: &mut Heights, s: &str) -> Result<(), ValueError> {
    let mut map = BTreeMap::new();
    if !s.is_empty() {
        for part in s.split(',') {
            let parts: Vec<&str> = part.split(':').collect();
            let [name, min_s, max_s] = parts.as_slice() else {
                return Err(invalid(property, s));
            };
            let name = name.trim();
            if name.is_empty() {
                return Err(invalid(property, s));
            }
            let min = len_parse(property, min_s)?;
            let max = len_parse(property, max_s)?;
            if min < 0 || max < 0 || min > max {
                return Err(invalid(property, s));
            }
            map.insert(name.to_owned(), Height { min, max });
        }
    }
    h.regions = map;
    Ok(())
}

/// Pad groups as text: `1, 2; 3, 4, 5`.
pub fn pad_groups_to_text(groups: &[Vec<String>]) -> String {
    groups.iter().map(|g| g.join(", ")).collect::<Vec<_>>().join("; ")
}

/// Inverse of [`pad_groups_to_text`]; the separators are `;` between groups and `,` between pads.
/// Empty groups and empty pad names are dropped on input, and pad names are trimmed.
///
/// A pad number that contains `;` or `,` cannot be represented here: it is split into several
/// pads, so a get followed by a set changes it silently. KiCad's `net_tie_pad_groups` format has
/// the same limit for `,`, so pad numbers with those characters are not expected.
pub fn pad_groups_from_text(text: &str) -> Vec<Vec<String>> {
    text.split(';')
        .map(|g| g.split(',').map(str::trim).filter(|p| !p.is_empty()).map(str::to_owned).collect::<Vec<_>>())
        .filter(|g: &Vec<String>| !g.is_empty())
        .collect()
}

impl Reflect for Zone {
    const KIND: ItemKind = ItemKind::Zone;
    fn properties() -> &'static [Property<Zone>] {
        static P: [Property<Zone>; 13] = [
            rw!("Net", Net, None, net),
            rw!("Layers", Layers, None, layers),
            rw!("Name", Str, None, name),
            Property {
                name: "Priority",
                ty: ValueType::Int,
                unit: Unit::None,
                get: |t| Value::Int(t.priority as i64),
                set: Some(|t, v| {
                    let Value::Int(n) = v else { return Err(wrong("Priority", ValueType::Int)) };
                    t.priority = u32::try_from(n).map_err(|_| invalid("Priority", &n.to_string()))?;
                    Ok(())
                }),
            },
            rw!("Clearance", Length, Length, clearance),
            rw!("Min_Thickness", Length, Length, min_thickness),
            rw!("Thermal_Gap", Length, Length, thermal_gap),
            rw!("Thermal_Bridge_Width", Length, Length, thermal_bridge_width),
            Property {
                name: "Pad_Connection",
                ty: ValueType::Str,
                unit: Unit::None,
                get: |t| Value::Str(ZONE_CONNS.iter().find(|(c, _)| *c == t.pad_connection).map_or("", |(_, n)| n).to_owned()),
                set: Some(|t, v| {
                    let Value::Str(s) = v else { return Err(wrong("Pad_Connection", ValueType::Str)) };
                    t.pad_connection = ZONE_CONNS.iter().find(|(_, n)| *n == s).ok_or_else(|| invalid("Pad_Connection", &s))?.0;
                    Ok(())
                }),
            },
            Property {
                name: "Island_Removal",
                ty: ValueType::Int,
                unit: Unit::None,
                get: |t| Value::Int(t.island_removal as i64),
                set: Some(|t, v| {
                    let Value::Int(n) = v else { return Err(wrong("Island_Removal", ValueType::Int)) };
                    t.island_removal = u8::try_from(n).map_err(|_| invalid("Island_Removal", &n.to_string()))?;
                    Ok(())
                }),
            },
            rw!("Min_Island_Area", Float, None, min_island_area),
            rw!("Filled", Bool, None, filled),
            ro_uuid!(),
        ];
        &P
    }
}

impl Reflect for Graphic {
    const KIND: ItemKind = ItemKind::Graphic;
    fn properties() -> &'static [Property<Graphic>] {
        static P: [Property<Graphic>; 5] = [
            rw!("Layer", Layer, None, layer),
            rw!("Width", Length, Length, width),
            rw!("Filled", Bool, None, filled),
            rw!("Net", Net, None, net),
            ro_uuid!(),
        ];
        &P
    }
}

/// The uuid-only kinds: a stub has no field yet (its owning task adds them), so its one property is
/// its UUID.
macro_rules! uuid_only {
    ($($t:ident => $kind:ident),* $(,)?) => {
        $(
            impl Reflect for $t {
                const KIND: ItemKind = ItemKind::$kind;
                fn properties() -> &'static [Property<$t>] {
                    static P: [Property<$t>; 1] = [ro_uuid!()];
                    &P
                }
            }
        )*
    };
}

uuid_only! {
    Stackup => Stackup,
    PadShapeDef => PadShape,
    Area => Area,
    FabNote => FabNote,
}

impl Reflect for Padstack {
    const KIND: ItemKind = ItemKind::Padstack;
    fn properties() -> &'static [Property<Padstack>] {
        static P: [Property<Padstack>; 5] = [
            Property {
                name: "Padstack_Mode",
                ty: ValueType::Str,
                unit: Unit::None,
                get: |t| Value::Str(t.mode.name().to_owned()),
                set: Some(|t, v| {
                    let Value::Str(s) = v else { return Err(wrong("Padstack_Mode", ValueType::Str)) };
                    t.mode = PadstackMode::from_name(&s).ok_or_else(|| invalid("Padstack_Mode", &s))?;
                    Ok(())
                }),
            },
            padstack_extra_shape!("Anti_Pad", ExtraKind::AntiPad),
            padstack_extra_shape!("Thermal_Shape", ExtraKind::Thermal),
            padstack_extra_shape!("Keepout_Shape", ExtraKind::Keepout),
            ro_uuid!(),
        ];
        &P
    }
}

impl Reflect for Variant {
    const KIND: ItemKind = ItemKind::Variant;
    fn properties() -> &'static [Property<Variant>] {
        static P: [Property<Variant>; 2] = [rw!("Name", Str, None, name), ro_uuid!()];
        &P
    }
}

impl Reflect for Group {
    const KIND: ItemKind = ItemKind::Group;
    fn properties() -> &'static [Property<Group>] {
        static P: [Property<Group>; 2] = [rw!("Name", Str, None, name), ro_uuid!()];
        &P
    }
}

impl Reflect for Generated {
    const KIND: ItemKind = ItemKind::Generated;
    fn properties() -> &'static [Property<Generated>] {
        static P: [Property<Generated>; 2] = [rw!("Name", Str, None, name), ro_uuid!()];
        &P
    }
}

impl Reflect for BoardRegion {
    const KIND: ItemKind = ItemKind::Region;
    fn properties() -> &'static [Property<BoardRegion>] {
        static P: [Property<BoardRegion>; 2] = [rw!("Name", Str, None, name), ro_uuid!()];
        &P
    }
}

impl Reflect for Barcode {
    const KIND: ItemKind = ItemKind::Barcode;
    fn properties() -> &'static [Property<Barcode>] {
        static P: [Property<Barcode>; 2] = [rw!("Content", Str, None, content), ro_uuid!()];
        &P
    }
}

impl Reflect for Leader {
    const KIND: ItemKind = ItemKind::Leader;
    fn properties() -> &'static [Property<Leader>] {
        static P: [Property<Leader>; 2] = [
            Property {
                name: "Text",
                ty: ValueType::Str,
                unit: Unit::None,
                get: |t| Value::Str(t.callout.text.clone()),
                set: Some(|t, v| match v {
                    Value::Str(s) => {
                        t.callout.text = s;
                        Ok(())
                    }
                    _ => Err(wrong("Text", ValueType::Str)),
                }),
            },
            ro_uuid!(),
        ];
        &P
    }
}

impl Reflect for WireBond {
    const KIND: ItemKind = ItemKind::WireBond;
    fn properties() -> &'static [Property<WireBond>] {
        static P: [Property<WireBond>; 10] = [
            rw!("Die_Pad", Str, None, die_pad),
            rw!("Finger_Pad", Str, None, finger_pad),
            rw!("Diameter", Length, Length, diameter),
            rw!("Material", Str, None, material),
            Property {
                name: "Loop_Profile",
                ty: ValueType::Str,
                unit: Unit::None,
                get: |w| Value::Str(w.loop_profile.format()),
                set: Some(|w, v| {
                    let Value::Str(s) = v else { return Err(wrong("Loop_Profile", ValueType::Str)) };
                    w.loop_profile = LoopProfile::parse(&s).ok_or_else(|| invalid("Loop_Profile", &s))?;
                    Ok(())
                }),
            },
            Property {
                name: "Loop_Kind",
                ty: ValueType::Str,
                unit: Unit::None,
                get: |w| Value::Str(w.loop_profile.kind.clone()),
                set: Some(|w, v| {
                    let Value::Str(s) = v else { return Err(wrong("Loop_Kind", ValueType::Str)) };
                    if s.trim().is_empty() {
                        return Err(invalid("Loop_Kind", &s));
                    }
                    w.loop_profile.kind = s.trim().to_owned();
                    Ok(())
                }),
            },
            Property {
                name: "Loop_Height",
                ty: ValueType::Length,
                unit: Unit::Length,
                get: |w| Value::Length(w.loop_profile.height),
                set: Some(|w, v| {
                    let Value::Length(h) = v else { return Err(wrong("Loop_Height", ValueType::Length)) };
                    w.loop_profile.height = h;
                    Ok(())
                }),
            },
            Property {
                name: "Loop_Points",
                ty: ValueType::Str,
                unit: Unit::None,
                get: |w| Value::Str(format_points(&w.loop_profile.points)),
                set: Some(|w, v| {
                    let Value::Str(s) = v else { return Err(wrong("Loop_Points", ValueType::Str)) };
                    w.loop_profile.points = parse_points(&s).ok_or_else(|| invalid("Loop_Points", &s))?;
                    Ok(())
                }),
            },
            rw!("Net", Net, None, net),
            ro_uuid!(),
        ];
        &P
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_layer_shape_rejects_out_of_range_values() {
        assert!(parse_layer_shape("Anti_Pad", "circle:1.6x1.2").is_err());
        assert!(parse_layer_shape("Anti_Pad", "circle:1.4x1.4").is_ok());
        assert!(parse_layer_shape("Anti_Pad", "roundrect:1.5:0.51").is_err());
        assert!(parse_layer_shape("Anti_Pad", "roundrect:1.5:0.5").is_ok());
        assert!(parse_layer_shape("Anti_Pad", "chamfered_rect:2x1.5:0.2:0.51:15").is_err());
        assert!(parse_layer_shape("Anti_Pad", "chamfered_rect:2x1.5:0.2:0.5:15").is_ok());
        assert!(parse_layer_shape("Anti_Pad", "chamfered_rect:2x1.5:0.2:0.1:16").is_err());
    }
}
