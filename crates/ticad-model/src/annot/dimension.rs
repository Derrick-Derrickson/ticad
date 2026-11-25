//! Linear dimensions: aligned, horizontal and vertical, each measured between two anchors; and
//! ordinate dimensions, the signed distance of a feature from a datum along one axis.
//!
//! A baseline dimension is a dimension whose first anchor is the datum shared with its sibling
//! dimensions: moving the datum moves every one of them. The measured value is the integer
//! nanometre distance (for an aligned dimension, the floor of the exact length). The layout is
//! drawn with rounded coordinates; the value never comes from the layout.
//!
//! The KiCad node is `(dimension (type aligned|orthogonal) (layer ..) (uuid ..) (pts ..)
//! (height ..) [(orientation 0|1)] (format ..) (style ..))`. An ordinate has no KiCad kind of its own,
//! so it is written as an orthogonal node (orientation 0 for X, 1 for Y), and the extension key
//! `ticad:dim.ord.<uuid>` (`x` or `y`) says which ordinate it is. The anchors are not in the node:
//! KiCad has no place for them, so they go to the board's extension properties (see [`write`] and
//! [`read`]). Leader nodes are read by [`crate::annot::leader`].
//!
//! KiCad does have places for part of the style: the `format` block (prefix, suffix, units,
//! precision) and the `style` block (arrow length, extension offset, text kept aligned). Those
//! fields are written from the dimension's style and read back on load, so a board opened in
//! KiCad shows the ticad style. Where an extension property holds the style, it wins on load.
//! Tolerances, second units and tick arrows have no KiCad field and stay in the extension
//! properties. Text size is not written here (it belongs to the dimension's text).

use crate::annot::anchor::Anchor;
use crate::annot::dimstyle::{ArrowKind, DimStyle, TextOrientation};
use crate::board::Board;
use crate::ext::{self, ExtError};
use crate::layer::LayerId;
use crate::numeric::LengthUnit;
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
            DimKind::Horizontal | DimKind::OrdinateX => {
                let y = p.y + self.height;
                (Point::new(p.x, y), Point::new(q.x, y))
            }
            DimKind::Vertical | DimKind::OrdinateY => {
                let x = p.x + self.height;
                (Point::new(x, p.y), Point::new(x, q.y))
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
        v.push(format_node(&self.style));
        v.push(style_node(&self.style));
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
            style: native_style(e),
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
    for fresh in [format_node(st), style_node(st)] {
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
        st.suffix = f.child_str("suffix").unwrap_or("").to_owned();
        st.unit = match f.child_f64("units") {
            Some(u) if u == 0.0 => LengthUnit::In,
            Some(u) if u == 1.0 => LengthUnit::Mil,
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

/// Writes the anchors of every dimension into the `kicad_pcb` node `root` as extension
/// properties, `dim.<uuid> = "<a>|<b>"`, and the styles that differ from the default as
/// `dimstyle.<uuid>` and the board defaults as `dimstyle.default`. Entries of dimensions that are
/// gone are removed. A dimension with no anchor gets no anchor property.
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
        if !(a.is_empty() && c.is_empty()) {
            let k = key(&d.uuid);
            ext::set(root, &k, &format!("{a}|{c}"))?;
            wanted.push(k);
        }
        if d.style != kicad_fields_only(&d.style) {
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
    for d in b.dimensions.iter_mut() {
        match ext::get(root, &ord_key(&d.uuid)).as_deref() {
            Some("x") => d.kind = DimKind::OrdinateX,
            Some("y") => d.kind = DimKind::OrdinateY,
            _ => {}
        }
    }
    refresh_all(b);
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
