//! This module reads and rasterises Gerber files: RS-274X, X2, and X3 (ARCH_OUT_010).
//!
//! [`parse`] reads one file into a [`FabLayer`] of apertures, objects, and attributes.
//! Attributes are read from both `%T` commands and `G04` comments.
//! [`rasterise`] draws the parsed form into a coverage bitmap to compare ticad with KiCad.
//!
//! This [`FabLayer`] is the content of one Gerber file, as objects with Y up.
//! [`crate::fabmodel::FabLayer`] is a different type: one layer of the model built from a board,
//! as features with Y down (ARCH_OUT_004).
//!
//! Coordinates are integer nanometres in the file coordinate system, with Y up.
//! The reader rounds finer values half away from zero.
//!
//! The input is untrusted, so the reader never fails or panics.
//! Unreadable commands are reported by line in [`FabLayer::diagnostics`].
//! Fixed limits bound step and repeat, macro instances, and attribute snapshots.

use std::collections::HashMap;
use std::sync::Arc;
use ticad_model::{Nm, Point};
use tiny_skia::{FillRule, Paint, Path, PathBuilder, Pixmap, Stroke, Transform};

/// This is the largest coordinate or dimension accepted (1 km).
pub(crate) const MAX_NM: Nm = 1_000_000_000_000;
/// This limits the objects of one file, including those in block apertures.
const MAX_OBJECTS: usize = 4_000_000;
/// This limits the region segments that step and repeat copies in one file.
const MAX_COPIED_SEGMENTS: usize = 4_000_000;
const MAX_DIAGNOSTICS: usize = 200;
/// This limits the macro points and primitives of one file.
const MAX_MACRO_GEOMETRY: usize = 4_000_000;
/// This limits the macro statements evaluated for one file.
/// A statement also counts once for every 16 bytes of its text.
const MAX_MACRO_STATEMENTS: usize = 8_000_000;
const MAX_DICTIONARY: usize = 256;
const MAX_ATTRIBUTE_BYTES: usize = 64 * 1024;
/// This limits the dictionary entries copied into snapshots for one file.
const MAX_SNAPSHOT_ENTRIES: usize = 16_000_000;
const MAX_EXPRESSION_DEPTH: usize = 32;
/// This limits the work of one [`rasterise`] call, including block replays.
/// Every object, macro primitive, and region segment counts as one.
const MAX_DRAWN: usize = 16_000_000;
const MAX_BLOCK_DEPTH: usize = 16;

/// This is a reading problem at a 1-based line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Diagnostic {
    pub line: u32,
    pub message: String,
}

pub(crate) fn report(list: &mut Vec<Diagnostic>, line: u32, message: impl Into<String>) {
    if list.len() < MAX_DIAGNOSTICS {
        list.push(Diagnostic { line, message: message.into() });
    } else if list.len() == MAX_DIAGNOSTICS {
        list.push(Diagnostic { line, message: "further problems are not reported".into() });
    }
}

/// This is one attribute, with a name such as `.N` or `.FileFunction`, and the fields.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Attribute {
    pub name: String,
    pub values: Vec<String>,
}

/// An attribute dictionary as it was when an object or aperture was created.
pub type Attributes = Arc<Vec<Arc<Attribute>>>;

/// This function returns the fields of attribute `name`, if present.
pub fn attribute<'a>(attrs: &'a [Arc<Attribute>], name: &str) -> Option<&'a [String]> {
    attrs.iter().find(|a| a.name == name).map(|a| a.values.as_slice())
}

/// Parse a decimal number of `unit_nm` units into nanometres, exactly, rounding half away from
/// zero below one nanometre.
pub(crate) fn decimal_to_nm(s: &str, unit_nm: i64) -> Option<Nm> {
    let s = s.trim();
    let (neg, s) = match s.as_bytes().first() {
        Some(b'-') => (true, &s[1..]),
        Some(b'+') => (false, &s[1..]),
        _ => (false, s),
    };
    let (int, frac) = s.split_once('.').unwrap_or((s, ""));
    if int.len() + frac.len() == 0 || !int.bytes().chain(frac.bytes()).all(|b| b.is_ascii_digit()) {
        return None;
    }
    let int = int.trim_start_matches('0');
    if int.len() > 13 {
        return None;
    }
    let frac = &frac[..frac.len().min(15)];
    let mut mantissa = 0i128;
    for b in int.bytes().chain(frac.bytes()) {
        mantissa = mantissa * 10 + i128::from(b - b'0');
    }
    let scale = 10i128.pow(frac.len() as u32);
    let nm = (mantissa * i128::from(unit_nm) + scale / 2) / scale;
    let nm = Nm::try_from(nm).ok().filter(|v| *v <= MAX_NM)?;
    Some(if neg { -nm } else { nm })
}

/// This is the `%LM`, `%LR`, and `%LS` state applied to an aperture.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ApertureTransform {
    pub mirror_x: bool,
    pub mirror_y: bool,
    pub rotation_deg: f64,
    pub scale: f64,
}

impl Default for ApertureTransform {
    fn default() -> Self {
        Self { mirror_x: false, mirror_y: false, rotation_deg: 0.0, scale: 1.0 }
    }
}

impl ApertureTransform {
    fn apply(&self, p: Point) -> Point {
        if *self == Self::default() {
            return p;
        }
        let x = if self.mirror_x { -p.x } else { p.x } as f64 * self.scale;
        let y = if self.mirror_y { -p.y } else { p.y } as f64 * self.scale;
        rotate(x, y, self.rotation_deg)
    }

    fn length(&self, v: Nm) -> Nm {
        clamp_nm(v as f64 * self.scale.abs())
    }
}

fn clamp_nm(v: f64) -> Nm {
    // Rust saturates the cast and converts NaN to zero.
    (v.round() as i64).clamp(-MAX_NM, MAX_NM)
}

fn rotate(x: f64, y: f64, deg: f64) -> Point {
    if deg == 0.0 {
        return Point::new(clamp_nm(x), clamp_nm(y));
    }
    let (s, c) = deg.to_radians().sin_cos();
    Point::new(clamp_nm(x * c - y * s), clamp_nm(x * s + y * c))
}

/// This is one primitive of a macro or standard aperture, relative to the flash point.
/// The rasteriser erases only the aperture image if `exposure` is false.
#[derive(Clone, Debug, PartialEq)]
pub struct Primitive {
    pub exposure: bool,
    pub shape: PrimitiveShape,
}

#[derive(Clone, Debug, PartialEq)]
pub enum PrimitiveShape {
    Circle { center: Point, dia: Nm },
    /// This variant is a vector line with square ends.
    Line { a: Point, b: Point, width: Nm },
    Polygon { pts: Vec<Point> },
}

/// This is an aperture shape. A zero `hole` means no hole.
#[derive(Clone, Debug, PartialEq)]
pub enum ApertureShape {
    Circle { dia: Nm, hole: Nm },
    Rect { x: Nm, y: Nm, hole: Nm },
    Obround { x: Nm, y: Nm, hole: Nm },
    Polygon { dia: Nm, vertices: u32, rotation_deg: f64, hole: Nm },
    Macro { name: String, primitives: Vec<Primitive> },
    /// This variant is a `%AB` block of objects, relative to the flash point.
    Block { objects: Vec<FabObject> },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Aperture {
    pub code: u32,
    pub shape: ApertureShape,
    /// This is the aperture dictionary at the time of definition.
    pub attributes: Attributes,
}

impl Aperture {
    /// This method returns the `.AperFunction` fields.
    pub fn function(&self) -> Option<&[String]> {
        attribute(&self.attributes, ".AperFunction")
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Polarity {
    Dark,
    Clear,
}

/// This is one contour segment, starting at the previous point.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Segment {
    Line { to: Point },
    Arc { to: Point, center: Point, clockwise: bool },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Contour {
    pub start: Point,
    pub segments: Vec<Segment>,
}

/// This is the geometry of one object, with `aperture` as an index into [`FabLayer::apertures`].
#[derive(Clone, Debug, PartialEq)]
pub enum ObjectShape {
    Draw { from: Point, to: Point, aperture: usize },
    /// An arc from `from` to `to` about `center`; equal end points make a full circle.
    Arc { from: Point, to: Point, center: Point, clockwise: bool, aperture: usize },
    Flash { at: Point, aperture: usize },
    /// This variant is a region. The `attributes` field is the aperture dictionary in force.
    Region { contours: Vec<Contour>, attributes: Attributes },
}

#[derive(Clone, Debug, PartialEq)]
pub struct FabObject {
    pub shape: ObjectShape,
    pub polarity: Polarity,
    pub transform: ApertureTransform,
    /// The object dictionary (`%TO`) when this object was created.
    pub attributes: Attributes,
    pub line: u32,
}

impl FabObject {
    /// This method returns the `.N` net names.
    pub fn net(&self) -> Option<&[String]> {
        attribute(&self.attributes, ".N")
    }

    /// This method returns the component reference from `.C`, or else from `.P`.
    pub fn component(&self) -> Option<&str> {
        attribute(&self.attributes, ".C")
            .or_else(|| attribute(&self.attributes, ".P"))
            .and_then(|v| v.first())
            .map(String::as_str)
    }

    /// This method returns the `.P` reference, number, and optional function.
    pub fn pin(&self) -> Option<(&str, &str, Option<&str>)> {
        let v = attribute(&self.attributes, ".P")?;
        Some((v.first()?, v.get(1)?, v.get(2).map(String::as_str)))
    }
}

/// One parsed Gerber file.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FabLayer {
    /// Every definition in file order. A redefined D code adds an entry.
    pub apertures: Vec<Aperture>,
    /// The objects in drawing order.
    pub objects: Vec<FabObject>,
    pub file_attributes: Vec<Attribute>,
    pub diagnostics: Vec<Diagnostic>,
}

impl FabLayer {
    pub fn file_attribute(&self, name: &str) -> Option<&[String]> {
        self.file_attributes.iter().find(|a| a.name == name).map(|a| a.values.as_slice())
    }

    /// This method returns the `.FileFunction` fields.
    pub fn file_function(&self) -> Option<&[String]> {
        self.file_attribute(".FileFunction")
    }

    /// This method returns the aperture of a draw, arc, or flash.
    pub fn aperture_of(&self, o: &FabObject) -> Option<&Aperture> {
        match o.shape {
            ObjectShape::Draw { aperture, .. }
            | ObjectShape::Arc { aperture, .. }
            | ObjectShape::Flash { aperture, .. } => self.apertures.get(aperture),
            ObjectShape::Region { .. } => None,
        }
    }

    /// This method returns the D code of a draw, arc, or flash.
    pub fn d_code(&self, o: &FabObject) -> Option<u32> {
        self.aperture_of(o).map(|a| a.code)
    }

    /// This method returns the applicable `.AperFunction` fields.
    pub fn function_of<'a>(&'a self, o: &'a FabObject) -> Option<&'a [String]> {
        match &o.shape {
            ObjectShape::Region { attributes, .. } => attribute(attributes, ".AperFunction"),
            _ => self.aperture_of(o)?.function(),
        }
    }
}

/// Decode `\uXXXX` and `\UXXXXXXXX` escapes.
fn unescape(s: &str) -> String {
    if !s.contains('\\') {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('\\') {
        out.push_str(&rest[..i]);
        rest = &rest[i + 1..];
        let n = match rest.as_bytes().first() {
            Some(b'u') => 4,
            Some(b'U') => 8,
            _ => 0,
        };
        let c = (n > 0)
            .then(|| rest.get(1..1 + n))
            .flatten()
            .and_then(|h| u32::from_str_radix(h, 16).ok())
            .and_then(char::from_u32);
        match c {
            Some(c) => {
                out.push(c);
                rest = &rest[1 + n..];
            }
            None => out.push('\\'),
        }
    }
    out.push_str(rest);
    out
}

pub(crate) fn parse_attribute(body: &str) -> Option<Attribute> {
    if body.len() > MAX_ATTRIBUTE_BYTES {
        return None;
    }
    let mut fields = body.split(',');
    let name = fields.next()?.trim().to_string();
    (!name.is_empty()).then(|| Attribute { name, values: fields.map(unescape).collect() })
}

/// This is a command word (the text before `*`) and the starting line number.
struct Word {
    text: String,
    line: u32,
}

/// Aperture macro body and evaluation.
mod macros {
    use super::*;

    struct Eval<'a> {
        s: &'a [u8],
        i: usize,
        vars: &'a HashMap<u32, f64>,
    }

    impl Eval<'_> {
        fn peek(&mut self) -> Option<u8> {
            while self.s.get(self.i).is_some_and(u8::is_ascii_whitespace) {
                self.i += 1;
            }
            self.s.get(self.i).copied()
        }

        fn sum(&mut self, depth: usize) -> Option<f64> {
            let mut v = self.product(depth)?;
            while let Some(op @ (b'+' | b'-')) = self.peek() {
                self.i += 1;
                let r = self.product(depth)?;
                v = if op == b'+' { v + r } else { v - r };
            }
            Some(v)
        }

        fn product(&mut self, depth: usize) -> Option<f64> {
            let mut v = self.value(depth)?;
            while let Some(op @ (b'x' | b'X' | b'/')) = self.peek() {
                self.i += 1;
                let r = self.value(depth)?;
                v = if op == b'/' { v / r } else { v * r };
            }
            Some(v)
        }

        fn value(&mut self, depth: usize) -> Option<f64> {
            if depth > MAX_EXPRESSION_DEPTH {
                return None;
            }
            match self.peek()? {
                b'-' => {
                    self.i += 1;
                    Some(-self.value(depth + 1)?)
                }
                b'+' => {
                    self.i += 1;
                    self.value(depth + 1)
                }
                b'(' => {
                    self.i += 1;
                    let v = self.sum(depth + 1)?;
                    (self.peek()? == b')').then(|| self.i += 1)?;
                    Some(v)
                }
                b'$' => {
                    self.i += 1;
                    let n = self.number()?;
                    Some(self.vars.get(&(n as u32)).copied().unwrap_or(0.0))
                }
                _ => self.number(),
            }
        }

        fn number(&mut self) -> Option<f64> {
            let start = self.i;
            while self.s.get(self.i).is_some_and(|b| b.is_ascii_digit() || *b == b'.') {
                self.i += 1;
            }
            std::str::from_utf8(&self.s[start..self.i]).ok()?.parse().ok()
        }
    }

    fn evaluate(s: &str, vars: &HashMap<u32, f64>) -> Option<f64> {
        let mut e = Eval { s: s.as_bytes(), i: 0, vars };
        let v = e.sum(0)?;
        (e.peek().is_none() && v.is_finite()).then_some(v)
    }

    /// This struct counts the remaining budgets of one file.
    pub(super) struct Budget {
        pub statements: usize,
        pub geometry: usize,
    }

    /// Instantiate a macro body with the parameters of one aperture definition.
    pub(super) fn instantiate(
        body: &[String],
        params: &[f64],
        unit_nm: i64,
        budget: &mut Budget,
    ) -> Result<Vec<Primitive>, &'static str> {
        const TOO_LARGE: &str = "aperture macros are too large; the rest is left out";
        const BAD: &str = "cannot read an aperture macro primitive";
        let mut vars: HashMap<u32, f64> =
            params.iter().enumerate().map(|(i, v)| (i as u32 + 1, *v)).collect();
        let mut out = Vec::new();
        let mut problem = None;
        for statement in body {
            let st = statement.trim();
            let cost = 1 + st.len() / 16;
            budget.statements = budget.statements.checked_sub(cost).ok_or(TOO_LARGE)?;
            if st == "0" || st.starts_with("0 ") {
                continue;
            }
            if let Some(assign) = st.strip_prefix('$') {
                let parsed = assign.split_once('=').and_then(|(n, e)| {
                    Some((n.trim().parse::<u32>().ok()?, evaluate(e, &vars)?))
                });
                match parsed {
                    Some((n, v)) if vars.len() < MAX_DICTIONARY || vars.contains_key(&n) => {
                        vars.insert(n, v);
                    }
                    _ => problem = Some(BAD),
                }
                continue;
            }
            let fields = st.split(',').count();
            budget.statements = budget.statements.checked_sub(fields).ok_or(TOO_LARGE)?;
            let v: Option<Vec<f64>> = st.split(',').map(|f| evaluate(f, &vars)).collect();
            let Some(v) = v else {
                problem = Some(BAD);
                continue;
            };
            let before = out.len();
            if primitive(&v, unit_nm as f64, &mut out).is_none() {
                problem = Some(BAD);
                continue;
            }
            let points: usize = out[before..]
                .iter()
                .map(|p| match &p.shape {
                    PrimitiveShape::Polygon { pts } => pts.len(),
                    _ => 1,
                })
                .sum();
            budget.geometry = budget.geometry.checked_sub(points).ok_or(TOO_LARGE)?;
        }
        match problem {
            Some(p) if out.is_empty() => Err(p),
            _ => Ok(out),
        }
    }

    fn primitive(v: &[f64], unit: f64, out: &mut Vec<Primitive>) -> Option<()> {
        let get = |i: usize| v.get(i).copied();
        let len = |i: usize| Some(clamp_nm(get(i)? * unit));
        let at = |x: f64, y: f64, rot: f64| rotate(x * unit, y * unit, rot);
        let mut push = |exposure: bool, shape| out.push(Primitive { exposure, shape });
        match get(0)? as i64 {
            1 => {
                let center = at(get(3)?, get(4)?, get(5).unwrap_or(0.0));
                push(get(1)? != 0.0, PrimitiveShape::Circle { center, dia: len(2)? });
            }
            2 | 20 => {
                let rot = get(7).unwrap_or(0.0);
                let a = at(get(3)?, get(4)?, rot);
                let b = at(get(5)?, get(6)?, rot);
                push(get(1)? != 0.0, PrimitiveShape::Line { a, b, width: len(2)? });
            }
            code @ (21 | 22) => {
                let (w, h, x, y) = (get(2)?, get(3)?, get(4)?, get(5)?);
                let rot = get(6).unwrap_or(0.0);
                // Code 21 gives the centre, and the deprecated code 22 gives the lower left corner.
                let (x, y) = if code == 21 { (x - w / 2.0, y - h / 2.0) } else { (x, y) };
                let pts = vec![at(x, y, rot), at(x + w, y, rot), at(x + w, y + h, rot), at(x, y + h, rot)];
                push(get(1)? != 0.0, PrimitiveShape::Polygon { pts });
            }
            4 => {
                let n = get(2)?;
                if !(1.0..=1e6).contains(&n) {
                    return None;
                }
                let n = n as usize;
                let rot = get(5 + 2 * n).unwrap_or(0.0);
                let mut pts = Vec::new();
                for i in 0..=n {
                    pts.push(at(get(3 + 2 * i)?, get(4 + 2 * i)?, rot));
                }
                push(get(1)? != 0.0, PrimitiveShape::Polygon { pts });
            }
            5 => {
                let n = get(2)?;
                if !(3.0..=12.0).contains(&n) {
                    return None;
                }
                let (x, y, r) = (get(3)?, get(4)?, get(5)? / 2.0);
                let rot = get(6).unwrap_or(0.0);
                let pts = (0..n as usize)
                    .map(|i| {
                        let a = std::f64::consts::TAU * i as f64 / n.floor();
                        at(x + r * a.cos(), y + r * a.sin(), rot)
                    })
                    .collect();
                push(get(1)? != 0.0, PrimitiveShape::Polygon { pts });
            }
            6 => {
                // Moire (deprecated): concentric rings and a cross hair.
                let (x, y) = (get(1)?, get(2)?);
                let (mut d, thick, gap) = (get(3)?, get(4)?, get(5)?);
                let rings = (get(6)? as i64).clamp(0, 32);
                let (cross, cross_len) = (get(7)?, get(8)?);
                let rot = get(9).unwrap_or(0.0);
                for _ in 0..rings {
                    if d <= 0.0 {
                        break;
                    }
                    let inner = (d - 2.0 * thick).max(0.0);
                    let mut pts = arc_polygon(x, y, d / 2.0, 0.0, 360.0, unit, rot);
                    if inner > 0.0 {
                        pts.extend(arc_polygon(x, y, inner / 2.0, 360.0, 0.0, unit, rot));
                    }
                    push(true, PrimitiveShape::Polygon { pts });
                    d = inner - 2.0 * gap;
                }
                let (h, t) = (cross_len / 2.0, cross / 2.0);
                for (hw, hh) in [(h, t), (t, h)] {
                    let pts = vec![
                        at(x - hw, y - hh, rot),
                        at(x + hw, y - hh, rot),
                        at(x + hw, y + hh, rot),
                        at(x - hw, y + hh, rot),
                    ];
                    push(true, PrimitiveShape::Polygon { pts });
                }
            }
            7 => {
                // Thermal: a ring cut by two gaps, as four quadrants.
                let (x, y) = (get(1)?, get(2)?);
                let (ro, ri, g) = (get(3)? / 2.0, get(4)? / 2.0, get(5)? / 2.0);
                let rot = get(6).unwrap_or(0.0);
                if !(g >= 0.0 && ri >= 0.0 && ro > ri) {
                    return None;
                }
                if g >= ro * std::f64::consts::FRAC_1_SQRT_2 {
                    return Some(());
                }
                let outer = (g / ro).asin().to_degrees();
                let inner_gap = g < ri * std::f64::consts::FRAC_1_SQRT_2;
                for q in 0..4 {
                    let base = rot + 90.0 * f64::from(q);
                    let mut pts = arc_polygon(x, y, ro, outer, 90.0 - outer, unit, base);
                    if inner_gap {
                        let inner = (g / ri).asin().to_degrees();
                        pts.extend(arc_polygon(x, y, ri, 90.0 - inner, inner, unit, base));
                    } else {
                        // Wide gaps pass the inner circle, so the gap edges meet in one corner.
                        pts.push(rotate((x + g) * unit, (y + g) * unit, base));
                    }
                    push(true, PrimitiveShape::Polygon { pts });
                }
            }
            _ => return None,
        }
        Some(())
    }

    fn arc_polygon(x: f64, y: f64, r: f64, from: f64, to: f64, unit: f64, rot: f64) -> Vec<Point> {
        const STEPS: u32 = 32;
        (0..=STEPS)
            .map(|i| {
                let a = (from + (to - from) * f64::from(i) / f64::from(STEPS)).to_radians();
                rotate((x + r * a.cos()) * unit, (y + r * a.sin()) * unit, rot)
            })
            .collect()
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Interpolation {
    Linear,
    Clockwise,
    CounterClockwise,
}

struct Format {
    integer: u32,
    decimal: u32,
    /// Trailing zeros are omitted (deprecated `%FST`), else leading zeros.
    trailing: bool,
    incremental: bool,
}

/// This is an open `%SR` or `%AB` command.
enum Open {
    StepRepeat { start: usize, nx: u64, ny: u64, dx: Nm, dy: Nm, line: u32 },
    Block { code: u32, outer: Vec<FabObject>, attributes: Attributes },
}

struct Parser {
    layer: FabLayer,
    format: Format,
    unit_nm: i64,
    seen_format: bool,
    seen_unit: bool,
    codes: HashMap<u32, usize>,
    macros: HashMap<String, Arc<Vec<String>>>,
    budget: macros::Budget,
    aperture: Option<usize>,
    pos: Point,
    interpolation: Interpolation,
    multi_quadrant: bool,
    polarity: Polarity,
    transform: ApertureTransform,
    region: Option<Vec<Contour>>,
    contour_open: bool,
    region_line: u32,
    last_operation: Option<u32>,
    reported_modal: bool,
    aperture_dict: Vec<Arc<Attribute>>,
    object_dict: Vec<Arc<Attribute>>,
    aperture_snapshot: Option<Attributes>,
    object_snapshot: Option<Attributes>,
    snapshot_entries: usize,
    open: Vec<Open>,
    /// Objects made so far, in the layer and in block apertures.
    made: usize,
    copied_segments: usize,
    full: bool,
    done: bool,
}

impl Parser {
    fn new() -> Self {
        Self {
            layer: FabLayer::default(),
            format: Format { integer: 4, decimal: 6, trailing: false, incremental: false },
            unit_nm: 1_000_000,
            seen_format: false,
            seen_unit: false,
            codes: HashMap::new(),
            macros: HashMap::new(),
            budget: macros::Budget {
                statements: MAX_MACRO_STATEMENTS,
                geometry: MAX_MACRO_GEOMETRY,
            },
            aperture: None,
            pos: Point::ZERO,
            interpolation: Interpolation::Linear,
            multi_quadrant: true,
            polarity: Polarity::Dark,
            transform: ApertureTransform::default(),
            region: None,
            contour_open: false,
            region_line: 0,
            last_operation: None,
            reported_modal: false,
            aperture_dict: Vec::new(),
            object_dict: Vec::new(),
            aperture_snapshot: None,
            object_snapshot: None,
            snapshot_entries: 0,
            open: Vec::new(),
            made: 0,
            copied_segments: 0,
            full: false,
            done: false,
        }
    }

    fn report(&mut self, line: u32, message: impl Into<String>) {
        report(&mut self.layer.diagnostics, line, message);
    }

    fn snapshot(&mut self, object: bool, line: u32) -> Attributes {
        let (dict, cache) = if object {
            (&self.object_dict, &mut self.object_snapshot)
        } else {
            (&self.aperture_dict, &mut self.aperture_snapshot)
        };
        if let Some(s) = cache {
            return s.clone();
        }
        let total = self.snapshot_entries + dict.len();
        let s = if total <= MAX_SNAPSHOT_ENTRIES {
            self.snapshot_entries = total;
            Arc::new(dict.clone())
        } else {
            report(&mut self.layer.diagnostics, line, "too many attribute changes; the rest are dropped");
            Attributes::default()
        };
        *cache = Some(s.clone());
        s
    }

    /// This method applies a `TF`, `TA`, `TO`, or `TD` command or comment.
    fn attribute_command(&mut self, body: &str, line: u32) {
        let (Some(kind), Some(rest)) = (body.get(..2), body.get(2..)) else {
            return;
        };
        if kind == "TD" {
            let name = rest.trim();
            if name.is_empty() {
                self.object_dict.clear();
                self.aperture_dict.clear();
            } else {
                self.object_dict.retain(|a| a.name != name);
                self.aperture_dict.retain(|a| a.name != name);
            }
            self.object_snapshot = None;
            self.aperture_snapshot = None;
            return;
        }
        let Some(attr) = parse_attribute(rest) else {
            self.report(line, "attribute without a name, or too long");
            return;
        };
        if kind == "TF" {
            let list = &mut self.layer.file_attributes;
            if let Some(a) = list.iter_mut().find(|a| a.name == attr.name) {
                *a = attr;
            } else if list.len() < MAX_DICTIONARY {
                list.push(attr);
            } else {
                self.report(line, "too many file attributes");
            }
            return;
        }
        let dict = if kind == "TO" {
            self.object_snapshot = None;
            &mut self.object_dict
        } else {
            self.aperture_snapshot = None;
            &mut self.aperture_dict
        };
        dict.retain(|a| a.name != attr.name);
        if dict.len() < MAX_DICTIONARY {
            dict.push(Arc::new(attr));
        } else {
            self.report(line, "too many attributes in force");
        }
    }

    fn push(&mut self, shape: ObjectShape, line: u32) {
        if self.made >= MAX_OBJECTS {
            if !self.full {
                self.full = true;
                self.report(line, "too many objects; the rest are left out");
            }
            return;
        }
        let attributes = self.snapshot(true, line);
        self.made += 1;
        self.layer.objects.push(FabObject {
            shape,
            polarity: self.polarity,
            transform: self.transform,
            attributes,
            line,
        });
    }

    /// Read a coordinate word's digits.
    fn coordinate(&self, s: &str) -> Option<Nm> {
        if s.contains('.') {
            return decimal_to_nm(s, self.unit_nm);
        }
        let (neg, digits) = match s.as_bytes().first() {
            Some(b'-') => (true, &s[1..]),
            Some(b'+') => (false, &s[1..]),
            _ => (false, s),
        };
        if digits.is_empty() || digits.len() > 18 || !digits.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        // This is the decimal point position, counted from the left.
        let point = if self.format.trailing {
            self.format.integer as usize
        } else {
            digits.len().saturating_sub(self.format.decimal as usize)
        };
        let mut text = String::with_capacity(digits.len() + 24);
        if neg {
            text.push('-');
        }
        if self.format.trailing {
            let split = point.min(digits.len());
            text.push_str(&digits[..split]);
            text.extend(std::iter::repeat_n('0', point - split));
            text.push('.');
            text.push_str(&digits[split..]);
        } else {
            text.push_str(&digits[..point]);
            text.push('.');
            let frac = &digits[point..];
            text.extend(std::iter::repeat_n('0', self.format.decimal as usize - frac.len()));
            text.push_str(frac);
        }
        decimal_to_nm(&text, self.unit_nm)
    }

    /// This method finds the arc center for end point `to` and offsets `(i, j)`.
    /// It returns `None` if no single quadrant center fits.
    fn center(&self, to: Point, i: Nm, j: Nm, clockwise: bool) -> Option<Point> {
        if self.multi_quadrant {
            return Some(Point::new(self.pos.x + i, self.pos.y + j));
        }
        let (i, j) = (i.abs(), j.abs());
        let mut best: Option<(f64, Point)> = None;
        for c in [(i, j), (-i, j), (i, -j), (-i, -j)] {
            let c = Point::new(self.pos.x + c.0, self.pos.y + c.1);
            let a0 = ((self.pos.y - c.y) as f64).atan2((self.pos.x - c.x) as f64);
            let a1 = ((to.y - c.y) as f64).atan2((to.x - c.x) as f64);
            let mut sweep = if clockwise { a0 - a1 } else { a1 - a0 };
            sweep = sweep.rem_euclid(std::f64::consts::TAU);
            if sweep > std::f64::consts::FRAC_PI_2 + 0.01 && to != self.pos {
                continue;
            }
            let r0 = ((self.pos.x - c.x) as f64).hypot((self.pos.y - c.y) as f64);
            let r1 = ((to.x - c.x) as f64).hypot((to.y - c.y) as f64);
            let error = (r0 - r1).abs();
            if best.is_none_or(|b| error < b.0) {
                best = Some((error, c));
            }
        }
        best.map(|b| b.1)
    }

    fn operation(&mut self, code: u32, x: Option<Nm>, y: Option<Nm>, i: Nm, j: Nm, line: u32) {
        let base = if self.format.incremental { self.pos } else { Point::ZERO };
        let to = Point::new(
            x.map_or(self.pos.x, |v| (base.x + v).clamp(-MAX_NM, MAX_NM)),
            y.map_or(self.pos.y, |v| (base.y + v).clamp(-MAX_NM, MAX_NM)),
        );
        let from = self.pos;
        match code {
            1 => {
                let clockwise = self.interpolation == Interpolation::Clockwise;
                let mut arc = None;
                if self.interpolation != Interpolation::Linear {
                    match self.center(to, i, j, clockwise) {
                        // A single quadrant arc with equal end points is of zero length.
                        Some(c) if self.multi_quadrant || to != from => arc = Some(c),
                        Some(_) => {}
                        None => self.report(line, "no arc center fits; drawn as a line"),
                    }
                }
                if self.region.is_some() {
                    let segment = match arc {
                        Some(center) => Segment::Arc { to, center, clockwise },
                        None => Segment::Line { to },
                    };
                    let open = self.contour_open;
                    if let Some(contours) = &mut self.region {
                        if !open {
                            contours.push(Contour { start: from, segments: Vec::new() });
                        }
                        if let Some(c) = contours.last_mut() {
                            c.segments.push(segment);
                        }
                    }
                    self.contour_open = true;
                } else if let Some(aperture) = self.aperture {
                    let shape = match arc {
                        Some(center) => {
                            ObjectShape::Arc { from, to, center, clockwise, aperture }
                        }
                        None => ObjectShape::Draw { from, to, aperture },
                    };
                    match self.layer.apertures[aperture].shape {
                        ApertureShape::Circle { .. } => self.push(shape, line),
                        ApertureShape::Rect { .. } if arc.is_none() => self.push(shape, line),
                        _ => self.report(line, "draw with an aperture that cannot draw; left out"),
                    }
                } else {
                    self.report(line, "draw without an aperture; left out");
                }
            }
            2 => self.contour_open = false,
            _ => {
                if self.region.is_some() {
                    self.report(line, "flash inside a region; left out");
                } else if let Some(aperture) = self.aperture {
                    self.push(ObjectShape::Flash { at: to, aperture }, line);
                } else {
                    self.report(line, "flash without an aperture; left out");
                }
            }
        }
        self.pos = to;
    }

    /// This method reads a word outside `%` blocks, such as a G code or coordinates.
    fn function_word(&mut self, word: &str, line: u32) {
        let b = word.as_bytes();
        let (mut x, mut y, mut i, mut j) = (None, None, 0, 0);
        let mut operation = None;
        let mut k = 0;
        while k < b.len() {
            let letter = b[k];
            k += 1;
            if letter.is_ascii_whitespace() {
                continue;
            }
            let start = k;
            while k < b.len() && (b[k].is_ascii_digit() || matches!(b[k], b'-' | b'+' | b'.')) {
                k += 1;
            }
            // Every byte of `start..k` is ASCII, so both ends are character boundaries.
            let Some(value) = word.get(start..k).filter(|v| !v.is_empty()) else {
                self.report(line, "cannot read a command");
                return;
            };
            match letter {
                b'G' => match value.parse::<u32>() {
                    Ok(1) => self.interpolation = Interpolation::Linear,
                    Ok(2) => self.interpolation = Interpolation::Clockwise,
                    Ok(3) => self.interpolation = Interpolation::CounterClockwise,
                    Ok(4) => return,
                    Ok(36) => {
                        self.region = Some(Vec::new());
                        self.region_line = line;
                        self.contour_open = false;
                    }
                    Ok(37) => self.end_region(),
                    Ok(54 | 55) => {}
                    Ok(70) => self.set_unit(25_400_000),
                    Ok(71) => self.set_unit(1_000_000),
                    Ok(74) => self.multi_quadrant = false,
                    Ok(75) => self.multi_quadrant = true,
                    Ok(90) => self.format.incremental = false,
                    Ok(91) => self.format.incremental = true,
                    _ => self.report(line, format!("unknown code G{value}")),
                },
                b'D' => match value.parse::<u32>() {
                    Ok(c @ 1..=3) => operation = Some(c),
                    Ok(c) if c >= 10 => {
                        self.aperture = self.codes.get(&c).copied();
                        if self.aperture.is_none() {
                            self.report(line, format!("aperture D{c} is not defined"));
                        }
                        self.last_operation = None;
                    }
                    _ => self.report(line, format!("unknown code D{value}")),
                },
                b'M' => match value.parse::<u32>() {
                    Ok(0 | 2) => self.done = true,
                    Ok(1) => {}
                    _ => self.report(line, format!("unknown code M{value}")),
                },
                b'N' => {}
                b'X' | b'Y' | b'I' | b'J' => {
                    let Some(v) = self.coordinate(value) else {
                        self.report(line, "cannot read a coordinate; command left out");
                        return;
                    };
                    match letter {
                        b'X' => x = Some(v),
                        b'Y' => y = Some(v),
                        b'I' => i = v,
                        _ => j = v,
                    }
                }
                _ => {
                    self.report(line, "unknown command");
                    return;
                }
            }
        }
        let has_data = x.is_some() || y.is_some() || i != 0 || j != 0;
        if operation.is_none() && has_data {
            // Deprecated: coordinates without a D code repeat the last D01.
            if self.last_operation == Some(1) {
                if !self.reported_modal {
                    self.reported_modal = true;
                    self.report(line, "coordinates without D01 (deprecated); read as D01");
                }
                operation = Some(1);
            } else {
                self.report(line, "coordinates without an operation; left out");
                return;
            }
        }
        if let Some(code) = operation {
            self.last_operation = Some(code);
            self.operation(code, x, y, i, j, line);
        }
    }

    fn set_unit(&mut self, unit_nm: i64) {
        self.unit_nm = unit_nm;
        self.seen_unit = true;
    }

    fn end_region(&mut self) {
        let Some(mut contours) = self.region.take() else {
            return;
        };
        contours.retain(|c| !c.segments.is_empty());
        if !contours.is_empty() {
            let line = self.region_line;
            let attributes = self.snapshot(false, line);
            self.push(ObjectShape::Region { contours, attributes }, line);
        }
    }

    /// This method reads one `%` block.
    fn extended(&mut self, words: &[Word]) {
        let mut k = 0;
        while k < words.len() {
            let (w, line) = (words[k].text.as_str(), words[k].line);
            k += 1;
            if let Some(name) = w.strip_prefix("AM") {
                // The rest of the block is the macro body.
                let body = words[k..].iter().map(|w| w.text.clone()).collect();
                self.macros.insert(name.trim().to_string(), Arc::new(body));
                return;
            }
            self.extended_word(w, line);
        }
    }

    fn extended_word(&mut self, w: &str, line: u32) {
        let code = w.get(..2).unwrap_or("");
        let rest = w.get(2..).unwrap_or("").trim();
        match code {
            "FS" => self.format_spec(rest, line),
            "MO" => match rest {
                "MM" => self.set_unit(1_000_000),
                "IN" => self.set_unit(25_400_000),
                _ => self.report(line, "unknown unit"),
            },
            "AD" => self.define_aperture(rest, line),
            "LP" => match rest {
                "D" => self.polarity = Polarity::Dark,
                "C" => self.polarity = Polarity::Clear,
                _ => self.report(line, "unknown polarity"),
            },
            "LM" => {
                self.transform.mirror_x = rest.contains('X');
                self.transform.mirror_y = rest.contains('Y');
            }
            "LR" | "LS" => match rest.parse::<f64>() {
                Ok(v) if code == "LR" && v.is_finite() => self.transform.rotation_deg = v,
                Ok(v) if v > 0.0 && v <= 1e6 => self.transform.scale = v,
                _ => self.report(line, "cannot read an aperture transformation"),
            },
            "TF" | "TA" | "TO" | "TD" => self.attribute_command(w, line),
            "SR" => self.step_repeat(rest, line),
            "AB" => self.block(rest, line),
            // The deprecated name commands leave the image unchanged.
            "IN" | "LN" => {}
            "IP" if rest == "POS" => {}
            "IP" | "AS" | "IR" | "MI" | "OF" | "SF" => {
                let neutral = matches!(w, "ASAXBY" | "IR0" | "MIA0B0" | "OFA0B0" | "OFA0.0B0.0" | "SFA1B1" | "SFA1.0B1.0");
                if !neutral {
                    self.report(line, format!("deprecated command {code} is not applied"));
                }
            }
            _ => self.report(line, "unknown extended command"),
        }
    }

    /// `FS` options: zero omission, notation, then `XidYid`.
    fn format_spec(&mut self, rest: &str, line: u32) {
        let digits = |axis: char| {
            let i = rest.find(axis)?;
            let d = rest.as_bytes().get(i + 1..i + 3)?;
            (d[0].is_ascii_digit() && d[1].is_ascii_digit())
                .then(|| (u32::from(d[0] - b'0'), u32::from(d[1] - b'0')))
        };
        let head = rest.split('X').next().unwrap_or("");
        match digits('X') {
            Some((integer, decimal)) if integer <= 6 && decimal <= 7 => {
                if digits('Y') != Some((integer, decimal)) {
                    self.report(line, "X and Y formats differ; the X format is used");
                }
                self.format = Format {
                    integer,
                    decimal,
                    trailing: head.contains('T'),
                    incremental: head.contains('I'),
                };
                self.seen_format = true;
            }
            _ => self.report(line, "cannot read the coordinate format"),
        }
    }

    fn define_aperture(&mut self, rest: &str, line: u32) {
        let Some(rest) = rest.strip_prefix('D') else {
            self.report(line, "cannot read an aperture definition");
            return;
        };
        let end = rest.find(|c: char| !c.is_ascii_digit()).unwrap_or(rest.len());
        let Some(code) = rest[..end].parse::<u32>().ok().filter(|c| *c >= 10) else {
            self.report(line, "aperture code must be 10 or more");
            return;
        };
        let (name, params) = rest[end..].split_once(',').unwrap_or((&rest[end..], ""));
        let name = name.trim();
        let params: Vec<&str> = if params.is_empty() {
            Vec::new()
        } else {
            params.split('X').collect()
        };
        let shape = self.aperture_shape(name, &params, line);
        let attributes = self.snapshot(false, line);
        self.add_aperture(Aperture { code, shape, attributes });
    }

    fn add_aperture(&mut self, aperture: Aperture) {
        self.codes.insert(aperture.code, self.layer.apertures.len());
        self.layer.apertures.push(aperture);
    }

    fn aperture_shape(&mut self, name: &str, params: &[&str], line: u32) -> ApertureShape {
        let unit = self.unit_nm;
        let mut bad = false;
        let mut dim = |i: usize, required: bool| match params.get(i) {
            Some(p) => decimal_to_nm(p, unit).filter(|v| *v >= 0).unwrap_or_else(|| {
                bad = true;
                0
            }),
            None => {
                bad |= required;
                0
            }
        };
        let shape = match name {
            "C" => ApertureShape::Circle { dia: dim(0, true), hole: dim(1, false) },
            "R" => ApertureShape::Rect { x: dim(0, true), y: dim(1, true), hole: dim(2, false) },
            "O" => ApertureShape::Obround { x: dim(0, true), y: dim(1, true), hole: dim(2, false) },
            "P" => {
                let (dia, hole) = (dim(0, true), dim(3, false));
                let n = params.get(1).and_then(|p| p.trim().parse::<f64>().ok()).unwrap_or(0.0);
                let rotation_deg = params.get(2).and_then(|p| p.trim().parse::<f64>().ok());
                bad |= !(3.0..=12.0).contains(&n);
                ApertureShape::Polygon {
                    dia,
                    vertices: n.clamp(3.0, 12.0) as u32,
                    rotation_deg: rotation_deg.filter(|r| r.is_finite()).unwrap_or(0.0),
                    hole,
                }
            }
            _ => {
                let values: Vec<f64> = params
                    .iter()
                    .take(MAX_DICTIONARY)
                    .map(|p| p.trim().parse().unwrap_or(0.0))
                    .collect();
                let body = self.macros.get(name).cloned();
                let primitives = match body {
                    Some(body) => macros::instantiate(&body, &values, unit, &mut self.budget)
                        .unwrap_or_else(|e| {
                            self.report(line, e);
                            Vec::new()
                        }),
                    None => {
                        self.report(line, "aperture macro is not defined");
                        Vec::new()
                    }
                };
                ApertureShape::Macro { name: name.to_string(), primitives }
            }
        };
        if bad {
            self.report(line, "cannot read the aperture parameters");
        }
        shape
    }

    /// This method opens (`%SRX3Y2I5J4*%`) or closes (`%SR*%`) a step and repeat.
    fn step_repeat(&mut self, rest: &str, line: u32) {
        if matches!(self.open.last(), Some(Open::StepRepeat { .. })) {
            self.close_step_repeat();
        }
        if rest.is_empty() {
            return;
        }
        let field = |key: char| {
            let v = &rest[rest.find(key)? + 1..];
            let end = v.find(|c: char| c.is_ascii_alphabetic()).unwrap_or(v.len());
            Some(&v[..end])
        };
        let count = |key| field(key).map_or(Some(1), |v| v.parse::<u64>().ok().filter(|n| *n > 0));
        let step = |key| field(key).map_or(Some(0), |v| decimal_to_nm(v, self.unit_nm));
        match (count('X'), count('Y'), step('I'), step('J')) {
            (Some(1), Some(1), ..) => {}
            (Some(nx), Some(ny), Some(dx), Some(dy)) => {
                if self.open.len() < MAX_BLOCK_DEPTH {
                    let start = self.layer.objects.len();
                    self.open.push(Open::StepRepeat { start, nx, ny, dx, dy, line });
                }
            }
            _ => self.report(line, "cannot read a step and repeat"),
        }
    }

    fn close_step_repeat(&mut self) {
        let Some(Open::StepRepeat { start, nx, ny, dx, dy, line }) = self.open.pop() else {
            return;
        };
        let len = self.layer.objects.len().saturating_sub(start);
        if len == 0 {
            return;
        }
        // A copy of a region duplicates its segments, so they have a limit of their own.
        let segments: usize = self.layer.objects[start..].iter().map(|o| segment_count(&o.shape)).sum();
        let copies = nx
            .checked_mul(ny)
            .and_then(|n| usize::try_from(n - 1).ok());
        let totals = copies.and_then(|c| Some((c.checked_mul(len)?, c.checked_mul(segments)?)));
        let Some((objects, segments)) = totals.filter(|(o, s)| {
            *o <= MAX_OBJECTS.saturating_sub(self.made)
                && *s <= MAX_COPIED_SEGMENTS - self.copied_segments
        }) else {
            self.report(line, "step and repeat makes too many objects; not repeated");
            return;
        };
        self.made += objects;
        self.copied_segments += segments;
        for ix in 0..nx {
            for iy in 0..ny {
                if ix == 0 && iy == 0 {
                    continue;
                }
                let offset = Point::new(
                    (ix as i64).saturating_mul(dx).clamp(-MAX_NM, MAX_NM),
                    (iy as i64).saturating_mul(dy).clamp(-MAX_NM, MAX_NM),
                );
                for k in start..start + len {
                    let mut o = self.layer.objects[k].clone();
                    translate(&mut o.shape, offset);
                    self.layer.objects.push(o);
                }
            }
        }
    }

    /// This method opens (`%ABD12*%`) or closes (`%AB*%`) a block aperture.
    fn block(&mut self, rest: &str, line: u32) {
        if rest.is_empty() {
            while matches!(self.open.last(), Some(Open::StepRepeat { .. })) {
                self.close_step_repeat();
            }
            let Some(Open::Block { code, outer, attributes }) = self.open.pop() else {
                self.report(line, "end of a block aperture that was not opened");
                return;
            };
            let objects = std::mem::replace(&mut self.layer.objects, outer);
            self.add_aperture(Aperture {
                code,
                shape: ApertureShape::Block { objects },
                attributes,
            });
            return;
        }
        match rest.strip_prefix('D').and_then(|r| r.parse::<u32>().ok()) {
            Some(code) if code >= 10 && self.open.len() < MAX_BLOCK_DEPTH => {
                let attributes = self.snapshot(false, line);
                let outer = std::mem::take(&mut self.layer.objects);
                self.open.push(Open::Block { code, outer, attributes });
            }
            _ => self.report(line, "cannot open a block aperture"),
        }
    }

    fn word(&mut self, text: &str, line: u32) {
        if let Some(comment) = text.strip_prefix("G04").or_else(|| text.strip_prefix("G4 ")) {
            // X1 files carry attributes as comments, KiCad's with a `#@!` mark.
            let comment = comment.trim_start();
            let comment = comment.strip_prefix("#@!").unwrap_or(comment).trim_start();
            if ["TF.", "TA.", "TO.", "TD"].iter().any(|p| comment.starts_with(p)) {
                self.attribute_command(comment, line);
            }
            return;
        }
        self.function_word(text, line);
    }

    fn finish(mut self, line: u32) -> FabLayer {
        if self.region.is_some() {
            self.report(line, "the file ends inside a region");
            self.end_region();
        }
        while let Some(open) = self.open.last() {
            match open {
                Open::StepRepeat { .. } => self.close_step_repeat(),
                Open::Block { .. } => {
                    self.report(line, "the file ends inside a block aperture");
                    self.block("", line);
                }
            }
        }
        if !self.done {
            self.report(line, "the file does not end with M02");
        }
        if !self.layer.objects.is_empty() && (!self.seen_format || !self.seen_unit) {
            self.report(1, "no coordinate format or unit; 4.6 and millimetres are assumed");
        }
        self.layer
    }
}

/// This function counts the region segments of a shape.
fn segment_count(shape: &ObjectShape) -> usize {
    match shape {
        ObjectShape::Region { contours, .. } => contours.iter().map(|c| c.segments.len()).sum(),
        _ => 0,
    }
}

fn translate(shape: &mut ObjectShape, by: Point) {
    let add = |p: &mut Point| {
        p.x = (p.x + by.x).clamp(-MAX_NM, MAX_NM);
        p.y = (p.y + by.y).clamp(-MAX_NM, MAX_NM);
    };
    match shape {
        ObjectShape::Draw { from, to, .. } => {
            add(from);
            add(to);
        }
        ObjectShape::Arc { from, to, center, .. } => {
            add(from);
            add(to);
            add(center);
        }
        ObjectShape::Flash { at, .. } => add(at),
        ObjectShape::Region { contours, .. } => {
            for c in contours {
                add(&mut c.start);
                for s in &mut c.segments {
                    match s {
                        Segment::Line { to } => add(to),
                        Segment::Arc { to, center, .. } => {
                            add(to);
                            add(center);
                        }
                    }
                }
            }
        }
    }
}

/// Parse a Gerber file. Problems are listed in [`FabLayer::diagnostics`].
pub fn parse(src: &str) -> FabLayer {
    let mut p = Parser::new();
    let mut text = String::new();
    let mut start_line = 1u32;
    let mut line = 1u32;
    // The loop collects the words of an open `%` block here.
    let mut block: Option<Vec<Word>> = None;
    for c in src.chars() {
        match c {
            '\n' => line = line.saturating_add(1),
            '\r' => {}
            '*' => {
                let word = text.trim();
                if !word.is_empty() {
                    match &mut block {
                        Some(words) => words.push(Word { text: word.to_string(), line: start_line }),
                        None => p.word(word, start_line),
                    }
                }
                text.clear();
                if p.done {
                    break;
                }
            }
            // A comment may contain a `%`.
            '%' if block.is_some() || !(text.starts_with("G04") || text.starts_with("G4 ")) => {
                if !text.trim().is_empty() {
                    p.report(start_line, "command without `*`; left out");
                }
                text.clear();
                match block.take() {
                    Some(words) => p.extended(&words),
                    None => block = Some(Vec::new()),
                }
            }
            c => {
                if text.is_empty() {
                    if c.is_whitespace() {
                        continue;
                    }
                    start_line = line;
                }
                text.push(c);
            }
        }
    }
    if block.is_some() {
        p.report(line, "the file ends inside a `%` block");
    } else if !p.done && !text.trim().is_empty() {
        p.report(start_line, "the file ends inside a command");
    }
    p.finish(line)
}

fn mm(v: Nm) -> f64 {
    v as f64 / 1e6
}

/// This function converts a primitive to a path in millimetres, offset by `at`.
fn primitive_path(shape: &PrimitiveShape, at: Point, t: &ApertureTransform) -> Option<(Path, Option<Stroke>)> {
    let xy = |p: Point| {
        let p = t.apply(p);
        ((mm(at.x) + mm(p.x)) as f32, (mm(at.y) + mm(p.y)) as f32)
    };
    match shape {
        PrimitiveShape::Circle { center, dia } => {
            let (x, y) = xy(*center);
            let r = (mm(t.length(*dia)) / 2.0).max(1e-4) as f32;
            Some((PathBuilder::from_circle(x, y, r)?, None))
        }
        PrimitiveShape::Line { a, b, width } => {
            let mut pb = PathBuilder::new();
            let (x, y) = xy(*a);
            pb.move_to(x, y);
            let (x, y) = xy(*b);
            pb.line_to(x, y);
            let stroke = Stroke {
                width: mm(t.length(*width)).max(1e-4) as f32,
                line_cap: tiny_skia::LineCap::Butt,
                ..Default::default()
            };
            Some((pb.finish()?, Some(stroke)))
        }
        PrimitiveShape::Polygon { pts } => {
            let mut pb = PathBuilder::new();
            let (first, rest) = pts.split_first()?;
            let (x, y) = xy(*first);
            pb.move_to(x, y);
            for p in rest {
                let (x, y) = xy(*p);
                pb.line_to(x, y);
            }
            pb.close();
            Some((pb.finish()?, None))
        }
    }
}

/// This function returns the corners of a `w` by `h` rectangle centered at `c`.
fn corners(c: Point, w: Nm, h: Nm) -> [Point; 4] {
    let (x0, y0) = (c.x - w / 2, c.y - h / 2);
    [Point::new(x0, y0), Point::new(x0 + w, y0), Point::new(x0 + w, y0 + h), Point::new(x0, y0 + h)]
}

/// This function computes a convex hull (monotone chain) to sweep a rectangular aperture.
fn hull(mut pts: Vec<Point>) -> Vec<Point> {
    pts.sort_by_key(|p| (p.x, p.y));
    pts.dedup();
    if pts.len() < 3 {
        return pts;
    }
    let cross = |o: Point, a: Point, b: Point| {
        i128::from(a.x - o.x) * i128::from(b.y - o.y) - i128::from(a.y - o.y) * i128::from(b.x - o.x)
    };
    let half = |pts: &mut dyn Iterator<Item = Point>| {
        let mut out: Vec<Point> = Vec::new();
        for p in pts {
            while out.len() >= 2 && cross(out[out.len() - 2], out[out.len() - 1], p) <= 0 {
                out.pop();
            }
            out.push(p);
        }
        out.pop();
        out
    };
    let mut lower = half(&mut pts.iter().copied());
    lower.extend(half(&mut pts.iter().rev().copied()));
    lower
}

/// This function returns the ordered paths and exposure flags for a flash at `at`.
fn flash_paths(shape: &ApertureShape, at: Point, t: &ApertureTransform) -> Vec<(bool, Path, Option<Stroke>)> {
    let mut prims: Vec<Primitive> = Vec::new();
    let mut add = |exposure, shape| prims.push(Primitive { exposure, shape });
    let mut hole = 0;
    let polygon = |pts: &[Point]| PrimitiveShape::Polygon { pts: pts.to_vec() };
    match shape {
        ApertureShape::Circle { dia, hole: h } => {
            hole = *h;
            add(true, PrimitiveShape::Circle { center: Point::ZERO, dia: *dia });
        }
        ApertureShape::Rect { x, y, hole: h } => {
            hole = *h;
            add(true, polygon(&corners(Point::ZERO, *x, *y)));
        }
        ApertureShape::Obround { x, y, hole: h } => {
            hole = *h;
            let d = (*x).min(*y);
            let off = Point::new((x - d) / 2, (y - d) / 2);
            add(true, PrimitiveShape::Circle { center: Point::new(-off.x, -off.y), dia: d });
            if x != y {
                add(true, PrimitiveShape::Circle { center: off, dia: d });
                let (w, h) = if x > y { (x - d, *y) } else { (*x, y - d) };
                add(true, polygon(&corners(Point::ZERO, w, h)));
            }
        }
        ApertureShape::Polygon { dia, vertices, rotation_deg, hole: h } => {
            hole = *h;
            let r = *dia as f64 / 2.0;
            let pts: Vec<Point> = (0..*vertices)
                .map(|i| {
                    let a = rotation_deg.to_radians() + std::f64::consts::TAU * f64::from(i) / f64::from(*vertices);
                    Point::new(clamp_nm(r * a.cos()), clamp_nm(r * a.sin()))
                })
                .collect();
            add(true, polygon(&pts));
        }
        ApertureShape::Macro { primitives, .. } => {
            return primitives
                .iter()
                .filter_map(|p| primitive_path(&p.shape, at, t).map(|(path, s)| (p.exposure, path, s)))
                .collect();
        }
        ApertureShape::Block { .. } => {}
    }
    if hole > 0 {
        add(false, PrimitiveShape::Circle { center: Point::ZERO, dia: hole });
    }
    prims
        .iter()
        .filter_map(|p| primitive_path(&p.shape, at, t).map(|(path, s)| (p.exposure, path, s)))
        .collect()
}

struct Raster<'a> {
    layer: &'a FabLayer,
    pm: Pixmap,
    tf: Transform,
    budget: usize,
}

fn paint(dark: bool) -> Paint<'static> {
    let mut paint = Paint { anti_alias: false, ..Default::default() };
    paint.set_color_rgba8(255, 255, 255, 255);
    paint.blend_mode = if dark { tiny_skia::BlendMode::SourceOver } else { tiny_skia::BlendMode::Clear };
    paint
}

fn draw_path(pm: &mut Pixmap, path: &Path, stroke: Option<&Stroke>, rule: FillRule, dark: bool, tf: Transform) {
    match stroke {
        Some(s) => pm.stroke_path(path, &paint(dark), s, tf, None),
        None => pm.fill_path(path, &paint(dark), rule, tf, None),
    }
}

impl Raster<'_> {
    fn flash_shapes(&mut self, paths: &[(bool, Path, Option<Stroke>)], dark: bool) {
        if paths.iter().all(|p| p.0) {
            for (_, path, stroke) in paths {
                let rule = if stroke.is_none() { FillRule::EvenOdd } else { FillRule::Winding };
                draw_path(&mut self.pm, path, stroke.as_ref(), rule, dark, self.tf);
            }
            return;
        }
        // The rasteriser builds an aperture with erased parts in a separate bitmap.
        // It then copies the covered pixels to the layer.
        let Some(bounds) = paths
            .iter()
            .filter_map(|(_, p, s)| {
                let pad = s.as_ref().map_or(0.0, |s| s.width);
                let b = p.bounds();
                tiny_skia::Rect::from_ltrb(b.left() - pad, b.top() - pad, b.right() + pad, b.bottom() + pad)?
                    .transform(self.tf)
            })
            .reduce(|a, b| {
                tiny_skia::Rect::from_ltrb(
                    a.left().min(b.left()),
                    a.top().min(b.top()),
                    a.right().max(b.right()),
                    a.bottom().max(b.bottom()),
                )
                .unwrap_or(a)
            })
        else {
            return;
        };
        let (w, h) = (self.pm.width() as i32, self.pm.height() as i32);
        let x0 = (bounds.left().floor() as i32).clamp(0, w);
        let y0 = (bounds.top().floor() as i32).clamp(0, h);
        let x1 = (bounds.right().ceil() as i32).clamp(0, w);
        let y1 = (bounds.bottom().ceil() as i32).clamp(0, h);
        let Some(mut own) = Pixmap::new((x1 - x0).max(0) as u32, (y1 - y0).max(0) as u32) else {
            return;
        };
        let tf = self.tf.post_translate(-x0 as f32, -y0 as f32);
        for (exposure, path, stroke) in paths {
            draw_path(&mut own, path, stroke.as_ref(), FillRule::Winding, *exposure, tf);
        }
        let (ow, stride) = (own.width() as usize, w as usize);
        let target = self.pm.data_mut();
        for (i, px) in own.data().chunks(4).enumerate() {
            if px[3] != 0 {
                let at = ((y0 as usize + i / ow) * stride + x0 as usize + i % ow) * 4;
                let v = if dark { 255 } else { 0 };
                if let Some(t) = target.get_mut(at..at + 4) {
                    t.fill(v);
                }
            }
        }
    }

    /// This method draws objects shifted by `offset`. A clear block flash sets `invert`.
    fn objects(&mut self, objects: &[FabObject], offset: Point, invert: bool, depth: usize) {
        let layer = self.layer;
        for o in objects {
            let cost = 1 + match &o.shape {
                ObjectShape::Flash { aperture, .. } => {
                    match layer.apertures.get(*aperture).map(|a| &a.shape) {
                        Some(ApertureShape::Macro { primitives, .. }) => primitives.len(),
                        _ => 0,
                    }
                }
                shape => segment_count(shape),
            };
            let Some(rest) = self.budget.checked_sub(cost) else {
                self.budget = 0;
                return;
            };
            self.budget = rest;
            let dark = (o.polarity == Polarity::Dark) != invert;
            let off = |p: Point| Point::new(p.x + offset.x, p.y + offset.y);
            let xy = |p: Point| {
                let p = off(p);
                (mm(p.x), mm(p.y))
            };
            match &o.shape {
                ObjectShape::Draw { from, to, aperture } => {
                    match layer.apertures.get(*aperture).map(|a| &a.shape) {
                        Some(ApertureShape::Circle { dia, .. }) => {
                            self.stroke(xy(*from), xy(*to), None, mm(o.transform.length(*dia)), dark);
                        }
                        Some(ApertureShape::Rect { x, y, .. }) => {
                            let (x, y) = (o.transform.length(*x), o.transform.length(*y));
                            let mut pts = corners(off(*from), x, y).to_vec();
                            pts.extend(corners(off(*to), x, y));
                            let shape = PrimitiveShape::Polygon { pts: hull(pts) };
                            if let Some((path, _)) = primitive_path(&shape, Point::ZERO, &Default::default()) {
                                draw_path(&mut self.pm, &path, None, FillRule::Winding, dark, self.tf);
                            }
                        }
                        _ => {}
                    }
                }
                ObjectShape::Arc { from, to, center, clockwise, aperture } => {
                    if let Some(ApertureShape::Circle { dia, .. }) = layer.apertures.get(*aperture).map(|a| &a.shape) {
                        let arc = Some((xy(*center), *clockwise));
                        self.stroke(xy(*from), xy(*to), arc, mm(o.transform.length(*dia)), dark);
                    }
                }
                ObjectShape::Flash { at, aperture } => match layer.apertures.get(*aperture).map(|a| &a.shape) {
                    Some(ApertureShape::Block { objects }) => {
                        if depth < MAX_BLOCK_DEPTH {
                            // Only the flash position applies to a block, without transformation.
                            self.objects(objects, off(*at), !dark, depth + 1);
                        }
                    }
                    Some(shape) => {
                        let paths = flash_paths(shape, off(*at), &o.transform);
                        self.flash_shapes(&paths, dark);
                    }
                    None => {}
                },
                ObjectShape::Region { contours, .. } => {
                    for c in contours {
                        let mut pb = PathBuilder::new();
                        let mut cur = xy(c.start);
                        pb.move_to(cur.0 as f32, cur.1 as f32);
                        for s in &c.segments {
                            match s {
                                Segment::Line { to } => {
                                    cur = xy(*to);
                                    pb.line_to(cur.0 as f32, cur.1 as f32);
                                }
                                Segment::Arc { to, center, clockwise } => {
                                    let to = xy(*to);
                                    arc_to(&mut pb, cur, to, xy(*center), *clockwise);
                                    cur = to;
                                }
                            }
                        }
                        if let Some(path) = pb.finish() {
                            draw_path(&mut self.pm, &path, None, FillRule::EvenOdd, dark, self.tf);
                        }
                    }
                }
            }
        }
    }

    /// Stroke a line or arc with a round aperture of diameter `d` millimetres.
    fn stroke(&mut self, from: (f64, f64), to: (f64, f64), arc: Option<((f64, f64), bool)>, d: f64, dark: bool) {
        let mut pb = PathBuilder::new();
        pb.move_to(from.0 as f32, from.1 as f32);
        match arc {
            Some((center, clockwise)) => arc_to(&mut pb, from, to, center, clockwise),
            None => pb.line_to(to.0 as f32, to.1 as f32),
        }
        if let Some(path) = pb.finish() {
            let stroke = Stroke {
                width: d.max(1e-4) as f32,
                line_cap: tiny_skia::LineCap::Round,
                line_join: tiny_skia::LineJoin::Round,
                ..Default::default()
            };
            self.pm.stroke_path(&path, &paint(dark), &stroke, self.tf, None);
        } else if let Some(c) = PathBuilder::from_circle(to.0 as f32, to.1 as f32, (d / 2.0).max(1e-4) as f32) {
            self.pm.fill_path(&c, &paint(dark), FillRule::Winding, self.tf, None);
        }
    }
}

/// This function rasterises a Gerber file into a `w` by `h` coverage bitmap.
/// The bitmap covers `[x0, y0]..[x0+span, y0+span*h/w]`, in millimetres with Y up.
/// The function returns an empty vector if the bitmap allocation fails.
pub fn rasterise(src: &str, x0: f64, y0: f64, span_mm: f64, w: u32, h: u32) -> Vec<u8> {
    rasterise_layer(&parse(src), x0, y0, span_mm, w, h)
}

/// This function is [`rasterise`] for a parsed layer.
pub fn rasterise_layer(layer: &FabLayer, x0: f64, y0: f64, span_mm: f64, w: u32, h: u32) -> Vec<u8> {
    let Some(pm) = Pixmap::new(w, h) else {
        return Vec::new();
    };
    let s = w as f64 / span_mm;
    // The transform flips the Gerber Y-up axis to the image Y-down axis.
    let tf = Transform::from_row(s as f32, 0.0, 0.0, -(s as f32), (-x0 * s) as f32, (h as f64 + y0 * s) as f32);
    let mut raster = Raster { layer, pm, tf, budget: MAX_DRAWN };
    raster.objects(&layer.objects, Point::ZERO, false, 0);
    raster.pm.data().chunks(4).map(|p| p[3]).collect()
}

fn arc_to(pb: &mut PathBuilder, from: (f64, f64), to: (f64, f64), center: (f64, f64), cw: bool) {
    let ((x, y), (nx, ny), (cx, cy)) = (from, to, center);
    let r = ((x - cx).powi(2) + (y - cy).powi(2)).sqrt();
    let a0 = (y - cy).atan2(x - cx);
    let mut a1 = (ny - cy).atan2(nx - cx);
    if cw {
        while a1 >= a0 {
            a1 -= std::f64::consts::TAU;
        }
    } else {
        while a1 <= a0 {
            a1 += std::f64::consts::TAU;
        }
    }
    let n = ((a1 - a0).abs() * 16.0).ceil().max(2.0) as usize;
    for i in 1..=n {
        let a = a0 + (a1 - a0) * i as f64 / n as f64;
        pb.line_to((cx + r * a.cos()) as f32, (cy + r * a.sin()) as f32);
    }
}

/// One `D03` aperture flash read back from a Gerber file.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GerberFlash {
    pub x_mm: f64,
    pub y_mm: f64,
    pub aperture: u32,
}

/// This function reads all `D03` flashes in `src`, with millimetre coordinates and D codes.
pub fn read_flashes(src: &str) -> Vec<GerberFlash> {
    let layer = parse(src);
    layer
        .objects
        .iter()
        .filter_map(|o| match o.shape {
            ObjectShape::Flash { at, aperture } => Some(GerberFlash {
                x_mm: mm(at.x),
                y_mm: mm(at.y),
                aperture: layer.apertures.get(aperture)?.code,
            }),
            _ => None,
        })
        .collect()
}
