//! The PostScript plot format (ARCH_OUT_005): level 2 with document structuring comments, one
//! page per layer, 1:1 with the board.
//!
//! The content of a page is in millimetres with y down, written from the board's nanometres, so
//! the bytes depend only on the plot (ARCH_CORE_009). The board's stroke font is not a PostScript
//! font: texts are the strokes and outlines the canvas draws. PostScript has no transparency, so a
//! see-through layer colour is mixed with the background, or the white of the paper.

use crate::generator::{FormatPlotter, PlotFormat};
use crate::pdf::{page_window, PdfPage};
use crate::plotter::{Page, PlotLayer, Plotter};
use std::f64::consts::TAU;
use std::fmt::Write as _;
use ticad_fab::framework::Settings;
use ticad_geom::text::knockout;
use ticad_model::annot::TextItem;
use ticad_model::font::{outline_for, FontDb, TextOutline};
use ticad_model::{Nm, Point, Rect};

/// Width of an outline drawn with no width.
const HAIRLINE: Nm = 10_000;
const PT_PER_MM: f64 = 72.0 / 25.4;
/// Characters of a layer name that go into its page label (comment lines are at most 255 long).
const LABEL_CHARS: usize = 100;

/// Short names for the operators of the page content.
const PROLOG: &str = "/m { moveto } bind def\n\
                      /l { lineto } bind def\n\
                      /h { closepath } bind def\n\
                      /S { stroke } bind def\n\
                      /f { fill } bind def\n\
                      /w { setlinewidth } bind def\n\
                      /D { 0 360 arc fill } bind def\n";

/// The `page` setting of the plot formats sized like a PDF page.
pub(crate) fn page_setting(settings: &Settings, format: &str) -> Result<PdfPage, String> {
    match settings.get_str("page").unwrap_or("auto") {
        "auto" => Ok(PdfPage::Auto),
        "sheet" => Ok(PdfPage::Sheet),
        "board" => Ok(PdfPage::Board),
        other => Err(format!("setting `page`: unknown {format} page size `{other}` (available: auto, sheet, board)")),
    }
}

/// The `ps` plot format: setting `page` (`auto`, `sheet` or `board`).
pub struct PsFormat;

impl PlotFormat for PsFormat {
    fn id(&self) -> &str {
        "ps"
    }

    fn extension(&self) -> &str {
        "ps"
    }

    fn plotter(&self, settings: &Settings) -> Result<Box<dyn FormatPlotter>, String> {
        Ok(Box::new(PsPlotter::new(page_setting(settings, "PostScript")?)))
    }
}

/// One page being drawn.
struct PageData {
    label: String,
    /// The part of the board shown.
    window: Rect,
    /// The colour the page is filled with.
    background: Option<[u8; 3]>,
    content: String,
}

impl PageData {
    /// Width and height in points.
    fn size(&self) -> (f64, f64) {
        let points = |v: Nm| v as f64 / 1e6 * PT_PER_MM;
        (points(self.window.width()), points(self.window.height()))
    }
}

/// Draws [`Plotter`] calls into PostScript documents, one for each call of `end`.
pub struct PsPlotter {
    page: PdfPage,
    fonts: &'static FontDb,
    pages: Vec<PageData>,
    documents: Vec<Vec<u8>>,
}

impl PsPlotter {
    /// A plotter whose outline-font texts use the system's fonts, as the canvas does.
    pub fn new(page: PdfPage) -> PsPlotter {
        PsPlotter { page, fonts: FontDb::system(), pages: Vec::new(), documents: Vec::new() }
    }

    fn out(&mut self) -> &mut String {
        &mut self.pages.last_mut().expect("a page is begun before drawing on it").content
    }

    fn width(&mut self, width: Nm) {
        let width = mm(if width > 0 { width } else { HAIRLINE });
        let _ = writeln!(self.out(), "{width} w");
    }

    fn to(&mut self, operator: char, p: Point) {
        let _ = writeln!(self.out(), "{} {} {operator}", mm(p.x), mm(p.y));
    }

    fn disc(&mut self, center: Point, diameter: Nm) {
        if diameter > 0 {
            let _ = writeln!(self.out(), "{} {} {} D", mm(center.x), mm(center.y), mm(diameter / 2));
        }
    }

    /// An open polyline stroked with a round pen; a single point is a dot.
    fn polyline(&mut self, points: &[Point], width: Nm) {
        let Some((&first, rest)) = points.split_first() else { return };
        if rest.iter().all(|&p| p == first) {
            return self.disc(first, width);
        }
        self.width(width);
        self.to('m', first);
        rest.iter().for_each(|&p| self.to('l', p));
        self.out().push_str("S\n");
    }

    fn document(&mut self) -> Vec<u8> {
        let pages = std::mem::take(&mut self.pages);
        let (width, height) = pages.iter().map(PageData::size).fold((0.0_f64, 0.0_f64), |m, s| (m.0.max(s.0), m.1.max(s.1)));
        let mut out = format!(
            "%!PS-Adobe-3.0\n%%Creator: ticad\n%%LanguageLevel: 2\n%%DocumentData: Clean7Bit\n%%Pages: {}\n\
             %%BoundingBox: 0 0 {} {}\n%%EndComments\n%%BeginProlog\n{PROLOG}%%EndProlog\n",
            pages.len(),
            width.ceil(),
            height.ceil(),
        );
        for (index, page) in pages.iter().enumerate() {
            let (w, h) = page.size();
            // Millimetres of the board with y down to points from the page's bottom left.
            let x = -(page.window.min.x as f64) / 1e6 * PT_PER_MM;
            let y = h + page.window.min.y as f64 / 1e6 * PT_PER_MM;
            let _ = write!(
                out,
                "%%Page: ({}) {}\n%%PageBoundingBox: 0 0 {} {}\n%%BeginPageSetup\n\
                 << /PageSize [{w:.4} {h:.4}] >> setpagedevice\n/pagesave save def\n\
                 [{k:.9} 0 0 -{k:.9} {x:.4} {y:.4}] concat\n1 setlinecap 1 setlinejoin\n%%EndPageSetup\n",
                page.label,
                index + 1,
                w.ceil(),
                h.ceil(),
                k = PT_PER_MM,
            );
            out.push_str(&page.content);
            out.push_str("pagesave restore\nshowpage\n");
        }
        out.push_str("%%Trailer\n%%EOF\n");
        out.into_bytes()
    }
}

impl Plotter for PsPlotter {
    fn begin_page(&mut self, page: &Page) {
        let window = page_window(page, self.page);
        self.pages.push(PageData { label: String::new(), window, background: page.background, content: String::new() });
        if let Some(background) = page.background {
            let [r, g, b] = background.map(|c| f64::from(c) / 255.0);
            let _ = writeln!(self.out(), "{r:.4} {g:.4} {b:.4} setrgbcolor");
            let (min, max) = (window.min, window.max);
            self.to('m', min);
            self.to('l', Point::new(max.x, min.y));
            self.to('l', max);
            self.to('l', Point::new(min.x, max.y));
            self.out().push_str("h\nf\n");
        }
    }

    fn begin_layer(&mut self, layer: &PlotLayer) {
        let [r, g, b, a] = layer.color;
        let label = escape(&layer.name);
        let page = self.pages.last_mut().expect("a page is begun before its layer");
        let [pr, pg, pb] = page.background.unwrap_or([u8::MAX; 3]);
        let mix = |c: u8, under: u8| f64::from(under) / 255.0 - (f64::from(under) - f64::from(c)) * f64::from(a) / (255.0 * 255.0);
        let [r, g, b] = [mix(r, pr), mix(g, pg), mix(b, pb)];
        page.label = label;
        let _ = writeln!(page.content, "{r:.4} {g:.4} {b:.4} setrgbcolor");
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
            let [cx, cy, r] = [(s.0 + m.0) / 2.0, (s.1 + m.1) / 2.0, radius].map(|v| mm(v.round() as Nm));
            self.width(width);
            let _ = writeln!(self.out(), "{cx} {cy} {r} 0 360 arc h S");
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
        let angle = |p: (f64, f64)| (p.1 - center.1).atan2(p.0 - center.0);
        let turn = |p: (f64, f64)| (angle(p) - angle(s)).rem_euclid(TAU);
        // The way round that passes through `mid`: `arc` turns towards larger angles.
        let (sweep, operator) = if turn(m) <= turn(e) { (turn(e), "arc") } else { (turn(e) - TAU, "arcn") };
        let [cx, cy, r] = [center.0, center.1, (s.0 - center.0).hypot(s.1 - center.1)].map(|v| mm(v.round() as Nm));
        let (from, to) = (angle(s).to_degrees(), (angle(s) + sweep).to_degrees());
        self.width(width);
        let _ = writeln!(self.out(), "{cx} {cy} {r} {from:.6} {to:.6} {operator} S");
    }

    fn polygon(&mut self, rings: &[Vec<Point>], filled: bool, width: Nm) {
        if rings.iter().all(Vec::is_empty) {
            return;
        }
        if !filled || width > 0 {
            self.width(width);
        }
        for ring in rings {
            let Some((&first, rest)) = ring.split_first() else { continue };
            self.to('m', first);
            rest.iter().for_each(|&p| self.to('l', p));
            self.out().push_str("h\n");
        }
        // The fill rule is non-zero.
        self.out().push_str(match (filled, width > 0) {
            (true, false) => "f\n",
            (true, true) => "gsave f grestore S\n",
            (false, _) => "S\n",
        });
    }

    fn text(&mut self, text: &TextItem) {
        match outline_for(self.fonts, text, Point::ZERO, 0.0) {
            TextOutline::Outline(polys) => self.polygon(&polys, true, 0),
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
                    layout.strokes.iter().for_each(|s| self.polyline(s, layout.pen));
                }
            }
        }
    }

    fn end(&mut self) {
        let document = self.document();
        self.documents.push(document);
    }
}

impl FormatPlotter for PsPlotter {
    fn finish(self: Box<Self>) -> Result<Vec<Vec<u8>>, String> {
        Ok(self.documents)
    }
}

/// Nanometres as millimetres, exactly, without trailing zeros.
pub(crate) fn mm(v: Nm) -> String {
    let (sign, v) = (if v < 0 { "-" } else { "" }, v.unsigned_abs());
    let s = format!("{sign}{}.{:06}", v / 1_000_000, v % 1_000_000);
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

/// `name` as the content of a PostScript string in 7-bit text.
fn escape(name: &str) -> String {
    let mut out = String::new();
    for c in name.chars().take(LABEL_CHARS) {
        match c {
            '(' | ')' | '\\' => out.extend(['\\', c]),
            ' '..='~' => out.push(c),
            _ => out.push('_'),
        }
    }
    out
}
