//! Dimensions: linear (aligned, horizontal, vertical), angular, radius, diameter and centre mark,
//! each anchored to board geometry.
//!
//! A baseline dimension is a dimension whose first anchor is the datum shared with its sibling
//! dimensions: moving the datum moves every one of them. The measured value is the integer
//! nanometre distance (for an aligned dimension, the floor of the exact length); an angular
//! dimension measures in micro-degrees. The layout is drawn with rounded coordinates; the value
//! never comes from the layout. The angular, radius, diameter and centre-mark kinds are laid out
//! in [`crate::annot::dim_round`].
//!
//! The KiCad node is `(dimension (type aligned|orthogonal|radial|center) (layer ..) (uuid ..)
//! (pts ..) (height ..) [(orientation 0|1)])`. The anchors are not in the node: KiCad has no place
//! for them, so they go to the board's extension properties (see [`write`] and [`read`]). An
//! angular dimension has no KiCad type; its node is written as `aligned`, and its extension
//! property carries the kind.

use crate::annot::anchor::Anchor;
use crate::annot::dim_round;
use crate::board::Board;
use crate::ext::{self, ExtError};
use crate::layer::LayerId;
use crate::units::{fmt_mm, mm_f64, Nm, Point};
use ticad_sexpr::Sexpr;

/// The kinds of dimension.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DimKind {
    /// Measures the straight distance between the anchors.
    #[default]
    Aligned,
    /// Measures the horizontal distance (the change in x).
    Horizontal,
    /// Measures the vertical distance (the change in y).
    Vertical,
    /// The angle at the apex (`b`) between the rays to `a` and `c`. Micro-degrees.
    Angular,
    /// The radius of an arc or circle: `a` is its centre, `b` an optional point on its rim (else
    /// the item's own rim, see [`dim_round::default_rim`]).
    Radius,
    /// The diameter of an arc or circle; anchored as [`DimKind::Radius`].
    Diameter,
    /// A cross at the centre of an arc or circle, anchored as [`DimKind::Radius`]. `height` is
    /// the arm half-length. Its measured value is the radius.
    CentreMark,
}

/// Dimension annotation.
#[derive(Clone, Debug, PartialEq)]
pub struct Dimension {
    pub uuid: String,
    pub kind: DimKind,
    pub layer: LayerId,
    /// First and second anchor. `None` until the dimension is attached to geometry. For an
    /// angular dimension `a` is the end of the first ray, `b` the apex and `c` the end of the
    /// second ray.
    pub a: Option<Anchor>,
    pub b: Option<Anchor>,
    pub c: Option<Anchor>,
    /// Angular only: measure the reflex angle (the larger of the two) instead of the acute one.
    pub reflex: bool,
    /// Distance from the measured line to the dimension line, nm; the sign picks the side. For an
    /// angular dimension the radius of its arc (zero: a default); for a centre mark the arm length.
    pub height: Nm,
    /// Last known anchor points (see [`Dimension::anchored_points`]): the first two, and for an
    /// angular dimension the third in `last_c`. Refreshed from the anchors by
    /// [`Dimension::refresh`]; drawn when an anchor does not resolve.
    pub last: [Point; 2],
    pub last_c: Point,
}

impl Default for Dimension {
    fn default() -> Self {
        Dimension {
            uuid: String::new(),
            kind: DimKind::default(),
            layer: LayerId::DWGS_USER,
            a: None,
            b: None,
            c: None,
            reflex: false,
            height: 0,
            last: [Point::ZERO; 2],
            last_c: Point::ZERO,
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
    /// A linear dimension between two anchors, not yet refreshed (call [`Dimension::refresh`]).
    pub fn new(uuid: &str, kind: DimKind, a: Anchor, b: Anchor, height: Nm) -> Dimension {
        Dimension { uuid: uuid.to_owned(), kind, a: Some(a), b: Some(b), height, ..Default::default() }
    }

    /// An angular dimension between the rays `a`–`apex` and `apex`–`c`, not yet refreshed.
    pub fn angular(uuid: &str, a: Anchor, apex: Anchor, c: Anchor, height: Nm, reflex: bool) -> Dimension {
        Dimension {
            uuid: uuid.to_owned(),
            kind: DimKind::Angular,
            a: Some(a),
            b: Some(apex),
            c: Some(c),
            reflex,
            height,
            ..Default::default()
        }
    }

    /// A radius, diameter or centre mark of the arc or circle `centre` (an [`Anchor::ArcCentre`]),
    /// with an optional rim point `rim`. Not yet refreshed.
    pub fn radial(uuid: &str, kind: DimKind, centre: Anchor, rim: Option<Anchor>, height: Nm) -> Dimension {
        Dimension { uuid: uuid.to_owned(), kind, a: Some(centre), b: rim, height, ..Default::default() }
    }

    /// The anchor points, in the order of the kind: linear `[a, b]`; angular `[a, apex, c]`;
    /// radial kinds `[centre, rim]`. Unused slots are zero. None if an anchor does not resolve.
    pub fn anchored_points(&self, b: &Board) -> Option<[Point; 3]> {
        let (a, m) = (self.a.as_ref()?, self.b.as_ref());
        match self.kind {
            DimKind::Angular => Some([a.resolve(b)?, m?.resolve(b)?, self.c.as_ref()?.resolve(b)?]),
            DimKind::Radius | DimKind::Diameter | DimKind::CentreMark => {
                let centre = a.resolve(b)?;
                let rim = match m {
                    Some(r) => r.resolve(b)?,
                    None => dim_round::default_rim(b, a.uuid())?,
                };
                Some([centre, rim, Point::ZERO])
            }
            _ => Some([a.resolve(b)?, m?.resolve(b)?, Point::ZERO]),
        }
    }

    /// Measured value, or None when an anchor does not resolve: nm for linear, radial and centre
    /// mark kinds (the radius of the arc for a centre mark), micro-degrees for an angular one.
    pub fn measure(&self, b: &Board) -> Option<Nm> {
        let pts = self.anchored_points(b)?;
        match self.kind {
            DimKind::Angular => dim_round::angle_udeg(&pts, self.reflex),
            DimKind::Diameter => Some(2 * value(DimKind::Aligned, pts[0], pts[1])),
            DimKind::Radius | DimKind::CentreMark => Some(value(DimKind::Aligned, pts[0], pts[1])),
            _ => Some(value(self.kind, pts[0], pts[1])),
        }
    }

    /// Stores the current anchor points as the last known ones.
    pub fn refresh(&mut self, b: &Board) {
        if let Some(pts) = self.anchored_points(b) {
            self.set_last(pts);
        }
    }

    fn set_last(&mut self, pts: [Point; 3]) {
        self.last = [pts[0], pts[1]];
        self.last_c = pts[2];
    }

    /// The lines, arrowheads and text of the dimension at the anchors' current positions. With an
    /// anchor missing the dimension keeps its last known points and reports `anchored: false`.
    pub fn layout(&self, b: &Board) -> DimLayout {
        let (anchored, pts) = match self.anchored_points(b) {
            Some(p) => (true, p),
            None => (false, [self.last[0], self.last[1], self.last_c]),
        };
        if matches!(self.kind, DimKind::Angular) {
            return DimLayout { anchored, ..dim_round::angular_layout(pts, self.height, self.reflex) };
        }
        if !matches!(self.kind, DimKind::Aligned | DimKind::Horizontal | DimKind::Vertical) {
            return DimLayout { anchored, ..dim_round::radial_layout(self.kind, pts, self.height) };
        }
        let [p, q, _] = pts;
        let h = self.height as f64;
        // Dimension-line ends, after the offset from the measured line.
        let (p2, q2) = match self.kind {
            DimKind::Horizontal => {
                // KiCad's orthogonal rule (PCB_DIM_ORTHOGONAL::updateGeometry): the crossbar sits at
                // the first anchor's coordinate plus `height` on the perpendicular axis, so the two
                // anchors need not share it.
                let y = p.y + self.height;
                (Point::new(p.x, y), Point::new(q.x, y))
            }
            DimKind::Vertical => {
                let x = p.x + self.height;
                (Point::new(x, p.y), Point::new(x, q.y))
            }
            _ => {
                let (dx, dy) = ((q.x - p.x) as f64, (q.y - p.y) as f64);
                let len = dx.hypot(dy);
                if len == 0.0 {
                    (p, q)
                } else {
                    let off = (-dy / len * h, dx / len * h);
                    (shift(p, off), shift(q, off))
                }
            }
        };
        let mut lines = Vec::new();
        for (m, d) in [(p, p2), (q, q2)] {
            if m != d {
                lines.push((m, d));
            }
        }
        if p2 != q2 {
            lines.push((p2, q2));
            let (ux, uy) = unit(((q2.x - p2.x) as f64, (q2.y - p2.y) as f64));
            lines.extend(arrowhead(p2, (ux, uy)));
            lines.extend(arrowhead(q2, (-ux, -uy)));
        }
        let mid = Point::new((p2.x + q2.x) / 2, (p2.y + q2.y) / 2);
        DimLayout { lines, texts: vec![(mid, fmt_mm(value(self.kind, p, q)))], anchored }
    }

    /// The KiCad dimension node, with the last known anchor points as `pts`: two, three for an
    /// angular dimension.
    pub fn to_node(&self) -> Sexpr {
        let (ty, orientation) = match self.kind {
            DimKind::Aligned | DimKind::Angular => ("aligned", None),
            DimKind::Horizontal => ("orthogonal", Some("0")),
            DimKind::Vertical => ("orthogonal", Some("1")),
            DimKind::Radius | DimKind::Diameter => ("radial", None),
            DimKind::CentreMark => ("center", None),
        };
        let mut v = vec![
            Sexpr::atom("dimension"),
            node("type", vec![Sexpr::atom(ty)]),
            node("layer", vec![Sexpr::string(self.layer.name())]),
            node("uuid", vec![Sexpr::string(self.uuid.clone())]),
            node("pts", self.pts_for_node().iter().map(|p| node("xy", vec![num(p.x), num(p.y)])).collect()),
            node("height", vec![num(self.height)]),
        ];
        if let Some(o) = orientation {
            v.push(node("orientation", vec![Sexpr::atom(o)]));
        }
        Sexpr::list(v)
    }

    fn pts_for_node(&self) -> Vec<Point> {
        let all = [self.last[0], self.last[1], self.last_c];
        all[..if self.kind == DimKind::Angular { 3 } else { 2 }].to_vec()
    }

    /// Reads a `dimension` node of an aligned, orthogonal, radial or centre kind. None for other
    /// dimension kinds (leader), which this model does not hold. The anchors are not read here.
    pub fn from_node(e: &Sexpr) -> Option<Dimension> {
        if !e.is("dimension") {
            return None;
        }
        let kind = match e.child("type")?.arg(0)?.as_str()? {
            "aligned" => DimKind::Aligned,
            "radial" => DimKind::Radius,
            "center" => DimKind::CentreMark,
            "orthogonal" => match e.child("orientation").and_then(|o| o.arg(0)).and_then(Sexpr::as_f64) {
                Some(o) if o == 0.0 => DimKind::Horizontal,
                Some(o) if o == 1.0 => DimKind::Vertical,
                _ => return None,
            },
            _ => return None,
        };
        let layer = e.child("layer").and_then(|l| l.arg(0)).and_then(Sexpr::as_str).and_then(LayerId::from_name).unwrap_or(LayerId::DWGS_USER);
        let mut last = [Point::ZERO; 3];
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
            last: [last[0], last[1]],
            last_c: last[2],
            ..Default::default()
        })
    }
}

/// Stores the resolved anchor points of every dimension as its last known ones. Anchors that do
/// not resolve keep the value they had.
pub fn refresh_all(b: &mut Board) {
    let pts: Vec<Option<[Point; 3]>> = b.dimensions.iter().map(|d| d.anchored_points(b)).collect();
    for (d, pts) in b.dimensions.iter_mut().zip(pts) {
        if let Some(pts) = pts {
            d.set_last(pts);
        }
    }
}

/// Measured value of a linear kind between two points, in nm.
pub(crate) fn value(kind: DimKind, p: Point, q: Point) -> Nm {
    let (dx, dy) = ((q.x - p.x) as i128, (q.y - p.y) as i128);
    match kind {
        DimKind::Horizontal => dx.unsigned_abs() as Nm,
        DimKind::Vertical => dy.unsigned_abs() as Nm,
        _ => isqrt(dx * dx + dy * dy) as Nm,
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

pub(crate) fn shift(p: Point, (dx, dy): (f64, f64)) -> Point {
    Point::new(p.x + dx.round() as Nm, p.y + dy.round() as Nm)
}

pub(crate) fn unit((x, y): (f64, f64)) -> (f64, f64) {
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

/// The flags of the extension value that the node cannot carry: `A` angular, `r` reflex (angular
/// only), `D` diameter.
fn flags(d: &Dimension) -> String {
    match d.kind {
        DimKind::Angular if d.reflex => "Ar".to_owned(),
        DimKind::Angular => "A".to_owned(),
        DimKind::Diameter => "D".to_owned(),
        _ => String::new(),
    }
}

/// Writes the anchors of every dimension into the `kicad_pcb` node `root` as extension
/// properties, `dim.<uuid> = "<a>|<b>"` (or `"<a>|<b>|<c>|<flags>"` for the kinds that need a
/// third anchor or a flag), and removes those of dimensions that are gone. A dimension with no
/// anchor gets no property.
pub fn write(b: &Board, root: &mut Sexpr) -> Result<(), ExtError> {
    let mut wanted = Vec::new();
    for d in b.dimensions.iter() {
        let enc = |a: &Option<Anchor>| a.as_ref().map(Anchor::encode).unwrap_or_default();
        let (a, m, c) = (enc(&d.a), enc(&d.b), enc(&d.c));
        if a.is_empty() && m.is_empty() && c.is_empty() {
            continue;
        }
        let f = flags(d);
        let val = if c.is_empty() && f.is_empty() { format!("{a}|{m}") } else { format!("{a}|{m}|{c}|{f}") };
        let k = key(&d.uuid);
        ext::set(root, &k, &val)?;
        wanted.push(k);
    }
    for k in ext::keys(root) {
        if k.starts_with(KEY) && !wanted.contains(&k) {
            ext::remove(root, &k);
        }
    }
    Ok(())
}

/// Reads the anchors of the dimensions of `b` from the extension properties of `root`, and the
/// kind flags that the node does not carry. An entry that does not decode leaves that end
/// unanchored.
pub fn read(b: &mut Board, root: &Sexpr) {
    for d in b.dimensions.iter_mut() {
        let Some(s) = ext::get(root, &key(&d.uuid)) else { continue };
        let parts: Vec<&str> = s.split('|').collect();
        d.a = parts.first().and_then(|p| Anchor::decode(p));
        d.b = parts.get(1).and_then(|p| Anchor::decode(p));
        d.c = parts.get(2).and_then(|p| Anchor::decode(p));
        let f = parts.get(3).copied().unwrap_or("");
        if f.contains('A') {
            d.kind = DimKind::Angular;
            d.reflex = f.contains('r');
        } else if f.contains('D') {
            d.kind = DimKind::Diameter;
        }
    }
    refresh_all(b);
}
