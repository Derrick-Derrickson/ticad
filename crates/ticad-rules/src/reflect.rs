//! Rule objects seen through property tables (T1.144, ARCH_RULE_001): the rules, net classes,
//! differential pairs, net groups and pin pairs that the generic object commands (`object.get`,
//! `object.set`) reach by name.
//!
//! The tables use the same `Property`, `Value`, `ValueType` and `ValueError` types as the item
//! tables of `ticad_model::reflect`, so a property reads and writes the same way in every object
//! kind. The trait is `RuleReflect` and not `ticad_model::reflect::Reflect` because that trait
//! names its kind with an `ItemKind`, and these objects are not board items: they live in the
//! rule text, the project's net classes and the board's pair and group lists.
//!
//! Rule sets (`ruleset:NAME`) have a table here too. Three of the objects the task names have
//! none, on purpose: a pair-table cell is a clearance rule (a pair of `A.Type`/`B.Type` scopes), so
//! it is reached as `rule:NAME`; component classes are computed from rule scopes and footprint
//! fields (`compclass`) and are not stored objects, and the board has no extended-net object to
//! read or write (extended nets are derived from nets through series parts). A `compclass:X` or
//! `xnet:X` target therefore falls through to item resolution and is refused as an unknown name.
//!
//! Each object is found by its name. A write goes back to the list it came from, so it is one
//! commit like every other change (the caller builds the operation; see `object.set`).

use ticad_model::board::NetClass;
use ticad_model::diffpair::DiffPair;
use ticad_model::netgroup::{Member, NetGroup};
use ticad_model::pinpair::PinPair;
use ticad_model::reflect::{Property, Unit, Value, ValueError, ValueType};
use ticad_model::units::Nm;

use crate::model::Rule;
use crate::sets::NamedSet;

/// A rule object's property table: names, types, getters and setters, as `Reflect` has them.
pub trait RuleReflect: Sized + 'static {
    /// The kind name the commands use (`rule`, `netclass`, `diffpair`, `netgroup`, `pinpair`).
    const KIND: &'static str;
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

fn want_bool(property: &'static str, v: Value) -> Result<bool, ValueError> {
    match v {
        Value::Bool(b) => Ok(b),
        _ => Err(ValueError::Type { property, expected: ValueType::Bool }),
    }
}

fn want_opt_length(property: &'static str, v: Value) -> Result<Option<Nm>, ValueError> {
    match v {
        Value::OptLength(o) => Ok(o),
        Value::Length(n) => Ok(Some(n)),
        _ => Err(ValueError::Type { property, expected: ValueType::OptLength }),
    }
}

impl RuleReflect for Rule {
    const KIND: &'static str = "rule";
    fn properties() -> &'static [Property<Rule>] {
        static P: [Property<Rule>; 3] = [
            Property { name: "Name", ty: ValueType::Str, unit: Unit::None, get: |r| Value::Str(r.name.clone()), set: None },
            Property { name: "Kind", ty: ValueType::Str, unit: Unit::None, get: |r| Value::Str(r.kind.as_str().to_owned()), set: None },
            Property {
                name: "Enabled",
                ty: ValueType::Bool,
                unit: Unit::None,
                get: |r| Value::Bool(r.enabled),
                set: Some(|r, v| {
                    r.enabled = want_bool("Enabled", v)?;
                    Ok(())
                }),
            },
        ];
        &P
    }
}

impl RuleReflect for NetClass {
    const KIND: &'static str = "netclass";
    fn properties() -> &'static [Property<NetClass>] {
        static P: [Property<NetClass>; 10] = [
            Property { name: "Name", ty: ValueType::Str, unit: Unit::None, get: |c| Value::Str(c.name.clone()), set: None },
            Property {
                name: "Clearance",
                ty: ValueType::OptLength,
                unit: Unit::Length,
                get: |c| Value::OptLength(c.clearance),
                set: Some(|c, v| {
                    c.clearance = want_opt_length("Clearance", v)?;
                    Ok(())
                }),
            },
            Property {
                name: "TrackWidth",
                ty: ValueType::OptLength,
                unit: Unit::Length,
                get: |c| Value::OptLength(c.track_width),
                set: Some(|c, v| {
                    c.track_width = want_opt_length("TrackWidth", v)?;
                    Ok(())
                }),
            },
            Property {
                name: "ViaDiameter",
                ty: ValueType::OptLength,
                unit: Unit::Length,
                get: |c| Value::OptLength(c.via_diameter),
                set: Some(|c, v| {
                    c.via_diameter = want_opt_length("ViaDiameter", v)?;
                    Ok(())
                }),
            },
            Property {
                name: "ViaDrill",
                ty: ValueType::OptLength,
                unit: Unit::Length,
                get: |c| Value::OptLength(c.via_drill),
                set: Some(|c, v| {
                    c.via_drill = want_opt_length("ViaDrill", v)?;
                    Ok(())
                }),
            },
            Property {
                name: "DiffPairWidth",
                ty: ValueType::OptLength,
                unit: Unit::Length,
                get: |c| Value::OptLength(c.diff_pair_width),
                set: Some(|c, v| {
                    c.diff_pair_width = want_opt_length("DiffPairWidth", v)?;
                    Ok(())
                }),
            },
            Property {
                name: "DiffPairGap",
                ty: ValueType::OptLength,
                unit: Unit::Length,
                get: |c| Value::OptLength(c.diff_pair_gap),
                set: Some(|c, v| {
                    c.diff_pair_gap = want_opt_length("DiffPairGap", v)?;
                    Ok(())
                }),
            },
            Property {
                name: "DiffPairViaGap",
                ty: ValueType::OptLength,
                unit: Unit::Length,
                get: |c| Value::OptLength(c.diff_pair_via_gap),
                set: Some(|c, v| {
                    c.diff_pair_via_gap = want_opt_length("DiffPairViaGap", v)?;
                    Ok(())
                }),
            },
            Property {
                name: "MicroviaDiameter",
                ty: ValueType::OptLength,
                unit: Unit::Length,
                get: |c| Value::OptLength(c.microvia_diameter),
                set: Some(|c, v| {
                    c.microvia_diameter = want_opt_length("MicroviaDiameter", v)?;
                    Ok(())
                }),
            },
            Property {
                name: "MicroviaDrill",
                ty: ValueType::OptLength,
                unit: Unit::Length,
                get: |c| Value::OptLength(c.microvia_drill),
                set: Some(|c, v| {
                    c.microvia_drill = want_opt_length("MicroviaDrill", v)?;
                    Ok(())
                }),
            },
        ];
        &P
    }
}

impl RuleReflect for DiffPair {
    const KIND: &'static str = "diffpair";
    fn properties() -> &'static [Property<DiffPair>] {
        static P: [Property<DiffPair>; 3] = [
            Property { name: "Name", ty: ValueType::Str, unit: Unit::None, get: |p| Value::Str(p.name.clone()), set: None },
            Property { name: "Positive", ty: ValueType::Str, unit: Unit::None, get: |p| Value::Str(p.positive.clone()), set: None },
            Property { name: "Negative", ty: ValueType::Str, unit: Unit::None, get: |p| Value::Str(p.negative.clone()), set: None },
        ];
        &P
    }
}

impl RuleReflect for NetGroup {
    const KIND: &'static str = "netgroup";
    fn properties() -> &'static [Property<NetGroup>] {
        static P: [Property<NetGroup>; 2] = [
            Property { name: "Name", ty: ValueType::Str, unit: Unit::None, get: |g| Value::Str(g.name.clone()), set: None },
            Property {
                name: "Members",
                ty: ValueType::Str,
                unit: Unit::None,
                get: |g| {
                    let names: Vec<&str> = g
                        .members
                        .iter()
                        .filter_map(|m| match m {
                            Member::Net(n) | Member::DiffPair(n) => Some(n.as_str()),
                            _ => None,
                        })
                        .collect();
                    Value::Str(names.join(","))
                },
                set: None,
            },
        ];
        &P
    }
}

impl RuleReflect for PinPair {
    const KIND: &'static str = "pinpair";
    fn properties() -> &'static [Property<PinPair>] {
        static P: [Property<PinPair>; 2] = [
            Property { name: "Name", ty: ValueType::Str, unit: Unit::None, get: |p| Value::Str(p.name.clone()), set: None },
            Property { name: "Net", ty: ValueType::Str, unit: Unit::None, get: |p| Value::Str(p.net.clone()), set: None },
        ];
        &P
    }
}

macro_rules! set_length {
    ($name:literal, $field:ident) => {
        Property {
            name: $name,
            ty: ValueType::OptLength,
            unit: Unit::Length,
            get: |s: &NamedSet| Value::OptLength(s.values.$field),
            set: Some(|s: &mut NamedSet, v| {
                s.values.$field = want_opt_length($name, v)?;
                Ok(())
            }),
        }
    };
}

impl RuleReflect for NamedSet {
    const KIND: &'static str = "ruleset";
    fn properties() -> &'static [Property<NamedSet>] {
        static P: [Property<NamedSet>; 5] = [
            Property { name: "Name", ty: ValueType::Str, unit: Unit::None, get: |s| Value::Str(s.name.clone()), set: None },
            set_length!("Clearance", clearance),
            set_length!("TrackWidth", track_width),
            set_length!("ViaDiameter", via_diameter),
            set_length!("ViaDrill", via_drill),
        ];
        &P
    }
}
