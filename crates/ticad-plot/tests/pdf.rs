//! T4.042: the PDF plotter (ARCH_OUT_005). Files are checked by a structural validator, then read
//! back with hayro, an independent PDF interpreter and rasteriser.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::Arc;

use hayro::hayro_interpret::hayro_syntax::page::Page as PdfPageRef;
use hayro::hayro_interpret::font::GlyphRun;
use hayro::hayro_interpret::hayro_syntax::Pdf;
use hayro::hayro_interpret::{
    interpret_page, BlendMode, ClipPath, Context, Device, DrawMode, DrawProps, Image, ImageDrawProps,
    InterpreterCache, InterpreterSettings, SoftMask, TransformExt,
};
use hayro::kurbo::{self, BezPath, Point as KPoint};
use hayro::vello_cpu::color::palette::css::WHITE;
use hayro::{render, PixmapSettings, RenderCache, RenderSettings};

use ticad_fab::framework::{run_outputs, OutputDef, OutputFile, Registry, Settings, Snapshot};
use ticad_model::annot::vars::resolved_graphic;
use ticad_model::annot::{HAlign, TextItem, VAlign};
use ticad_model::font::FontDb;
use ticad_model::{Board, GraphicGeom, LayerId, Nm, Point, Rect};
use ticad_plot::pdf::{page_window, PdfOptions, PdfPage, PdfPlotter};
use ticad_plot::{plot, BoardAppearance, FormatPlotter, Page, PlotFiles, PlotOptions};
use ticad_render::{Gpu, Scene, SceneLayer, ViewRequest};

/// PDF points per board millimetre.
const PT_PER_MM: f64 = 72.0 / 25.4;

fn corpus_off() -> bool {
    std::env::var_os("TICAD_NO_CORPUS").is_some()
}

fn corpus_path(dir: &str, file: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../corpus/boards").join(dir).join(file)
}

/// The corpus board `file` of `dir`. None only when the corpus is switched off.
fn load(dir: &str, file: &str) -> Option<Snapshot> {
    if corpus_off() {
        return None;
    }
    let (board, _) = ticad_model::load(corpus_path(dir, &format!("{file}.kicad_pcb"))).unwrap();
    Some(Snapshot::new(Arc::new(board), file))
}

fn plot_with(snapshot: &Snapshot, layers: &[LayerId], files: PlotFiles, plotter: PdfPlotter) -> Vec<Vec<u8>> {
    let mut plotter = Box::new(plotter);
    let options = PlotOptions { layers: Some(layers.to_vec()), files, ..PlotOptions::default() };
    plot(snapshot, &BoardAppearance, &options, &mut *plotter);
    plotter.finish().unwrap()
}

// ---- The validator. ----

fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack.windows(needle.len()).position(|w| w == needle)
}

/// One object of a validated file: its dictionary text and its stream, decompressed.
struct Object {
    dict: String,
    stream: Option<Vec<u8>>,
}

/// The object numbers `dict` refers to (`N 0 R`).
fn references(dict: &str) -> Vec<usize> {
    let words: Vec<&str> = dict.split(|c: char| c.is_whitespace() || "[]<>".contains(c)).filter(|w| !w.is_empty()).collect();
    words.windows(3).filter(|w| w[1] == "0" && w[2] == "R").map(|w| w[0].parse().expect("object number")).collect()
}

/// Checks the file structure a strict reader relies on: header, cross-reference offsets, trailer,
/// stream lengths and filters, and that every reference has an object. Panics on a fault.
fn validate(pdf: &[u8]) -> BTreeMap<usize, Object> {
    assert!(pdf.starts_with(b"%PDF-1."), "header");
    assert!(pdf.ends_with(b"%%EOF\n"), "end of file marker");
    let tail = std::str::from_utf8(&pdf[pdf.len() - 40..]).expect("trailer end");
    let xref_at: usize = tail.split("startxref\n").nth(1).expect("startxref").lines().next().unwrap().parse().unwrap();
    let xref = std::str::from_utf8(&pdf[xref_at..]).expect("cross-reference table is text");
    let mut lines = xref.lines();
    assert_eq!(lines.next(), Some("xref"), "startxref points at the table");
    let size: usize = lines.next().unwrap().strip_prefix("0 ").expect("one section from 0").parse().unwrap();
    assert_eq!(lines.next(), Some("0000000000 65535 f "), "free entry");
    let mut offsets = Vec::new();
    for _ in 1..size {
        let line = lines.next().expect("an entry for every object");
        assert_eq!(line.len(), 19, "entries are 20 bytes: {line:?}");
        offsets.push(line[..10].parse::<usize>().unwrap());
    }
    assert_eq!(lines.next(), Some("trailer"));
    let trailer = lines.next().unwrap();
    assert!(trailer.contains(&format!("/Size {size}")) && trailer.contains("/Root "), "{trailer}");

    let mut objects = BTreeMap::new();
    for (i, &at) in offsets.iter().enumerate() {
        let number = i + 1;
        let head = format!("{number} 0 obj\n");
        assert!(pdf[at..].starts_with(head.as_bytes()), "offset of object {number}");
        let body = &pdf[at + head.len()..];
        let end = find(body, b"endobj").expect("endobj");
        let object = match find(&body[..end], b">>\nstream\n") {
            Some(dict_end) => {
                let dict = String::from_utf8(body[..dict_end + 2].to_vec()).unwrap();
                let words: Vec<&str> = dict.split_whitespace().collect();
                let at = words.iter().position(|w| *w == "/Length").expect("/Length");
                let length: usize = words[at + 1].parse().unwrap();
                let data = &body[dict_end + b">>\nstream\n".len()..];
                assert!(data[length..].starts_with(b"\nendstream\nendobj\n"), "/Length of object {number}");
                assert!(dict.contains("/Filter /FlateDecode"), "stream {number} is compressed");
                let stream = miniz_oxide::inflate::decompress_to_vec_zlib(&data[..length]).expect("flate data");
                Object { dict, stream: Some(stream) }
            }
            None => Object { dict: String::from_utf8(body[..end].to_vec()).unwrap(), stream: None },
        };
        objects.insert(number, object);
    }
    for object in objects.values() {
        for r in references(&object.dict) {
            assert!(objects.contains_key(&r), "reference to missing object {r}");
        }
    }
    let pages = objects.values().filter(|o| o.dict.contains("/Type /Page ")).count();
    let tree = objects.values().find(|o| o.dict.contains("/Type /Pages")).expect("page tree");
    assert!(tree.dict.contains(&format!("/Count {pages}")), "{}", tree.dict);
    objects
}

/// Validates and parses one document; the interpreter must have nothing to warn about.
fn open(bytes: &[u8]) -> Pdf {
    validate(bytes);
    Pdf::new(bytes.to_vec()).unwrap_or_else(|e| panic!("hayro cannot read the file: {e:?}"))
}

fn settings() -> (InterpreterSettings, Arc<std::sync::Mutex<Vec<String>>>) {
    let warnings = Arc::new(std::sync::Mutex::new(Vec::new()));
    let sink = warnings.clone();
    let settings = InterpreterSettings {
        warning_sink: Arc::new(move |w| sink.lock().unwrap().push(format!("{w:?}"))),
        ..InterpreterSettings::default()
    };
    (settings, warnings)
}

// ---- Rasterising. ----

/// Ink coverage of a picture, 0 (none) to 255.
struct Coverage {
    width: usize,
    height: usize,
    ink: Vec<u8>,
}

impl Coverage {
    fn near(&self, x: usize, y: usize, at_least: u8) -> bool {
        (y.saturating_sub(1)..=(y + 1).min(self.height - 1))
            .any(|v| (x.saturating_sub(1)..=(x + 1).min(self.width - 1)).any(|u| self.ink[v * self.width + u] >= at_least))
    }

    /// The solid pixels of `self` with no ink of `other` within one pixel, and all solid pixels.
    fn missing_from(&self, other: &Coverage) -> (usize, usize) {
        let (mut missing, mut solid) = (0, 0);
        for y in 0..self.height.min(other.height) {
            for x in 0..self.width.min(other.width) {
                if self.ink[y * self.width + x] >= 200 {
                    solid += 1;
                    missing += usize::from(!other.near(x, y, 40));
                }
            }
        }
        (missing, solid)
    }
}

/// The page drawn black on white at `px_per_mm`.
fn raster(page: &PdfPageRef, px_per_mm: f64) -> Coverage {
    let (settings, warnings) = settings();
    let scale = (px_per_mm / PT_PER_MM) as f32;
    let pixmap = render(
        page,
        &RenderCache::new(),
        &settings,
        &RenderSettings::default(),
        &PixmapSettings { x_scale: scale, y_scale: scale, bg_color: WHITE },
    );
    assert_eq!(*warnings.lock().unwrap(), Vec::<String>::new());
    let ink = pixmap.data_as_u8_slice().chunks(4).map(|p| 255 - p[0]).collect();
    Coverage { width: pixmap.width() as usize, height: pixmap.height() as usize, ink }
}

/// What the canvas renderer draws of `layer` in the board window, white on black.
fn canvas(gpu: &Gpu, scene: &ticad_render::GpuScene, board: &Board, layer: LayerId, window: Rect, px_per_mm: f64) -> Coverage {
    let (w_mm, h_mm) = (ticad_model::to_mm(window.width()), ticad_model::to_mm(window.height()));
    let px = ((w_mm * px_per_mm).round() as u32, (h_mm * px_per_mm).round() as u32);
    let mut view = ViewRequest { px: Some(px), ..ViewRequest::default() }.resolve(board, &Default::default());
    view.size_mm = (f64::from(px.0) / px_per_mm, f64::from(px.1) / px_per_mm);
    view.center_mm = (
        ticad_model::to_mm(window.min.x) + view.size_mm.0 / 2.0,
        ticad_model::to_mm(window.min.y) + view.size_mm.1 / 2.0,
    );
    view.layers = [SceneLayer::ZoneFill(layer), SceneLayer::Board(layer)].map(|l| (l, [1.0; 4])).to_vec();
    view.background = [0.0; 3];
    let image = gpu.render_unculled(scene, &view);
    let ink = image.rgba.chunks(4).map(|p| p[0]).collect();
    Coverage { width: image.width as usize, height: image.height as usize, ink }
}

fn page_of(snapshot: &Snapshot) -> Page {
    Page { index: 0, count: 1, bbox: snapshot.board.bbox(), sheet: snapshot.board.sheet.clone(), background: None }
}

fn names(files: &[OutputFile]) -> Vec<&str> {
    files.iter().map(|f| f.name.as_str()).collect()
}

/// The names of the optional content groups of a file, in object order.
fn layer_groups(objects: &BTreeMap<usize, Object>) -> Vec<String> {
    objects
        .values()
        .filter_map(|o| o.dict.strip_prefix("<< /Type /OCG /Name (")?.split(')').next().map(str::to_owned))
        .collect()
}

// req: REQ_OUT_044
#[test]
fn req_out_044_pdf_one_file_per_layer_or_one_multipage_file() {
    let Some(snapshot) = load("pic_programmer", "pic_programmer") else { return };
    let layers = [LayerId::F_CU, LayerId::B_CU, LayerId::F_SILKS, LayerId::EDGE_CUTS];
    let mut registry = Registry::new();
    ticad_plot::register(&mut registry).unwrap();
    let run = |multi_page: bool, page: &str| {
        let mut settings = Settings::new();
        settings.set("format", toml::Value::String("pdf".into()));
        settings.set("layers", toml::Value::Array(layers.iter().map(|l| l.name().into()).collect()));
        settings.set("multi_page", toml::Value::Boolean(multi_page));
        settings.set("page", toml::Value::String(page.into()));
        let defs = [OutputDef { generator: "plot".into(), settings, name: None }];
        run_outputs(&snapshot, &registry, &defs, None).unwrap()
    };

    let single = run(false, "board");
    assert_eq!(
        names(&single),
        ["pic_programmer-F_Cu.pdf", "pic_programmer-B_Cu.pdf", "pic_programmer-F_SilkS.pdf", "pic_programmer-Edge_Cuts.pdf"]
    );
    let multi = run(true, "board");
    assert_eq!(names(&multi), ["pic_programmer.pdf"]);
    let all = open(&multi[0].bytes);
    assert_eq!(all.pages().len(), 4);
    // The board's own names for the layers.
    let layer_names: Vec<String> = layers
        .iter()
        .map(|&l| snapshot.board.layers.iter().find(|d| d.id == l).map(|d| d.name()).unwrap())
        .collect();
    assert_eq!(layer_groups(&validate(&multi[0].bytes)), layer_names);

    let window = page_window(&page_of(&snapshot), PdfPage::Board);
    let ppmm = 8.0;
    let gpu = match Gpu::new(Some("software")) {
        Ok(g) => Some(g),
        Err(e) => {
            // CI has lavapipe; a machine without it must opt out explicitly.
            assert!(std::env::var("TICAD_ALLOW_NO_SOFTWARE").is_ok(), "no software adapter ({e})");
            None
        }
    };
    let scene = gpu.as_ref().map(|g| g.upload(&Scene::build(&snapshot.board, FontDb::system())));
    for (i, &layer) in layers.iter().enumerate() {
        let one = open(&single[i].bytes);
        assert_eq!(one.pages().len(), 1);
        assert_eq!(layer_groups(&validate(&single[i].bytes)), [layer_names[i].clone()]);
        let pdf = raster(&all.pages()[i], ppmm);
        assert!(raster(&one.pages()[0], ppmm).ink == pdf.ink, "{}: one file and one page differ", layer_names[i]);
        assert!(pdf.ink.iter().any(|&v| v > 200), "{}: blank page", layer_names[i]);
        let (Some(gpu), Some(scene)) = (&gpu, &scene) else { continue };
        let screen = canvas(gpu, scene, &snapshot.board, layer, window, ppmm);
        assert!(screen.width.abs_diff(pdf.width) <= 1 && screen.height.abs_diff(pdf.height) <= 1);
        for (from, to, what) in [(&screen, &pdf, "on screen, not in the PDF"), (&pdf, &screen, "in the PDF, not on screen")] {
            let (missing, solid) = from.missing_from(to);
            assert!(solid > 1000, "{}: {solid} solid pixels", layer_names[i]);
            assert!(missing * 500 < solid, "{}: {missing} of {solid} pixels {what}", layer_names[i]);
        }
    }

    // The sheet as the page: its size, at 1:1.
    let sheet = run(true, "sheet");
    let (w, h) = snapshot.board.sheet.effective_size();
    for page in open(&sheet[0].bytes).pages().iter() {
        let (pw, ph) = page.render_dimensions();
        assert!((f64::from(pw) - ticad_model::to_mm(w) * PT_PER_MM).abs() < 0.01);
        assert!((f64::from(ph) - ticad_model::to_mm(h) * PT_PER_MM).abs() < 0.01);
    }
    // The board extents as the page.
    let (pw, ph) = all.pages()[0].render_dimensions();
    assert!((f64::from(pw) - ticad_model::to_mm(window.width()) * PT_PER_MM).abs() < 0.01);
    assert!((f64::from(ph) - ticad_model::to_mm(window.height()) * PT_PER_MM).abs() < 0.01);

    // The command reaches the format, on a copy of the board.
    let dir = std::env::temp_dir().join(format!("ticad-pdf-command-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let copy = dir.join("copy.kicad_pcb");
    std::fs::write(&copy, std::fs::read(corpus_path("pic_programmer", "pic_programmer.kicad_pcb")).unwrap()).unwrap();
    let commands = ticad_edit::commands::registry();
    let mut engine = ticad_engine::Engine::new();
    engine.open(&copy).unwrap();
    let params = ticad_engine::command::Params::new()
        .text("format", "pdf")
        .text("layers", "F.Cu,Edge.Cuts")
        .text("dir", &dir.join("out").display().to_string());
    let reply = commands.invoke(&mut engine, "plot.layers", params);
    let written: Vec<Vec<u8>> =
        ["copy-F_Cu.pdf", "copy-Edge_Cuts.pdf"].iter().filter_map(|n| std::fs::read(dir.join("out").join(n)).ok()).collect();
    let _ = std::fs::remove_dir_all(&dir);
    assert!(!reply.is_error, "{}", reply.text);
    assert_eq!(written.len(), 2, "{}", reply.text);
    written.iter().for_each(|bytes| assert_eq!(open(bytes).pages().len(), 1));
}

// ---- Text extraction. ----

/// One extracted glyph: its text and where its origin lies on the board.
#[derive(Debug)]
struct Glyph {
    text: String,
    at: Point,
}

/// Collects the glyphs of a page in content order.
#[derive(Default)]
struct Extract(Vec<(String, KPoint, bool)>);

impl<'a> Device<'a> for Extract {
    fn draw_path(&mut self, _: &BezPath, _: DrawProps<'a>, _: &DrawMode) {}
    fn push_clip_path(&mut self, _: &ClipPath) {}
    fn push_transparency_group(&mut self, _: f32, _: Option<SoftMask<'a>>, _: BlendMode, _: bool, _: bool) {}
    fn draw_glyph_run(&mut self, run: &GlyphRun<'_, 'a>, props: DrawProps<'a>, mode: &DrawMode) {
        for glyph in run.glyphs() {
            let text = match glyph.as_unicode().expect("every glyph maps to text") {
                hayro::hayro_interpret::hayro_cmap::BfString::Char(c) => c.to_string(),
                hayro::hayro_interpret::hayro_cmap::BfString::String(s) => s,
            };
            let origin = props.transform * glyph.transform() * KPoint::ZERO;
            self.0.push((text, origin, matches!(mode, DrawMode::Invisible)));
        }
    }
    fn draw_image(&mut self, _: Image<'a, '_>, _: ImageDrawProps<'a>) {}
    fn pop_clip(&mut self) {}
    fn pop_transparency_group(&mut self) {}
}

/// The glyphs of a page whose top left corner is `origin` on the board.
fn extract(pdf: &Pdf, page: &PdfPageRef, origin: Point) -> Vec<Glyph> {
    let (settings, warnings) = settings();
    let (w, h) = page.render_dimensions();
    let cache = InterpreterCache::new();
    let mut context = Context::new(
        page.initial_transform(true).to_kurbo(),
        kurbo::Rect::new(0.0, 0.0, f64::from(w), f64::from(h)),
        &cache,
        pdf.xref(),
        settings,
    );
    let mut device = Extract::default();
    interpret_page(page, &mut context, &mut device);
    assert_eq!(*warnings.lock().unwrap(), Vec::<String>::new());
    let nm = |pt: f64| (pt / PT_PER_MM * 1e6).round() as Nm;
    device
        .0
        .into_iter()
        .map(|(text, p, invisible)| {
            assert!(invisible, "text is laid over the drawn strokes, not painted");
            Glyph { text, at: Point::new(origin.x + nm(p.x), origin.y + nm(p.y)) }
        })
        .collect()
}

/// `p` lies in the rectangle with corners `quad` (in order), grown by `slack`.
fn inside(quad: [Point; 4], p: Point, slack: f64) -> bool {
    let f = |p: Point| (p.x as f64, p.y as f64);
    let (o, a, b) = (f(quad[0]), f(quad[1]), f(quad[3]));
    let p = f(p);
    let along = |end: (f64, f64)| {
        let (ux, uy) = (end.0 - o.0, end.1 - o.1);
        let length = ux.hypot(uy);
        let t = ((p.0 - o.0) * ux + (p.1 - o.1) * uy) / length;
        t >= -slack && t <= length + slack
    };
    along(a) && along(b)
}

/// The string is in the glyphs, in reading order, with every glyph origin in `quad`.
fn found(glyphs: &[Glyph], want: &str, quad: [Point; 4], slack: f64) -> bool {
    let n = want.chars().count();
    glyphs.windows(n).any(|w| w.iter().map(|g| g.text.as_str()).collect::<String>() == want && w.iter().all(|g| inside(quad, g.at, slack)))
}

/// The text a reader sees: markup removed, lines joined.
fn visible(text: &str) -> Vec<String> {
    text.lines().map(|line| ticad_model::text::runs(line).into_iter().map(|r| r.0).collect()).collect()
}

// req: REQ_OUT_045
#[test]
fn req_out_045_pdf_text_is_searchable() {
    let layers = [LayerId::F_SILKS, LayerId::B_SILKS, LayerId::F_FAB, LayerId::B_FAB];
    for (dir, file) in [("pic_programmer", "pic_programmer"), ("video", "video"), ("stickhub", "StickHub")] {
        let Some(snapshot) = load(dir, file) else { return };
        let board = &*snapshot.board;
        let documents = plot_with(&snapshot, &layers, PlotFiles::MultiPage, PdfPlotter::new(PdfOptions::default()));
        let pdf = open(&documents[0]);
        let origin = page_window(&page_of(&snapshot), PdfPage::Auto).min;
        let (mut references, mut values) = (0, 0);
        for (index, &layer) in layers.iter().enumerate() {
            let glyphs = extract(&pdf, &pdf.pages()[index], origin);
            for f in &board.footprints {
                for (_, graphic) in f.board_graphics().filter(|(_, g)| g.layer == layer) {
                    let graphic = resolved_graphic(board, Some(f), graphic);
                    let GraphicGeom::Text { item, .. } = &graphic.geom else { continue };
                    let is_reference = item.text == f.reference;
                    if item.text.is_empty() || !(is_reference || item.text == f.value) {
                        continue;
                    }
                    let quad = item.layout(Point::ZERO, 0.0).bbox;
                    let slack = 0.3 * item.size.0 as f64;
                    for line in visible(&item.text) {
                        assert!(found(&glyphs, &line, quad, slack), "{file} {} {}: `{line}` not found at {quad:?}", layer.name(), f.reference);
                    }
                    *if is_reference { &mut references } else { &mut values } += 1;
                }
            }
        }
        assert!(references > 20 && values > 20, "{file}: {references} references, {values} values");
    }
}

/// A board with one text of every style the placement depends on.
fn styled_board() -> (Board, Vec<(TextItem, Vec<&'static str>)>) {
    let at = |x: i64, y: i64| Point::new(x * 1_000_000, y * 1_000_000);
    let item = |text: &str, pos: Point| TextItem {
        text: text.into(),
        at: pos,
        layer: LayerId::F_SILKS,
        size: (2_000_000, 1_500_000),
        ..TextItem::default()
    };
    let mut texts = Vec::new();
    let mut add = |t: TextItem, words: &[&'static str]| texts.push((t, words.to_vec()));
    add(item("plain R12", at(30, 20)), &["plain R12"]);
    add(TextItem { angle: 37.0, ..item("slanted", at(60, 20)) }, &["slanted"]);
    add(TextItem { angle: 90.0, h: HAlign::Left, v: VAlign::Bottom, ..item("upward", at(90, 40)) }, &["upward"]);
    add(TextItem { angle: 180.0, ..item("upside", at(120, 20)) }, &["upside"]);
    let mut t = TextItem { angle: 180.0, h: HAlign::Right, ..item("kept", at(150, 20)) };
    t.style.keep_upright = true;
    add(t, &["kept"]);
    let mut t = item("mirrored U7", at(30, 50));
    t.style.mirrored = true;
    add(t, &["mirrored U7"]);
    let mut t = TextItem { h: HAlign::Left, angle: 15.0, ..item("V_{CC} ~{RESET}", at(70, 50)) };
    t.style.mirrored = true;
    t.style.italic = true;
    add(t, &["VCC RESET"]);
    add(TextItem { v: VAlign::Top, h: HAlign::Right, ..item("first line\nsecond line", at(130, 50)) }, &["first line", "second line"]);
    let mut t = TextItem { frame: Some((30_000_000, 8_000_000)), h: HAlign::Left, v: VAlign::Top, ..item("boxed", at(20, 70)) };
    t.angle = 10.0;
    add(t, &["boxed"]);
    let mut t = item("knocked out", at(80, 75));
    t.style.knockout = true;
    add(t, &["knocked out"]);
    // Characters outside the stroke font are drawn as `?` but stay searchable as themselves.
    add(item("4k7 \u{3a9} \u{b5}F (a\\b)", at(130, 75)), &["4k7 \u{3a9} \u{b5}F (a\\b)"]);
    add(TextItem { font: Some("Lato".into()), h: HAlign::Left, angle: 25.0, ..item("Outline C3", at(40, 100)) }, &["Outline C3"]);

    let mut board = Board::new();
    texts.iter().for_each(|(t, _)| {
        board.texts.push(t.clone());
    });
    (board, texts)
}

// req: REQ_OUT_045
#[test]
fn req_out_045_pdf_text_of_every_style_is_searchable() {
    let (board, texts) = styled_board();
    let snapshot = Snapshot::new(Arc::new(board), "styles");
    let fixture = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../ticad-model/tests/fixtures/test-font.ttf");
    let fonts: &'static FontDb = Box::leak(Box::new(FontDb::new(vec![fixture])));
    let plotter = PdfPlotter::with_fonts(PdfOptions { page: PdfPage::Sheet, ..PdfOptions::default() }, fonts);
    let documents = plot_with(&snapshot, &[LayerId::F_SILKS], PlotFiles::PerLayer, plotter);
    let pdf = open(&documents[0]);
    let glyphs = extract(&pdf, &pdf.pages()[0], Point::ZERO);
    for (item, words) in &texts {
        let quad = match item.font {
            // The outline text's own extents: advance to the right of the anchor at its angle.
            Some(_) => {
                let polys = match ticad_model::font::outline_for(fonts, item, Point::ZERO, 0.0) {
                    ticad_model::font::TextOutline::Outline(polys) => polys,
                    other => panic!("the fixture font was not used: {other:?}"),
                };
                let mut r = Rect::EMPTY;
                polys.iter().flatten().for_each(|p| r.add_point((*p - item.at).rotated(-item.angle) + item.at));
                let corner = |x, y| (Point::new(x, y) - item.at).rotated(item.angle) + item.at;
                [corner(r.min.x, r.min.y), corner(r.max.x, r.min.y), corner(r.max.x, r.max.y), corner(r.min.x, r.max.y)]
            }
            None => item.layout(Point::ZERO, 0.0).bbox,
        };
        let slack = 0.3 * item.size.0 as f64;
        for word in words {
            assert!(found(&glyphs, word, quad, slack), "`{word}` not found at {quad:?} in {glyphs:?}");
        }
    }
    // Nothing but those texts is in the page's text.
    let got: usize = glyphs.len();
    assert_eq!(got, texts.iter().flat_map(|(_, w)| w).map(|w| w.chars().count()).sum::<usize>());

    // The embedded font holds the glyphs used and no others.
    let objects = validate(&documents[0]);
    let font = objects.values().find(|o| o.dict.contains("/Subtype /Type3")).expect("an embedded font");
    assert!(font.dict.contains("/ToUnicode "), "{}", font.dict);
    let used: BTreeSet<char> = texts.iter().flat_map(|(_, w)| w).flat_map(|w| w.chars()).collect();
    assert!(font.dict.contains(&format!("/LastChar {} ", used.len())), "{}", font.dict);
    assert!(objects.values().any(|o| o.stream.as_ref().is_some_and(|s| s.starts_with(b"/CIDInit"))));
}

/// More characters than one font can code go into further fonts.
#[test]
fn pdf_splits_many_characters_over_fonts() {
    let mut board = Board::new();
    let text: String = (0..600).filter_map(|i| char::from_u32(0x4e00 + i)).collect();
    board.texts.push(TextItem { text: text.clone(), at: Point::new(150_000_000, 100_000_000), size: (500_000, 400_000), ..TextItem::default() });
    let snapshot = Snapshot::new(Arc::new(board), "many");
    let plotter = PdfPlotter::new(PdfOptions { page: PdfPage::Sheet, ..PdfOptions::default() });
    let documents = plot_with(&snapshot, &[LayerId::F_SILKS], PlotFiles::PerLayer, plotter);
    let fonts = validate(&documents[0]).values().filter(|o| o.dict.contains("/Subtype /Type3")).count();
    assert_eq!(fonts, 3);
    let pdf = open(&documents[0]);
    let got: String = extract(&pdf, &pdf.pages()[0], Point::ZERO).into_iter().map(|g| g.text).collect();
    assert_eq!(got, text);
}

#[test]
fn pdf_is_deterministic() {
    let Some(snapshot) = load("video", "video") else { return };
    let layers = [LayerId::F_CU, LayerId::F_SILKS, LayerId::EDGE_CUTS];
    let run = |threads: usize, created: Option<&str>| {
        let pool = rayon::ThreadPoolBuilder::new().num_threads(threads).build().unwrap();
        let options = PdfOptions { created: created.map(str::to_owned), ..PdfOptions::default() };
        pool.install(|| plot_with(&snapshot, &layers, PlotFiles::MultiPage, PdfPlotter::new(options)))
    };
    let one = run(1, None);
    assert_eq!(one.len(), 1);
    for threads in [1, 3, 8] {
        assert!(run(threads, None) == one, "{threads} threads differ");
    }
    for key in [&b"/CreationDate"[..], b"/ModDate", b"/ID "] {
        assert_eq!(find(&one[0], key), None);
    }
    let dated = run(1, Some("D:20260102030405Z"));
    assert!(find(&dated[0], b"/CreationDate (D:20260102030405Z)").is_some());

    // A second document from the same plotter starts afresh: each file stands alone.
    let per_layer = plot_with(&snapshot, &layers, PlotFiles::PerLayer, PdfPlotter::new(PdfOptions::default()));
    let alone = plot_with(&snapshot, &layers[1..2], PlotFiles::PerLayer, PdfPlotter::new(PdfOptions::default()));
    assert_eq!(per_layer.len(), 3);
    assert!(per_layer[1] == alone[0]);
}
