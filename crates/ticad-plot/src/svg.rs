//! The SVG plot format (ARCH_OUT_005): one group per layer, arcs as arcs, and text as text
//! elements or, as a fallback for viewers without a suitable font, as the canvas's own strokes.
//!
//! One user unit is one millimetre and a page is 1:1 with the board. Every length is written with
//! the chosen number of decimals, rounded from the board's nanometres, so the bytes depend only on
//! the plot (ARCH_CORE_009). A file holds no script and refers to nothing outside itself.
//!
//! A multi-page plot is one file holding all its layers, the first one topmost.

use crate::generator::{FormatPlotter, PlotFormat};
use crate::pdf::{self, PdfPage};
use crate::plotter::{Page, PlotLayer, Plotter};
use std::f64::consts::{FRAC_PI_2, TAU};
use std::fmt::Write as _;
use ticad_fab::framework::Settings;
use ticad_geom::text::knockout;
use ticad_model::annot::{HAlign, TextItem, VAlign};
use ticad_model::font::{outline_for, FontDb, TextOutline};
use ticad_model::text::{line_origins, line_width, runs, ITALIC_TILT};
use ticad_model::{Nm, Point, Rect};

/// Decimals of a millimetre written when the plot does not say.
pub const DEFAULT_PRECISION: u8 = 4;
/// The most decimals: one nanometre.
pub const MAX_PRECISION: u8 = 6;
/// Width of an outline drawn with no width.
const HAIRLINE: Nm = 10_000;
/// Font size of a text element per unit of stroke-font height, which is its capital height.
const EM_PER_CAP: f64 = 1.4;

/// What sizes a page.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SvgPage {
    /// The drawing sheet when the board lies on it, else the board extents with a margin.
    #[default]
    Auto,
    /// The drawing sheet.
    Sheet,
    /// The page fits the board: the view box is the board extents.
    Board,
}

/// How texts are written.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SvgText {
    /// Text elements, placed and stretched as the board's text is laid out. A knocked-out text is
    /// filled outlines all the same.
    #[default]
    Elements,
    /// The strokes or outlines the canvas draws, for a viewer that has no suitable font or ignores
    /// `textLength`.
    Strokes,
}

/// The options of the SVG format.
#[derive(Clone, Copy, Debug)]
pub struct SvgOptions {
    /// Decimals of a millimetre, 1 to [`MAX_PRECISION`].
    pub precision: u8,
    pub page: SvgPage,
    pub text: SvgText,
}

impl Default for SvgOptions {
    fn default() -> Self {
        SvgOptions { precision: DEFAULT_PRECISION, page: SvgPage::default(), text: SvgText::default() }
    }
}

/// The part of the board a page shows: its view box.
pub fn view_box(page: &Page, choice: SvgPage) -> Rect {
    match choice {
        SvgPage::Board if page.bbox.width() > 0 && page.bbox.height() > 0 => page.bbox,
        SvgPage::Auto => pdf::page_window(page, PdfPage::Auto),
        _ => pdf::page_window(page, PdfPage::Sheet),
    }
}

/// The `svg` plot format: settings `precision`, `page` (`auto`, `sheet` or `board`) and `text`
/// (`elements` or `strokes`).
pub struct SvgFormat;

impl PlotFormat for SvgFormat {
    fn id(&self) -> &str {
        "svg"
    }

    fn extension(&self) -> &str {
        "svg"
    }

    fn plotter(&self, settings: &Settings) -> Result<Box<dyn FormatPlotter>, String> {
        let precision = settings.get_int("precision").unwrap_or(i64::from(DEFAULT_PRECISION));
        let precision = u8::try_from(precision)
            .ok()
            .filter(|p| (1..=MAX_PRECISION).contains(p))
            .ok_or_else(|| format!("setting `precision`: SVG precision {precision} is not between 1 and {MAX_PRECISION} decimals"))?;
        let page = match settings.get_str("page").unwrap_or("auto") {
            "auto" => SvgPage::Auto,
            "sheet" => SvgPage::Sheet,
            "board" => SvgPage::Board,
            other => return Err(format!("setting `page`: unknown SVG page size `{other}` (available: auto, sheet, board)")),
        };
        let text = match settings.get_str("text").unwrap_or("elements") {
            "elements" => SvgText::Elements,
            "strokes" => SvgText::Strokes,
            other => return Err(format!("setting `text`: unknown SVG text form `{other}` (available: elements, strokes)")),
        };
        Ok(Box::new(SvgPlotter::new(SvgOptions { precision, page, text })))
    }
}

/// Where a text element goes: the anchor its layout is justified about, the direction of reading
/// and the layout's mirroring and italic shear.
#[derive(Clone, Copy)]
struct Placing {
    anchor: Point,
    degrees: f64,
    mirrored: bool,
    /// Horizontal shift per unit of height above the line's baseline.
    shear: f64,
}

/// The baseline of one text element in the unturned, unmirrored layout, in nm: it starts at
/// (`left`, `baseline`) from the anchor and runs for `length`, with an em of `em`.
#[derive(Clone, Copy)]
struct Span {
    left: f64,
    baseline: f64,
    em: f64,
    length: f64,
}

/// Draws [`Plotter`] calls into SVG documents, one for each call of `end`.
pub struct SvgPlotter {
    options: SvgOptions,
    fonts: &'static FontDb,
    /// The view box of the document.
    window: Rect,
    /// The colour the page is filled with.
    background: Option<[u8; 3]>,
    /// The finished content of each layer group of the document, in page order.
    groups: Vec<String>,
    /// The group being drawn.
    group: String,
    documents: Vec<Vec<u8>>,
}

impl SvgPlotter {
    /// A plotter whose outline-font texts use the system's fonts, as the canvas does.
    pub fn new(options: SvgOptions) -> SvgPlotter {
        SvgPlotter::with_fonts(options, FontDb::system())
    }

    /// [`SvgPlotter::new`] with the outline fonts of `fonts`. A precision out of range is brought
    /// into it.
    pub fn with_fonts(mut options: SvgOptions, fonts: &'static FontDb) -> SvgPlotter {
        options.precision = options.precision.clamp(1, MAX_PRECISION);
        SvgPlotter { options, fonts, window: Rect::EMPTY, background: None, groups: Vec::new(), group: String::new(), documents: Vec::new() }
    }

    /// The smallest length the precision can write.
    fn step(&self) -> Nm {
        10_i64.pow(u32::from(MAX_PRECISION - self.options.precision))
    }

    /// `v` in millimetres with exactly the chosen decimals, rounded half away from zero.
    fn num(&self, v: Nm) -> String {
        let decimals = usize::from(self.options.precision);
        let unit = self.step().unsigned_abs();
        let scale = 10_u64.pow(u32::from(self.options.precision));
        let q = (v.unsigned_abs() + unit / 2) / unit;
        let sign = if v < 0 && q != 0 { "-" } else { "" };
        format!("{sign}{}.{:0decimals$}", q / scale, q % scale)
    }

    /// A stroke width: a positive one never rounds away, and none is a hairline.
    fn pen(&self, width: Nm) -> String {
        self.num(if width > 0 { width } else { HAIRLINE }.max(self.step()))
    }

    /// Append `command` and the point `p` to path data.
    fn to(&self, d: &mut String, command: char, p: Point) {
        if !d.is_empty() {
            d.push(' ');
        }
        let _ = write!(d, "{command} {} {}", self.num(p.x), self.num(p.y));
    }

    fn stroked_path(&mut self, d: &str, width: Nm) {
        let width = self.pen(width);
        let _ = writeln!(self.group, "<path d=\"{d}\" fill=\"none\" stroke-width=\"{width}\"/>");
    }

    /// An open polyline stroked with a round pen; a single point is a dot.
    fn polyline(&mut self, points: &[Point], width: Nm) {
        let Some((&first, rest)) = points.split_first() else { return };
        if rest.iter().all(|&p| p == first) {
            return self.disc(first, width);
        }
        if let [b] = *rest {
            let [x1, y1, x2, y2] = [first.x, first.y, b.x, b.y].map(|v| self.num(v));
            let width = self.pen(width);
            let _ = writeln!(self.group, "<line x1=\"{x1}\" y1=\"{y1}\" x2=\"{x2}\" y2=\"{y2}\" stroke-width=\"{width}\"/>");
            return;
        }
        let mut d = String::new();
        self.to(&mut d, 'M', first);
        rest.iter().for_each(|&p| self.to(&mut d, 'L', p));
        self.stroked_path(&d, width);
    }

    fn disc(&mut self, center: Point, diameter: Nm) {
        if diameter > 0 {
            let [cx, cy, r] = [center.x, center.y, (diameter / 2).max(self.step())].map(|v| self.num(v));
            let _ = writeln!(self.group, "<circle cx=\"{cx}\" cy=\"{cy}\" r=\"{r}\" stroke=\"none\"/>");
        }
    }

    /// One `<text>` over `span`, turned and mirrored about the anchor.
    fn text_element(&mut self, content: &str, placing: Placing, span: Span, attributes: &str) {
        let Span { left, baseline, em, length } = span;
        if em <= 0.0 || length <= 0.0 {
            return;
        }
        let (sin, cos) = placing.degrees.to_radians().sin_cos();
        let s = if placing.mirrored { -1.0 } else { 1.0 };
        let k = placing.shear;
        // Text space to board: shear, then mirror, then turn about the anchor.
        let [a, b, c, d] = [s * cos, -s * sin, sin - s * k * cos, cos + s * k * sin].map(unitless);
        let e = placing.anchor.x + (s * left * cos + baseline * sin).round() as Nm;
        let f = placing.anchor.y + (baseline * cos - s * left * sin).round() as Nm;
        let (e, f) = (self.num(e), self.num(f));
        let [em, length] = [em, length].map(|v| self.num((v.round() as Nm).max(self.step())));
        let _ = writeln!(
            self.group,
            "<text xml:space=\"preserve\" transform=\"matrix({a} {b} {c} {d} {e} {f})\" font-size=\"{em}\" textLength=\"{length}\" \
             lengthAdjust=\"spacingAndGlyphs\" stroke=\"none\"{attributes}>{}</text>",
            escape(content)
        );
    }

    /// The text elements of a stroke-font text drawn with `pen`, run by run as laid out.
    fn stroke_font_text(&mut self, t: &TextItem, pen: Nm) {
        let (sy, sx) = (t.size.0 as f64, t.size.1 as f64);
        let (anchor, degrees) = t.placement(Point::ZERO, 0.0);
        let shear = if t.style.italic { ITALIC_TILT } else { 0.0 };
        let placing = Placing { anchor, degrees, mirrored: t.style.mirrored, shear };
        let justify = format!("{} {}", t.h.name(), t.v.name());
        let weight = weight(t);
        for (line, (mut x, base)) in t.text.lines().zip(line_origins(&t.text, t.size, pen, &justify)) {
            for (run, k, offset, overbar) in runs(line) {
                let (rsx, rsy) = (sx * k, sy * k);
                let rbase = base + offset * rsy;
                let length: f64 = run.chars().map(|c| line_width(c.encode_utf8(&mut [0; 4]))).sum::<f64>() * rsx;
                // The shear is about the line's baseline, which a sub or superscript is off.
                let span = Span { left: x - shear * (rbase - base), baseline: rbase, em: rsy * EM_PER_CAP, length };
                self.text_element(&run, placing, span, weight);
                if overbar && length > 0.0 {
                    let y = rbase - rsy * 1.15;
                    let end = |x: f64| {
                        let x = if placing.mirrored { -x } else { x };
                        Point::new(x.round() as Nm, y.round() as Nm).rotated(degrees) + anchor
                    };
                    self.polyline(&[end(x), end(x + length)], pen);
                }
                x += length;
            }
        }
    }

    /// The text element of an outline-font text, stretched to the outline's advance.
    fn outline_font_text(&mut self, t: &TextItem) {
        let Some(family) = t.font.as_deref() else { return };
        let Some(face) = self.fonts.find(family, t.style.bold, t.style.italic) else { return };
        let Some(o) = self.fonts.tessellate(&face, &t.text, t.size.0.max(1)) else { return };
        let wide = o.advance as f64;
        // Justified and turned as `ticad_model::font` places the outline.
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
        let placing = Placing { anchor: t.at, degrees: t.placement(Point::ZERO, 0.0).1, mirrored: t.style.mirrored, shear: 0.0 };
        let slant = if t.style.italic { " font-style=\"italic\"" } else { "" };
        let attributes = format!(" font-family=\"{}\"{}{slant}", escape(family), weight(t));
        self.text_element(&t.text, placing, Span { left, baseline, em: t.size.0 as f64, length: wide }, &attributes);
    }

    fn document(&mut self, groups: Vec<String>) -> Vec<u8> {
        let w = self.window;
        let [x, y, width, height] = [w.min.x, w.min.y, w.width(), w.height()].map(|v| self.num(v));
        let mut out = format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
             <svg xmlns=\"http://www.w3.org/2000/svg\" version=\"1.1\" width=\"{width}mm\" height=\"{height}mm\" \
             viewBox=\"{x} {y} {width} {height}\">\n"
        );
        if let Some([r, g, b]) = self.background {
            let _ = writeln!(out, "<rect x=\"{x}\" y=\"{y}\" width=\"{width}\" height=\"{height}\" fill=\"#{r:02x}{g:02x}{b:02x}\"/>");
        }
        // Later elements cover earlier ones, and the first page is the topmost layer.
        groups.iter().rev().for_each(|g| out.push_str(g));
        out.push_str("</svg>\n");
        out.into_bytes()
    }

    fn end_group(&mut self) {
        if !self.group.is_empty() {
            self.group.push_str("</g>\n");
            self.groups.push(std::mem::take(&mut self.group));
        }
    }
}

impl Plotter for SvgPlotter {
    fn begin_page(&mut self, page: &Page) {
        self.end_group();
        self.window = view_box(page, self.options.page);
        self.background = page.background;
    }

    fn begin_layer(&mut self, layer: &PlotLayer) {
        self.end_group();
        let [r, g, b, a] = layer.color;
        let color = format!("#{r:02x}{g:02x}{b:02x}");
        // The layer's canonical name is a valid and unique XML id; the user's name is its title.
        let _ = write!(
            self.group,
            "<g id=\"{}\" fill=\"{color}\" stroke=\"{color}\" stroke-linecap=\"round\" stroke-linejoin=\"round\"",
            escape(&layer.id.name())
        );
        if a < u8::MAX {
            let _ = write!(self.group, " opacity=\"{}\"", unitless(f64::from(a) / 255.0));
        }
        let _ = writeln!(self.group, ">\n<title>{}</title>", escape(&layer.name));
    }

    fn line(&mut self, a: Point, b: Point, width: Nm) {
        self.polyline(&[a, b], width);
    }

    fn arc(&mut self, start: Point, mid: Point, end: Point, width: Nm) {
        let at = |p: Point| (p.x as f64, p.y as f64);
        let (s, m, e) = (at(start), at(mid), at(end));
        if start == end {
            let radius = (m.0 - s.0).hypot(m.1 - s.1) / 2.0;
            if radius == 0.0 {
                return self.disc(start, width);
            }
            let center = [(s.0 + m.0) / 2.0, (s.1 + m.1) / 2.0, radius].map(|v| v.round() as Nm);
            let [cx, cy, r] = center.map(|v| self.num(v));
            let width = self.pen(width);
            let _ = writeln!(self.group, "<circle cx=\"{cx}\" cy=\"{cy}\" r=\"{r}\" fill=\"none\" stroke-width=\"{width}\"/>");
            return;
        }
        // The centre of the circle through the three points, relative to the start.
        let (b, c) = ((m.0 - s.0, m.1 - s.1), (e.0 - s.0, e.1 - s.1));
        let d = 2.0 * (b.0 * c.1 - b.1 * c.0);
        if d.abs() <= 1e-9 * b.0.hypot(b.1) * c.0.hypot(c.1) {
            return self.polyline(&[start, mid, end], width);
        }
        let (bb, cc) = (b.0 * b.0 + b.1 * b.1, c.0 * c.0 + c.1 * c.1);
        let center = (s.0 + (c.1 * bb - b.1 * cc) / d, s.1 + (b.0 * cc - c.0 * bb) / d);
        let radius = (s.0 - center.0).hypot(s.1 - center.1);
        let angle = |p: (f64, f64)| (p.1 - center.1).atan2(p.0 - center.0);
        let turn = |p: (f64, f64)| (angle(p) - angle(s)).rem_euclid(TAU);
        // The way round that passes through `mid`.
        let sweep = if turn(m) <= turn(e) { turn(e) } else { turn(e) - TAU };
        // Pieces of at most a quarter turn: a viewer finds the centre from the rounded ends and
        // radius, which is ill-conditioned near a half turn.
        let pieces = (sweep.abs() / FRAC_PI_2 - 1e-9).ceil().max(1.0) as u32;
        let r = self.num(radius.round() as Nm);
        let clockwise = u8::from(sweep > 0.0);
        let mut path = String::new();
        self.to(&mut path, 'M', start);
        for i in 1..=pieces {
            let p = if i == pieces {
                end
            } else {
                let (sin, cos) = (angle(s) + sweep * f64::from(i) / f64::from(pieces)).sin_cos();
                Point::new((center.0 + radius * cos).round() as Nm, (center.1 + radius * sin).round() as Nm)
            };
            let _ = write!(path, " A {r} {r} 0 0 {clockwise} {} {}", self.num(p.x), self.num(p.y));
        }
        self.stroked_path(&path, width);
    }

    fn polygon(&mut self, rings: &[Vec<Point>], filled: bool, width: Nm) {
        let mut d = String::new();
        for ring in rings {
            let Some((&first, rest)) = ring.split_first() else { continue };
            self.to(&mut d, 'M', first);
            rest.iter().for_each(|&p| self.to(&mut d, 'L', p));
            d.push_str(" Z");
        }
        if d.is_empty() {
            return;
        }
        // Fill and stroke are the group's unless switched off; the fill rule is non-zero.
        let paint = match (filled, width > 0) {
            (true, false) => " stroke=\"none\"".to_string(),
            (true, true) => format!(" stroke-width=\"{}\"", self.pen(width)),
            (false, _) => format!(" fill=\"none\" stroke-width=\"{}\"", self.pen(width)),
        };
        let _ = writeln!(self.group, "<path d=\"{d}\"{paint}/>");
    }

    fn text(&mut self, text: &TextItem) {
        match outline_for(self.fonts, text, Point::ZERO, 0.0) {
            TextOutline::Outline(polys) => match self.options.text {
                SvgText::Elements => self.outline_font_text(text),
                SvgText::Strokes => self.polygon(&polys, true, 0),
            },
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
                } else if self.options.text == SvgText::Elements {
                    self.stroke_font_text(text, layout.pen);
                } else {
                    layout.strokes.iter().for_each(|s| self.polyline(s, layout.pen));
                }
            }
        }
    }

    fn end(&mut self) {
        self.end_group();
        let groups = std::mem::take(&mut self.groups);
        let document = self.document(groups);
        self.documents.push(document);
    }
}

impl FormatPlotter for SvgPlotter {
    fn finish(self: Box<Self>) -> Result<Vec<Vec<u8>>, String> {
        Ok(self.documents)
    }
}

fn weight(t: &TextItem) -> &'static str {
    if t.style.bold { " font-weight=\"bold\"" } else { "" }
}

/// A factor, not a length: at most six decimals, whatever the precision.
fn unitless(v: f64) -> String {
    let s = format!("{v:.6}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s == "-0" { "0".into() } else { s.into() }
}

/// `s` for element content or a quoted attribute. Control characters and the two non-characters
/// XML forbids become spaces.
fn escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            '\u{fffe}' | '\u{ffff}' => out.push(' '),
            c if c.is_control() => out.push(' '),
            c => out.push(c),
        }
    }
    out
}
