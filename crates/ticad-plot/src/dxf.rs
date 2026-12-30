//! The DXF plot format (ARCH_OUT_005): R2000 (`AC1015`) text form, in model space, at 1:1 in
//! millimetres or inches, y up. A plot of several layers in one file keeps each on its DXF layer.
//!
//! Tracks, vias and pads are drawn as their contours, or as solid hatches of those contours; zones
//! as closed polylines or solid hatches. Everything else keeps its centre lines as `LINE`, `ARC`
//! and `CIRCLE` entities, so a board outline reads back as it was drawn. Arcs are written as arcs
//! or as polyline bulges, except in pad shapes the traversal has already made polygons and in the
//! contour of a stroked custom pad primitive. The bytes depend only on the plot (ARCH_CORE_009).

use crate::generator::{FormatPlotter, PlotFormat};
use crate::plotter::{Page, PlotLayer, Plotter};
use std::collections::BTreeMap;
use std::f64::consts::{PI, TAU};
use std::fmt::{Display, Write as _};
use ticad_fab::compose::parse_layer;
use ticad_fab::framework::Settings;
use ticad_geom::poly::{stroke, union, union_all, End, Join, Polys, Rule};
use ticad_geom::text::knockout;
use ticad_geom::P;
use ticad_model::annot::{HAlign, TextItem, VAlign};
use ticad_model::font::{outline_for, FontDb, TextOutline};
use ticad_model::text::{line_origins, line_width, runs, ITALIC_TILT};
use ticad_model::{LayerId, Nm, Point, Rect};
use ticad_render::ObjectClass;

/// The unit of the coordinates, recorded in `$INSUNITS` and `$MEASUREMENT`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DxfUnits {
    #[default]
    Millimetre,
    Inch,
}

/// How tracks, vias and pads are drawn.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DxfFill {
    /// Solid hatches of their contours.
    #[default]
    Filled,
    /// Their contours alone.
    Outline,
}

/// How zone fills are drawn.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DxfPolygons {
    /// Closed polylines.
    #[default]
    Polyline,
    /// Solid hatches.
    Hatch,
}

/// The DXF layer a board layer goes to. What is None follows the board: the layer's name, and the
/// standard colour nearest its colour in the appearance.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DxfLayer {
    pub name: Option<String>,
    /// AutoCAD colour index, 1 to 255.
    pub color: Option<u8>,
}

/// The options of the DXF format.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DxfOptions {
    pub units: DxfUnits,
    pub fill: DxfFill,
    pub polygons: DxfPolygons,
    /// Board layers not listed keep their own name and colour.
    pub layers: BTreeMap<LayerId, DxfLayer>,
}

/// The `dxf` plot format: settings `units` (`mm` or `inch`), `mode` (`filled` or `outline`),
/// `polygons` (`polyline` or `hatch`) and `layer_map` (entries `Board.Layer=NAME`,
/// `Board.Layer=NAME:COLOUR` or `Board.Layer=:COLOUR`).
pub struct DxfFormat;

impl PlotFormat for DxfFormat {
    fn id(&self) -> &str {
        "dxf"
    }

    fn extension(&self) -> &str {
        "dxf"
    }

    fn plotter(&self, settings: &Settings) -> Result<Box<dyn FormatPlotter>, String> {
        let units = match settings.get_str("units").unwrap_or("mm") {
            "mm" => DxfUnits::Millimetre,
            "inch" => DxfUnits::Inch,
            other => return Err(format!("setting `units`: unknown DXF unit `{other}` (available: mm, inch)")),
        };
        let fill = match settings.get_str("mode").unwrap_or("filled") {
            "filled" => DxfFill::Filled,
            "outline" => DxfFill::Outline,
            other => return Err(format!("setting `mode`: unknown DXF mode `{other}` (available: filled, outline)")),
        };
        let polygons = match settings.get_str("polygons").unwrap_or("polyline") {
            "polyline" => DxfPolygons::Polyline,
            "hatch" => DxfPolygons::Hatch,
            other => return Err(format!("setting `polygons`: unknown DXF polygon mode `{other}` (available: polyline, hatch)")),
        };
        let mut layers = BTreeMap::new();
        for entry in settings.get_str_list("layer_map").unwrap_or_default() {
            let (layer, target) = parse_mapping(entry)?;
            layers.insert(layer, target);
        }
        Ok(Box::new(DxfPlotter::new(DxfOptions { units, fill, polygons, layers })))
    }
}

/// One `layer_map` entry.
fn parse_mapping(entry: &str) -> Result<(LayerId, DxfLayer), String> {
    let bad = || format!("setting `layer_map`: bad DXF layer mapping `{entry}` (expected Layer=NAME[:COLOUR])");
    let (layer, target) = entry.split_once('=').ok_or_else(bad)?;
    let (name, color) = match target.rsplit_once(':') {
        Some((name, color)) => {
            let color = color.trim().parse::<u8>().ok().filter(|&c| c > 0).ok_or_else(bad)?;
            (name, Some(color))
        }
        None => (target, None),
    };
    let name = Some(name.trim()).filter(|n| !n.is_empty()).map(str::to_owned);
    if name.is_none() && color.is_none() {
        return Err(bad());
    }
    let layer = parse_layer(layer.trim()).map_err(|e| format!("setting `layer_map`: {e}"))?;
    Ok((layer, DxfLayer { name, color }))
}

// ---- Geometry, in output units with y up. ----

type Xy = (f64, f64);

/// A polyline vertex; `bulge` is the tangent of a quarter of the arc to the next one,
/// anticlockwise positive (0: a straight edge).
#[derive(Clone, Copy)]
struct Vertex {
    at: Xy,
    bulge: f64,
}

enum Contour {
    Circle { center: Xy, radius: f64 },
    /// A closed polyline.
    Path(Vec<Vertex>),
}

/// A circular arc running anticlockwise from `from` (radians) through `sweep`.
struct Curve {
    center: Xy,
    radius: f64,
    from: f64,
    sweep: f64,
}

fn add(a: Xy, b: Xy) -> Xy {
    (a.0 + b.0, a.1 + b.1)
}

fn sub(a: Xy, b: Xy) -> Xy {
    (a.0 - b.0, a.1 - b.1)
}

fn polar(center: Xy, radius: f64, angle: f64) -> Xy {
    add(center, (radius * angle.cos(), radius * angle.sin()))
}

/// The bulge of the anticlockwise arc about `center` from `from` to `to`.
fn bulge_about(center: Xy, from: Xy, to: Xy) -> f64 {
    let angle = |p: Xy| (p.1 - center.1).atan2(p.0 - center.0);
    ((angle(to) - angle(from)).rem_euclid(TAU) / 4.0).tan()
}

/// The arc through three points; None when they are on a line. `start == end` is the full circle
/// whose diameter runs from `start` to `mid`.
fn curve(start: Xy, mid: Xy, end: Xy) -> Option<Curve> {
    if start == end {
        let center = ((start.0 + mid.0) / 2.0, (start.1 + mid.1) / 2.0);
        let radius = (mid.0 - start.0).hypot(mid.1 - start.1) / 2.0;
        return (radius > 0.0).then_some(Curve { center, radius, from: 0.0, sweep: TAU });
    }
    let (b, c) = (sub(mid, start), sub(end, start));
    let d = 2.0 * (b.0 * c.1 - b.1 * c.0);
    let (bb, cc) = (b.0 * b.0 + b.1 * b.1, c.0 * c.0 + c.1 * c.1);
    if d.abs() <= 1e-9 * (bb * cc).sqrt() {
        return None;
    }
    let u = ((c.1 * bb - b.1 * cc) / d, (b.0 * cc - c.0 * bb) / d);
    let center = add(start, u);
    // Three points turning clockwise are the anticlockwise arc from the end to the start.
    let (first, last) = if d > 0.0 { (start, end) } else { (end, start) };
    let angle = |p: Xy| (p.1 - center.1).atan2(p.0 - center.0);
    let from = angle(first);
    Some(Curve { center, radius: u.0.hypot(u.1), from, sweep: (angle(last) - from).rem_euclid(TAU) })
}

/// The contour of a round-ended stroke from `a` to `b` of half width `h`.
fn segment_contour(a: Xy, b: Xy, h: f64) -> Contour {
    if a == b {
        return Contour::Circle { center: a, radius: h };
    }
    let d = sub(b, a);
    let length = d.0.hypot(d.1);
    let left = (-d.1 / length * h, d.0 / length * h);
    let v = |at: Xy, bulge: f64| Vertex { at, bulge };
    Contour::Path(vec![v(sub(a, left), 0.0), v(sub(b, left), 1.0), v(add(b, left), 0.0), v(add(a, left), 1.0)])
}

/// The contours of a round-ended stroke of half width `h` along `c`: two for a full circle wider
/// than its stroke, else one.
fn curve_contours(c: &Curve, h: f64) -> Vec<Contour> {
    let (outer, inner) = (c.radius + h, c.radius - h);
    if c.sweep >= TAU {
        let mut out = vec![Contour::Circle { center: c.center, radius: outer }];
        if inner > 0.0 {
            out.push(Contour::Circle { center: c.center, radius: inner });
        }
        return out;
    }
    let to = c.from + c.sweep;
    let (start, end) = (polar(c.center, c.radius, c.from), polar(c.center, c.radius, to));
    let (first, last) = (polar(c.center, outer, c.from), polar(c.center, outer, to));
    let along = (c.sweep / 4.0).tan();
    let v = |at: Xy, bulge: f64| Vertex { at, bulge };
    let path = if inner > 0.0 {
        let (p, q) = (polar(c.center, inner, to), polar(c.center, inner, c.from));
        vec![v(first, along), v(last, 1.0), v(p, -along), v(q, 1.0)]
    } else {
        // The stroke covers the centre: the end caps meet in one point opposite the arc.
        let half = c.sweep / 2.0;
        let reach = c.radius * half.cos() - (h * h - (c.radius * half.sin()).powi(2)).max(0.0).sqrt();
        let meet = polar(c.center, reach, c.from + half);
        vec![v(first, along), v(last, bulge_about(end, last, meet)), v(meet, bulge_about(start, meet, first))]
    };
    vec![Contour::Path(path)]
}

// ---- Writing. ----

/// A real number: nine decimals (exact nanometres in millimetres), trailing zeros dropped.
fn num(v: f64) -> String {
    let s = format!("{v:.9}");
    let s = s.trim_end_matches('0');
    let s = if s.ends_with('.') { format!("{s}0") } else { s.to_owned() };
    if s == "-0.0" {
        "0.0".into()
    } else {
        s
    }
}

fn pair(out: &mut String, code: u16, value: impl Display) {
    let _ = write!(out, "{code:>3}\n{value}\n");
}

fn pairs(out: &mut String, list: &[(u16, &str)]) {
    list.iter().for_each(|&(code, value)| pair(out, code, value));
}

fn point(out: &mut String, code: u16, p: Xy) {
    pair(out, code, num(p.0));
    pair(out, code + 10, num(p.1));
}

fn point3(out: &mut String, code: u16, p: Xy) {
    point(out, code, p);
    pair(out, code + 20, "0.0");
}

/// `s` as a DXF string: characters outside ASCII as `\U+XXXX`, control characters as spaces.
fn ascii(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            c if c.is_control() => out.push(' '),
            c if c.is_ascii() => out.push(c),
            c if u32::from(c) <= 0xffff => {
                let _ = write!(out, "\\U+{:04X}", u32::from(c));
            }
            _ => out.push('?'),
        }
    }
    out
}

/// The content of a `TEXT` entity: `^` and `%%` are control sequences there.
fn content(s: &str) -> String {
    let s = if s.contains("%%") { s.replace('%', "%%%") } else { s.to_owned() };
    ascii(&s).replace('^', "^ ")
}

/// `s` without the characters a layer name may not hold.
fn layer_name(s: &str) -> String {
    s.trim().chars().map(|c| if c.is_control() || "<>/\\\":;?*|=,`".contains(c) { '_' } else { c }).collect()
}

/// The standard colour index (1 to 9) nearest to `rgb`; black and white are both 7.
fn standard_color([r, g, b, _]: [u8; 4]) -> u8 {
    const COLORS: [(u8, [u8; 3]); 10] = [
        (7, [0, 0, 0]),
        (1, [255, 0, 0]),
        (2, [255, 255, 0]),
        (3, [0, 255, 0]),
        (4, [0, 255, 255]),
        (5, [0, 0, 255]),
        (6, [255, 0, 255]),
        (7, [255, 255, 255]),
        (8, [128, 128, 128]),
        (9, [192, 192, 192]),
    ];
    let distance = |c: [u8; 3]| [r, g, b].iter().zip(c).map(|(&a, b)| (i32::from(a) - i32::from(b)).pow(2)).sum::<i32>();
    COLORS.iter().min_by_key(|(_, c)| distance(*c)).map_or(7, |c| c.0)
}

/// The line weight (hundredths of a millimetre) nearest to `width`, from the values DXF allows.
fn line_weight(width: Nm) -> u16 {
    const WEIGHTS: [u16; 24] =
        [0, 5, 9, 13, 15, 18, 20, 25, 30, 35, 40, 50, 53, 60, 70, 80, 90, 100, 106, 120, 140, 158, 200, 211];
    WEIGHTS.into_iter().min_by_key(|&w| (Nm::from(w) * 10_000 - width).abs()).unwrap_or(0)
}

/// The first handle of the objects made while plotting; those below are the fixed ones.
const FIRST_HANDLE: u32 = 0x30;
/// The handle of the model space block record, which owns the entities.
const MODEL_SPACE: &str = "1F";

/// Draws [`Plotter`] calls into DXF documents, one for each call of `end`.
pub struct DxfPlotter {
    options: DxfOptions,
    fonts: &'static FontDb,
    /// The entities of the document.
    body: String,
    /// The DXF layers of the document and their colours, in first-use order.
    layers: Vec<(String, u8)>,
    /// The layer and object class being drawn.
    layer: String,
    class: ObjectClass,
    extents: Rect,
    handle: u32,
    documents: Vec<Vec<u8>>,
}

impl DxfPlotter {
    /// A plotter whose outline-font texts are measured with the system's fonts.
    pub fn new(options: DxfOptions) -> DxfPlotter {
        DxfPlotter {
            options,
            fonts: FontDb::system(),
            body: String::new(),
            layers: Vec::new(),
            layer: "0".into(),
            class: ObjectClass::Graphic,
            extents: Rect::EMPTY,
            handle: FIRST_HANDLE,
            documents: Vec::new(),
        }
    }

    fn length(&self, nm: f64) -> f64 {
        match self.options.units {
            DxfUnits::Millimetre => nm / 1e6,
            DxfUnits::Inch => nm / 25.4e6,
        }
    }

    /// A board position in output units, y up.
    fn at(&self, p: Point) -> Xy {
        (self.length(p.x as f64), self.length(-p.y as f64))
    }

    /// Tracks, vias and pads follow [`DxfOptions::fill`].
    fn copper_item(&self) -> bool {
        use ObjectClass::{PadBack, PadFront, PadThru, Track, Via};
        matches!(self.class, Track | Via | PadFront | PadBack | PadThru)
    }

    /// Start an entity on the current layer.
    fn entity(&mut self, kind: &str, width: Option<Nm>) {
        let handle = format!("{:X}", self.handle);
        self.handle += 1;
        pairs(&mut self.body, &[(0, kind), (5, &handle), (330, MODEL_SPACE), (100, "AcDbEntity"), (8, &self.layer)]);
        if let Some(width) = width.filter(|&w| w > 0) {
            pair(&mut self.body, 370, line_weight(width));
        }
    }

    fn circle(&mut self, center: Xy, radius: f64, width: Option<Nm>) {
        self.entity("CIRCLE", width);
        pair(&mut self.body, 100, "AcDbCircle");
        point3(&mut self.body, 10, center);
        pair(&mut self.body, 40, num(radius));
    }

    fn contour(&mut self, contour: &Contour, width: Option<Nm>) {
        match contour {
            Contour::Circle { center, radius } => self.circle(*center, *radius, width),
            Contour::Path(vertices) => {
                self.entity("LWPOLYLINE", width);
                pair(&mut self.body, 100, "AcDbPolyline");
                pair(&mut self.body, 90, vertices.len());
                pair(&mut self.body, 70, 1);
                for v in vertices {
                    point(&mut self.body, 10, v.at);
                    if v.bulge != 0.0 {
                        pair(&mut self.body, 42, num(v.bulge));
                    }
                }
            }
        }
    }

    /// One solid hatch bounded by `contours`, nested ones being holes.
    fn hatch(&mut self, contours: &[Contour]) {
        if contours.is_empty() {
            return;
        }
        self.entity("HATCH", None);
        let out = &mut self.body;
        pair(out, 100, "AcDbHatch");
        point3(out, 10, (0.0, 0.0));
        pairs(out, &[(210, "0.0"), (220, "0.0"), (230, "1.0"), (2, "SOLID"), (70, "1"), (71, "0")]);
        pair(out, 91, contours.len());
        for contour in contours {
            let halves;
            let vertices = match contour {
                Contour::Path(vertices) => vertices,
                Contour::Circle { center, radius } => {
                    halves = [-radius, *radius].map(|dx| Vertex { at: add(*center, (dx, 0.0)), bulge: 1.0 }).to_vec();
                    &halves
                }
            };
            let bulged = vertices.iter().any(|v| v.bulge != 0.0);
            pairs(out, &[(92, "2"), (72, if bulged { "1" } else { "0" }), (73, "1")]);
            pair(out, 93, vertices.len());
            for v in vertices {
                point(out, 10, v.at);
                if bulged {
                    pair(out, 42, num(v.bulge));
                }
            }
            pair(out, 97, 0);
        }
        pairs(out, &[(75, "0"), (76, "1"), (98, "0")]);
    }

    /// The contour of a track, via or pad stroke, as the fill option says.
    fn copper_stroke(&mut self, contours: &[Contour]) {
        match self.options.fill {
            DxfFill::Filled => self.hatch(contours),
            DxfFill::Outline => contours.iter().for_each(|c| self.contour(c, None)),
        }
    }

    /// A stroked copper area (a custom pad primitive). The stroke is copper, so the area drawn is
    /// that within half of `width` of the edges, and the inside if `filled`. Filled mode hatches
    /// the inside and each edge (as a round-ended stroke) on its own, for hatch boundaries that
    /// overlap would cancel; outline mode draws the contours of their union.
    fn copper_area(&mut self, rings: &[Vec<Point>], filled: bool, width: Nm) {
        let edges = rings.iter().flat_map(|r| r.iter().copied().zip(r.iter().copied().cycle().skip(1)));
        let half = width as f64 / 2.0;
        match self.options.fill {
            DxfFill::Filled => {
                if filled {
                    let inside: Vec<Contour> = rings.iter().filter(|r| r.len() > 2).map(|r| self.ring(r)).collect();
                    self.hatch(&inside);
                }
                let h = self.length(half);
                for (a, b) in edges {
                    let capsule = segment_contour(self.at(a), self.at(b), h);
                    self.hatch(&[capsule]);
                }
            }
            DxfFill::Outline => {
                let p = |q: Point| P::new(q.x as f64, q.y as f64);
                let mut strokes = Polys::new();
                edges.for_each(|(a, b)| strokes.extend(stroke(&[p(a), p(b)], half, Join::Round, End::Round)));
                let mut inside = Polys::new();
                if filled {
                    rings.iter().for_each(|r| inside.push_ring(&r.iter().map(|&q| p(q)).collect::<Vec<_>>()));
                }
                // The inside alone first: that turns its rings the way the strokes' run.
                for ring in union(union_all(inside), strokes, Rule::NonZero).rings() {
                    let points: Vec<Point> = ring.iter().map(|q| Point::new(q.x as Nm, q.y as Nm)).collect();
                    let contour = self.ring(&points);
                    self.contour(&contour, None);
                }
            }
        }
    }

    /// The straight-sided contour through `points`.
    fn ring(&self, points: &[Point]) -> Contour {
        Contour::Path(points.iter().map(|&p| Vertex { at: self.at(p), bulge: 0.0 }).collect())
    }

    fn straight(&mut self, a: Xy, b: Xy, width: Nm) {
        self.entity("LINE", Some(width));
        pair(&mut self.body, 100, "AcDbLine");
        point3(&mut self.body, 10, a);
        point3(&mut self.body, 11, b);
    }

    /// One `TEXT` entity fitted between `ends`, the two ends of its baseline.
    fn text_entity(&mut self, text: &str, ends: [Xy; 2], height: f64, mirrored: bool, italic: bool) {
        let [a, b] = ends;
        if text.trim().is_empty() || a == b {
            return;
        }
        self.entity("TEXT", None);
        let out = &mut self.body;
        pair(out, 100, "AcDbText");
        point3(out, 10, a);
        pair(out, 40, num(height));
        pair(out, 1, content(text));
        pair(out, 50, num((b.1 - a.1).atan2(b.0 - a.0) * 180.0 / PI));
        if italic {
            pair(out, 51, num(ITALIC_TILT.atan().to_degrees()));
        }
        pair(out, 7, "STANDARD");
        if mirrored {
            pair(out, 71, 2);
        }
        // Fitted: the reader's font is stretched to the board's text length.
        pair(out, 72, 5);
        point3(out, 11, b);
        pair(out, 100, "AcDbText");
    }

    /// The two ends, on the page, of a baseline from `left` to `left + length` in the unturned,
    /// unmirrored frame of a text at `anchor`.
    fn baseline(&self, anchor: Point, degrees: f64, mirrored: bool, left: f64, length: f64, y: f64) -> [Xy; 2] {
        let ends = if mirrored { [-(left + length), -left] } else { [left, left + length] };
        ends.map(|x| self.at(Point::new(x.round() as Nm, y.round() as Nm).rotated(degrees) + anchor))
    }

    /// A stroke-font text, one entity per line and markup run, placed as the canvas places it.
    fn stroke_font_text(&mut self, t: &TextItem, pen: Nm) {
        let (sy, sx) = (t.size.0 as f64, t.size.1 as f64);
        let (anchor, degrees) = t.placement(Point::ZERO, 0.0);
        let shear = if t.style.italic { ITALIC_TILT } else { 0.0 };
        let mirrored = t.style.mirrored;
        let justify = format!("{} {}", t.h.name(), t.v.name());
        for (line, (mut x, base)) in t.text.lines().zip(line_origins(&t.text, t.size, pen, &justify)) {
            for (run, k, offset, overbar) in runs(line) {
                let (rsx, rsy) = (sx * k, sy * k);
                let rbase = base + offset * rsy;
                let length: f64 = run.chars().map(|c| line_width(c.encode_utf8(&mut [0; 4]))).sum::<f64>() * rsx;
                let left = x - shear * (rbase - base);
                let ends = self.baseline(anchor, degrees, mirrored, left, length, rbase);
                self.text_entity(&run, ends, self.length(rsy), mirrored, t.style.italic);
                if overbar && length > 0.0 {
                    let [a, b] = self.baseline(anchor, degrees, mirrored, x, length, rbase - rsy * 1.15);
                    self.straight(a, b, pen);
                }
                x += length;
            }
        }
    }

    /// An outline-font text, justified and turned as `ticad_model::font` places its outline.
    fn outline_font_text(&mut self, t: &TextItem) {
        let Some(family) = t.font.as_deref() else { return };
        let Some(face) = self.fonts.find(family, t.style.bold, t.style.italic) else { return };
        let Some(o) = self.fonts.tessellate(&face, &t.text, t.size.0.max(1)) else { return };
        let wide = o.advance as f64;
        let left = match t.h {
            HAlign::Left => 0.0,
            HAlign::Center => -wide / 2.0,
            HAlign::Right => -wide,
        };
        let baseline = match t.v {
            VAlign::Top => o.ascent as f64,
            VAlign::Center => (o.ascent - o.descent) as f64 / 2.0,
            VAlign::Bottom => -(o.descent as f64),
        };
        let degrees = t.placement(Point::ZERO, 0.0).1;
        let ends = self.baseline(t.at, degrees, t.style.mirrored, left, wide, baseline);
        self.text_entity(&t.text, ends, self.length(t.size.0 as f64), t.style.mirrored, t.style.italic);
    }

    /// The whole file around the entities drawn so far.
    fn document(&mut self) -> Vec<u8> {
        let mut layers = vec![("0".to_owned(), 7)];
        for (name, color) in std::mem::take(&mut self.layers) {
            if name == "0" {
                layers[0].1 = color;
            } else {
                layers.push((name, color));
            }
        }
        let first_layer = self.handle;
        let seed = format!("{:X}", first_layer + layers.len() as u32);
        let extents = std::mem::replace(&mut self.extents, Rect::EMPTY);
        let (min, max) = if extents.is_empty() { (Point::ZERO, Point::ZERO) } else { (extents.min, extents.max) };
        let (units, measurement) = match self.options.units {
            DxfUnits::Millimetre => (4, 1),
            DxfUnits::Inch => (1, 0),
        };

        let mut out = String::new();
        pairs(&mut out, &[(0, "SECTION"), (2, "HEADER")]);
        pairs(&mut out, &[(9, "$ACADVER"), (1, "AC1015"), (9, "$DWGCODEPAGE"), (3, "ANSI_1252")]);
        pair(&mut out, 9, "$INSBASE");
        point3(&mut out, 10, (0.0, 0.0));
        pair(&mut out, 9, "$EXTMIN");
        point3(&mut out, 10, self.at(Point::new(min.x, max.y)));
        pair(&mut out, 9, "$EXTMAX");
        point3(&mut out, 10, self.at(Point::new(max.x, min.y)));
        pair(&mut out, 9, "$INSUNITS");
        pair(&mut out, 70, units);
        pair(&mut out, 9, "$MEASUREMENT");
        pair(&mut out, 70, measurement);
        pairs(&mut out, &[(9, "$HANDSEED"), (5, &seed), (0, "ENDSEC")]);
        pairs(&mut out, &[(0, "SECTION"), (2, "CLASSES"), (0, "ENDSEC")]);

        pairs(&mut out, &[(0, "SECTION"), (2, "TABLES")]);
        table(&mut out, "VPORT", "8", 1);
        record(&mut out, "VPORT", "23", "8", "AcDbViewportTableRecord", "*Active");
        pairs(&mut out, &[(70, "0"), (10, "0.0"), (20, "0.0"), (11, "1.0"), (21, "1.0")]);
        pairs(&mut out, &[(0, "ENDTAB")]);
        table(&mut out, "LTYPE", "5", 3);
        for (handle, name) in [("14", "ByBlock"), ("15", "ByLayer"), ("16", "Continuous")] {
            record(&mut out, "LTYPE", handle, "5", "AcDbLinetypeTableRecord", name);
            pairs(&mut out, &[(70, "0"), (3, ""), (72, "65"), (73, "0"), (40, "0.0")]);
        }
        pairs(&mut out, &[(0, "ENDTAB")]);
        table(&mut out, "LAYER", "2", layers.len());
        for (i, (name, color)) in layers.iter().enumerate() {
            let handle = if i == 0 { "10".to_owned() } else { format!("{:X}", first_layer + i as u32) };
            record(&mut out, "LAYER", &handle, "2", "AcDbLayerTableRecord", name);
            pair(&mut out, 70, 0);
            pair(&mut out, 62, color);
            pair(&mut out, 6, "Continuous");
        }
        pairs(&mut out, &[(0, "ENDTAB")]);
        table(&mut out, "STYLE", "3", 1);
        record(&mut out, "STYLE", "11", "3", "AcDbTextStyleTableRecord", "STANDARD");
        pairs(&mut out, &[(70, "0"), (40, "0.0"), (41, "1.0"), (50, "0.0"), (71, "0"), (42, "2.5"), (3, "txt"), (4, "")]);
        pairs(&mut out, &[(0, "ENDTAB")]);
        for (name, handle) in [("VIEW", "6"), ("UCS", "7")] {
            table(&mut out, name, handle, 0);
            pairs(&mut out, &[(0, "ENDTAB")]);
        }
        table(&mut out, "APPID", "9", 1);
        record(&mut out, "APPID", "12", "9", "AcDbRegAppTableRecord", "ACAD");
        pairs(&mut out, &[(70, "0"), (0, "ENDTAB")]);
        table(&mut out, "DIMSTYLE", "A", 1);
        pair(&mut out, 100, "AcDbDimStyleTable");
        // Dimension styles alone carry their handle in group 105.
        pairs(&mut out, &[(0, "DIMSTYLE"), (105, "17"), (330, "A"), (100, "AcDbSymbolTableRecord")]);
        pairs(&mut out, &[(100, "AcDbDimStyleTableRecord"), (2, "STANDARD"), (70, "0"), (0, "ENDTAB")]);
        table(&mut out, "BLOCK_RECORD", "1", 2);
        record(&mut out, "BLOCK_RECORD", MODEL_SPACE, "1", "AcDbBlockTableRecord", "*Model_Space");
        record(&mut out, "BLOCK_RECORD", "1B", "1", "AcDbBlockTableRecord", "*Paper_Space");
        pairs(&mut out, &[(0, "ENDTAB"), (0, "ENDSEC")]);

        pairs(&mut out, &[(0, "SECTION"), (2, "BLOCKS")]);
        for (name, owner, begin, end) in [("*Model_Space", MODEL_SPACE, "20", "21"), ("*Paper_Space", "1B", "1C", "1D")] {
            pairs(&mut out, &[(0, "BLOCK"), (5, begin), (330, owner), (100, "AcDbEntity"), (8, "0")]);
            pairs(&mut out, &[(100, "AcDbBlockBegin"), (2, name), (70, "0")]);
            point3(&mut out, 10, (0.0, 0.0));
            pairs(&mut out, &[(3, name), (1, "")]);
            pairs(&mut out, &[(0, "ENDBLK"), (5, end), (330, owner), (100, "AcDbEntity"), (8, "0"), (100, "AcDbBlockEnd")]);
        }
        pairs(&mut out, &[(0, "ENDSEC"), (0, "SECTION"), (2, "ENTITIES")]);
        out.push_str(&std::mem::take(&mut self.body));
        pairs(&mut out, &[(0, "ENDSEC"), (0, "SECTION"), (2, "OBJECTS")]);
        pairs(&mut out, &[(0, "DICTIONARY"), (5, "C"), (330, "0"), (100, "AcDbDictionary"), (281, "1")]);
        pairs(&mut out, &[(3, "ACAD_GROUP"), (350, "D")]);
        pairs(&mut out, &[(0, "DICTIONARY"), (5, "D"), (330, "C"), (100, "AcDbDictionary"), (281, "1")]);
        pairs(&mut out, &[(0, "ENDSEC"), (0, "EOF")]);
        self.handle = FIRST_HANDLE;
        out.into_bytes()
    }
}

/// The head of a symbol table.
fn table(out: &mut String, name: &str, handle: &str, count: usize) {
    pairs(out, &[(0, "TABLE"), (2, name), (5, handle), (330, "0"), (100, "AcDbSymbolTable")]);
    pair(out, 70, count);
}

/// The head of a symbol table entry.
fn record(out: &mut String, kind: &str, handle: &str, owner: &str, subclass: &str, name: &str) {
    pairs(out, &[(0, kind), (5, handle), (330, owner), (100, "AcDbSymbolTableRecord"), (100, subclass), (2, name)]);
}

impl Plotter for DxfPlotter {
    fn begin_page(&mut self, page: &Page) {
        if !page.bbox.is_empty() {
            self.extents.add_point(page.bbox.min);
            self.extents.add_point(page.bbox.max);
        }
    }

    fn begin_layer(&mut self, layer: &PlotLayer) {
        let target = self.options.layers.get(&layer.id);
        let mut name = layer_name(target.and_then(|t| t.name.as_deref()).unwrap_or(&layer.name));
        if name.is_empty() {
            name = layer.id.name();
        }
        let mut name = ascii(&name);
        let color = target.and_then(|t| t.color).unwrap_or_else(|| standard_color(layer.color));
        // Layer names ignore case, and board layers mapped to one name share its first colour.
        match self.layers.iter().find(|(n, _)| n.eq_ignore_ascii_case(&name)) {
            Some((existing, _)) => name = existing.clone(),
            None => self.layers.push((name.clone(), color)),
        }
        self.layer = name;
        self.class = ObjectClass::Graphic;
    }

    fn object(&mut self, class: ObjectClass) {
        self.class = class;
    }

    fn line(&mut self, a: Point, b: Point, width: Nm) {
        let (from, to, h) = (self.at(a), self.at(b), self.length(width as f64 / 2.0));
        if self.copper_item() && width > 0 {
            self.copper_stroke(&[segment_contour(from, to, h)]);
        } else if a != b {
            self.straight(from, to, width);
        } else if width > 0 {
            self.hatch(&[Contour::Circle { center: from, radius: h }]);
        }
    }

    fn arc(&mut self, start: Point, mid: Point, end: Point, width: Nm) {
        let Some(c) = curve(self.at(start), self.at(mid), self.at(end)) else {
            return self.line(start, end, width);
        };
        if self.copper_item() && width > 0 {
            let contours = curve_contours(&c, self.length(width as f64 / 2.0));
            self.copper_stroke(&contours);
        } else if c.sweep >= TAU {
            self.circle(c.center, c.radius, Some(width));
        } else {
            self.entity("ARC", Some(width));
            pair(&mut self.body, 100, "AcDbCircle");
            point3(&mut self.body, 10, c.center);
            pair(&mut self.body, 40, num(c.radius));
            pair(&mut self.body, 100, "AcDbArc");
            pair(&mut self.body, 50, num(c.from.to_degrees().rem_euclid(360.0)));
            pair(&mut self.body, 51, num((c.from + c.sweep).to_degrees().rem_euclid(360.0)));
        }
    }

    fn polygon(&mut self, rings: &[Vec<Point>], filled: bool, width: Nm) {
        if self.copper_item() && width > 0 {
            return self.copper_area(rings, filled, width);
        }
        let contours: Vec<Contour> = rings.iter().filter(|r| r.len() > 1).map(|r| self.ring(r)).collect();
        let zone = self.class == ObjectClass::Zone;
        let hatched = filled
            && if zone {
                self.options.polygons == DxfPolygons::Hatch
            } else {
                !self.copper_item() || self.options.fill == DxfFill::Filled
            };
        if hatched {
            self.hatch(&contours);
        }
        // A hatch covers no stroke, so a stroked area keeps its boundary as well.
        if !hatched || width > 0 {
            contours.iter().for_each(|c| self.contour(c, Some(width)));
        }
    }

    fn text(&mut self, text: &TextItem) {
        match outline_for(self.fonts, text, Point::ZERO, 0.0) {
            TextOutline::Outline(_) => self.outline_font_text(text),
            TextOutline::Stroke { .. } => {
                // The frame of a text box comes from the traversal as lines.
                let layout = text.layout(Point::ZERO, 0.0);
                if layout.knockout {
                    let rings: Vec<Vec<Point>> = knockout(&layout)
                        .rings()
                        .into_iter()
                        .map(|ring| ring.into_iter().map(|p| Point::new(p.x.round() as Nm, p.y.round() as Nm)).collect())
                        .collect();
                    self.polygon(&rings, true, 0);
                } else {
                    self.stroke_font_text(text, layout.pen);
                }
            }
        }
    }

    fn end(&mut self) {
        let document = self.document();
        self.documents.push(document);
    }
}

impl FormatPlotter for DxfPlotter {
    fn finish(self: Box<Self>) -> Result<Vec<Vec<u8>>, String> {
        Ok(self.documents)
    }
}
