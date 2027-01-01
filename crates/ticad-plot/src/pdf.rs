//! The PDF plot format (ARCH_OUT_005): vector pages written directly, one optional content group
//! per layer, and searchable text.
//!
//! Text looks as it does on the canvas: its strokes, or its outline-font glyphs, are drawn as
//! paths. Over them the same characters are written as invisible PDF text, so that a viewer can
//! search, select and copy them. The embedded font is the stroke font itself, as a Type 3 font
//! holding only the glyphs the document uses, with the advance widths of the stroke layout.
//!
//! Pages are 1:1 with the board. A file holds no time stamp unless one is given, and its bytes
//! depend only on the plot (ARCH_CORE_009). Bookmarks, metadata and component pop-ups are
//! [`crate::pdf_extras`].

use crate::generator::{FormatPlotter, PlotFormat};
use crate::pdf_extras::{Extras, PdfExtraOptions};
use crate::plotter::{Page, Placed, PlotLayer, Plotter};
use std::collections::HashMap;
use std::fmt::Write as _;
use ticad_fab::framework::{Settings, Snapshot};
use ticad_geom::text::knockout;
use ticad_model::annot::{HAlign, TextItem, VAlign};
use ticad_model::font::{outline_for, FontDb, TextOutline};
use ticad_model::text::{line_origins, line_width, runs, stroke, ITALIC_TILT};
use ticad_model::{fmt_mm, Nm, Point, Rect};

/// PDF units (points) per millimetre.
const PT_PER_MM: f64 = 72.0 / 25.4;
/// Space left around the board when its extents size the page.
pub const BOARD_MARGIN: Nm = 5_000_000;
/// The codes of one simple font; code 0 is not used.
const CODES: usize = 255;
/// Size the stroke font is laid out at to read a glyph: 1000 glyph units.
const GLYPH_SIZE: Nm = 1_000_000;
/// Pen of the embedded glyphs, in glyph units.
const GLYPH_PEN: i32 = 120;

/// What sizes a page.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PdfPage {
    /// The drawing sheet when the board lies on it, else the board extents.
    #[default]
    Auto,
    /// The drawing sheet.
    Sheet,
    /// The board extents with [`BOARD_MARGIN`] around them.
    Board,
}

/// The options of the PDF format.
#[derive(Clone, Debug, Default)]
pub struct PdfOptions {
    pub page: PdfPage,
    /// The creation date to record, as a PDF date (`D:YYYYMMDDHHmmSSZ`). None records none.
    pub created: Option<String>,
    /// Metadata and component pop-ups.
    pub extras: PdfExtraOptions,
}

/// The part of the board a page shows; its corners are the corners of the page.
pub fn page_window(page: &Page, choice: PdfPage) -> Rect {
    let (w, h) = page.sheet.effective_size();
    let sheet = Rect::from_points(Point::ZERO, Point::new(w, h));
    let b = page.bbox;
    let on_sheet = !b.is_empty() && b.min.x >= 0 && b.min.y >= 0 && b.max.x <= w && b.max.y <= h;
    match choice {
        PdfPage::Sheet => sheet,
        PdfPage::Auto if on_sheet => sheet,
        _ if b.is_empty() => sheet,
        _ => b.inflate(BOARD_MARGIN),
    }
}

/// The `pdf` plot format: settings `page` (`auto`, `sheet` or `board`), `created` and those of
/// [`PdfExtraOptions::from_settings`].
pub struct PdfFormat;

impl PlotFormat for PdfFormat {
    fn id(&self) -> &str {
        "pdf"
    }

    fn extension(&self) -> &str {
        "pdf"
    }

    fn plotter(&self, settings: &Settings) -> Result<Box<dyn FormatPlotter>, String> {
        let page = match settings.get_str("page").unwrap_or("auto") {
            "auto" => PdfPage::Auto,
            "sheet" => PdfPage::Sheet,
            "board" => PdfPage::Board,
            other => return Err(format!("setting `page`: unknown PDF page size `{other}` (available: auto, sheet, board)")),
        };
        let created = settings.get_str("created").map(str::to_owned);
        let extras = PdfExtraOptions::from_settings(settings);
        Ok(Box::new(PdfPlotter::new(PdfOptions { page, created, extras })))
    }
}

/// One page being drawn.
struct PageData {
    /// Width and height in points.
    size: (f64, f64),
    /// The part of the board shown.
    window: Rect,
    content: String,
    /// A layer's marked content is open.
    in_layer: bool,
}

impl PageData {
    fn end_layer(&mut self) {
        if std::mem::take(&mut self.in_layer) {
            self.content.push_str("Q\nEMC\n");
        }
    }
}

/// Where a run of invisible text goes: the text's anchor (nm) and direction of reading.
#[derive(Clone, Copy)]
struct Turn {
    anchor: Point,
    sin: f64,
    cos: f64,
}

impl Turn {
    fn new(anchor: Point, degrees: f64) -> Turn {
        let (sin, cos) = degrees.to_radians().sin_cos();
        Turn { anchor, sin, cos }
    }
}

/// Draws [`Plotter`] calls into PDF documents, one for each call of `end`.
pub struct PdfPlotter {
    options: PdfOptions,
    fonts: &'static FontDb,
    pages: Vec<PageData>,
    /// Names of the optional content groups of the document.
    layers: Vec<String>,
    /// Opacities the document uses.
    alphas: Vec<u8>,
    /// The characters the document's text uses, in first-use order, and their places in it.
    chars: Vec<char>,
    codes: HashMap<char, usize>,
    /// Bookmarks, metadata and pop-ups of the document.
    extras: Extras,
    documents: Vec<Vec<u8>>,
}

impl PdfPlotter {
    /// A plotter whose outline-font texts use the system's fonts, as the canvas does.
    pub fn new(options: PdfOptions) -> PdfPlotter {
        PdfPlotter::with_fonts(options, FontDb::system())
    }

    /// [`PdfPlotter::new`] with the outline fonts of `fonts`.
    pub fn with_fonts(options: PdfOptions, fonts: &'static FontDb) -> PdfPlotter {
        PdfPlotter {
            options,
            fonts,
            pages: Vec::new(),
            layers: Vec::new(),
            alphas: Vec::new(),
            chars: Vec::new(),
            codes: HashMap::new(),
            extras: Extras::default(),
            documents: Vec::new(),
        }
    }

    fn out(&mut self) -> &mut String {
        &mut self.pages.last_mut().expect("a page is begun before drawing").content
    }

    fn width(&mut self, width: Nm) {
        let out = self.out();
        let _ = writeln!(out, "{} w", fmt_mm(width));
    }

    /// An open polyline stroked with a round pen; a single point is a dot.
    fn polyline(&mut self, points: &[Point], width: Nm) {
        let Some((&first, rest)) = points.split_first() else { return };
        if rest.iter().all(|&p| p == first) {
            return self.disc(first, width / 2);
        }
        self.width(width);
        let out = self.out();
        move_to(out, first);
        rest.iter().for_each(|&p| line_to(out, p));
        out.push_str("S\n");
    }

    fn disc(&mut self, center: Point, radius: Nm) {
        if radius > 0 {
            let out = self.out();
            circle(out, mm(center), radius as f64 / 1e6);
            out.push_str("f\n");
        }
    }

    /// Write `text` as invisible text. In board millimetres, its baseline starts at `origin` and
    /// one em is `scale` wide and high before the turn; `shear` slants the upright strokes.
    fn invisible(&mut self, text: &str, turn: Turn, origin: (f64, f64), scale: (f64, f64), shear: f64) {
        let (sin, cos) = (turn.sin, turn.cos);
        let (sx, sy) = (scale.0 / 1e6, scale.1 / 1e6);
        let (x, y) = (origin.0 / 1e6, origin.1 / 1e6);
        let (ax, ay) = mm(turn.anchor);
        // Glyph space has y up, the board y down.
        let matrix = [
            sx * cos,
            -sx * sin,
            shear * sy * cos - sy * sin,
            -shear * sy * sin - sy * cos,
            ax + x * cos + y * sin,
            ay - x * sin + y * cos,
        ];
        let mut ops = String::from("BT\n3 Tr\n");
        matrix.iter().for_each(|&v| {
            ops.push_str(&num(v));
            ops.push(' ');
        });
        ops.push_str("Tm\n");
        let mut font = None;
        for c in text.chars() {
            let c = if c.is_control() { ' ' } else { c };
            let next = self.chars.len();
            let index = *self.codes.entry(c).or_insert(next);
            if index == next {
                self.chars.push(c);
            }
            if font != Some(index / CODES) {
                if font.is_some() {
                    ops.push_str("> Tj\n");
                }
                font = Some(index / CODES);
                let _ = write!(ops, "/F{} 1 Tf\n<", index / CODES);
            }
            let _ = write!(ops, "{:02X}", index % CODES + 1);
        }
        if font.is_some() {
            ops.push_str("> Tj\nET\n");
            self.out().push_str(&ops);
        }
    }

    /// The invisible text over a stroke-font text drawn with `pen`, run by run as laid out.
    fn over_strokes(&mut self, t: &TextItem, pen: Nm) {
        let (sy, sx) = (t.size.0 as f64, t.size.1 as f64);
        if sy <= 0.0 || sx <= 0.0 {
            return;
        }
        let (anchor, angle) = t.placement(Point::ZERO, 0.0);
        let turn = Turn::new(anchor, angle);
        let just = format!("{} {}", t.h.name(), t.v.name());
        let tilt = if t.style.italic { ITALIC_TILT } else { 0.0 };
        for (line, (x, base)) in t.text.lines().zip(line_origins(&t.text, t.size, pen, &just)) {
            let width = line_width(line) * sx;
            let mut along = x;
            for (run, k, offset, _) in runs(line) {
                let (rsx, rsy) = (sx * k, sy * k);
                let rbase = base + offset * rsy;
                // A mirrored line covers the mirrored span but still reads left to right, so that
                // a search finds its words.
                let (left, shear) = if t.style.mirrored {
                    (-(x + width) + (along - x), -tilt)
                } else {
                    (along, tilt)
                };
                self.invisible(&run, turn, (left - shear * (rbase - base), rbase), (rsx, rsy), shear);
                along += advance(&run) * rsx;
            }
        }
    }

    /// The invisible text over an outline-font text, stretched to the outline's advance.
    fn over_outline(&mut self, t: &TextItem) {
        let Some(face) = t.font.as_deref().and_then(|f| self.fonts.find(f, t.style.bold, t.style.italic)) else { return };
        let Some(o) = self.fonts.tessellate(&face, &t.text, t.size.0.max(1)) else { return };
        let text: String = t.text.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
        let (wide, units) = (o.advance as f64, advance(&text));
        if wide <= 0.0 || units <= 0.0 {
            return;
        }
        // Justified as `ticad_model::font` places the outline.
        let dx = match t.h {
            HAlign::Left => 0.0,
            HAlign::Center => -wide / 2.0,
            HAlign::Right => -wide,
        };
        let dy = match t.v {
            VAlign::Top => o.ascent as f64,
            VAlign::Center => (o.ascent - o.descent) as f64 / 2.0,
            VAlign::Bottom => -(o.descent as f64),
        };
        let left = if t.style.mirrored { -(dx + wide) } else { dx };
        let turn = Turn::new(t.at, t.placement(Point::ZERO, 0.0).1);
        self.invisible(&text, turn, (left, dy), (wide / units, t.size.0 as f64), 0.0);
    }

    fn document(&mut self) -> Vec<u8> {
        let mut file = File::default();
        let (catalog, tree, resources) = (file.reserve(), file.reserve(), file.reserve());
        let extras = std::mem::take(&mut self.extras);
        let info = file.add(extras.info(&self.options.extras, self.options.created.as_deref()));

        let groups: Vec<usize> = self.layers.iter().map(|name| file.add(format!("<< /Type /OCG /Name {} >>", pdf_string(name)))).collect();
        let mut res = String::from("<< /ProcSet [/PDF /Text] /Font <<");
        for (i, chars) in self.chars.chunks(CODES).enumerate() {
            let font = add_font(&mut file, chars);
            let _ = write!(res, " /F{i} {font} 0 R");
        }
        res.push_str(" >> /Properties <<");
        for (i, group) in groups.iter().enumerate() {
            let _ = write!(res, " /oc{i} {group} 0 R");
        }
        res.push_str(" >> /ExtGState <<");
        for &a in &self.alphas {
            let v = num(f64::from(a) / 255.0);
            let _ = write!(res, " /GS{a} << /Type /ExtGState /ca {v} /CA {v} >>");
        }
        res.push_str(" >> >>");
        file.set(resources, res);

        let pages = std::mem::take(&mut self.pages);
        // Bookmarks and pop-ups point at pages, so their numbers come first.
        let kids: Vec<usize> = pages.iter().map(|_| file.reserve()).collect();
        let windows: Vec<Rect> = pages.iter().map(|p| p.window).collect();
        let annotations = extras.popups(&mut file, &kids, &windows);
        for ((mut page, &number), annotations) in pages.into_iter().zip(&kids).zip(annotations) {
            page.end_layer();
            let content = file.add_stream(page.content.as_bytes());
            let (w, h) = (num(page.size.0), num(page.size.1));
            let annotations = if annotations.is_empty() { String::new() } else { format!(" /Annots [{}]", refs(&annotations)) };
            file.set(number, format!(
                "<< /Type /Page /Parent {tree} 0 R /MediaBox [0 0 {w} {h}] /Resources {resources} 0 R /Contents {content} 0 R{annotations} >>"
            ));
        }
        let outline = extras.outline(&mut file, &kids, &windows);
        let outline = outline.map_or_else(String::new, |o| format!(" /Outlines {o} 0 R /PageMode /UseOutlines"));
        file.set(tree, format!("<< /Type /Pages /Kids [{}] /Count {} >>", refs(&kids), kids.len()));
        let groups = refs(&groups);
        file.set(
            catalog,
            format!("<< /Type /Catalog /Pages {tree} 0 R{outline} /OCProperties << /OCGs [{groups}] /D << /Order [{groups}] /ON [{groups}] >> >> >>"),
        );
        self.layers.clear();
        self.alphas.clear();
        self.chars.clear();
        self.codes.clear();
        file.finish(catalog, info)
    }
}

impl Plotter for PdfPlotter {
    fn begin_page(&mut self, page: &Page) {
        if let Some(last) = self.pages.last_mut() {
            last.end_layer();
        }
        let window = page_window(page, self.options.page);
        let size = (window.width() as f64 / 1e6 * PT_PER_MM, window.height() as f64 / 1e6 * PT_PER_MM);
        let (x, y) = mm(window.min);
        // Everything after this is in board millimetres with y down.
        let mut content = format!(
            "{k:.9} 0 0 -{k:.9} {} {} cm\n1 J 1 j\n",
            num(-x * PT_PER_MM),
            num(size.1 + y * PT_PER_MM),
            k = PT_PER_MM,
        );
        if let Some(background) = page.background {
            let [r, g, b] = background.map(|c| num(f64::from(c) / 255.0));
            let (w, h) = (num(window.width() as f64 / 1e6), num(window.height() as f64 / 1e6));
            let _ = write!(content, "q\n{r} {g} {b} rg\n{} {} {w} {h} re\nf\nQ\n", num(x), num(y));
        }
        self.pages.push(PageData { size, window, content, in_layer: false });
    }

    fn describes_components(&self) -> bool {
        true
    }

    fn components(&mut self, snapshot: &Snapshot, placed: &[Placed]) {
        self.extras.components(&self.options.extras, snapshot, placed);
    }

    fn begin_layer(&mut self, layer: &PlotLayer) {
        self.extras.page(layer.id, &layer.name);
        let group = self.layers.iter().position(|n| *n == layer.name).unwrap_or_else(|| {
            self.layers.push(layer.name.clone());
            self.layers.len() - 1
        });
        let [r, g, b, a] = layer.color;
        if a < u8::MAX && !self.alphas.contains(&a) {
            self.alphas.push(a);
        }
        let page = self.pages.last_mut().expect("a page is begun before its layer");
        page.end_layer();
        page.in_layer = true;
        let [r, g, b] = [r, g, b].map(|c| num(f64::from(c) / 255.0));
        let _ = write!(page.content, "/OC /oc{group} BDC\nq\n{r} {g} {b} rg\n{r} {g} {b} RG\n");
        if a < u8::MAX {
            let _ = writeln!(page.content, "/GS{a} gs");
        }
    }

    fn line(&mut self, a: Point, b: Point, width: Nm) {
        self.polyline(&[a, b], width);
    }

    fn arc(&mut self, start: Point, mid: Point, end: Point, width: Nm) {
        let (s, m, e) = (mm(start), mm(mid), mm(end));
        if start == end {
            let center = ((s.0 + m.0) / 2.0, (s.1 + m.1) / 2.0);
            let radius = (m.0 - s.0).hypot(m.1 - s.1) / 2.0;
            if radius == 0.0 {
                return self.disc(start, width / 2);
            }
            self.width(width);
            let out = self.out();
            circle(out, center, radius);
            out.push_str("S\n");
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
        let turn = |p: (f64, f64)| (angle(p) - angle(s)).rem_euclid(std::f64::consts::TAU);
        // The way round that passes through `mid`.
        let sweep = if turn(m) <= turn(e) { turn(e) } else { turn(e) - std::f64::consts::TAU };
        self.width(width);
        let out = self.out();
        move_to(out, start);
        curve(out, center, (s.0 - center.0).hypot(s.1 - center.1), angle(s), sweep);
        out.push_str("S\n");
    }

    fn polygon(&mut self, rings: &[Vec<Point>], filled: bool, width: Nm) {
        if rings.iter().all(Vec::is_empty) {
            return;
        }
        if !filled || width > 0 {
            self.width(width);
        }
        let out = self.out();
        for ring in rings {
            let Some((&first, rest)) = ring.split_first() else { continue };
            move_to(out, first);
            rest.iter().for_each(|&p| line_to(out, p));
            out.push_str("h\n");
        }
        out.push_str(match (filled, width > 0) {
            (true, false) => "f\n",
            (true, true) => "B\n",
            (false, _) => "S\n",
        });
    }

    fn text(&mut self, text: &TextItem) {
        match outline_for(self.fonts, text, Point::ZERO, 0.0) {
            TextOutline::Outline(polys) => {
                self.polygon(&polys, true, 0);
                self.over_outline(text);
            }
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
                self.over_strokes(text, layout.pen);
            }
        }
    }

    fn end(&mut self) {
        let document = self.document();
        self.documents.push(document);
    }
}

impl FormatPlotter for PdfPlotter {
    fn finish(self: Box<Self>) -> Result<Vec<Vec<u8>>, String> {
        Ok(self.documents)
    }
}

// ---- Content stream operators. ----

fn mm(p: Point) -> (f64, f64) {
    (p.x as f64 / 1e6, p.y as f64 / 1e6)
}

/// A real number with at most six decimals.
pub(crate) fn num(v: f64) -> String {
    let s = format!("{v:.6}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s == "-0" { "0".into() } else { s.into() }
}

fn move_to(out: &mut String, p: Point) {
    let _ = writeln!(out, "{} {} m", fmt_mm(p.x), fmt_mm(p.y));
}

fn line_to(out: &mut String, p: Point) {
    let _ = writeln!(out, "{} {} l", fmt_mm(p.x), fmt_mm(p.y));
}

/// Bézier curves for the arc of `sweep` radians from angle `from`, at most a quarter turn each.
fn curve(out: &mut String, c: (f64, f64), r: f64, from: f64, sweep: f64) {
    let n = (sweep.abs() / std::f64::consts::FRAC_PI_2 - 1e-9).ceil().max(1.0);
    let step = sweep / n;
    let k = 4.0 / 3.0 * (step / 4.0).tan();
    for i in 0..n as u32 {
        let (a, b) = (from + step * f64::from(i), from + step * f64::from(i + 1));
        let ((sa, ca), (sb, cb)) = (a.sin_cos(), b.sin_cos());
        for (x, y) in [(ca - k * sa, sa + k * ca), (cb + k * sb, sb - k * cb), (cb, sb)] {
            let _ = write!(out, "{} {} ", num(c.0 + r * x), num(c.1 + r * y));
        }
        out.push_str("c\n");
    }
}

/// A closed circle.
fn circle(out: &mut String, c: (f64, f64), r: f64) {
    let _ = writeln!(out, "{} {} m", num(c.0 + r), num(c.1));
    curve(out, c, r, 0.0, std::f64::consts::TAU);
    out.push_str("h\n");
}

// ---- The embedded stroke font. ----

/// The advance of `text`, markup not applied, in ems.
fn advance(text: &str) -> f64 {
    text.chars().map(|c| line_width(c.encode_utf8(&mut [0; 4]))).sum()
}

/// A Type 3 font coding `chars` from 1, with their Unicode values; the object number.
fn add_font(file: &mut File, chars: &[char]) -> usize {
    let (mut procs, mut differences, mut widths, mut unicode) = (String::new(), String::new(), String::new(), String::new());
    // Lower left and upper right of every glyph, pen included.
    let mut bbox = [0.0_f64; 4];
    for (i, &c) in chars.iter().enumerate() {
        let code = i + 1;
        let width = advance(c.encode_utf8(&mut [0; 4])) * 1000.0;
        // The stroke layout of one glyph, left aligned with its baseline `GLYPH_SIZE` down.
        let (strokes, _) = stroke(Point::ZERO, c.encode_utf8(&mut [0; 4]), (GLYPH_SIZE, GLYPH_SIZE), 0, 0.0, false, "left top");
        let mut glyph = format!("{} 0 d0\n{GLYPH_PEN} w 1 J 1 j\n", num(width));
        for points in &strokes {
            for (j, p) in points.iter().enumerate() {
                let (x, y) = (p.x as f64 / 1000.0, (GLYPH_SIZE - p.y) as f64 / 1000.0);
                let pen = f64::from(GLYPH_PEN) / 2.0;
                bbox = [bbox[0].min(x - pen), bbox[1].min(y - pen), bbox[2].max(x + pen), bbox[3].max(y + pen)];
                let _ = writeln!(glyph, "{} {} {}", num(x), num(y), if j == 0 { "m" } else { "l" });
            }
        }
        if !strokes.is_empty() {
            glyph.push_str("S\n");
        }
        bbox[2] = bbox[2].max(width);
        let _ = write!(procs, " /g{code} {} 0 R", file.add_stream(glyph.as_bytes()));
        let _ = write!(differences, " /g{code}");
        let _ = write!(widths, " {}", num(width));
        let _ = write!(unicode, "<{code:02X}> <");
        c.encode_utf16(&mut [0; 2]).iter().for_each(|u| {
            let _ = write!(unicode, "{u:04X}");
        });
        unicode.push_str(">\n");
    }
    let mut cmap = String::from(
        "/CIDInit /ProcSet findresource begin\n12 dict begin\nbegincmap\n\
         /CIDSystemInfo << /Registry (Adobe) /Ordering (UCS) /Supplement 0 >> def\n\
         /CMapName /Adobe-Identity-UCS def\n/CMapType 2 def\n\
         1 begincodespacerange\n<00> <FF>\nendcodespacerange\n",
    );
    // A block of a character map holds at most 100 entries.
    let entries: Vec<&str> = unicode.lines().collect();
    for block in entries.chunks(100) {
        let _ = write!(cmap, "{} beginbfchar\n{}\nendbfchar\n", block.len(), block.join("\n"));
    }
    cmap.push_str("endcmap\nCMapName currentdict /CMap defineresource pop\nend\nend\n");
    let cmap = file.add_stream(cmap.as_bytes());
    let bbox = bbox.map(num).join(" ");
    file.add(format!(
        "<< /Type /Font /Subtype /Type3 /FontBBox [{bbox}] /FontMatrix [0.001 0 0 0.001 0 0] \
         /CharProcs <<{procs} >> /Encoding << /Type /Encoding /Differences [1{differences} ] >> \
         /FirstChar 1 /LastChar {} /Widths [{widths} ] /Resources << /ProcSet [/PDF] >> /ToUnicode {cmap} 0 R >>",
        chars.len()
    ))
}

// ---- The file. ----

/// The objects of a document; object `n` is at `n - 1`.
#[derive(Default)]
pub(crate) struct File(Vec<Vec<u8>>);

impl File {
    pub(crate) fn reserve(&mut self) -> usize {
        self.0.push(Vec::new());
        self.0.len()
    }

    pub(crate) fn set(&mut self, number: usize, body: String) {
        self.0[number - 1] = body.into_bytes();
    }

    pub(crate) fn add(&mut self, body: String) -> usize {
        self.0.push(body.into_bytes());
        self.0.len()
    }

    /// A compressed stream object.
    fn add_stream(&mut self, data: &[u8]) -> usize {
        self.add_stream_with("", data)
    }

    /// A compressed stream object with the dictionary entries `entries`.
    pub(crate) fn add_stream_with(&mut self, entries: &str, data: &[u8]) -> usize {
        let packed = miniz_oxide::deflate::compress_to_vec_zlib(data, 6);
        let mut body = format!("<< {entries}/Length {} /Filter /FlateDecode >>\nstream\n", packed.len()).into_bytes();
        body.extend_from_slice(&packed);
        body.extend_from_slice(b"\nendstream");
        self.0.push(body);
        self.0.len()
    }

    fn finish(self, root: usize, info: usize) -> Vec<u8> {
        // The comment's high bytes mark the file as binary.
        let mut out = b"%PDF-1.5\n%\xE2\xE3\xCF\xD3\n".to_vec();
        let mut table = format!("xref\n0 {}\n0000000000 65535 f \n", self.0.len() + 1);
        for (i, body) in self.0.iter().enumerate() {
            let _ = writeln!(table, "{:010} 00000 n ", out.len());
            out.extend_from_slice(format!("{} 0 obj\n", i + 1).as_bytes());
            out.extend_from_slice(body);
            out.extend_from_slice(b"\nendobj\n");
        }
        let start = out.len();
        let _ = write!(table, "trailer\n<< /Size {} /Root {root} 0 R /Info {info} 0 R >>\nstartxref\n{start}\n%%EOF\n", self.0.len() + 1);
        out.extend_from_slice(table.as_bytes());
        out
    }
}

fn refs(objects: &[usize]) -> String {
    objects.iter().map(|n| format!("{n} 0 R")).collect::<Vec<_>>().join(" ")
}

/// A PDF text string: a literal for printable ASCII, else UTF-16 with a byte order mark.
pub(crate) fn pdf_string(s: &str) -> String {
    if s.bytes().all(|b| (0x20..0x7f).contains(&b)) {
        return format!("({})", s.replace('\\', "\\\\").replace('(', "\\(").replace(')', "\\)"));
    }
    let hex: String = s.encode_utf16().map(|u| format!("{u:04X}")).collect();
    format!("<FEFF{hex}>")
}
