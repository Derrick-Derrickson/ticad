//! The user-editable materials library (REQ_BRD_033, ARCH_MODEL_002, ARCH_IO_002): dielectrics,
//! copper weights and solder masks, each with values at one or more frequencies, in a TOML file.
//!
//! File shape:
//! ```toml
//! [[material]]
//! name = "Generic FR-4"
//! kind = "dielectric"
//! [[material.point]]
//! frequency_hz = 1000000.0
//! epsilon_r = 4.5
//! loss_tangent = 0.02
//! ```
//! Every point of a material has the same value keys. Output is deterministic: materials keep
//! their order, points are sorted by frequency and values by key.

use std::collections::BTreeMap;
use std::path::Path;

/// Frequency at which a material's nominal values are taken (1 GHz, the usual datasheet point).
pub const NOMINAL_HZ: f64 = 1.0e9;

/// What a library entry is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MaterialKind {
    Dielectric,
    Copper,
    SolderMask,
}

impl MaterialKind {
    fn key(self) -> &'static str {
        match self {
            MaterialKind::Dielectric => "dielectric",
            MaterialKind::Copper => "copper",
            MaterialKind::SolderMask => "solder_mask",
        }
    }

    fn from_key(s: &str) -> Option<MaterialKind> {
        Some(match s {
            "dielectric" => MaterialKind::Dielectric,
            "copper" => MaterialKind::Copper,
            "solder_mask" => MaterialKind::SolderMask,
            _ => return None,
        })
    }
}

/// The values of one material at one frequency, e.g. `epsilon_r` and `loss_tangent`.
#[derive(Clone, Debug, PartialEq)]
pub struct Point {
    pub frequency_hz: f64,
    pub values: BTreeMap<String, f64>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Material {
    pub name: String,
    pub kind: MaterialKind,
    /// Sorted by frequency, no two at the same frequency.
    pub points: Vec<Point>,
}

impl Material {
    pub fn new(name: &str, kind: MaterialKind) -> Material {
        Material { name: name.to_owned(), kind, points: Vec::new() }
    }

    /// Adds the values at `frequency_hz`, replacing any point already at that frequency.
    pub fn with_point(mut self, frequency_hz: f64, values: &[(&str, f64)]) -> Material {
        let point = Point {
            frequency_hz,
            values: values.iter().map(|(k, v)| ((*k).to_owned(), *v)).collect(),
        };
        match self.points.binary_search_by(|p| p.frequency_hz.total_cmp(&frequency_hz)) {
            Ok(i) => self.points[i] = point,
            Err(i) => self.points.insert(i, point),
        }
        self
    }
}

/// A material chosen for a layer: its name and its nominal values.
#[derive(Clone, Debug, PartialEq)]
pub struct Selection {
    pub name: String,
    pub kind: MaterialKind,
    pub values: BTreeMap<String, f64>,
}

/// The library: an ordered list of materials, unique by name.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Materials {
    pub materials: Vec<Material>,
}

#[derive(Debug)]
pub enum MaterialsError {
    Io(std::io::Error),
    Parse(String),
}

impl std::fmt::Display for MaterialsError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            MaterialsError::Io(e) => write!(f, "{e}"),
            MaterialsError::Parse(m) => write!(f, "materials library: {m}"),
        }
    }
}

impl std::error::Error for MaterialsError {}

impl Materials {
    /// Adds a material, replacing an entry of the same name.
    pub fn add(&mut self, material: Material) {
        match self.materials.iter().position(|m| m.name == material.name) {
            Some(i) => self.materials[i] = material,
            None => self.materials.push(material),
        }
    }

    pub fn get(&self, name: &str) -> Option<&Material> {
        self.materials.iter().find(|m| m.name == name)
    }

    /// The values of `name` at `frequency_hz`, interpolated linearly between the neighbouring
    /// points and clamped outside the listed range. `None` for an unknown or empty material.
    /// A non-finite `frequency_hz` gives `None`.
    pub fn at(&self, name: &str, frequency_hz: f64) -> Option<BTreeMap<String, f64>> {
        if !frequency_hz.is_finite() {
            return None;
        }
        let points = &self.get(name)?.points;
        let first = points.first()?;
        let last = points.last()?;
        if frequency_hz <= first.frequency_hz {
            return Some(first.values.clone());
        }
        if frequency_hz >= last.frequency_hz {
            return Some(last.values.clone());
        }
        let i = points.partition_point(|p| p.frequency_hz <= frequency_hz);
        let (a, b) = (&points[i - 1], &points[i]);
        let t = (frequency_hz - a.frequency_hz) / (b.frequency_hz - a.frequency_hz);
        Some(
            a.values
                .iter()
                .filter_map(|(k, va)| {
                    let vb = b.values.get(k)?;
                    Some((k.clone(), va + t * (vb - va)))
                })
                .collect(),
        )
    }

    /// The nominal values of `name` (at [`NOMINAL_HZ`]) for selecting it into a layer.
    pub fn select(&self, name: &str) -> Option<Selection> {
        let m = self.get(name)?;
        Some(Selection { name: m.name.clone(), kind: m.kind, values: self.at(name, NOMINAL_HZ)? })
    }

    /// Reads a library file.
    pub fn load(path: &Path) -> Result<Materials, MaterialsError> {
        let at = |m: &dyn std::fmt::Display| format!("{}: {m}", path.display());
        let text = std::fs::read_to_string(path).map_err(|e| MaterialsError::Io(std::io::Error::new(e.kind(), at(&e))))?;
        Materials::parse(&text).map_err(|e| match e {
            MaterialsError::Parse(m) => MaterialsError::Parse(at(&m)),
            other => other,
        })
    }

    pub fn parse(text: &str) -> Result<Materials, MaterialsError> {
        let doc: toml::Table = text.parse().map_err(|e| MaterialsError::Parse(format!("{e}")))?;
        let mut lib = Materials::default();
        let entries = match doc.get("material") {
            None => return Ok(lib),
            Some(toml::Value::Array(a)) => a,
            Some(_) => return Err(bad("`material` must be an array of tables")),
        };
        for entry in entries {
            let t = entry.as_table().ok_or_else(|| bad("`material` entry is not a table"))?;
            let name = t.get("name").and_then(toml::Value::as_str).ok_or_else(|| bad("material without a name"))?;
            if lib.get(name).is_some() {
                return Err(bad(&format!("material `{name}` is listed more than once")));
            }
            let kind_key = t.get("kind").and_then(toml::Value::as_str).unwrap_or_default();
            let kind = MaterialKind::from_key(kind_key)
                .ok_or_else(|| bad(&format!("material `{name}`: unknown kind `{kind_key}`")))?;
            let mut m = Material::new(name, kind);
            let points = t.get("point").and_then(toml::Value::as_array).map(Vec::as_slice).unwrap_or_default();
            if points.is_empty() {
                return Err(bad(&format!("material `{name}` has no points")));
            }
            for p in points {
                let pt = p.as_table().ok_or_else(|| bad(&format!("material `{name}`: point is not a table")))?;
                let mut frequency = None;
                let mut values = Vec::new();
                for (k, v) in pt {
                    let x = v.as_float().or_else(|| v.as_integer().map(|i| i as f64));
                    let x = x.ok_or_else(|| bad(&format!("material `{name}`: `{k}` is not a number")))?;
                    if !x.is_finite() {
                        return Err(bad(&format!("material `{name}`: `{k}` is not finite")));
                    }
                    if k == "frequency_hz" {
                        frequency = Some(x);
                    } else {
                        values.push((k.as_str(), x));
                    }
                }
                let f = frequency.ok_or_else(|| bad(&format!("material `{name}`: point without frequency_hz")))?;
                if f <= 0.0 {
                    return Err(bad(&format!("material `{name}`: frequency_hz must be positive")));
                }
                m = m.with_point(f, &values);
            }
            let keys = |p: &Point| p.values.keys().cloned().collect::<Vec<_>>();
            if m.points.windows(2).any(|w| keys(&w[0]) != keys(&w[1])) {
                return Err(bad(&format!("material `{name}`: points give different values")));
            }
            lib.add(m);
        }
        Ok(lib)
    }

    /// Writes the library file; the same library always gives the same bytes.
    pub fn save(&self, path: &Path) -> Result<(), MaterialsError> {
        std::fs::write(path, self.to_text()).map_err(MaterialsError::Io)
    }

    pub fn to_text(&self) -> String {
        let mut entries = Vec::new();
        for m in &self.materials {
            let mut t = toml::Table::new();
            t.insert("name".into(), toml::Value::String(m.name.clone()));
            t.insert("kind".into(), toml::Value::String(m.kind.key().into()));
            let points = m
                .points
                .iter()
                .map(|p| {
                    let mut pt = toml::Table::new();
                    pt.insert("frequency_hz".into(), toml::Value::Float(p.frequency_hz));
                    for (k, v) in &p.values {
                        pt.insert(k.clone(), toml::Value::Float(*v));
                    }
                    toml::Value::Table(pt)
                })
                .collect();
            t.insert("point".into(), toml::Value::Array(points));
            entries.push(toml::Value::Table(t));
        }
        let mut doc = toml::Table::new();
        doc.insert("material".into(), toml::Value::Array(entries));
        toml::to_string(&doc).expect("a table of strings and floats serializes")
    }
}

fn bad(msg: &str) -> MaterialsError {
    MaterialsError::Parse(msg.to_owned())
}
