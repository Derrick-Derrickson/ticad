//! Integer-nanometre units and exact decimal-mm conversion.

use std::fmt;
use std::ops::{Add, Mul, Neg, Sub};

/// Length in nanometres.
pub type Nm = i64;

pub const NM_PER_MM: i64 = 1_000_000;

/// Parse a KiCad decimal millimetre literal ("110.49", "-0.000001") to nm exactly.
/// Digits beyond 1e-6 mm are rounded half away from zero. Falls back to f64 for exotic forms.
pub fn parse_mm(s: &str) -> Option<Nm> {
    let (neg, body) = match s.as_bytes().first()? {
        b'-' => (true, &s[1..]),
        b'+' => (false, &s[1..]),
        _ => (false, s),
    };
    let (int, frac) = body.split_once('.').unwrap_or((body, ""));
    if int.is_empty() && frac.is_empty()
        || !int.bytes().all(|b| b.is_ascii_digit())
        || !frac.bytes().all(|b| b.is_ascii_digit())
    {
        return s.parse::<f64>().ok().map(mm_f64);
    }
    let mut v: i64 = if int.is_empty() { 0 } else { int.parse().ok()? };
    v = v.checked_mul(NM_PER_MM)?;
    let fb = frac.as_bytes();
    let mut f: i64 = 0;
    for i in 0..6 {
        f = f * 10 + fb.get(i).map_or(0, |b| (b - b'0') as i64);
    }
    if fb.get(6).is_some_and(|&b| b >= b'5') {
        f += 1;
    }
    v += f;
    Some(if neg { -v } else { v })
}

pub fn mm_f64(mm: f64) -> Nm {
    (mm * NM_PER_MM as f64).round() as Nm
}

pub fn to_mm(nm: Nm) -> f64 {
    nm as f64 / NM_PER_MM as f64
}

/// Format nm as KiCad writes mm: shortest decimal, no trailing zeros, max 6 fraction digits.
pub fn fmt_mm(nm: Nm) -> String {
    let neg = nm < 0;
    let a = nm.unsigned_abs();
    let int = a / NM_PER_MM as u64;
    let frac = a % NM_PER_MM as u64;
    let mut s = String::new();
    if neg {
        s.push('-');
    }
    s.push_str(&int.to_string());
    if frac != 0 {
        let f = format!("{frac:06}");
        s.push('.');
        s.push_str(f.trim_end_matches('0'));
    }
    s
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Point {
    pub x: Nm,
    pub y: Nm,
}

impl Point {
    pub const ZERO: Point = Point { x: 0, y: 0 };
    pub const fn new(x: Nm, y: Nm) -> Self {
        Point { x, y }
    }
    pub fn mm(x: f64, y: f64) -> Self {
        Point::new(mm_f64(x), mm_f64(y))
    }
    /// Rotate about the origin by `deg` degrees, KiCad convention (Y down, positive = CCW on screen).
    pub fn rotated(self, deg: f64) -> Point {
        let d = deg.rem_euclid(360.0);
        // Exact for multiples of 90°.
        match d {
            0.0 => self,
            90.0 => Point::new(self.y, -self.x),
            180.0 => Point::new(-self.x, -self.y),
            270.0 => Point::new(-self.y, self.x),
            _ => {
                let (s, c) = d.to_radians().sin_cos();
                let (x, y) = (self.x as f64, self.y as f64);
                Point::new((x * c + y * s).round() as Nm, (-x * s + y * c).round() as Nm)
            }
        }
    }
    pub fn dist(self, o: Point) -> f64 {
        (((self.x - o.x) as f64).powi(2) + ((self.y - o.y) as f64).powi(2)).sqrt()
    }
}

impl Add for Point {
    type Output = Point;
    fn add(self, o: Point) -> Point {
        Point::new(self.x + o.x, self.y + o.y)
    }
}
impl Sub for Point {
    type Output = Point;
    fn sub(self, o: Point) -> Point {
        Point::new(self.x - o.x, self.y - o.y)
    }
}
impl Neg for Point {
    type Output = Point;
    fn neg(self) -> Point {
        Point::new(-self.x, -self.y)
    }
}
impl Mul<i64> for Point {
    type Output = Point;
    fn mul(self, k: i64) -> Point {
        Point::new(self.x * k, self.y * k)
    }
}
impl fmt::Display for Point {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{},{}", fmt_mm(self.x), fmt_mm(self.y))
    }
}

/// Axis-aligned box in nm (inclusive min, inclusive max).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rect {
    pub min: Point,
    pub max: Point,
}

impl Rect {
    pub const EMPTY: Rect = Rect {
        min: Point { x: i64::MAX, y: i64::MAX },
        max: Point { x: i64::MIN, y: i64::MIN },
    };
    pub fn from_points(a: Point, b: Point) -> Rect {
        Rect {
            min: Point::new(a.x.min(b.x), a.y.min(b.y)),
            max: Point::new(a.x.max(b.x), a.y.max(b.y)),
        }
    }
    pub fn is_empty(&self) -> bool {
        self.min.x > self.max.x || self.min.y > self.max.y
    }
    pub fn add_point(&mut self, p: Point) {
        self.min.x = self.min.x.min(p.x);
        self.min.y = self.min.y.min(p.y);
        self.max.x = self.max.x.max(p.x);
        self.max.y = self.max.y.max(p.y);
    }
    pub fn union(&self, o: &Rect) -> Rect {
        if self.is_empty() {
            return *o;
        }
        if o.is_empty() {
            return *self;
        }
        Rect {
            min: Point::new(self.min.x.min(o.min.x), self.min.y.min(o.min.y)),
            max: Point::new(self.max.x.max(o.max.x), self.max.y.max(o.max.y)),
        }
    }
    pub fn inflate(&self, d: Nm) -> Rect {
        Rect { min: Point::new(self.min.x - d, self.min.y - d), max: Point::new(self.max.x + d, self.max.y + d) }
    }
    pub fn intersects(&self, o: &Rect) -> bool {
        self.min.x <= o.max.x && o.min.x <= self.max.x && self.min.y <= o.max.y && o.min.y <= self.max.y
    }
    pub fn contains(&self, p: Point) -> bool {
        p.x >= self.min.x && p.x <= self.max.x && p.y >= self.min.y && p.y <= self.max.y
    }
    pub fn width(&self) -> Nm {
        self.max.x - self.min.x
    }
    pub fn height(&self) -> Nm {
        self.max.y - self.min.y
    }
    pub fn center(&self) -> Point {
        Point::new((self.min.x + self.max.x) / 2, (self.min.y + self.max.y) / 2)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn mm_parse_exact() {
        assert_eq!(parse_mm("110.49"), Some(110_490_000));
        assert_eq!(parse_mm("-0.000001"), Some(-1));
        assert_eq!(parse_mm("0.0000005"), Some(1));
        assert_eq!(parse_mm("3"), Some(3_000_000));
        assert_eq!(parse_mm(".5"), Some(500_000));
        assert_eq!(fmt_mm(110_490_000), "110.49");
        assert_eq!(fmt_mm(-1), "-0.000001");
        assert_eq!(fmt_mm(3_000_000), "3");
    }
    #[test]
    fn rotate_exact() {
        let p = Point::new(1000, 0);
        assert_eq!(p.rotated(90.0), Point::new(0, -1000));
        assert_eq!(p.rotated(-90.0), Point::new(0, 1000));
    }
}
