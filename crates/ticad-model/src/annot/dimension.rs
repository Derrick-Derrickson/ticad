//! Dimensions: linear (aligned, horizontal, vertical), ordinate, angular, radius, diameter and
//! centre mark, each anchored to board geometry. An ordinate is the signed distance of a feature
//! from a datum along one axis.
//!
//! A baseline dimension is a dimension whose first anchor is the datum shared with its sibling
//! dimensions: moving the datum moves every one of them. The measured value is the integer
//! nanometre distance (for an aligned dimension, the floor of the exact length); an angular
//! dimension measures in micro-degrees. The layout is drawn with rounded coordinates; the value
//! never comes from the layout. The angular, radius, diameter and centre-mark kinds are laid out
//! in [`crate::annot::dim_round`].
//!
//! The KiCad node is `(dimension (type aligned|orthogonal|radial|center) (layer ..) (uuid ..)
//! (pts ..) (height ..) [(orientation 0|1)] (format ..) (style ..))`, with exactly two `pts` in
//! every case. The anchors are not in the node: KiCad has no place for them, so they go to the
//! board's extension properties (see [`write`] and [`read`]). The kinds KiCad has no type for are
//! written as follows, and their extension property carries the rest:
//!
//! - an angular dimension is `aligned`: `pts` are the end of the first ray and the apex, and the
//!   third anchor with its last point is in the extension property;
//! - an ordinate is `orthogonal` (orientation 0 for X, 1 for Y), and the extension key
//!   `ticad:dim.ord.<uuid>` (`x` or `y`) says which ordinate it is;
//! - a diameter is `radial` with the prefix `∅`, which is how KiCad marks one (a radius is `radial`
//!   with the prefix `R`; a style prefix replaces the mark);
//! - a centre mark is `center`: `pts` are the centre and the end of one arm, so the arm length is
//!   the distance between them (KiCad ignores `height`).
//!
//! On reading, a `radial` node with a `∅` prefix is a diameter, and a `center` node's arm length
//! is taken from its `pts`. Leader nodes are read by [`crate::annot::leader`].
//!
//! KiCad does have places for part of the style: the `format` block (prefix, suffix, units,
//! precision) and the `style` block (arrow length, extension offset, text kept aligned). Those
//! fields are written from the dimension's style and read back on load, so a board opened in
//! KiCad shows the ticad style. Where an extension property holds the style, it wins on load.
//! Tolerances, second units and tick arrows have no KiCad field and stay in the extension
//! properties. Text size is not written here (it belongs to the dimension's text).

use crate::annot::anchor::Anchor;
use crate::annot::dim_round;
use crate::annot::dimstyle::{parse_tolerance, tolerance_text, ArrowKind, DimStyle, TextOrientation};
use crate::board::Board;
use crate::ext::{self, ExtError};
use crate::item::ItemKind;
use crate::layer::LayerId;
use crate::numeric::LengthUnit;
use crate::reflect::{Property, Reflect, Unit, Value, ValueError, ValueType};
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
    /// Ordinate along X: the signed x of the second anchor from the datum (the first anchor).
    /// Drawn as a horizontal line at `height` from the datum's y, with one arrow at the feature.
    OrdinateX,
    /// Ordinate along Y: the signed y of the second anchor from the datum. Drawn as a vertical
    /// line at `height` from the datum's x, with one arrow at the feature.
    OrdinateY,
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
            c: None,
            reflex: false,
            height: 0,
            last: [Point::ZERO; 2],
            last_c: Point::ZERO,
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
    /// A linear dimension between two anchors, not yet refreshed (call [`Dimension::refresh`]).
    pub fn new(uuid: &str, kind: DimKind, a: Anchor, b: Anchor, height: Nm) -> Dimension {
        Dimension { uuid: uuid.to_owned(), kind, a: Some(a), b: Some(b), height, ..Default::default() }
    }

    /// A dimension that takes the board's default styles (T1.118), not yet refreshed.
    pub fn new_in(board: &Board, uuid: &str, kind: DimKind, a: Anchor, b: Anchor, height: Nm) -> Dimension {
        Dimension { style: board.dim_defaults.clone(), ..Dimension::new(uuid, kind, a, b, height) }
    }

    /// An angular dimension between the rays `a`–`apex` and `apex`–`c`, not yet refreshed. Both
    /// rays must start at the apex; two edges that meet only at an extended intersection cannot be
    /// measured (see [`crate::annot::dim_round`]).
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

    /// A radial kind (see [`Dimension::radial`]) that takes the board's default styles (T1.118),
    /// not yet refreshed.
    pub fn radial_in(board: &Board, uuid: &str, kind: DimKind, centre: Anchor, rim: Option<Anchor>, height: Nm) -> Dimension {
        Dimension { style: board.dim_defaults.clone(), ..Dimension::radial(uuid, kind, centre, rim, height) }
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
            return DimLayout { anchored, text_size: self.style.text_size, text_horizontal: self.style.text_orientation == TextOrientation::Horizontal, ..dim_round::angular_layout(pts, self.height, self.reflex, self.style.arrow_size as f64) };
        }
        if !matches!(self.kind, DimKind::Aligned | DimKind::Horizontal | DimKind::Vertical | DimKind::OrdinateX | DimKind::OrdinateY) {
            return DimLayout { anchored, text_size: self.style.text_size, text_horizontal: self.style.text_orientation == TextOrientation::Horizontal, ..dim_round::radial_layout(self.kind, pts, self.height, self.style.arrow_size as f64) };
        }
        let [p, q, _] = pts;
        let h = self.height as f64;
        // Dimension-line ends, after the offset from the measured line.
        let (p2, q2) = match self.kind {
            DimKind::Horizontal | DimKind::OrdinateX => {
                // KiCad's orthogonal rule (PCB_DIM_ORTHOGONAL::updateGeometry): the crossbar sits at
                // the first anchor's coordinate plus `height` on the perpendicular axis, so the two
                // anchors need not share it.
                let y = p.y + self.height;
                (Point::new(p.x, y), Point::new(q.x, y))
            }
            DimKind::Vertical | DimKind::OrdinateY => {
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
        let st = &self.style;
        let ordinate = ordinate_axis(self.kind).is_some();
        let mut lines = Vec::new();
        // An ordinate has no extension line at its datum: the datum is the origin of the value.
        for (m, d) in if ordinate { vec![(q, q2)] } else { vec![(p, p2), (q, q2)] } {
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
                    if !ordinate {
                        lines.extend(arrowhead(p2, (ux, uy), len));
                    }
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

    /// The KiCad dimension node, with the last known anchor points as its two `pts` (see the
    /// module documentation for the kinds KiCad has no type for).
    pub fn to_node(&self) -> Sexpr {
        let (ty, orientation) = match self.kind {
            DimKind::Aligned | DimKind::Angular => ("aligned", None),
            DimKind::Horizontal | DimKind::OrdinateX => ("orthogonal", Some("0")),
            DimKind::Vertical | DimKind::OrdinateY => ("orthogonal", Some("1")),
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
        let mut format = format_node(&self.node_style());
        if self.kind == DimKind::CentreMark {
            // A centre mark has no value text, so no prefix.
            if let Some(items) = format.as_list_mut() {
                items.retain(|c| !c.is("prefix"));
            }
        }
        v.push(format);
        v.push(style_node(&self.style));
        Sexpr::list(v)
    }

    /// The two `pts` of the node. A centre mark's are its centre and the end of its arm to the
    /// right, so that the arm length is their distance.
    fn pts_for_node(&self) -> [Point; 2] {
        match self.kind {
            DimKind::CentreMark => {
                let c = self.last[0];
                [c, Point::new(c.x + dim_round::arm_length(self.height), c.y)]
            }
            _ => self.last,
        }
    }

    /// The style as the node's `format` block says it: a radius or diameter with no style prefix
    /// carries its kind's mark (`R`, `∅`).
    fn node_style(&self) -> DimStyle {
        let mut st = self.style.clone();
        if st.prefix.is_empty()
            && let Some(m) = prefix_for(self.kind) {
                st.prefix = m.to_owned();
            }
        st
    }

    /// Reads a `dimension` node of an aligned, orthogonal, radial or centre kind. None for other
    /// dimension kinds (a leader, which [`crate::annot::Leader::from_node`] reads). An ordinate
    /// reads as an orthogonal one here; [`read`] makes it an ordinate. The anchors are not read here.
    pub fn from_node(e: &Sexpr) -> Option<Dimension> {
        if !e.is("dimension") {
            return None;
        }
        let prefix = e.child("format").and_then(|f| f.child("prefix")).and_then(|p| p.arg(0)).and_then(Sexpr::as_str).unwrap_or("");
        let kind = match e.child("type")?.arg(0)?.as_str()? {
            "aligned" => DimKind::Aligned,
            "radial" if prefix.contains(DIAMETER_MARK) => DimKind::Diameter,
            "radial" => DimKind::Radius,
            "center" => DimKind::CentreMark,
            "orthogonal" => match e.child("orientation").and_then(|o| o.arg(0)).and_then(Sexpr::as_f64) {
                Some(0.0) => DimKind::Horizontal,
                Some(1.0) => DimKind::Vertical,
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
        // A centre mark's arm is the distance from its centre to the end of its arm (KiCad ignores
        // `height`); the other kinds keep the stored height.
        let height = match kind {
            DimKind::CentreMark => value(DimKind::Aligned, last[0], last[1]),
            _ => e.child("height").and_then(|h| h.arg(0)).and_then(Sexpr::as_f64).map(mm_f64).unwrap_or(0),
        };
        Some(Dimension {
            uuid: e.child_str("uuid").unwrap_or("").to_owned(),
            kind,
            layer,
            height,
            last,
            style: native_style(e),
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

/// Measured value of a kind between two points, in nm; for a radial kind, the straight distance.
/// Ordinates are signed, from `p` (the datum) to `q`.
pub(crate) fn value(kind: DimKind, p: Point, q: Point) -> Nm {
    let (dx, dy) = ((q.x - p.x) as i128, (q.y - p.y) as i128);
    match kind {
        DimKind::Horizontal => dx.unsigned_abs() as Nm,
        DimKind::Vertical => dy.unsigned_abs() as Nm,
        DimKind::OrdinateX => dx as Nm,
        DimKind::OrdinateY => dy as Nm,
        _ => isqrt(dx * dx + dy * dy) as Nm,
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
pub(crate) fn arrowhead(tip: Point, (ux, uy): (f64, f64), len: f64) -> [(Point, Point); 2] {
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

/// KiCad's unit codes in a `format` block: 0 inches, 1 mils, 2 millimetres. Automatic (3) and
/// micrometres have no code here.
fn kicad_units(u: LengthUnit) -> Option<f64> {
    match u {
        LengthUnit::In => Some(0.0),
        LengthUnit::Mil => Some(1.0),
        LengthUnit::Mm => Some(2.0),
        LengthUnit::Um => None,
    }
}

/// The most decimals KiCad's precision takes as a plain count (its values 6-9 are unit-scaled
/// modes, read here as 2-5 decimals).
const KICAD_MAX_PRECISION: u32 = 5;

/// The `format` block of a dimension: prefix, suffix, units and precision (the last two omitted
/// when the style has no such value).
fn format_node(st: &DimStyle) -> Sexpr {
    let mut v = vec![
        Sexpr::atom("format"),
        node("prefix", vec![Sexpr::string(st.prefix.clone())]),
        node("suffix", vec![Sexpr::string(st.suffix.clone())]),
    ];
    if let Some(u) = kicad_units(st.unit) {
        v.push(node("units", vec![num_f64(u)]));
    }
    if let Some(p) = st.precision {
        v.push(node("precision", vec![num_f64(f64::from(p.min(KICAD_MAX_PRECISION)))]));
    }
    Sexpr::list(v)
}

/// The `style` block of a dimension: arrow length, extension offset and whether the text is kept
/// aligned with the dimension line.
fn style_node(st: &DimStyle) -> Sexpr {
    Sexpr::list(vec![
        Sexpr::atom("style"),
        node("arrow_length", vec![num(st.arrow_size)]),
        node("extension_offset", vec![num(st.ext_offset)]),
        node("keep_text_aligned", vec![Sexpr::atom(if st.text_orientation == TextOrientation::Aligned { "yes" } else { "no" })]),
    ])
}

/// Brings the `format` and `style` blocks of a loaded dimension node into line with the style
/// `st` a dimension shows, so KiCad shows the ticad style. A node is left alone when it already
/// says `st` (a dimension read from KiCad keeps KiCad's own values, such as an automatic unit),
/// (a default style on a node without blocks included). KiCad's own children of the blocks stay; a
/// field `st` does not give (a unit micrometres has no KiCad code) is removed.
pub fn patch_style(orig: &Sexpr, st: &DimStyle) -> Sexpr {
    /// The children of the two blocks that this model writes.
    const OWNED: [&str; 7] = ["prefix", "suffix", "units", "precision", "arrow_length", "extension_offset", "keep_text_aligned"];
    if native_style(orig) == *st {
        return orig.clone();
    }
    let mut n = orig.clone();
    let mut node_st = st.clone();
    if node_st.prefix.is_empty()
        && let Some(m) = loaded_mark(orig) {
            node_st.prefix = m.to_owned();
        }
    for fresh in [format_node(&node_st), style_node(st)] {
        let Some(parent) = fresh.head().map(str::to_owned) else { continue };
        match n.child_mut(&parent) {
            Some(block) => merge_owned(block, &fresh, &OWNED),
            None => {
                if let Some(items) = n.as_list_mut() {
                    items.push(fresh);
                }
            }
        }
    }
    n
}

/// The mark (`R` or `∅`) a loaded radial node carries as its prefix.
fn loaded_mark(n: &Sexpr) -> Option<&'static str> {
    if n.child("type").and_then(|t| t.arg(0)).and_then(Sexpr::as_str) != Some("radial") {
        return None;
    }
    let p = n.child("format").and_then(|f| f.child_str("prefix")).unwrap_or("");
    if p.contains(DIAMETER_MARK) {
        Some("∅")
    } else if p.starts_with('R') || p.is_empty() {
        Some("R")
    } else {
        None
    }
}

/// Sets, adds or removes the `owned` children of `block` so that they match `fresh`; the other
/// children stay.
fn merge_owned(block: &mut Sexpr, fresh: &Sexpr, owned: &[&str]) {
    let Some(items) = block.as_list_mut() else { return };
    for name in owned {
        match (fresh.child(name), items.iter().position(|c| c.is(name))) {
            (Some(v), Some(i)) => {
                if items[i] != *v {
                    items[i] = v.clone();
                }
            }
            (Some(v), None) => items.push(v.clone()),
            (None, Some(i)) => {
                items.remove(i);
            }
            (None, None) => {}
        }
    }
}

/// The style that the KiCad `format` and `style` blocks of `st` read back as. A style equal to
/// it needs no extension property: KiCad's fields hold all of it. Anything else (tolerances, a
/// second unit, tick arrows, text size, a micrometre unit) is kept in the extension property.
fn kicad_fields_only(st: &DimStyle) -> DimStyle {
    native_style(&Sexpr::list(vec![Sexpr::atom("dimension"), format_node(st), style_node(st)]))
}

/// The style a dimension node's `format` and `style` blocks give. Anything missing keeps the
/// default; an automatic unit reads as millimetres, the board's own unit.
fn native_style(e: &Sexpr) -> DimStyle {
    let mut st = DimStyle::default();
    if let Some(f) = e.child("format") {
        st.prefix = f.child_str("prefix").unwrap_or("").to_owned();
        // A radial node's own mark is the kind's, not a style prefix.
        if e.child("type").and_then(|t| t.arg(0)).and_then(Sexpr::as_str) == Some("radial") && (st.prefix == "R" || st.prefix == "∅") {
            st.prefix.clear();
        }
        st.suffix = f.child_str("suffix").unwrap_or("").to_owned();
        st.unit = match f.child_f64("units") {
            Some(0.0) => LengthUnit::In,
            Some(1.0) => LengthUnit::Mil,
            _ => LengthUnit::Mm,
        };
        st.precision = f.child_f64("precision").map(|p| {
            let p = p.round().clamp(0.0, 9.0) as u32;
            if p > KICAD_MAX_PRECISION { p - 4 } else { p }
        });
    }
    if let Some(s) = e.child("style") {
        if let Some(a) = s.child_f64("arrow_length") {
            st.arrow_size = mm_f64(a);
        }
        if let Some(o) = s.child_f64("extension_offset") {
            st.ext_offset = mm_f64(o);
        }
        if s.child_str("keep_text_aligned") == Some("no") {
            st.text_orientation = TextOrientation::Horizontal;
        }
    }
    st
}

fn node(name: &str, args: Vec<Sexpr>) -> Sexpr {
    let mut v = vec![Sexpr::atom(name)];
    v.extend(args);
    Sexpr::list(v)
}

fn num(nm: Nm) -> Sexpr {
    Sexpr::atom(fmt_mm(nm))
}

/// The KiCad radial prefix that marks a diameter.
const DIAMETER_MARK: char = '∅';

/// The prefix a radial node carries: `R` for a radius, the diameter mark for a diameter.
fn prefix_for(kind: DimKind) -> Option<&'static str> {
    match kind {
        DimKind::Radius => Some("R"),
        DimKind::Diameter => Some("∅"),
        _ => None,
    }
}

fn num_f64(x: f64) -> Sexpr {
    Sexpr::atom(format!("{x}"))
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

/// Extension-property key of the ordinate axis (`ticad:dim.ord.<uuid>` = `x` or `y`). KiCad
/// has no ordinate dimension, so the node is written as an orthogonal one and this key says
/// which ordinate it is.
fn ord_key(uuid: &str) -> String {
    format!("{KEY}ord.{uuid}")
}

/// `x,y` in nm, the text of a point in an extension value.
fn encode_point(p: Point) -> String {
    format!("{},{}", p.x, p.y)
}

fn decode_point(s: &str) -> Option<Point> {
    let (x, y) = s.split_once(',')?;
    Some(Point::new(x.parse::<Nm>().ok()?, y.parse::<Nm>().ok()?))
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
/// properties, `dim.<uuid> = "<a>|<b>"` (or `"<a>|<b>|<c>|<flags>|<last c>"` for the kinds that need
/// a third anchor or a flag; the last point of the third anchor is kept only for an angular
/// dimension), the styles that differ from the default as `dimstyle.<uuid>` and the board defaults
/// as `dimstyle.default`. Entries of dimensions that are gone are removed. A dimension with no
/// anchor gets no anchor property.
pub fn write(b: &Board, root: &mut Sexpr) -> Result<(), ExtError> {
    write_with_defaults(b, root, true)
}

/// Like [`write`], but only writes `dimstyle.default` when `write_defaults` is true.
pub fn write_with_defaults(b: &Board, root: &mut Sexpr, write_defaults: bool) -> Result<(), ExtError> {
    let mut wanted = Vec::new();
    for d in b.dimensions.iter() {
        if let Some(axis) = ordinate_axis(d.kind) {
            let k = ord_key(&d.uuid);
            ext::set(root, &k, axis)?;
            wanted.push(k);
        }
        let enc = |a: &Option<Anchor>| a.as_ref().map(Anchor::encode).unwrap_or_default();
        let (a, m, c) = (enc(&d.a), enc(&d.b), enc(&d.c));
        if !(a.is_empty() && m.is_empty() && c.is_empty()) {
            let f = flags(d);
            let last_c = if d.kind == DimKind::Angular { encode_point(d.anchored_points(b).map_or(d.last_c, |p| p[2])) } else { String::new() };
            let val = if c.is_empty() && f.is_empty() && last_c.is_empty() {
                format!("{a}|{m}")
            } else {
                format!("{a}|{m}|{c}|{f}|{last_c}")
            };
            let k = key(&d.uuid);
            ext::set(root, &k, &val)?;
            wanted.push(k);
        }
        if d.style != kicad_fields_only(&d.style) {
            let k = style_key(&d.uuid);
            ext::set_value(root, &k, &d.style.to_value())?;
            wanted.push(k);
        }
    }
    if write_defaults {
        if b.dim_defaults != DimStyle::default() {
            ext::set_value(root, DEFAULTS_KEY, &b.dim_defaults.to_value())?;
            wanted.push(DEFAULTS_KEY.to_owned());
        }
    } else if ext::get_value(root, DEFAULTS_KEY).is_some() {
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
/// extension properties of `root`, and the kind flags that the node does not carry. An anchor
/// entry that does not decode leaves that end unanchored; a style entry that does not decode
/// leaves the default style.
pub fn read(b: &mut Board, root: &Sexpr) {
    for d in b.dimensions.iter_mut() {
        if let Some(s) = ext::get(root, &key(&d.uuid)) {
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
            if let Some(p) = parts.get(4).and_then(|p| decode_point(p)) {
                d.last_c = p;
            }
        }
        if let Some(st) = ext::get_value(root, &style_key(&d.uuid)).and_then(|v| DimStyle::from_value(&v)) {
            d.style = st;
        }
    }
    if let Some(st) = ext::get_value(root, DEFAULTS_KEY).and_then(|v| DimStyle::from_value(&v)) {
        b.dim_defaults = st;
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

/// The kind names of the `Kind` property, as the object commands spell them.
const KIND_NAMES: [(DimKind, &str); 9] = [
    (DimKind::Aligned, "aligned"),
    (DimKind::Horizontal, "horizontal"),
    (DimKind::Vertical, "vertical"),
    (DimKind::OrdinateX, "ordinate_x"),
    (DimKind::OrdinateY, "ordinate_y"),
    (DimKind::Angular, "angular"),
    (DimKind::Radius, "radius"),
    (DimKind::Diameter, "diameter"),
    (DimKind::CentreMark, "centre_mark"),
];

fn kind_name(k: DimKind) -> &'static str {
    KIND_NAMES.iter().find(|(x, _)| *x == k).map_or("", |(_, n)| n)
}

/// The name of a dimension length unit: `mm`, `mil`, `in` or `um`.
pub fn unit_name(u: LengthUnit) -> &'static str {
    match u {
        LengthUnit::Mm => "mm",
        LengthUnit::Mil => "mil",
        LengthUnit::In => "in",
        LengthUnit::Um => "um",
    }
}

/// The unit a name stands for (see [`unit_name`]).
pub fn unit_from_name(s: &str) -> Option<LengthUnit> {
    Some(match s {
        "mm" => LengthUnit::Mm,
        "mil" => LengthUnit::Mil,
        "in" => LengthUnit::In,
        "um" => LengthUnit::Um,
        _ => return None,
    })
}

/// A precision as the integer the properties show: decimals, or -1 for the default.
pub fn precision_int(p: Option<u32>) -> i64 {
    p.map_or(-1, i64::from)
}

/// The precision an integer names (see [`precision_int`]); None when it is out of range.
pub fn precision_from_int(n: i64) -> Option<Option<u32>> {
    match n {
        -1 => Some(None),
        0..=8 => Some(Some(n as u32)),
        _ => None,
    }
}

fn anchor_text(a: &Option<Anchor>) -> String {
    a.as_ref().map(Anchor::encode).unwrap_or_default()
}

/// An anchor from its text (see [`Anchor::encode`]); empty or `-` is no anchor.
fn anchor_parse(property: &'static str, s: &str) -> Result<Option<Anchor>, ValueError> {
    if s.is_empty() || s == "-" {
        return Ok(None);
    }
    Anchor::decode(s).map(Some).ok_or_else(|| ValueError::Invalid { property, got: s.to_owned() })
}

fn wrong(property: &'static str, expected: ValueType) -> ValueError {
    ValueError::Type { property, expected }
}

impl Reflect for Dimension {
    const KIND: ItemKind = ItemKind::Dimension;
    fn properties() -> &'static [Property<Dimension>] {
        static P: [Property<Dimension>; 11] = [
            Property {
                name: "Kind",
                ty: ValueType::Str,
                unit: Unit::None,
                get: |t| Value::Str(kind_name(t.kind).to_owned()),
                set: Some(|t, v| {
                    let Value::Str(s) = v else { return Err(wrong("Kind", ValueType::Str)) };
                    t.kind = KIND_NAMES
                        .iter()
                        .find(|(_, n)| *n == s)
                        .map(|(k, _)| *k)
                        .ok_or_else(|| ValueError::Invalid { property: "Kind", got: s.clone() })?;
                    Ok(())
                }),
            },
            Property {
                name: "Anchor_A",
                ty: ValueType::Str,
                unit: Unit::None,
                get: |t| Value::Str(anchor_text(&t.a)),
                set: Some(|t, v| {
                    let Value::Str(s) = v else { return Err(wrong("Anchor_A", ValueType::Str)) };
                    t.a = anchor_parse("Anchor_A", &s)?;
                    Ok(())
                }),
            },
            Property {
                name: "Anchor_B",
                ty: ValueType::Str,
                unit: Unit::None,
                get: |t| Value::Str(anchor_text(&t.b)),
                set: Some(|t, v| {
                    let Value::Str(s) = v else { return Err(wrong("Anchor_B", ValueType::Str)) };
                    t.b = anchor_parse("Anchor_B", &s)?;
                    Ok(())
                }),
            },
            Property {
                name: "Anchor_C",
                ty: ValueType::Str,
                unit: Unit::None,
                get: |t| Value::Str(anchor_text(&t.c)),
                set: Some(|t, v| {
                    let Value::Str(s) = v else { return Err(wrong("Anchor_C", ValueType::Str)) };
                    t.c = anchor_parse("Anchor_C", &s)?;
                    Ok(())
                }),
            },
            Property {
                name: "Reflex",
                ty: ValueType::Bool,
                unit: Unit::None,
                get: |t| Value::Bool(t.reflex),
                set: Some(|t, v| match v {
                    Value::Bool(x) => {
                        t.reflex = x;
                        Ok(())
                    }
                    _ => Err(wrong("Reflex", ValueType::Bool)),
                }),
            },
            Property {
                name: "Height",
                ty: ValueType::Length,
                unit: Unit::Length,
                get: |t| Value::Length(t.height),
                set: Some(|t, v| match v {
                    Value::Length(x) => {
                        t.height = x;
                        Ok(())
                    }
                    _ => Err(wrong("Height", ValueType::Length)),
                }),
            },
            // The value's units, precision, prefix and suffix (REQ_OUT_103). Units are mm, mil,
            // in or um; precision is a count of decimals (0 to 8), or -1 for the default.
            Property {
                name: "Unit",
                ty: ValueType::Str,
                unit: Unit::None,
                get: |t| Value::Str(unit_name(t.style.unit).to_owned()),
                set: Some(|t, v| {
                    let Value::Str(s) = v else { return Err(wrong("Unit", ValueType::Str)) };
                    t.style.unit = unit_from_name(&s).ok_or(ValueError::Invalid { property: "Unit", got: s })?;
                    Ok(())
                }),
            },
            Property {
                name: "Precision",
                ty: ValueType::Int,
                unit: Unit::None,
                get: |t| Value::Int(precision_int(t.style.precision)),
                set: Some(|t, v| {
                    let Value::Int(n) = v else { return Err(wrong("Precision", ValueType::Int)) };
                    t.style.precision = precision_from_int(n).ok_or(ValueError::Invalid { property: "Precision", got: n.to_string() })?;
                    Ok(())
                }),
            },
            Property {
                name: "Prefix",
                ty: ValueType::Str,
                unit: Unit::None,
                get: |t| Value::Str(t.style.prefix.clone()),
                set: Some(|t, v| match v {
                    Value::Str(s) => {
                        t.style.prefix = s;
                        Ok(())
                    }
                    _ => Err(wrong("Prefix", ValueType::Str)),
                }),
            },
            Property {
                name: "Suffix",
                ty: ValueType::Str,
                unit: Unit::None,
                get: |t| Value::Str(t.style.suffix.clone()),
                set: Some(|t, v| match v {
                    Value::Str(s) => {
                        t.style.suffix = s;
                        Ok(())
                    }
                    _ => Err(wrong("Suffix", ValueType::Str)),
                }),
            },
            // The tolerance shown after the value (REQ_OUT_104): `none`, `±0.05` or `+0.1/-0`, in mm.
            Property {
                name: "Tolerance",
                ty: ValueType::Str,
                unit: Unit::None,
                get: |t| Value::Str(tolerance_text(t.style.tolerance)),
                set: Some(|t, v| {
                    let Value::Str(s) = v else { return Err(wrong("Tolerance", ValueType::Str)) };
                    t.style.tolerance = parse_tolerance(&s).ok_or(ValueError::Invalid { property: "Tolerance", got: s })?;
                    Ok(())
                }),
            },
        ];
        &P
    }
}

#[cfg(test)]
mod style_tests {
    use super::*;

    #[test]
    fn reset_to_default_rewrites_stale_kicad_blocks() {
        let src = r#"(dimension (format (units 0) (precision 4) (suffix "in")) (style (arrow_length 1.27)))"#;
        let orig = ticad_sexpr::parse(src).unwrap();
        let loaded = native_style(&orig);
        assert_eq!(loaded.unit, LengthUnit::In);
        assert_eq!(loaded.precision, Some(4));
        let patched = patch_style(&orig, &DimStyle::default());
        assert_eq!(native_style(&patched), DimStyle::default());
    }

    #[test]
    fn precision_enum_maps_to_decimals() {
        let n = ticad_sexpr::parse("(dimension (format (precision 7)))").unwrap();
        assert_eq!(native_style(&n).precision, Some(3));
        let st = DimStyle { precision: Some(8), ..DimStyle::default() };
        assert_eq!(format_node(&st).child_f64("precision"), Some(5.0));
    }
}
