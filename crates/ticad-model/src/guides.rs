//! Named guide lines and snap/reference points (T2.098: REQ_UI_060, REQ_UI_061, REQ_BRD_231).
//!
//! Stored with the board as `ticad:guides` extension property in exact integer nanometres
//! (ARCH_MODEL_006), never part of fabrication output.

use crate::board::Board;
use crate::ext::{self, ExtError, Value};
use crate::units::{Nm, Point};
use std::collections::BTreeMap;
use ticad_sexpr::Sexpr;

const EXT_KEY: &str = "guides";

/// Orientation of a named guide line (`REQ_UI_060`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum GuideOrientation {
    /// Horizontal line (`y = anchor.y`).
    Horizontal,
    /// Vertical line (`x = anchor.x`).
    Vertical,
    /// +45-degree diagonal line (`y - anchor.y = x - anchor.x`).
    Diag45,
    /// -45-degree (135-degree) diagonal line (`y - anchor.y = -(x - anchor.x)`).
    Diag135,
}

impl GuideOrientation {
    /// Parse an orientation string (`horizontal`/`h`, `vertical`/`v`, `45`/`+45`, `-45`/`135`).
    pub fn parse(s: &str) -> Result<Self, String> {
        match s.trim().to_ascii_lowercase().as_str() {
            "horizontal" | "horiz" | "h" | "0" | "0deg" => Ok(Self::Horizontal),
            "vertical" | "vert" | "v" | "90" | "90deg" => Ok(Self::Vertical),
            "45" | "+45" | "45deg" | "diag45" | "diagonal45" => Ok(Self::Diag45),
            "-45" | "135" | "-45deg" | "135deg" | "diag135" | "diagonal135" => Ok(Self::Diag135),
            other => Err(format!(
                "unknown guide orientation '{other}' (expected horizontal, vertical, 45, or -45)"
            )),
        }
    }

    /// Canonical string identifier for serialization and display.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Horizontal => "horizontal",
            Self::Vertical => "vertical",
            Self::Diag45 => "45",
            Self::Diag135 => "-45",
        }
    }

    /// Integer normal coefficients `(nx, ny, c)` for `nx * x + ny * y = c` passing through `anchor`.
    pub fn line_equation(self, anchor: Point) -> (i128, i128, i128) {
        let ax = anchor.x as i128;
        let ay = anchor.y as i128;
        match self {
            Self::Horizontal => (0, 1, ay),
            Self::Vertical => (1, 0, ax),
            Self::Diag45 => (1, -1, ax - ay),
            Self::Diag135 => (1, 1, ax + ay),
        }
    }

    /// Project `raw` orthogonally onto this guide line passing through `anchor`.
    /// Returns `(projected_point, perpendicular_distance_nm)`.
    pub fn project(self, anchor: Point, raw: Point) -> (Point, Nm) {
        let ax = anchor.x as i128;
        let ay = anchor.y as i128;
        let rx = raw.x as i128;
        let ry = raw.y as i128;
        let dx = rx - ax;
        let dy = ry - ay;
        match self {
            Self::Horizontal => (Point::new(raw.x, anchor.y), dy.abs() as Nm),
            Self::Vertical => (Point::new(anchor.x, raw.y), dx.abs() as Nm),
            Self::Diag45 => {
                let t = div_round(dx + dy, 2);
                let proj = Point::new((ax + t) as Nm, (ay + t) as Nm);
                let dist = (((dx - dy).abs() as f64) / std::f64::consts::SQRT_2).round() as Nm;
                (proj, dist)
            }
            Self::Diag135 => {
                let t = div_round(dx - dy, 2);
                let proj = Point::new((ax + t) as Nm, (ay - t) as Nm);
                let dist = (((dx + dy).abs() as f64) / std::f64::consts::SQRT_2).round() as Nm;
                (proj, dist)
            }
        }
    }
}

fn div_round(n: i128, d: i128) -> i128 {
    let q = n / d;
    let r = n % d;
    if r.abs() * 2 >= d.abs() {
        q + n.signum() * d.signum()
    } else {
        q
    }
}

/// A named horizontal, vertical, or 45-degree guide line (`REQ_UI_060`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GuideLine {
    pub name: String,
    pub orientation: GuideOrientation,
    pub anchor: Point,
    pub color: Option<String>,
}

impl GuideLine {
    /// Intersection with another guide line, or `None` if parallel.
    pub fn intersect(&self, other: &GuideLine) -> Option<Point> {
        let (a1, b1, c1) = self.orientation.line_equation(self.anchor);
        let (a2, b2, c2) = other.orientation.line_equation(other.anchor);
        let det = a1 * b2 - a2 * b1;
        if det == 0 {
            return None;
        }
        let x = div_round(c1 * b2 - c2 * b1, det);
        let y = div_round(a1 * c2 - a2 * c1, det);
        Some(Point::new(x as Nm, y as Nm))
    }

    fn to_value(&self) -> Value {
        let mut m = BTreeMap::new();
        m.insert("name".into(), Value::Str(self.name.clone()));
        m.insert("orientation".into(), Value::Str(self.orientation.as_str().into()));
        m.insert("x".into(), Value::Length(self.anchor.x));
        m.insert("y".into(), Value::Length(self.anchor.y));
        if let Some(ref c) = self.color {
            m.insert("color".into(), Value::Str(c.clone()));
        }
        Value::Map(m)
    }

    fn from_value(v: &Value) -> Option<Self> {
        let Value::Map(m) = v else { return None };
        let Value::Str(name) = m.get("name")? else { return None };
        let Value::Str(orient_s) = m.get("orientation")? else { return None };
        let orientation = GuideOrientation::parse(orient_s).ok()?;
        let Value::Length(x) = m.get("x")? else { return None };
        let Value::Length(y) = m.get("y")? else { return None };
        let color = match m.get("color") {
            Some(Value::Str(c)) => Some(c.clone()),
            _ => None,
        };
        Some(Self {
            name: name.clone(),
            orientation,
            anchor: Point::new(*x, *y),
            color,
        })
    }
}

/// A named snap / reference point (`REQ_UI_061`, `REQ_BRD_231`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SnapPoint {
    pub name: String,
    pub pos: Point,
    pub color: Option<String>,
}

impl SnapPoint {
    fn to_value(&self) -> Value {
        let mut m = BTreeMap::new();
        m.insert("name".into(), Value::Str(self.name.clone()));
        m.insert("x".into(), Value::Length(self.pos.x));
        m.insert("y".into(), Value::Length(self.pos.y));
        if let Some(ref c) = self.color {
            m.insert("color".into(), Value::Str(c.clone()));
        }
        Value::Map(m)
    }

    fn from_value(v: &Value) -> Option<Self> {
        let Value::Map(m) = v else { return None };
        let Value::Str(name) = m.get("name")? else { return None };
        let Value::Length(x) = m.get("x")? else { return None };
        let Value::Length(y) = m.get("y")? else { return None };
        let color = match m.get("color") {
            Some(Value::Str(c)) => Some(c.clone()),
            _ => None,
        };
        Some(Self {
            name: name.clone(),
            pos: Point::new(*x, *y),
            color,
        })
    }
}

/// Board-level collection of named guide lines and snap/reference points (`ARCH_MODEL_006`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GuideSet {
    pub lines: Vec<GuideLine>,
    pub points: Vec<SnapPoint>,
}

impl GuideSet {
    pub fn is_empty(&self) -> bool {
        self.lines.is_empty() && self.points.is_empty()
    }

    pub fn line(&self, name: &str) -> Option<&GuideLine> {
        self.lines.iter().find(|l| l.name == name)
    }

    pub fn point(&self, name: &str) -> Option<&SnapPoint> {
        self.points.iter().find(|p| p.name == name)
    }

    pub fn add_line(&mut self, line: GuideLine) -> Result<(), String> {
        let name = line.name.trim();
        if name.is_empty() {
            return Err("guide line name cannot be empty".into());
        }
        if self.line(name).is_some() {
            return Err(format!("guide line '{name}' already exists"));
        }
        self.lines.push(GuideLine {
            name: name.to_string(),
            ..line
        });
        Ok(())
    }

    pub fn rename_line(&mut self, name: &str, new_name: &str) -> Result<(), String> {
        let new_name = new_name.trim();
        if new_name.is_empty() {
            return Err("guide line name cannot be empty".into());
        }
        if name != new_name && self.line(new_name).is_some() {
            return Err(format!("guide line '{new_name}' already exists"));
        }
        let line = self
            .lines
            .iter_mut()
            .find(|l| l.name == name)
            .ok_or_else(|| format!("unknown guide line '{name}'"))?;
        line.name = new_name.to_string();
        Ok(())
    }

    pub fn move_line(&mut self, name: &str, anchor: Point) -> Result<(), String> {
        let line = self
            .lines
            .iter_mut()
            .find(|l| l.name == name)
            .ok_or_else(|| format!("unknown guide line '{name}'"))?;
        line.anchor = anchor;
        Ok(())
    }

    pub fn remove_line(&mut self, name: &str) -> Result<(), String> {
        let idx = self
            .lines
            .iter()
            .position(|l| l.name == name)
            .ok_or_else(|| format!("unknown guide line '{name}'"))?;
        self.lines.remove(idx);
        Ok(())
    }

    pub fn add_point(&mut self, pt: SnapPoint) -> Result<(), String> {
        let name = pt.name.trim();
        if name.is_empty() {
            return Err("snap point name cannot be empty".into());
        }
        if self.point(name).is_some() {
            return Err(format!("snap point '{name}' already exists"));
        }
        self.points.push(SnapPoint {
            name: name.to_string(),
            ..pt
        });
        Ok(())
    }

    pub fn rename_point(&mut self, name: &str, new_name: &str) -> Result<(), String> {
        let new_name = new_name.trim();
        if new_name.is_empty() {
            return Err("snap point name cannot be empty".into());
        }
        if name != new_name && self.point(new_name).is_some() {
            return Err(format!("snap point '{new_name}' already exists"));
        }
        let pt = self
            .points
            .iter_mut()
            .find(|p| p.name == name)
            .ok_or_else(|| format!("unknown snap point '{name}'"))?;
        pt.name = new_name.to_string();
        Ok(())
    }

    pub fn move_point(&mut self, name: &str, pos: Point) -> Result<(), String> {
        let pt = self
            .points
            .iter_mut()
            .find(|p| p.name == name)
            .ok_or_else(|| format!("unknown snap point '{name}'"))?;
        pt.pos = pos;
        Ok(())
    }

    pub fn remove_point(&mut self, name: &str) -> Result<(), String> {
        let idx = self
            .points
            .iter()
            .position(|p| p.name == name)
            .ok_or_else(|| format!("unknown snap point '{name}'"))?;
        self.points.remove(idx);
        Ok(())
    }

    fn to_value(&self) -> Value {
        let mut m = BTreeMap::new();
        m.insert(
            "lines".into(),
            Value::List(self.lines.iter().map(GuideLine::to_value).collect()),
        );
        m.insert(
            "points".into(),
            Value::List(self.points.iter().map(SnapPoint::to_value).collect()),
        );
        Value::Map(m)
    }

    fn from_value(v: &Value) -> Option<Self> {
        let Value::Map(m) = v else { return None };
        let lines = match m.get("lines") {
            Some(Value::List(items)) => items.iter().map(GuideLine::from_value).collect::<Option<Vec<_>>>()?,
            None => Vec::new(),
            _ => return None,
        };
        let points = match m.get("points") {
            Some(Value::List(items)) => items.iter().map(SnapPoint::from_value).collect::<Option<Vec<_>>>()?,
            None => Vec::new(),
            _ => return None,
        };
        Some(Self { lines, points })
    }
}

/// True if the guide sets differ, so a save must rewrite them.
pub fn changed(a: &Board, b: &Board) -> bool {
    a.guides != b.guides
}

/// Read `ticad:guides` from `root` into `b.guides`.
pub fn read(b: &mut Board, root: &Sexpr) {
    if let Some(v) = ext::get_value(root, EXT_KEY)
        && let Some(guides) = GuideSet::from_value(&v)
    {
        b.guides = guides;
    }
}

/// Write `b.guides` to `root` as `ticad:guides` (or remove it when empty).
pub fn write(b: &Board, root: &mut Sexpr) -> Result<(), ExtError> {
    if b.guides.is_empty() {
        ext::remove(root, EXT_KEY);
        return Ok(());
    }
    ext::set_value(root, EXT_KEY, &b.guides.to_value())
}

/// Resolve a `ref:NAME` reference point token against `b.guides.points`.
/// Returns `Ok(None)` if `raw` does not start with `ref:` (case-insensitive).
pub fn resolve_ref_point(b: &Board, raw: &str) -> Result<Option<Point>, String> {
    let trimmed = raw.trim();
    let Some(prefix) = trimmed.get(..4) else {
        return Ok(None);
    };
    if !prefix.eq_ignore_ascii_case("ref:") {
        return Ok(None);
    }
    let name = trimmed[4..].trim();
    if name.is_empty() {
        return Err("reference point name after 'ref:' cannot be empty".into());
    }
    let pt = b
        .guides
        .point(name)
        .ok_or_else(|| format!("unknown reference point '{name}'"))?;
    Ok(Some(pt.pos))
}
