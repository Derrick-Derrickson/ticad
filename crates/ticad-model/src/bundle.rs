//! Routing bundles (REQ_RTE_055): a planned channel for a group of nets.
//!
//! A bundle is a polyline with a width, a set of copper layers, and a list of member nets. Bundles
//! are planning objects stored with the board in the `ticad:bundles` extension property. KiCad
//! ignores that property. A bundle is never copper, so DRC and fabrication outputs skip bundles.

use crate::board::Board;
use crate::ext::{self, ExtError, Value};
use crate::layer::LayerId;
use crate::units::{Nm, Point};
use std::collections::BTreeMap;
use ticad_sexpr::Sexpr;

const EXT_KEY: &str = "bundles";

/// The largest coordinate or width: KiCad's 32-bit nanometre range.
const LIMIT: u64 = i32::MAX as u64;

/// This type describes one planned flow of nets through a channel.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Bundle {
    pub name: String,
    /// The centreline, at least two points.
    pub points: Vec<Point>,
    /// The full width of the channel.
    pub width: Nm,
    /// Copper layers the members' tracks may use; empty means the board's routing layers.
    pub layers: Vec<LayerId>,
    /// Member net names in routing order.
    pub nets: Vec<String>,
}

impl Bundle {
    /// Check the bundle against board `b`.
    pub fn validate(&self, b: &Board) -> Result<(), String> {
        if self.name.trim().is_empty() {
            return Err("bundle name cannot be empty".into());
        }
        self.check_shape()?;
        let stack = b.copper_stack();
        if let Some(l) = self.layers.iter().find(|l| !stack.contains(l)) {
            return Err(format!("{} is not a copper layer of this board", l.name()));
        }
        if self.nets.is_empty() {
            return Err("a bundle needs at least one net".into());
        }
        for (i, n) in self.nets.iter().enumerate() {
            if n.is_empty() || b.net(n).is_none() {
                return Err(format!("unknown net '{n}'"));
            }
            if self.nets[..i].contains(n) {
                return Err(format!("net '{n}' is listed twice"));
            }
        }
        Ok(())
    }

    /// Check the centreline and width, which a board file can hold in any form.
    pub fn check_shape(&self) -> Result<(), String> {
        if self.points.len() < 2 || self.points.windows(2).any(|w| w[0] == w[1]) {
            return Err("a bundle needs at least two points, each different from the one before".into());
        }
        if self.width <= 0 {
            return Err("bundle width must be positive".into());
        }
        let far = self.points.iter().flat_map(|p| [p.x, p.y]).any(|v| v.unsigned_abs() > LIMIT);
        if far || self.width.unsigned_abs() > LIMIT {
            return Err("bundle points and width must be within 2147 mm".into());
        }
        Ok(())
    }

    fn to_value(&self) -> Value {
        let mut m = BTreeMap::new();
        m.insert("name".into(), Value::Str(self.name.clone()));
        m.insert("width".into(), Value::Length(self.width));
        let points = self.points.iter().map(|p| Value::List(vec![Value::Length(p.x), Value::Length(p.y)]));
        m.insert("points".into(), Value::List(points.collect()));
        m.insert("layers".into(), Value::List(self.layers.iter().map(|l| Value::Str(l.name())).collect()));
        m.insert("nets".into(), Value::List(self.nets.iter().cloned().map(Value::Str).collect()));
        Value::Map(m)
    }

    fn from_value(v: &Value) -> Option<Self> {
        let Value::Map(m) = v else { return None };
        let Value::Str(name) = m.get("name")? else { return None };
        let Value::Length(width) = m.get("width")? else { return None };
        let list = |key: &str| match m.get(key) {
            Some(Value::List(v)) => Some(v),
            _ => None,
        };
        let text = |v: &Value| match v {
            Value::Str(s) => Some(s.clone()),
            _ => None,
        };
        let points = list("points")?
            .iter()
            .map(|p| match p {
                Value::List(xy) => match xy.as_slice() {
                    [Value::Length(x), Value::Length(y)] => Some(Point::new(*x, *y)),
                    _ => None,
                },
                _ => None,
            })
            .collect::<Option<Vec<_>>>()?;
        let layers = list("layers")?.iter().map(|l| LayerId::from_name(&text(l)?)).collect::<Option<Vec<_>>>()?;
        let nets = list("nets")?.iter().map(text).collect::<Option<Vec<_>>>()?;
        Some(Self { name: name.clone(), points, width: *width, layers, nets })
    }
}

/// Encode all bundles as one extension value.
pub fn to_value(bundles: &[Bundle]) -> Value {
    Value::List(bundles.iter().map(Bundle::to_value).collect())
}

/// Decode an extension value written by [`to_value`].
pub fn from_value(v: &Value) -> Option<Vec<Bundle>> {
    let Value::List(items) = v else { return None };
    items.iter().map(Bundle::from_value).collect()
}

/// Report whether a save must rewrite the bundles.
pub fn changed(a: &Board, b: &Board) -> bool {
    a.bundles != b.bundles
}

/// Read `ticad:bundles` from `root` into `b.bundles`.
pub fn read(b: &mut Board, root: &Sexpr) {
    if let Some(v) = ext::get_value(root, EXT_KEY)
        && let Some(bundles) = from_value(&v)
    {
        b.bundles = bundles;
    }
}

/// Write `b.bundles` to `root` as `ticad:bundles` (or remove it when empty).
pub fn write(b: &Board, root: &mut Sexpr) -> Result<(), ExtError> {
    if b.bundles.is_empty() {
        ext::remove(root, EXT_KEY);
        return Ok(());
    }
    ext::set_value(root, EXT_KEY, &to_value(&b.bundles))
}
