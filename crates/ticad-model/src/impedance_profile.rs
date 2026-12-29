//! Impedance profiles (REQ_BRD_038, ARCH_MODEL_002): named impedance targets stored with the layer
//! stack, with the structure and reference layers of each layer they apply to.
//!
//! Only what the user chose is stored. The widths and gaps that meet a target are derived from the
//! stack by `ticad-signal` and never saved, so they cannot go stale. In the board file the profiles
//! are the `impedance` entry of the `ticad:stack` property, which KiCad keeps and otherwise ignores.

use std::collections::BTreeMap;

use crate::ext::Value;
use crate::units::Nm;

/// Whether a profile is for one trace or a pair.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProfileKind {
    SingleEnded,
    Differential,
}

impl ProfileKind {
    pub fn as_str(self) -> &'static str {
        match self {
            ProfileKind::SingleEnded => "single_ended",
            ProfileKind::Differential => "differential",
        }
    }
    /// Reads [`ProfileKind::as_str`]; `single` is short for `single_ended`.
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "single" | "single_ended" => Some(ProfileKind::SingleEnded),
            "differential" => Some(ProfileKind::Differential),
            _ => None,
        }
    }
}

/// The kind of line a profile uses on one layer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProfileStructure {
    Microstrip,
    Stripline,
    /// Coplanar waveguide with ground.
    Coplanar,
}

impl ProfileStructure {
    pub fn as_str(self) -> &'static str {
        match self {
            ProfileStructure::Microstrip => "microstrip",
            ProfileStructure::Stripline => "stripline",
            ProfileStructure::Coplanar => "coplanar",
        }
    }
    pub fn parse(s: &str) -> Option<Self> {
        [ProfileStructure::Microstrip, ProfileStructure::Stripline, ProfileStructure::Coplanar].into_iter().find(|k| k.as_str() == s)
    }
}

/// What a profile says about one copper layer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProfileLayer {
    /// Copper layer name.
    pub layer: String,
    pub structure: ProfileStructure,
    /// Reference layer above: a copper layer name or [`crate::stack::NO_REFERENCE`]. `None` takes
    /// the layer's own reference plane.
    pub above: Option<String>,
    /// Reference layer below, as `above`.
    pub below: Option<String>,
    /// Differential only: the chosen trace width, for which the pair gap is solved.
    pub width: Option<Nm>,
    /// Differential only: the chosen pair gap, for which the trace width is solved.
    pub gap: Option<Nm>,
    /// Coplanar only: the gap from each trace to the side ground.
    pub ground_gap: Option<Nm>,
}

impl ProfileLayer {
    pub fn new(layer: &str, structure: ProfileStructure) -> ProfileLayer {
        ProfileLayer { layer: layer.to_owned(), structure, above: None, below: None, width: None, gap: None, ground_gap: None }
    }
}

/// A named impedance target.
#[derive(Clone, Debug, PartialEq)]
pub struct ImpedanceProfile {
    pub name: String,
    pub kind: ProfileKind,
    /// Target impedance in ohms; differential impedance for a pair.
    pub target: f64,
    /// Permitted deviation from the target, per cent.
    pub tolerance: f64,
    /// One entry per layer the profile applies to, at most one per layer.
    pub layers: Vec<ProfileLayer>,
}

impl ImpedanceProfile {
    pub fn layer(&self, name: &str) -> Option<&ProfileLayer> {
        self.layers.iter().find(|l| l.layer == name)
    }

    pub(crate) fn to_value(&self) -> Value {
        let layers = self.layers.iter().map(|l| {
            let mut m = BTreeMap::new();
            m.insert("layer".to_string(), Value::Str(l.layer.clone()));
            m.insert("structure".to_string(), Value::Str(l.structure.as_str().into()));
            for (key, v) in [("above", &l.above), ("below", &l.below)] {
                if let Some(v) = v {
                    m.insert(key.to_string(), Value::Str(v.clone()));
                }
            }
            for (key, v) in [("width", l.width), ("gap", l.gap), ("ground_gap", l.ground_gap)] {
                if let Some(v) = v {
                    m.insert(key.to_string(), Value::Length(v));
                }
            }
            Value::Map(m)
        });
        let mut m = BTreeMap::new();
        m.insert("name".to_string(), Value::Str(self.name.clone()));
        m.insert("kind".to_string(), Value::Str(self.kind.as_str().into()));
        m.insert("target".to_string(), Value::Str(self.target.to_string()));
        m.insert("tolerance".to_string(), Value::Str(self.tolerance.to_string()));
        m.insert("layers".to_string(), Value::List(layers.collect()));
        Value::Map(m)
    }

    /// Read [`ImpedanceProfile::to_value`]; `None` for an entry without a name, a known kind and
    /// finite numbers. A layer entry of an unknown structure is left out.
    pub(crate) fn from_value(v: &Value) -> Option<ImpedanceProfile> {
        let Value::Map(m) = v else { return None };
        let text = |m: &BTreeMap<String, Value>, k: &str| match m.get(k) {
            Some(Value::Str(s)) => Some(s.clone()),
            _ => None,
        };
        let length = |m: &BTreeMap<String, Value>, k: &str| match m.get(k) {
            Some(Value::Length(n)) => Some(*n),
            _ => None,
        };
        let number = |k: &str| text(m, k)?.parse::<f64>().ok().filter(|x| x.is_finite());
        let layer = |v: &Value| {
            let Value::Map(l) = v else { return None };
            Some(ProfileLayer {
                layer: text(l, "layer")?,
                structure: ProfileStructure::parse(&text(l, "structure")?)?,
                above: text(l, "above"),
                below: text(l, "below"),
                width: length(l, "width"),
                gap: length(l, "gap"),
                ground_gap: length(l, "ground_gap"),
            })
        };
        let Some(Value::List(layers)) = m.get("layers") else { return None };
        Some(ImpedanceProfile {
            name: text(m, "name")?,
            kind: ProfileKind::parse(&text(m, "kind")?)?,
            target: number("target")?,
            tolerance: number("tolerance")?,
            layers: layers.iter().filter_map(layer).collect(),
        })
    }
}
