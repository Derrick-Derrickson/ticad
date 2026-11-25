//! Property reflection: a static table per item kind giving each property's name, type, unit,
//! getter and setter. Property names follow the rule scope language where both exist
//! (`Layer`, `Reference`, `Pad_Type`); lengths are `Nm`, never floats.

use crate::component;
use crate::board::{FabProperty, Footprint, Graphic, NetId, Pad, PadKind, Track, TrackGeom, Via, Zone, ZoneConnection};
use crate::item::ItemKind;
use crate::layer::{LayerId, LayerSet};
use crate::units::{Nm, Point};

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

// Deferred to later tasks (plain fields with no property yet): Pad `shape`, `drill`, `unused`;
// Zone `teardrop`, `smoothing`, `keepout`; Footprint `attrs`, `props`, `net_tie_groups`, `jumper_groups`;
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

impl Reflect for Via {
    const KIND: ItemKind = ItemKind::Via;
    fn properties() -> &'static [Property<Via>] {
        static P: [Property<Via>; 8] = [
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
        ];
        &P
    }
}

impl Reflect for Pad {
    const KIND: ItemKind = ItemKind::Pad;
    fn properties() -> &'static [Property<Pad>] {
        static P: [Property<Pad>; 21] = [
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
        ];
        &P
    }
}

impl Reflect for Footprint {
    const KIND: ItemKind = ItemKind::Footprint;
    fn properties() -> &'static [Property<Footprint>] {
        static P: [Property<Footprint>; 21] = [
            rw!("Reference", Str, None, reference),
            rw!("Value", Str, None, value),
            rw!("Library_Id", Str, None, lib_id),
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
        ];
        &P
    }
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
