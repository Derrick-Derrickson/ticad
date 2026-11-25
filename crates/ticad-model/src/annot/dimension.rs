//! Linear dimensions: aligned, horizontal and vertical, each measured between two anchors; and
//! ordinate dimensions, the signed distance of a feature from a datum along one axis.
//!
//! A baseline dimension is a dimension whose first anchor is the datum shared with its sibling
//! dimensions: moving the datum moves every one of them. The measured value is the integer
//! nanometre distance (for an aligned dimension, the floor of the exact length). The layout is
//! drawn with rounded coordinates; the value never comes from the layout.
//!
//! The KiCad node is `(dimension (type aligned|orthogonal) (layer ..) (uuid ..) (pts ..)
//! (height ..) [(orientation 0|1)])`. An ordinate has no KiCad kind of its own, so it is written
//! as an orthogonal node (orientation 0 for X, 1 for Y), and the extension key
//! `ticad:dim.ord.<uuid>` (`x` or `y`) says which ordinate it is. The anchors are not in the node:
//! KiCad has no place for them, so they go to the board's extension properties `ticad:dim.<uuid>`
//! (see [`write`] and [`read`]). Leader nodes are read by [`crate::annot::leader`].

use crate::annot::anchor::Anchor;
use crate::board::Board;
use crate::ext::{self, ExtError};
use crate::layer::LayerId;
use crate::units::{fmt_mm, mm_f64, Nm, Point};
use ticad_sexpr::Sexpr;

/// The linear kinds (aligned, horizontal, vertical) and the two ordinate kinds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DimKind {
    /// Measures the straight distance between the anchors.
    #[default]
    Aligned,
    /// Measures the horizontal distance (the change in x).
    Horizontal,
    /// Measures the vertical distance (the change in y).
    Vertical,
    /// Ordinate along X: the signed x of the second anchor from the datum (the first anchor).
    /// Drawn as a horizontal line at `height` from the datum's y, with one arrow at the feature.
    OrdinateX,
    /// Ordinate along Y: the signed y of the second anchor from the datum. Drawn as a vertical
    /// line at `height` from the datum's x, with one arrow at the feature.
    OrdinateY,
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
}

/// Arrowhead length and half-angle.
const ARROW_LEN: f64 = 1_000_000.0;
const ARROW_HALF_ANGLE: f64 = 0.3;

impl Dimension {
    /// A dimension between two anchors, not yet refreshed (call [`Dimension::refresh`]).
    pub fn new(uuid: &str, kind: DimKind, a: Anchor, b: Anchor, height: Nm) -> Dimension {
        Dimension { uuid: uuid.to_owned(), kind, a: Some(a), b: Some(b), height, ..Default::default() }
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
            DimKind::Horizontal | DimKind::OrdinateX => {
                let y = p.y + self.height;
                (Point::new(p.x, y), Point::new(q.x, y))
            }
            DimKind::Vertical | DimKind::OrdinateY => {
                let x = p.x + self.height;
                (Point::new(x, p.y), Point::new(x, q.y))
            }
        };
        let ordinate = ordinate_axis(self.kind).is_some();
        let mut lines = Vec::new();
        // An ordinate has no extension line at its datum: the datum is the origin of the value.
        for (m, d) in if ordinate { vec![(q, q2)] } else { vec![(p, p2), (q, q2)] } {
            if m != d {
                lines.push((m, d));
            }
        }
        if p2 != q2 {
            lines.push((p2, q2));
            let (ux, uy) = unit(((q2.x - p2.x) as f64, (q2.y - p2.y) as f64));
            if !ordinate {
                lines.extend(arrowhead(p2, (ux, uy)));
            }
            lines.extend(arrowhead(q2, (-ux, -uy)));
        }
        let mid = Point::new((p2.x + q2.x) / 2, (p2.y + q2.y) / 2);
        DimLayout { lines, texts: vec![(mid, fmt_mm(value(self.kind, p, q)))], anchored }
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
            DimKind::Horizontal | DimKind::OrdinateX => v.push(node("orientation", vec![Sexpr::atom("0")])),
            DimKind::Vertical | DimKind::OrdinateY => v.push(node("orientation", vec![Sexpr::atom("1")])),
        }
        Sexpr::list(v)
    }

    /// Reads a `dimension` node of an aligned or orthogonal kind. None for other dimension kinds
    /// (leader, which [`crate::annot::Leader::from_node`] reads, and radial or centre), which this
    /// model does not hold here. The anchors are not read here.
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

/// Measured value of a kind between two points, in nm. Ordinates are signed, from `p` (the
/// datum) to `q`.
fn value(kind: DimKind, p: Point, q: Point) -> Nm {
    let (dx, dy) = ((q.x - p.x) as i128, (q.y - p.y) as i128);
    match kind {
        DimKind::Aligned => isqrt(dx * dx + dy * dy) as Nm,
        DimKind::Horizontal => dx.unsigned_abs() as Nm,
        DimKind::Vertical => dy.unsigned_abs() as Nm,
        DimKind::OrdinateX => dx as Nm,
        DimKind::OrdinateY => dy as Nm,
    }
}

/// The axis of an ordinate kind (`"x"` or `"y"`), None for the other kinds.
fn ordinate_axis(kind: DimKind) -> Option<&'static str> {
    match kind {
        DimKind::OrdinateX => Some("x"),
        DimKind::OrdinateY => Some("y"),
        _ => None,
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

/// The two wings of an arrowhead whose tip is `tip` and whose direction (from the tip into the
/// dimension line) is `u`.
pub(crate) fn arrowhead(tip: Point, (ux, uy): (f64, f64)) -> [(Point, Point); 2] {
    let wing = |s: f64| {
        let (c, sn) = ((ARROW_HALF_ANGLE * s).cos(), (ARROW_HALF_ANGLE * s).sin());
        let (wx, wy) = (ux * c - uy * sn, ux * sn + uy * c);
        (tip, shift(tip, (wx * ARROW_LEN, wy * ARROW_LEN)))
    };
    [wing(1.0), wing(-1.0)]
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

fn key(uuid: &str) -> String {
    format!("{KEY}{uuid}")
}

/// Extension-property key of the ordinate axis (`ticad:dim.ord.<uuid>` = `x` or `y`). KiCad
/// has no ordinate dimension, so the node is written as an orthogonal one and this key says
/// which ordinate it is.
fn ord_key(uuid: &str) -> String {
    format!("{KEY}ord.{uuid}")
}

/// Writes the anchors of every dimension into the `kicad_pcb` node `root` as extension
/// properties, `dim.<uuid> = "<a>|<b>"`, and removes those of dimensions that are gone. A
/// dimension with no anchor gets no property.
pub fn write(b: &Board, root: &mut Sexpr) -> Result<(), ExtError> {
    let mut wanted = Vec::new();
    for d in b.dimensions.iter() {
        if let Some(axis) = ordinate_axis(d.kind) {
            let k = ord_key(&d.uuid);
            ext::set(root, &k, axis)?;
            wanted.push(k);
        }
        let enc = |a: &Option<Anchor>| a.as_ref().map(Anchor::encode).unwrap_or_default();
        let (a, c) = (enc(&d.a), enc(&d.b));
        if a.is_empty() && c.is_empty() {
            continue;
        }
        let k = key(&d.uuid);
        ext::set(root, &k, &format!("{a}|{c}"))?;
        wanted.push(k);
    }
    for k in ext::keys(root) {
        if k.starts_with(KEY) && !wanted.contains(&k) {
            ext::remove(root, &k);
        }
    }
    Ok(())
}

/// Reads the anchors of the dimensions of `b` from the extension properties of `root`. An entry
/// that does not decode leaves that end unanchored.
pub fn read(b: &mut Board, root: &Sexpr) {
    for d in b.dimensions.iter_mut() {
        let Some(s) = ext::get(root, &key(&d.uuid)) else { continue };
        let Some((a, c)) = s.split_once('|') else { continue };
        d.a = Anchor::decode(a);
        d.b = Anchor::decode(c);
    }
    for d in b.dimensions.iter_mut() {
        match ext::get(root, &ord_key(&d.uuid)).as_deref() {
            Some("x") => d.kind = DimKind::OrdinateX,
            Some("y") => d.kind = DimKind::OrdinateY,
            _ => {}
        }
    }
    refresh_all(b);
}
