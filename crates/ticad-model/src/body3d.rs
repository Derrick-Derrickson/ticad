//! Basic 3D bodies of a footprint that has no model file (REQ_LIB_118): an extruded polygon, a
//! cylinder or a sphere, with colour and opacity.
//!
//! They are held in the footprint's hidden `ticad:bodies` field, so they go wherever the footprint
//! goes: the board file, library files, undo and copies. Positions are in the footprint's frame as
//! a footprint on the front has it (x right, y down, as in the footprint file); heights are above
//! the face of the board. A footprint on the back is turned over as its 3D models are, so the
//! stored values do not change.

use std::collections::BTreeMap;

use crate::ext::Value;
use crate::footprint::{Field, Footprint, BODIES_PROP};
use crate::layer::LayerId;
use crate::units::{Nm, Point};

/// The largest size or distance of a body from the footprint's origin, nm (1 m).
pub const LIMIT: Nm = 1_000_000_000;
/// The most corners of an extruded polygon.
pub const MAX_POINTS: usize = 512;
/// The colour of a body that is given none.
pub const DEFAULT_COLOUR: [u8; 3] = [128, 128, 128];
/// Opacity is in thousandths; this is opaque.
pub const OPAQUE: u16 = 1000;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PrimitiveShape {
    /// A prism over a simple polygon, whose closing edge is implied.
    Extrusion { points: Vec<Point>, height: Nm },
    /// An upright cylinder.
    Cylinder { centre: Point, radius: Nm, height: Nm },
    Sphere { centre: Point, radius: Nm },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PrimitiveBody {
    pub shape: PrimitiveShape,
    /// From the face of the board to the lowest point of the body.
    pub standoff: Nm,
    pub colour: [u8; 3],
    /// 0 (not seen) to [`OPAQUE`].
    pub opacity: u16,
}

/// Twice the signed area of the triangle `o a b`: the side of `o a` that `b` lies on.
pub fn cross(o: Point, a: Point, b: Point) -> i128 {
    let d = |p: Point| (i128::from(p.x) - i128::from(o.x), i128::from(p.y) - i128::from(o.y));
    let ((ax, ay), (bx, by)) = (d(a), d(b));
    ax * by - ay * bx
}

/// Twice the signed area of a ring.
pub fn area2(ring: &[Point]) -> i128 {
    let Some(&o) = ring.first() else { return 0 };
    ring.windows(2).map(|w| cross(o, w[0], w[1])).sum()
}

/// Whether `p`, known to be on the line of `a b`, lies between them.
fn between(a: Point, b: Point, p: Point) -> bool {
    p.x >= a.x.min(b.x) && p.x <= a.x.max(b.x) && p.y >= a.y.min(b.y) && p.y <= a.y.max(b.y)
}

/// Whether the closed segments `a b` and `c d` have a point in common.
fn segments_meet(a: Point, b: Point, c: Point, d: Point) -> bool {
    let (s, t, u, v) = (cross(a, b, c).signum(), cross(a, b, d).signum(), cross(c, d, a).signum(), cross(c, d, b).signum());
    if s * t < 0 && u * v < 0 {
        return true;
    }
    s == 0 && between(a, b, c) || t == 0 && between(a, b, d) || u == 0 && between(c, d, a) || v == 0 && between(c, d, b)
}

/// Why `ring` is not a simple polygon with an area.
fn check_ring(ring: &[Point]) -> Result<(), String> {
    let n = ring.len();
    if !(3..=MAX_POINTS).contains(&n) {
        return Err(format!("a polygon needs 3 to {MAX_POINTS} different points, got {n}"));
    }
    if area2(ring) == 0 {
        return Err("the polygon has no area".into());
    }
    let edge = |i: usize| (ring[i], ring[(i + 1) % n]);
    for i in 0..n {
        let (a, b) = edge(i);
        if a == b {
            return Err("the polygon repeats a point".into());
        }
        // The next edge shares `b`: it must not fold back along this one.
        let c = ring[(i + 2) % n];
        if cross(a, b, c) == 0 && (between(a, b, c) || between(b, c, a)) {
            return Err("the polygon folds back on itself".into());
        }
        // The edges that share no point with this one.
        for j in i + 2..n {
            if (j + 1) % n != i && segments_meet(a, b, edge(j).0, edge(j).1) {
                return Err("the polygon crosses or touches itself".into());
            }
        }
    }
    Ok(())
}

impl PrimitiveBody {
    /// Why the body cannot be made.
    pub fn check(&self) -> Result<(), String> {
        let near = |v: Nm| (-LIMIT..=LIMIT).contains(&v);
        let near_point = |p: &Point| near(p.x) && near(p.y);
        let size = |name: &str, v: Nm| if v > 0 && v <= LIMIT { Ok(()) } else { Err(format!("the {name} must be more than 0 and at most 1 m")) };
        let out_of_range = || Err("a position is further than 1 m from the footprint".to_owned());
        if !near(self.standoff) {
            return out_of_range();
        }
        if self.opacity > OPAQUE {
            return Err("the opacity must be from 0 to 1".into());
        }
        match &self.shape {
            PrimitiveShape::Extrusion { points, height } => {
                size("height", *height)?;
                if !points.iter().all(near_point) {
                    return out_of_range();
                }
                check_ring(points)
            }
            PrimitiveShape::Cylinder { centre, radius, height } => {
                size("radius", *radius)?;
                size("height", *height)?;
                if near_point(centre) { Ok(()) } else { out_of_range() }
            }
            PrimitiveShape::Sphere { centre, radius } => {
                size("radius", *radius)?;
                if near_point(centre) { Ok(()) } else { out_of_range() }
            }
        }
    }

    fn to_value(&self) -> Value {
        let point = |p: &Point| [Value::Length(p.x), Value::Length(p.y)];
        let [r, g, b] = self.colour;
        let mut m = BTreeMap::from([
            ("colour".to_owned(), Value::Str(format!("#{r:02x}{g:02x}{b:02x}"))),
            ("opacity".to_owned(), Value::Int(i64::from(self.opacity))),
            ("standoff".to_owned(), Value::Length(self.standoff)),
        ]);
        let mut put = |k: &str, v: Value| m.insert(k.to_owned(), v);
        let kind = match &self.shape {
            PrimitiveShape::Extrusion { points, height } => {
                put("points", Value::List(points.iter().flat_map(point).collect()));
                put("height", Value::Length(*height));
                "extrusion"
            }
            PrimitiveShape::Cylinder { centre, radius, height } => {
                put("centre", Value::List(point(centre).into()));
                put("radius", Value::Length(*radius));
                put("height", Value::Length(*height));
                "cylinder"
            }
            PrimitiveShape::Sphere { centre, radius } => {
                put("centre", Value::List(point(centre).into()));
                put("radius", Value::Length(*radius));
                "sphere"
            }
        };
        put("shape", Value::Str(kind.to_owned()));
        Value::Map(m)
    }

    /// The body `v` describes; `None` for one this version cannot make.
    fn from_value(v: &Value) -> Option<PrimitiveBody> {
        let Value::Map(m) = v else { return None };
        let length = |k: &str| match m.get(k) {
            Some(Value::Length(n)) => Some(*n),
            _ => None,
        };
        let points = |k: &str| -> Option<Vec<Point>> {
            let Some(Value::List(l)) = m.get(k) else { return None };
            let (pairs, rest) = l.as_chunks::<2>();
            if !rest.is_empty() {
                return None;
            }
            pairs
                .iter()
                .map(|p| match p {
                    [Value::Length(x), Value::Length(y)] => Some(Point::new(*x, *y)),
                    _ => None,
                })
                .collect()
        };
        let centre = || match points("centre")?.as_slice() {
            [c] => Some(*c),
            _ => None,
        };
        let Some(Value::Str(kind)) = m.get("shape") else { return None };
        let shape = match kind.as_str() {
            "extrusion" => PrimitiveShape::Extrusion { points: points("points")?, height: length("height")? },
            "cylinder" => PrimitiveShape::Cylinder { centre: centre()?, radius: length("radius")?, height: length("height")? },
            "sphere" => PrimitiveShape::Sphere { centre: centre()?, radius: length("radius")? },
            _ => return None,
        };
        let colour = match m.get("colour") {
            Some(Value::Str(s)) => parse_colour(s)?,
            _ => DEFAULT_COLOUR,
        };
        let opacity = match m.get("opacity") {
            Some(Value::Int(n)) => u16::try_from(*n).ok()?,
            _ => OPAQUE,
        };
        let body = PrimitiveBody { shape, standoff: length("standoff").unwrap_or(0), colour, opacity };
        body.check().ok().map(|()| body)
    }
}

/// `#RRGGBB`, or the six digits alone.
pub fn parse_colour(text: &str) -> Option<[u8; 3]> {
    let hex = text.strip_prefix('#').unwrap_or(text);
    if hex.len() != 6 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let byte = |i: usize| u8::from_str_radix(&hex[i..i + 2], 16).ok();
    Some([byte(0)?, byte(2)?, byte(4)?])
}

/// The bodies of `f`, in the order they were added. An entry that cannot be made is left out.
pub fn of_footprint(f: &Footprint) -> Vec<PrimitiveBody> {
    match f.field(BODIES_PROP).and_then(|x| Value::decode(&x.text)) {
        Some(Value::List(l)) => l.iter().filter_map(PrimitiveBody::from_value).collect(),
        _ => Vec::new(),
    }
}

/// Add a body to `f` and return how many it then holds. The entries it has are kept as they are,
/// those of a later version too.
pub fn add(f: &mut Footprint, body: &PrimitiveBody) -> Result<usize, String> {
    body.check()?;
    let mut list = match f.field(BODIES_PROP).map(|x| x.text.as_str()).filter(|t| !t.is_empty()) {
        None => Vec::new(),
        Some(text) => match Value::decode(text) {
            Some(Value::List(l)) => l,
            _ => return Err(format!("the footprint's {BODIES_PROP} property cannot be read")),
        },
    };
    list.push(body.to_value());
    let count = list.len();
    let text = Value::List(list).encode();
    match f.fields.iter_mut().find(|x| x.name == BODIES_PROP) {
        Some(field) => field.text = text,
        None => {
            let mut field = Field::user(BODIES_PROP, &text);
            field.style.angle = f.angle;
            if f.layer == LayerId::B_CU {
                field.layer = LayerId::B_FAB;
                field.style.mirror = true;
            }
            f.fields.push(field);
        }
    }
    Ok(count)
}
