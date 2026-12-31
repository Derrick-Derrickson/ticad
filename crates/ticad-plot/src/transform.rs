//! Plot scale, mirroring, scale corrections and line-width adjustment (ARCH_OUT_005): a
//! [`PlotHook`], so that every format gets them. Add it after the hooks that choose or restyle
//! elements.
//!
//! Positions are mapped in integer nanometres with factors in parts per billion, before a format
//! rounds anything.
//!
//! Shapes and strokes differ. Everything a pad or a via draws, every dot (a filled disc) and
//! every filled polygon with its outline is a shape: the plot scale and the corrections size it,
//! so that it is the corrected image of itself (a round or oval one becomes a filled polygon
//! when X and Y differ), and the width adjustment leaves it alone, whatever its form. Tracks,
//! lines, arcs, unfilled outlines and texts are strokes: their round pen follows the plot scale
//! only, and the width adjustment is added to it. The corrections move every point of a stroke
//! and size each text along and across its direction (the glyphs of an outline font keep their
//! proportions, so only their height is exact).

use crate::options::PlotHook;
use crate::plotter::{Element, Page, PlotLayer, Primitive};
use std::f64::consts::{FRAC_PI_2, FRAC_PI_4, PI, TAU};
use ticad_fab::framework::Settings;
use ticad_model::annot::{HAlign, TextItem, VAlign};
use ticad_model::font::{outline_for, FontDb, TextOutline};
use ticad_model::{Board, Nm, Point, Rect};
use ticad_render::ObjectClass;

/// Margin left on every side of a board fitted to the page.
pub const FIT_MARGIN: Nm = 10_000_000;
/// The narrowest stroke a width adjustment leaves.
pub const HAIRLINE: Nm = 10_000;
/// The smallest scale or correction factor.
pub const MIN_FACTOR: f64 = 0.001;
/// The largest scale or correction factor.
pub const MAX_FACTOR: f64 = 1000.0;
/// The largest width adjustment of an output definition, either way, in millimetres.
const MAX_ADJUST_MM: f64 = 100.0;

/// A factor of one, in parts per billion.
const ONE: i64 = 1_000_000_000;
/// The denominator of a scale times a correction.
const UNIT: i128 = ONE as i128 * ONE as i128;
/// How far a chord of a corrected arc may lie from it, in output nanometres.
const CHORD_ERROR: f64 = 1_000.0;

/// The size of the plot.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum PlotScale {
    #[default]
    OneToOne,
    /// As large as the drawing sheet's paper holds with [`FIT_MARGIN`] around it, centred.
    Fit,
    /// This many times 1:1, about the centre of the board.
    Custom(f64),
}

/// Left and right swapped about the vertical centreline of the board.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PlotMirror {
    #[default]
    Off,
    /// The whole drawing, texts with it.
    Mirrored,
    /// The drawing, with every text written forwards (and never upside down) where its mirror
    /// image would be.
    ReadableText,
}

/// The scale, mirroring, corrections and width adjustment of a plot. The default changes nothing.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlotTransform {
    scale: PlotScale,
    mirror: PlotMirror,
    /// X and Y, parts per billion.
    correction: (i64, i64),
    width_adjust: Nm,
}

impl Default for PlotTransform {
    fn default() -> Self {
        PlotTransform { scale: PlotScale::OneToOne, mirror: PlotMirror::Off, correction: (ONE, ONE), width_adjust: 0 }
    }
}

/// `factor` in parts per billion, if it is within range; `setting` is where it came from.
fn ppb(factor: f64, setting: &str) -> Result<i64, String> {
    if (MIN_FACTOR..=MAX_FACTOR).contains(&factor) {
        Ok((factor * ONE as f64).round() as i64)
    } else {
        Err(format!("setting `{setting}`: plot factor {factor} is not between {MIN_FACTOR} and {MAX_FACTOR}"))
    }
}

/// `v * factor / unit`, rounded half away from zero.
fn times(v: Nm, factor: i128, unit: i128) -> Nm {
    let n = i128::from(v) * factor;
    ((n + n.signum() * (unit / 2)) / unit) as Nm
}

/// Where one page's points go: `p` to `to + factor * (p - from)`, x negated when mirrored.
struct Map {
    from: Point,
    to: Point,
    /// Scale times correction, over [`UNIT`].
    x: i128,
    y: i128,
    /// The plot scale alone, parts per billion.
    scale: i64,
    mirrored: bool,
}

impl Map {
    fn point(&self, p: Point) -> Point {
        let x = times(p.x - self.from.x, self.x, UNIT);
        let y = times(p.y - self.from.y, self.y, UNIT);
        Point::new(if self.mirrored { self.to.x - x } else { self.to.x + x }, self.to.y + y)
    }

    /// A pen width: by the plot scale.
    fn length(&self, v: Nm) -> Nm {
        times(v, i128::from(self.scale), i128::from(ONE))
    }

    /// Whether X and Y are sized alike, so that round stays round.
    fn even(&self) -> bool {
        self.x == self.y
    }

    /// A width of a shape, when [`Map::even`]: by the plot scale and the correction.
    fn size(&self, v: Nm) -> Nm {
        times(v, self.x, UNIT)
    }

    /// The larger of the X and Y factors.
    fn factor(&self) -> f64 {
        self.x.max(self.y) as f64 / UNIT as f64
    }

    fn ring(&self, ring: &[Point]) -> Vec<Point> {
        ring.iter().map(|&p| self.point(p)).collect()
    }

    /// The image of the round-ended stroke from `a` to `b`, filled.
    fn capsule(&self, a: Point, b: Point, width: Nm) -> Primitive {
        let ring = self.ring(&capsule(a, b, width, self.factor()));
        Primitive::Polygon { rings: vec![ring], filled: true, width: 0 }
    }
}

/// Whether `class` is a pad or a via: everything it draws is part of its shape.
fn is_land(class: ObjectClass) -> bool {
    matches!(class, ObjectClass::Via | ObjectClass::PadFront | ObjectClass::PadBack | ObjectClass::PadThru)
}

impl PlotTransform {
    /// `correction` is the X and Y factors applied on top of the scale; `width_adjust` is added to
    /// every stroke width after scaling and may be negative. Pads, vias and filled shapes keep
    /// their size.
    pub fn new(scale: PlotScale, mirror: PlotMirror, correction: (f64, f64), width_adjust: Nm) -> Result<PlotTransform, String> {
        if let PlotScale::Custom(factor) = scale {
            ppb(factor, "scale")?;
        }
        let correction = (ppb(correction.0, "x_correction")?, ppb(correction.1, "y_correction")?);
        Ok(PlotTransform { scale, mirror, correction, width_adjust })
    }

    /// The options from the settings of an output definition: `scale` (`1:1`, `fit` or a
    /// factor), `mirror` (`off`, `mirrored` or `readable_text`), `x_correction` and
    /// `y_correction` (factors) and `width_adjust` (millimetres). Those left out change nothing.
    pub fn from_settings(settings: &Settings) -> Result<PlotTransform, String> {
        let scale = match settings.get("scale") {
            None => PlotScale::OneToOne,
            Some(value) => match (value.as_str(), settings.get_float("scale")) {
                (Some("1:1"), _) => PlotScale::OneToOne,
                (Some("fit"), _) => PlotScale::Fit,
                (_, Some(factor)) => PlotScale::Custom(factor),
                _ => return Err(format!("setting `scale`: plot scale {value} is not \"1:1\", \"fit\" or a factor")),
            },
        };
        let mirror = match settings.get_str("mirror") {
            None | Some("off") => PlotMirror::Off,
            Some("mirrored") => PlotMirror::Mirrored,
            Some("readable_text") => PlotMirror::ReadableText,
            Some(other) => return Err(format!("setting `mirror`: plot mirror `{other}` is not off, mirrored or readable_text")),
        };
        let correction = |key: &str| settings.get_float(key).unwrap_or(1.0);
        let adjust = settings.get_float("width_adjust").unwrap_or(0.0);
        if !(-MAX_ADJUST_MM..=MAX_ADJUST_MM).contains(&adjust) {
            return Err(format!("setting `width_adjust`: plot width adjustment {adjust} mm is not between -{MAX_ADJUST_MM} and {MAX_ADJUST_MM}"));
        }
        let adjust = (adjust * 1e6).round() as Nm;
        PlotTransform::new(scale, mirror, (correction("x_correction"), correction("y_correction")), adjust)
    }

    fn map(&self, page: &Page) -> Map {
        let b = page.bbox;
        let from = if b.is_empty() { Point::ZERO } else { Point::new((b.min.x + b.max.x) / 2, (b.min.y + b.max.y) / 2) };
        let (to, scale) = match self.scale {
            PlotScale::OneToOne => (from, ONE),
            PlotScale::Custom(factor) => (from, ppb(factor, "scale").expect("checked by new")),
            PlotScale::Fit => {
                let (w, h) = page.sheet.effective_size();
                // A sheet too small for the margins is filled.
                let room = |side: Nm| if side > 2 * FIT_MARGIN { side - 2 * FIT_MARGIN } else { side };
                let factor = |side: Nm, size: Nm| (size > 0).then(|| i128::from(room(side)) * i128::from(ONE) / i128::from(size));
                let fit = if b.is_empty() {
                    None
                } else {
                    [factor(w, b.width()), factor(h, b.height())].into_iter().flatten().min()
                };
                let limit = |f: f64| (f * ONE as f64) as i128;
                let fit = fit.map_or(ONE, |f| f.clamp(limit(MIN_FACTOR), limit(MAX_FACTOR)) as i64);
                (Point::new(w / 2, h / 2), fit)
            }
        };
        Map {
            from,
            to,
            x: i128::from(scale) * i128::from(self.correction.0),
            y: i128::from(scale) * i128::from(self.correction.1),
            scale,
            mirrored: self.mirror != PlotMirror::Off,
        }
    }

    /// The width of a stroke that was `width` wide.
    fn stroke(&self, map: &Map, width: Nm) -> Nm {
        self.adjusted(map.length(width))
    }

    fn adjusted(&self, width: Nm) -> Nm {
        if self.width_adjust == 0 {
            width
        } else {
            width.saturating_add(self.width_adjust).max(HAIRLINE)
        }
    }

    fn shape(&self, map: &Map, class: ObjectClass, shape: Primitive, push: &mut impl FnMut(Primitive)) {
        let land = is_land(class);
        match shape {
            // A pad, a via or a dot.
            Primitive::Line { a, b, width } if land || a == b => {
                if map.even() || width == 0 {
                    push(Primitive::Line { a: map.point(a), b: map.point(b), width: map.size(width) });
                } else {
                    push(map.capsule(a, b, width));
                }
            }
            Primitive::Line { a, b, width } => {
                push(Primitive::Line { a: map.point(a), b: map.point(b), width: self.stroke(map, width) });
            }
            Primitive::Arc { start, mid, end, width } => {
                if map.even() {
                    let width = if land { map.size(width) } else { self.stroke(map, width) };
                    push(Primitive::Arc { start: map.point(start), mid: map.point(mid), end: map.point(end), width });
                } else {
                    // Unequal corrections make it part of an ellipse, which three points cannot say.
                    for w in chords(start, mid, end, map.factor()).windows(2) {
                        push(if land && width > 0 {
                            map.capsule(w[0], w[1], width)
                        } else {
                            Primitive::Line { a: map.point(w[0]), b: map.point(w[1]), width: self.stroke(map, width) }
                        });
                    }
                }
            }
            Primitive::Polygon { rings, filled, width } => {
                let mapped = rings.iter().map(|r| map.ring(r)).collect();
                if !(filled || land) {
                    push(Primitive::Polygon { rings: mapped, filled, width: self.stroke(map, width) });
                } else if map.even() || width == 0 {
                    push(Primitive::Polygon { rings: mapped, filled, width: map.size(width) });
                } else {
                    // No round pen draws a corrected outline: fill each side's image.
                    if filled {
                        push(Primitive::Polygon { rings: mapped, filled, width: 0 });
                    }
                    for ring in &rings {
                        for (&a, &b) in ring.iter().zip(ring.iter().cycle().skip(1)) {
                            push(map.capsule(a, b, width));
                        }
                    }
                }
            }
            Primitive::Text(text) => self.text(map, &text, push),
        }
    }

    /// The text as a plain text (no box: its frame is drawn by lines of its own) placed, turned
    /// and sized so that it draws the mapped strokes.
    fn text(&self, map: &Map, t: &TextItem, push: &mut impl FnMut(Primitive)) {
        // Asked only of a text that names a font, so that others never scan the system's fonts.
        let outline = t.font.is_some() && matches!(outline_for(FontDb::system(), t, Point::ZERO, 0.0), TextOutline::Outline(_));
        let (anchor, mut degrees) = t.placement(Point::ZERO, 0.0);
        let mut out = t.clone();
        // An outline font is placed at `at`, inside a box or not.
        out.at = map.point(if outline { t.at } else { anchor });
        out.frame = None;
        out.outline = None;
        out.style.keep_upright = false;

        // The factors along the baseline and up the glyphs.
        let (fx, fy) = (map.x as f64 / UNIT as f64, map.y as f64 / UNIT as f64);
        let (mut along, mut up) = (fx, fy);
        if map.x != map.y {
            let (sin, cos) = degrees.to_radians().sin_cos();
            along = (fx * cos).hypot(fy * sin);
            up = fx * fy / along;
            degrees = (fy * sin).atan2(fx * cos).to_degrees();
        }
        let sized = |v: Nm, f: f64| (v as f64 * f).round() as Nm;
        out.size = (sized(t.size.0, up), sized(t.size.1, along));
        out.thickness = map.length(t.thickness);

        match self.mirror {
            PlotMirror::Off => {}
            PlotMirror::Mirrored => {
                degrees = -degrees;
                out.style.mirrored = !t.style.mirrored;
            }
            PlotMirror::ReadableText => {
                degrees = -degrees;
                if !t.style.mirrored {
                    out.h = other_side(out.h);
                }
                out.style.mirrored = false;
                let turned = degrees.rem_euclid(360.0);
                if turned > 90.0 && turned <= 270.0 {
                    degrees -= 180.0;
                    out.h = other_side(out.h);
                    out.v = match out.v {
                        VAlign::Top => VAlign::Bottom,
                        VAlign::Center => VAlign::Center,
                        VAlign::Bottom => VAlign::Top,
                    };
                }
            }
        }
        out.angle = degrees;
        if outline {
            // Filled glyphs: no stroke to widen or narrow.
            push(Primitive::Text(Box::new(out)));
            return;
        }

        let before = t.layout(Point::ZERO, 0.0).pen;
        let pen = out.layout(Point::ZERO, 0.0).pen;
        // The stroke font places lines by the pen width: move the anchor so that the centrelines
        // stay where the mapping puts them, whatever the pen has become.
        let steady = |item: &mut TextItem, pen: Nm| {
            let x = match item.h {
                HAlign::Left => (before as f64 * along - pen as f64) / 1.52,
                HAlign::Center => 0.0,
                HAlign::Right => (pen as f64 - before as f64 * along) / 1.52,
            };
            let x = if item.style.mirrored { -x } else { x };
            let y = (pen as f64 - before as f64 * up) * 0.052;
            item.at = item.at + Point::new(x.round() as Nm, y.round() as Nm).rotated(item.angle);
        };
        // In a knocked-out text the strokes are gaps, not strokes.
        let wanted = if out.style.knockout { pen } else { self.adjusted(pen) };
        if wanted == pen {
            steady(&mut out, pen);
            push(Primitive::Text(Box::new(out)));
            return;
        }
        let mut wide = out.clone();
        wide.thickness = wanted;
        if wide.layout(Point::ZERO, 0.0).pen == wanted {
            steady(&mut wide, wanted);
            push(Primitive::Text(Box::new(wide)));
            return;
        }
        // A text item holds its pen to a quarter of its size: draw the strokes themselves.
        steady(&mut out, pen);
        for stroke in out.layout(Point::ZERO, 0.0).strokes {
            if let [dot] = stroke[..] {
                push(Primitive::Line { a: dot, b: dot, width: wanted });
            }
            for w in stroke.windows(2) {
                push(Primitive::Line { a: w[0], b: w[1], width: wanted });
            }
        }
    }
}

impl PlotHook for PlotTransform {
    fn place(&self, page: &Page, points: &mut [Point]) {
        if *self != PlotTransform::default() {
            let map = self.map(page);
            points.iter_mut().for_each(|p| *p = map.point(*p));
        }
    }

    fn apply(&self, _: &Board, page: &mut Page, _: &mut PlotLayer, elements: &mut Vec<Element>) {
        if *self == PlotTransform::default() {
            return;
        }
        let map = self.map(page);
        let mut out = Vec::with_capacity(elements.len());
        for Element { class, footprint, shape } in elements.drain(..) {
            self.shape(&map, class, shape, &mut |shape| out.push(Element { class, footprint, shape }));
        }
        *elements = out;
        // Formats size their page from the board extents.
        if !page.bbox.is_empty() {
            page.bbox = Rect::from_points(map.point(page.bbox.min), map.point(page.bbox.max));
        }
    }
}

fn other_side(h: HAlign) -> HAlign {
    match h {
        HAlign::Left => HAlign::Right,
        HAlign::Center => HAlign::Center,
        HAlign::Right => HAlign::Left,
    }
}

/// Points along the arc through `start`, `mid` and `end` (the full circle when `start == end`),
/// close enough that chords between them stay within [`CHORD_ERROR`] after scaling by `factor`.
pub(crate) fn chords(start: Point, mid: Point, end: Point, factor: f64) -> Vec<Point> {
    // Relative to the start.
    let at = |p: Point| ((p.x - start.x) as f64, (p.y - start.y) as f64);
    let (m, e) = (at(mid), at(end));
    let (centre, sweep) = if start == end {
        if start == mid {
            return vec![start, end];
        }
        ((m.0 / 2.0, m.1 / 2.0), TAU)
    } else {
        let d = 2.0 * (m.0 * e.1 - m.1 * e.0);
        if d.abs() <= 1e-9 * m.0.hypot(m.1) * e.0.hypot(e.1) {
            return vec![start, mid, end];
        }
        let (mm, ee) = (m.0 * m.0 + m.1 * m.1, e.0 * e.0 + e.1 * e.1);
        let centre = ((e.1 * mm - m.1 * ee) / d, (m.0 * ee - e.0 * mm) / d);
        let angle = |p: (f64, f64)| (p.1 - centre.1).atan2(p.0 - centre.0);
        let turn = |p: (f64, f64)| (angle(p) - angle((0.0, 0.0))).rem_euclid(TAU);
        // The way round that passes through `mid`.
        (centre, if turn(m) <= turn(e) { turn(e) } else { turn(e) - TAU })
    };
    let radius = centre.0.hypot(centre.1);
    let from = (-centre.1).atan2(-centre.0);
    let n = (sweep.abs() / step(radius, factor)).ceil().clamp(1.0, 4096.0) as u32;
    let mut points = vec![start];
    points.extend((1..n).map(|i| {
        let (sin, cos) = (from + sweep * f64::from(i) / f64::from(n)).sin_cos();
        let (x, y) = (centre.0 + radius * cos, centre.1 + radius * sin);
        start + Point::new(x.round() as Nm, y.round() as Nm)
    }));
    points.push(end);
    points
}

/// The widest angle a chord of a circle of `radius` may span and stay within [`CHORD_ERROR`] of
/// it after scaling by `factor`.
fn step(radius: f64, factor: f64) -> f64 {
    let flat = 1.0 - CHORD_ERROR / (radius * factor);
    if flat > 0.0 {
        (2.0 * flat.acos()).min(FRAC_PI_4)
    } else {
        FRAC_PI_4
    }
}

/// The outline of the round-ended stroke from `a` to `b` (a disc when they are one point), with
/// chords as [`step`] allows.
pub(crate) fn capsule(a: Point, b: Point, width: Nm, factor: f64) -> Vec<Point> {
    let radius = width as f64 / 2.0;
    // An even number of chords to each end, so that a disc reaches its full size both ways.
    let n = 2 * (PI / step(radius, factor) / 2.0).ceil().clamp(2.0, 2048.0) as u32;
    let d = b - a;
    let direction = (d.y as f64).atan2(d.x as f64);
    let mut ring = Vec::with_capacity(2 * n as usize + 2);
    for (centre, from) in [(b, direction - FRAC_PI_2), (a, direction + FRAC_PI_2)] {
        ring.extend((0..=n).map(|i| {
            let (sin, cos) = (from + PI * f64::from(i) / f64::from(n)).sin_cos();
            centre + Point::new((radius * cos).round() as Nm, (radius * sin).round() as Nm)
        }));
    }
    // The two ends of a disc meet.
    ring.dedup();
    if ring.len() > 1 && ring.first() == ring.last() {
        ring.pop();
    }
    ring
}
