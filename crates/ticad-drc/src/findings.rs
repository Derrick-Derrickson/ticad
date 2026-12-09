//! Vendor-neutral JSON format for external DFM findings import and export (T2.528, ARCH_DRC_008).

use std::collections::{HashMap, HashSet};
use std::path::Path;

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use ticad_model::{LayerId, Point, Rect};

use crate::{Severity, Violation};

/// Current schema version of the JSON findings format.
pub const FINDINGS_FORMAT_VERSION: u32 = 1;

/// Maximum coordinate magnitude accepted from external findings (mm).
const MAX_COORD_MM: f64 = 1_000_000.0;

/// Severity level of an external or exported finding.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum FindingSeverity {
    Error,
    Warning,
    Info,
}

impl From<Severity> for FindingSeverity {
    fn from(s: Severity) -> Self {
        match s {
            Severity::Error => Self::Error,
            Severity::Warning => Self::Warning,
            Severity::Ignore => Self::Info,
        }
    }
}

impl From<FindingSeverity> for Severity {
    fn from(s: FindingSeverity) -> Self {
        match s {
            FindingSeverity::Error => Self::Error,
            FindingSeverity::Warning => Self::Warning,
            FindingSeverity::Info => Self::Ignore,
        }
    }
}

impl Serialize for FindingSeverity {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let s = match self {
            Self::Error => "error",
            Self::Warning => "warning",
            Self::Info => "info",
        };
        serializer.serialize_str(s)
    }
}

impl<'de> Deserialize<'de> for FindingSeverity {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let s = String::deserialize(deserializer)?;
        match s.trim().to_ascii_lowercase().as_str() {
            "error" => Ok(Self::Error),
            "warning" => Ok(Self::Warning),
            "info" | "ignore" => Ok(Self::Info),
            other => Err(serde::de::Error::custom(format!(
                "unknown severity '{other}'; expected error, warning, or info"
            ))),
        }
    }
}

/// 2D board coordinate in millimetres (top-view, KiCad board coordinates).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct FindingPoint {
    pub x_mm: f64,
    pub y_mm: f64,
}

impl FindingPoint {
    /// Convert a model [`Point`] (nanometres) to millimetres.
    pub fn from_point(p: Point) -> Self {
        Self {
            x_mm: p.x as f64 / 1_000_000.0,
            y_mm: p.y as f64 / 1_000_000.0,
        }
    }

    /// Validate and convert to a model [`Point`] (nanometres).
    pub fn to_point(self) -> Result<Point, String> {
        if !self.x_mm.is_finite() || !self.y_mm.is_finite() {
            return Err("coordinate must be a finite number".into());
        }
        if self.x_mm.abs() > MAX_COORD_MM || self.y_mm.abs() > MAX_COORD_MM {
            return Err(format!(
                "coordinate ({}, {}) exceeds +/-{MAX_COORD_MM} mm limit",
                self.x_mm, self.y_mm
            ));
        }
        Ok(Point::mm(self.x_mm, self.y_mm))
    }
}

fn default_source() -> String {
    "external".to_owned()
}

/// A single vendor-neutral DFM finding record.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Finding {
    pub id: String,
    pub severity: FindingSeverity,
    pub title: String,
    #[serde(default)]
    pub description: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub layer: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub position: Option<FindingPoint>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outline: Option<Vec<FindingPoint>>,
    #[serde(default = "default_source")]
    pub source: String,
}

/// Top-level JSON findings document.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FindingsReport {
    pub version: u32,
    pub findings: Vec<Finding>,
}

/// Validated finding ready to become a navigable marker.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ValidatedFinding {
    pub id: String,
    pub severity: Severity,
    pub title: String,
    pub description: String,
    pub layer: Option<LayerId>,
    pub pos: Point,
    pub boxes: Vec<Rect>,
    pub source: String,
}

impl FindingsReport {
    /// Build a [`FindingsReport`] from ticad's own DRC violations.
    pub fn from_violations(violations: &[Violation]) -> Self {
        let mut counts: HashMap<String, usize> = HashMap::new();
        let findings = violations
            .iter()
            .map(|v| {
                let base_id = v.key().to_string();
                let n = counts.entry(base_id.clone()).or_insert(0);
                let id = if *n == 0 {
                    base_id
                } else {
                    format!("{base_id}#{}", *n)
                };
                *n += 1;
                let title = if v.rule.is_empty() {
                    v.kind.to_owned()
                } else {
                    v.rule.clone()
                };
                Finding {
                    id,
                    severity: v.severity.into(),
                    title,
                    description: v.describe(),
                    layer: v.layer.map(|l| l.to_string()),
                    position: Some(FindingPoint::from_point(v.pos)),
                    outline: None,
                    source: "ticad".to_owned(),
                }
            })
            .collect();
        Self {
            version: FINDINGS_FORMAT_VERSION,
            findings,
        }
    }

    /// Validate all fields and convert coordinates and layers into model types.
    pub fn validate(&self) -> Result<Vec<ValidatedFinding>, String> {
        if self.version != FINDINGS_FORMAT_VERSION {
            return Err(format!(
                "unsupported findings version {}; expected {FINDINGS_FORMAT_VERSION}",
                self.version
            ));
        }
        let mut out = Vec::with_capacity(self.findings.len());
        let mut seen_ids = HashSet::with_capacity(self.findings.len());
        for (idx, f) in self.findings.iter().enumerate() {
            let id = f.id.trim();
            if id.is_empty() {
                return Err(format!("finding #{idx} has an empty 'id'"));
            }
            if !seen_ids.insert(id) {
                return Err(format!("duplicate finding id '{id}'"));
            }
            let title = f.title.trim();
            if title.is_empty() {
                return Err(format!("finding '{id}' has an empty 'title'"));
            }
            let source = f.source.trim();
            if source.is_empty() {
                return Err(format!("finding '{id}' has an empty 'source'"));
            }
            let layer = match f.layer.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                Some(name) => Some(
                    LayerId::from_name(name)
                        .ok_or_else(|| format!("finding '{id}' has unknown layer '{name}'"))?,
                ),
                None => None,
            };

            let explicit_pos = match f.position {
                Some(p) => Some(
                    p.to_point()
                        .map_err(|e| format!("finding '{id}' invalid position: {e}"))?,
                ),
                None => None,
            };

            let outline_bbox = match f.outline.as_ref() {
                Some(pts) => {
                    if pts.is_empty() {
                        return Err(format!("finding '{id}' has an empty 'outline'"));
                    }
                    let mut min_x = i64::MAX;
                    let mut min_y = i64::MAX;
                    let mut max_x = i64::MIN;
                    let mut max_y = i64::MIN;
                    for p in pts {
                        let pt = p
                            .to_point()
                            .map_err(|e| format!("finding '{id}' invalid outline point: {e}"))?;
                        min_x = min_x.min(pt.x);
                        min_y = min_y.min(pt.y);
                        max_x = max_x.max(pt.x);
                        max_y = max_y.max(pt.y);
                    }
                    Some(Rect::from_points(Point::new(min_x, min_y), Point::new(max_x, max_y)))
                }
                None => None,
            };

            let pos = match (explicit_pos, outline_bbox) {
                (Some(p), _) => p,
                (None, Some(b)) => Point::new((b.min.x + b.max.x) / 2, (b.min.y + b.max.y) / 2),
                (None, None) => {
                    return Err(format!(
                        "finding '{id}' must specify either 'position' or 'outline'"
                    ));
                }
            };

            let boxes = match outline_bbox {
                Some(b) => vec![b],
                None => vec![Rect::from_points(pos, pos)],
            };

            out.push(ValidatedFinding {
                id: id.to_owned(),
                severity: f.severity.into(),
                title: title.to_owned(),
                description: f.description.trim().to_owned(),
                layer,
                pos,
                boxes,
                source: source.to_owned(),
            });
        }
        Ok(out)
    }
}

/// Parse and validate a JSON findings string.
pub fn parse_findings_str(json: &str) -> Result<Vec<ValidatedFinding>, String> {
    let report: FindingsReport =
        serde_json::from_str(json).map_err(|e| format!("invalid findings JSON: {e}"))?;
    report.validate()
}

/// Read, parse, and validate a JSON findings file.
pub fn read_findings_file(path: &Path) -> Result<Vec<ValidatedFinding>, String> {
    let text = std::fs::read_to_string(path)
        .map_err(|e| format!("cannot read findings file '{}': {e}", path.display()))?;
    parse_findings_str(&text)
}

/// Serialize and write a [`FindingsReport`] as pretty-printed JSON.
pub fn write_findings_file(path: &Path, report: &FindingsReport) -> Result<(), String> {
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("cannot create directory '{}': {e}", parent.display()))?;
    }
    let json = serde_json::to_string_pretty(report)
        .map_err(|e| format!("cannot serialize findings: {e}"))?;
    std::fs::write(path, format!("{json}\n"))
        .map_err(|e| format!("cannot write findings file '{}': {e}", path.display()))
}
