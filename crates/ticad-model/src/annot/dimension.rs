//! Linear dimensions: aligned, horizontal and vertical, each measured between two anchors.
//!
//! A baseline dimension is a dimension whose first anchor is the datum shared with its sibling
//! dimensions: moving the datum moves every one of them. The measured value is the integer
//! nanometre distance (for an aligned dimension, the floor of the exact length). The layout is
//! drawn with rounded coordinates; the value never comes from the layout.
//!
//! The KiCad node is `(dimension (type aligned|orthogonal) (layer ..) (uuid ..) (pts ..)
//! (height ..) [(orientation 0|1)])`. The anchors are not in the node: KiCad has no place for
//! them, so they go to the board's extension properties (see [`write`] and [`read`]).

use crate::annot::anchor::Anchor;
use crate::annot::dimstyle::{ArrowKind, DimStyle, TextOrientation};
use crate::board::Board;
use crate::ext::{self, ExtError};
use crate::layer::LayerId;
use crate::units::{fmt_mm, mm_f64, Nm, Point};
use ticad_sexpr::Sexpr;

/// The three linear kinds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DimKind {
    /// Measures the straight distance between the anchors.
    #[default]
    Aligned,
    /// Measures the horizontal distance (the change in x).
    Horizontal,
    /// Measures the vertical distance (the change in y).
    Vertical,
}

/// Linear dimension annotation.
#[derive(Clone, Debug, PartialEq)]
pub struct Dimension {
    pub uuid: String,
    pub kind: DimKind,
    pub layer: LayerId,
    /// First and second anchor. `None` until the dimension is attached to geometry.
    pub a: Option<Anchor>,
    pub b: Option<Anchor>,
    /// Distance from the measured line to the dimension line, nm; the sign picks the side.
    pub height: Nm,
    /// Last known end points. Refreshed from the anchors by [`Dimension::refresh`]; drawn when an
    /// anchor does not resolve.
    pub last: [Point; 2],
    /// Text, arrow and extension-line style (T1.118).
    pub style: DimStyle,
}

impl Default for Dimension {
    fn default() -> Self {
        Dimension {
            uuid: String::new(),
            kind: DimKind::default(),
            layer: LayerId::DWGS_USER,
            a: None,
            b: None,
            height: 0,
            last: [Point::ZERO; 2],
            style: DimStyle::default(),
        }
    }
}

/// The drawn form of a dimension: lines (extension lines, the dimension line, arrowheads) and
/// texts with their anchor point. `anchored` is false when an anchor does not resolve; the
/// geometry is then the last known one.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct DimLayout {
    pub lines: Vec<(Point, Point)>,
    pub texts: Vec<(Point, String)>,
    pub anchored: bool,
    /// Text height, nm, and whether the text is drawn horizontally.
    pub text_size: Nm,
    pub text_horizontal: bool,
}

/// Arrowhead half-angle.
const ARROW_HALF_ANGLE: f64 = 0.3;

impl Dimension {
    /// A dimension between two anchors, not yet refreshed (call [`Dimension::refresh`]).
    pub fn new(uuid: &str, kind: DimKind, a: Anchor, b: Anchor, height: Nm) -> Dimension {
        Dimension { uuid: uuid.to_owned(), kind, a: Some(a), b: Some(b), height, ..Default::default() }
    }

    /// A dimension that takes the board's default styles (T1.118), not yet refreshed.
    pub fn new_in(board: &Board, uuid: &str, kind: DimKind, a: Anchor, b: Anchor, height: Nm) -> Dimension {
        Dimension { style: board.dim_defaults.clone(), ..Dimension::new(uuid, kind, a, b, height) }
    }

    /// Both end points at their anchors' current positions, or None if either does not resolve.
    pub fn anchored_points(&self, b: &Board) -> Option<[Point; 2]> {
        Some([self.a.as_ref()?.resolve(b)?, self.b.as_ref()?.resolve(b)?])
    }

    /// Measured value in nm, or None when an anchor does not resolve.
    pub fn measure(&self, b: &Board) -> Option<Nm> {
        let [p, q] = self.anchored_points(b)?;
        Some(value(self.kind, p, q))
    }

    /// Stores the current end points as the last known ones.
    pub fn refresh(&mut self, b: &Board) {
        if let Some(pts) = self.anchored_points(b) {
            self.last = pts;
        }
    }

    /// The lines, arrowheads and text of the dimension at the anchors' current positions. With an
    /// anchor missing the dimension keeps its last known end points and reports `anchored: false`.
    pub fn layout(&self, b: &Board) -> DimLayout {
        let (anchored, [p, q]) = match self.anchored_points(b) {
            Some(pts) => (true, pts),
            None => (false, self.last),
        };
        let h = self.height as f64;
        // Dimension-line ends, after the offset from the measured line.
        let (p2, q2) = match self.kind {
            DimKind::Aligned => {
                let (dx, dy) = ((q.x - p.x) as f64, (q.y - p.y) as f64);
                let len = dx.hypot(dy);
                if len == 0.0 {
                    (p, q)
                } else {
                    let off = (-dy / len * h, dx / len * h);
                    (shift(p, off), shift(q, off))
                }
            }
            // KiCad's orthogonal rule (PCB_DIM_ORTHOGONAL::updateGeometry): the crossbar sits at the
            // first anchor's coordinate plus `height` on the perpendicular axis, so the two anchors
            // need not share it.
            DimKind::Horizontal => {
                let y = p.y + self.height;
                (Point::new(p.x, y), Point::new(q.x, y))
            }
            DimKind::Vertical => {
                let x = p.x + self.height;
                (Point::new(x, p.y), Point::new(x, q.y))
            }
        };
        let st = &self.style;
        let mut lines = Vec::new();
        for (m, d) in [(p, p2), (q, q2)] {
            if m != d {
                lines.push((extension_start(m, d, st.ext_offset as f64), d));
            }
        }
        let (ux, uy) = unit(((q2.x - p2.x) as f64, (q2.y - p2.y) as f64));
        if p2 != q2 {
            lines.push((p2, q2));
            let len = st.arrow_size as f64;
            match st.arrow {
                ArrowKind::Closed => {
                    lines.extend(arrowhead(p2, (ux, uy), len));
                    lines.extend(arrowhead(q2, (-ux, -uy), len));
                }
                ArrowKind::Tick => {
                    lines.push(tick(p2, (ux, uy), len));
                    lines.push(tick(q2, (ux, uy), len));
                }
                ArrowKind::None => {}
            }
        }
        let mid = Point::new((p2.x + q2.x) / 2, (p2.y + q2.y) / 2);
        // The text sits `text_offset` from the dimension line, on the side of its normal.
        let t = st.text_offset as f64;
        let at = shift(mid, (-uy * t, ux * t));
        let text = (at, st.text(value(self.kind, p, q)));
        DimLayout {
            lines,
            texts: vec![text],
            anchored,
            text_size: st.text_size,
            text_horizontal: st.text_orientation == TextOrientation::Horizontal,
        }
    }

    /// The KiCad dimension node, with the last known end points as `pts`.
    pub fn to_node(&self) -> Sexpr {
        let mut v = vec![
            Sexpr::atom("dimension"),
            node("type", vec![Sexpr::atom(if self.kind == DimKind::Aligned { "aligned" } else { "orthogonal" })]),
            node("layer", vec![Sexpr::string(self.layer.name())]),
            node("uuid", vec![Sexpr::string(self.uuid.clone())]),
            node("pts", self.last.iter().map(|p| node("xy", vec![num(p.x), num(p.y)])).collect()),
            node("height", vec![num(self.height)]),
        ];
        match self.kind {
            DimKind::Aligned => {}
            DimKind::Horizontal => v.push(node("orientation", vec![Sexpr::atom("0")])),
            DimKind::Vertical => v.push(node("orientation", vec![Sexpr::atom("1")])),
        }
        Sexpr::list(v)
    }

    /// Reads a `dimension` node of an aligned or orthogonal kind. None for other dimension kinds
    /// (leader, radial, centre), which this model does not hold. The anchors are not read here.
    pub fn from_node(e: &Sexpr) -> Option<Dimension> {
        if !e.is("dimension") {
            return None;
        }
        let kind = match e.child("type")?.arg(0)?.as_str()? {
            "aligned" => DimKind::Aligned,
            "orthogonal" => match e.child("orientation").and_then(|o| o.arg(0)).and_then(Sexpr::as_f64) {
                Some(o) if o == 0.0 => DimKind::Horizontal,
                Some(o) if o == 1.0 => DimKind::Vertical,
                _ => return None,
            },
            _ => return None,
        };
        let layer = e.child("layer").and_then(|l| l.arg(0)).and_then(Sexpr::as_str).and_then(LayerId::from_name).unwrap_or(LayerId::DWGS_USER);
        let mut last = [Point::ZERO; 2];
        if let Some(pts) = e.child("pts") {
            for (slot, xy) in last.iter_mut().zip(pts.children("xy")) {
                if let (Some(x), Some(y)) = (xy.arg(0).and_then(Sexpr::as_f64), xy.arg(1).and_then(Sexpr::as_f64)) {
                    *slot = Point::new(mm_f64(x), mm_f64(y));
                }
            }
        }
        Some(Dimension {
            uuid: e.child_str("uuid").unwrap_or("").to_owned(),
            kind,
            layer,
            height: e.child("height").and_then(|h| h.arg(0)).and_then(Sexpr::as_f64).map(mm_f64).unwrap_or(0),
            last,
            ..Default::default()
        })
    }
}

/// Stores the resolved end points of every dimension as its last known ones. Anchors that do not
/// resolve keep the value they had.
pub fn refresh_all(b: &mut Board) {
    let pts: Vec<Option<[Point; 2]>> = b.dimensions.iter().map(|d| d.anchored_points(b)).collect();
    for (d, pts) in b.dimensions.iter_mut().zip(pts) {
        if let Some(pts) = pts {
            d.last = pts;
        }
    }
}

/// Measured value of a kind between two points, in nm.
fn value(kind: DimKind, p: Point, q: Point) -> Nm {
    let (dx, dy) = ((q.x - p.x) as i128, (q.y - p.y) as i128);
    match kind {
        DimKind::Aligned => isqrt(dx * dx + dy * dy) as Nm,
        DimKind::Horizontal => dx.unsigned_abs() as Nm,
        DimKind::Vertical => dy.unsigned_abs() as Nm,
    }
}

/// Floor of the square root of a non-negative integer.
fn isqrt(n: i128) -> i128 {
    if n <= 0 {
        return 0;
    }
    let mut r = (n as f64).sqrt() as i128;
    while r * r > n {
        r -= 1;
    }
    while (r + 1) * (r + 1) <= n {
        r += 1;
    }
    r
}

fn shift(p: Point, (dx, dy): (f64, f64)) -> Point {
    Point::new(p.x + dx.round() as Nm, p.y + dy.round() as Nm)
}

fn unit((x, y): (f64, f64)) -> (f64, f64) {
    let l = x.hypot(y);
    if l == 0.0 {
        (0.0, 0.0)
    } else {
        (x / l, y / l)
    }
}

/// Start of an extension line that leaves the measured point `m` towards `d`, `gap` nm away from
/// `m` (or at `d` when the gap is longer than the line).
fn extension_start(m: Point, d: Point, gap: f64) -> Point {
    let (ux, uy) = unit(((d.x - m.x) as f64, (d.y - m.y) as f64));
    let len = ((d.x - m.x) as f64).hypot((d.y - m.y) as f64);
    if gap >= len {
        d
    } else {
        shift(m, (ux * gap, uy * gap))
    }
}

/// The two wings of an arrowhead of length `len` whose tip is `tip` and whose direction (from the
/// tip into the dimension line) is `u`.
fn arrowhead(tip: Point, (ux, uy): (f64, f64), len: f64) -> [(Point, Point); 2] {
    let wing = |s: f64| {
        let (c, sn) = ((ARROW_HALF_ANGLE * s).cos(), (ARROW_HALF_ANGLE * s).sin());
        let (wx, wy) = (ux * c - uy * sn, ux * sn + uy * c);
        (tip, shift(tip, (wx * len, wy * len)))
    };
    [wing(1.0), wing(-1.0)]
}

/// A tick across the dimension line at `tip`: `len` long, at 45 degrees to `u`.
fn tick(tip: Point, (ux, uy): (f64, f64), len: f64) -> (Point, Point) {
    let k = std::f64::consts::FRAC_1_SQRT_2;
    let (dx, dy) = ((ux - uy) * k * len / 2.0, (ux + uy) * k * len / 2.0);
    (shift(tip, (-dx, -dy)), shift(tip, (dx, dy)))
}

fn node(name: &str, args: Vec<Sexpr>) -> Sexpr {
    let mut v = vec![Sexpr::atom(name)];
    v.extend(args);
    Sexpr::list(v)
}

fn num(nm: Nm) -> Sexpr {
    Sexpr::atom(fmt_mm(nm))
}

/// Extension-property key prefix of the anchors (`ticad:dim.<uuid>`).
const KEY: &str = "dim.";

/// Extension-property key prefix of the styles (`ticad:dimstyle.<uuid>`); the board defaults are
/// `ticad:dimstyle.default`.
const STYLE_KEY: &str = "dimstyle.";
const DEFAULTS_KEY: &str = "dimstyle.default";

fn key(uuid: &str) -> String {
    format!("{KEY}{uuid}")
}

fn style_key(uuid: &str) -> String {
    format!("{STYLE_KEY}{uuid}")
}

/// Writes the anchors of every dimension into the `kicad_pcb` node `root` as extension
/// properties, `dim.<uuid> = "<a>|<b>"`, and the styles that differ from the default as
/// `dimstyle.<uuid>` and the board defaults as `dimstyle.default`. Entries of dimensions that are
/// gone are removed. A dimension with no anchor gets no anchor property.
pub fn write(b: &Board, root: &mut Sexpr) -> Result<(), ExtError> {
    let mut wanted = Vec::new();
    for d in b.dimensions.iter() {
        let enc = |a: &Option<Anchor>| a.as_ref().map(Anchor::encode).unwrap_or_default();
        let (a, c) = (enc(&d.a), enc(&d.b));
        if !(a.is_empty() && c.is_empty()) {
            let k = key(&d.uuid);
            ext::set(root, &k, &format!("{a}|{c}"))?;
            wanted.push(k);
        }
        if d.style != DimStyle::default() {
            let k = style_key(&d.uuid);
            ext::set_value(root, &k, &d.style.to_value())?;
            wanted.push(k);
        }
    }
    if b.dim_defaults != DimStyle::default() {
        ext::set_value(root, DEFAULTS_KEY, &b.dim_defaults.to_value())?;
        wanted.push(DEFAULTS_KEY.to_owned());
    }
    for k in ext::keys(root) {
        if (k.starts_with(KEY) || k.starts_with(STYLE_KEY)) && !wanted.contains(&k) {
            ext::remove(root, &k);
        }
    }
    Ok(())
}

/// Reads the anchors and styles of the dimensions of `b`, and the board defaults, from the
/// extension properties of `root`. An anchor entry that does not decode leaves that end
/// unanchored; a style entry that does not decode leaves the default style.
pub fn read(b: &mut Board, root: &Sexpr) {
    for d in b.dimensions.iter_mut() {
        if let Some(s) = ext::get(root, &key(&d.uuid)) {
            if let Some((a, c)) = s.split_once('|') {
                d.a = Anchor::decode(a);
                d.b = Anchor::decode(c);
            }
        }
        if let Some(st) = ext::get_value(root, &style_key(&d.uuid)).and_then(|v| DimStyle::from_value(&v)) {
            d.style = st;
        }
    }
    if let Some(st) = ext::get_value(root, DEFAULTS_KEY).and_then(|v| DimStyle::from_value(&v)) {
        b.dim_defaults = st;
    }
    refresh_all(b);
}
