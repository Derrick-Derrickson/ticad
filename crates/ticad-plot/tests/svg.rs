//! T4.043: the SVG plotter (ARCH_OUT_005). Files are read back with a strict XML parser and
//! rasterised with resvg, an independent SVG renderer, against the canvas renderer.

use std::path::PathBuf;
use std::sync::Arc;

use resvg::tiny_skia;
use resvg::usvg;
use usvg::roxmltree::{Document, Node};

use ticad_fab::framework::{run_outputs, OutputDef, Registry, Settings, Snapshot};
use ticad_model::annot::{HAlign, TextItem, VAlign};
use ticad_model::font::FontDb;
use ticad_model::{Board, Graphic, GraphicGeom, LayerDef, LayerId, NetId, Nm, Point, Rect, Shape, TrackGeom};
use ticad_plot::svg::{SvgOptions, SvgPage, SvgPlotter, SvgText};
use ticad_plot::{plot, BoardAppearance, FormatPlotter, PlotFiles, PlotOptions};
use ticad_render::{Gpu, Scene, SceneLayer, ViewRequest};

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

fn options(precision: u8, page: SvgPage, text: SvgText) -> SvgOptions {
    SvgOptions { precision, page, text }
}

fn plot_with(snapshot: &Snapshot, layers: &[LayerId], files: PlotFiles, plotter: SvgPlotter) -> Vec<String> {
    let mut plotter = Box::new(plotter);
    let options = PlotOptions { layers: Some(layers.to_vec()), files, ..PlotOptions::default() };
    plot(snapshot, &BoardAppearance, &options, &mut *plotter);
    plotter.finish().unwrap().into_iter().map(|d| String::from_utf8(d).expect("UTF-8")).collect()
}

fn gpu() -> Option<Gpu> {
    match Gpu::new(Some("software")) {
        Ok(g) => Some(g),
        Err(e) => {
            // CI has lavapipe; a machine without it must opt out explicitly.
            assert!(std::env::var("TICAD_ALLOW_NO_SOFTWARE").is_ok(), "no software adapter ({e})");
            None
        }
    }
}

// ---- Reading the file. ----

/// A strict XML parse (no DTD), checked to hold drawing elements only and to refer to nothing
/// outside itself.
fn parse(svg: &str) -> Document<'_> {
    assert!(svg.starts_with("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n"), "XML declaration");
    let doc = Document::parse(svg).unwrap_or_else(|e| panic!("not well-formed: {e}"));
    let root = doc.root_element();
    assert_eq!(root.tag_name().name(), "svg");
    assert_eq!(root.tag_name().namespace(), Some("http://www.w3.org/2000/svg"));
    for node in doc.descendants() {
        assert!(!node.is_pi(), "processing instruction");
        if !node.is_element() {
            continue;
        }
        let name = node.tag_name().name();
        assert!(["svg", "g", "title", "path", "line", "circle", "text"].contains(&name), "element <{name}>");
        for a in node.attributes() {
            assert!(!a.name().starts_with("on"), "event handler {}", a.name());
            assert!(!["href", "src", "style", "class"].contains(&a.name()), "attribute {}", a.name());
            if a.name() != "font-family" {
                assert!(!a.value().contains("url(") && !a.value().contains("://"), "reference in {}", a.value());
            }
        }
    }
    doc
}

fn elements<'a, 'i>(doc: &'a Document<'i>, name: &'static str) -> impl Iterator<Item = Node<'a, 'i>> {
    doc.descendants().filter(move |n| n.is_element() && n.tag_name().name() == name)
}

/// The six numbers of a `matrix(..)` transform.
fn matrix<'a>(node: Node<'a, '_>) -> Vec<&'a str> {
    let t = node.attribute("transform").expect("transform");
    t.strip_prefix("matrix(").and_then(|t| t.strip_suffix(')')).expect("a matrix").split(' ').collect()
}

/// Every length and coordinate of the file, as written.
fn coordinates<'a>(doc: &'a Document) -> Vec<&'a str> {
    const NAMES: [&str; 12] = ["x1", "y1", "x2", "y2", "cx", "cy", "r", "width", "height", "stroke-width", "font-size", "textLength"];
    let mut out = Vec::new();
    for node in doc.descendants().filter(Node::is_element) {
        for a in node.attributes() {
            match a.name() {
                "viewBox" => out.extend(a.value().split(' ')),
                "transform" => out.extend(&matrix(node)[4..]),
                "d" => {
                    let mut words = a.value().split_whitespace();
                    while let Some(command) = words.next() {
                        match command {
                            "M" | "L" => out.extend(words.by_ref().take(2)),
                            "A" => {
                                out.extend(words.by_ref().take(2));
                                // Rotation and the two flags are not coordinates.
                                assert_eq!(words.next(), Some("0"));
                                assert_eq!(words.next(), Some("0"), "pieces are at most a quarter turn");
                                assert!(matches!(words.next(), Some("0" | "1")));
                                out.extend(words.by_ref().take(2));
                            }
                            "Z" => {}
                            other => panic!("path command {other}"),
                        }
                    }
                }
                name if NAMES.contains(&name) => out.push(a.value().trim_end_matches("mm")),
                _ => {}
            }
        }
    }
    out
}

fn decimals(number: &str) -> usize {
    number.split_once('.').map_or(0, |(_, f)| f.len())
}

/// `nm` as written with `precision` decimals of a millimetre, rounding half away from zero.
fn rounded(nm: Nm, precision: u32) -> f64 {
    let unit = 10_i64.pow(6 - precision);
    ((nm.abs() + unit / 2) / unit * unit * nm.signum()) as f64 / 1e6
}

fn view_box(doc: &Document) -> [f64; 4] {
    let v: Vec<f64> = doc.root_element().attribute("viewBox").expect("viewBox").split(' ').map(|n| n.parse().unwrap()).collect();
    v.try_into().expect("four numbers")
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

/// The document drawn black on white at `px_per_mm`.
fn raster(svg: &str, px_per_mm: f64) -> Coverage {
    let tree = usvg::Tree::from_str(svg, &usvg::Options::default()).expect("resvg reads the file");
    let [_, _, w_mm, h_mm] = view_box(&parse(svg));
    let (width, height) = ((w_mm * px_per_mm).round() as u32, (h_mm * px_per_mm).round() as u32);
    let mut pixmap = tiny_skia::Pixmap::new(width, height).expect("a pixmap");
    pixmap.fill(tiny_skia::Color::WHITE);
    // The tree's size is the page's millimetres as CSS pixels.
    let scale = (px_per_mm * w_mm) as f32 / tree.size().width();
    resvg::render(&tree, tiny_skia::Transform::from_scale(scale, scale), &mut pixmap.as_mut());
    let ink = pixmap.data().chunks(4).map(|p| 255 - p[0]).collect();
    Coverage { width: width as usize, height: height as usize, ink }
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

/// The SVG raster of each layer covers what the canvas covers, and nothing else.
fn assert_matches_canvas(snapshot: &Snapshot, layers: &[LayerId], documents: &[String], at_least: usize) {
    let Some(gpu) = gpu() else { return };
    let scene = gpu.upload(&Scene::build(&snapshot.board, FontDb::system()));
    let window = snapshot.board.bbox();
    // Fine enough that an outline 0.1 mm wide has solid pixels.
    let ppmm = 16.0;
    for (&layer, svg) in layers.iter().zip(documents) {
        let file = raster(svg, ppmm);
        let screen = canvas(&gpu, &scene, &snapshot.board, layer, window, ppmm);
        assert!(screen.width.abs_diff(file.width) <= 1 && screen.height.abs_diff(file.height) <= 1);
        for (from, to, what) in [(&screen, &file, "on screen, not in the SVG"), (&file, &screen, "in the SVG, not on screen")] {
            let (missing, solid) = from.missing_from(to);
            assert!(solid > at_least, "{}: {solid} solid pixels", layer.name());
            assert!(missing * 500 < solid, "{}: {missing} of {solid} pixels {what}", layer.name());
        }
    }
}

// req: REQ_OUT_050
#[test]
fn req_out_050_svg_precision_and_fit_page_to_board() {
    let Some(snapshot) = load("pic_programmer", "pic_programmer") else { return };
    let board = &*snapshot.board;
    let layers = [LayerId::F_CU, LayerId::B_CU, LayerId::F_SILKS, LayerId::EDGE_CUTS];
    let mut registry = Registry::new();
    ticad_plot::register(&mut registry).unwrap();
    let run = |precision: i64, page: &str, text: &str| -> Result<Vec<String>, String> {
        let mut settings = Settings::new();
        settings.set("format", toml::Value::String("svg".into()));
        settings.set("layers", toml::Value::Array(layers.iter().map(|l| l.name().into()).collect()));
        settings.set("precision", toml::Value::Integer(precision));
        settings.set("page", toml::Value::String(page.into()));
        settings.set("text", toml::Value::String(text.into()));
        let defs = [OutputDef { generator: "plot".into(), settings, name: None }];
        let files = run_outputs(&snapshot, &registry, &defs, None).map_err(|e| e.to_string())?;
        let names: Vec<&str> = files.iter().map(|f| f.name.as_str()).collect();
        assert_eq!(
            names,
            ["pic_programmer-F_Cu.svg", "pic_programmer-B_Cu.svg", "pic_programmer-F_SilkS.svg", "pic_programmer-Edge_Cuts.svg"]
        );
        Ok(files.into_iter().map(|f| String::from_utf8(f.bytes).unwrap()).collect())
    };

    let bbox = board.bbox();
    let (sheet_w, sheet_h) = board.sheet.effective_size();
    let segment = board
        .tracks
        .iter()
        .find_map(|t| match t.geom {
            TrackGeom::Segment { a, b } if t.layer == LayerId::F_CU && a != b => Some((a, b)),
            _ => None,
        })
        .expect("a track on F.Cu");

    for precision in [1_u8, 2, 4, 6] {
        let p = u32::from(precision);
        for (page, window) in [("board", bbox), ("sheet", Rect::from_points(Point::ZERO, Point::new(sheet_w, sheet_h)))] {
            let documents = run(precision.into(), page, "elements").unwrap();
            for svg in &documents {
                let doc = parse(svg);
                for n in coordinates(&doc) {
                    assert_eq!(decimals(n), usize::from(precision), "`{n}` at precision {precision}");
                }
                let want = [window.min.x, window.min.y, window.width(), window.height()].map(|v| rounded(v, p));
                let got = view_box(&doc);
                assert!(got.iter().zip(want).all(|(g, w)| (g - w).abs() < 1e-9), "{page} {precision}: {got:?} not {want:?}");
                // One user unit of the view box is one millimetre of the page.
                let size = |a| doc.root_element().attribute(a).unwrap().strip_suffix("mm").expect("millimetres").parse::<f64>().unwrap();
                assert_eq!((size("width"), size("height")), (got[2], got[3]));
            }
            // A track of the board, at the chosen precision.
            let (a, b) = segment;
            let ends = [a.x, a.y, b.x, b.y].map(|v| rounded(v, p));
            let doc = parse(&documents[0]);
            let written = elements(&doc, "line").any(|line| {
                ["x1", "y1", "x2", "y2"].iter().zip(ends).all(|(a, want)| (line.attribute(*a).unwrap().parse::<f64>().unwrap() - want).abs() < 1e-9)
            });
            assert!(written, "precision {precision}: no line {ends:?}");
        }
    }

    // The defaults: four decimals, and the sheet when the board lies on it.
    let plain = plot_with(&snapshot, &layers[..1], PlotFiles::PerLayer, SvgPlotter::new(SvgOptions::default()));
    let doc = parse(&plain[0]);
    assert!(coordinates(&doc).iter().all(|n| decimals(n) == 4));
    assert!(bbox.min.x >= 0 && bbox.max.x <= sheet_w && bbox.max.y <= sheet_h);
    assert_eq!(view_box(&doc), [0.0, 0.0, ticad_model::to_mm(sheet_w), ticad_model::to_mm(sheet_h)]);

    for bad in [0, 7, -1] {
        assert!(run(bad, "board", "elements").is_err(), "precision {bad} accepted");
    }
    assert!(run(4, "a9", "elements").is_err());
    assert!(run(4, "board", "curves").is_err());

    // The stroke fallback holds no text element, and it looks like the canvas.
    let strokes = run(4, "board", "strokes").unwrap();
    assert!(strokes.iter().all(|svg| elements(&parse(svg), "text").next().is_none()));
    assert_matches_canvas(&snapshot, &layers, &strokes, 1000);

    // The command reaches the format, on a copy of the board.
    let dir = std::env::temp_dir().join(format!("ticad-svg-command-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let copy = dir.join("copy.kicad_pcb");
    std::fs::write(&copy, std::fs::read(corpus_path("pic_programmer", "pic_programmer.kicad_pcb")).unwrap()).unwrap();
    let commands = ticad_edit::commands::registry();
    let mut engine = ticad_engine::Engine::new();
    engine.open(&copy).unwrap();
    let params = ticad_engine::command::Params::new()
        .text("format", "svg")
        .text("layers", "F.Cu,Edge.Cuts")
        .text("dir", &dir.join("out").display().to_string());
    let reply = commands.invoke(&mut engine, "plot.layers", params);
    let written: Vec<String> =
        ["copy-F_Cu.svg", "copy-Edge_Cuts.svg"].iter().filter_map(|n| std::fs::read_to_string(dir.join("out").join(n)).ok()).collect();
    let _ = std::fs::remove_dir_all(&dir);
    assert!(!reply.is_error, "{}", reply.text);
    assert_eq!(written.len(), 2, "{}", reply.text);
    written.iter().for_each(|svg| {
        parse(svg);
    });
}

fn at(x: i64, y: i64) -> Point {
    Point::new(x * 1_000_000, y * 1_000_000)
}

fn graphic(shape: Shape, width: Nm, layer: LayerId) -> Graphic {
    Graphic { geom: GraphicGeom::Simple(shape), layer, width, filled: false, net: NetId::default(), uuid: String::new() }
}

/// The arc of the circle about `center` from `from` degrees through `sweep` degrees.
fn arc(center: Point, radius: f64, from: f64, sweep: f64) -> Shape {
    let on = |degrees: f64| {
        let (s, c) = degrees.to_radians().sin_cos();
        Point::new(center.x + (radius * c).round() as Nm, center.y + (radius * s).round() as Nm)
    };
    Shape::Arc { start: on(from), mid: on(from + sweep / 2.0), end: on(from + sweep) }
}

#[test]
fn svg_arcs_stay_arcs_and_match_the_canvas() {
    let mut board = Board::new();
    let layer = LayerId::F_SILKS;
    board.graphics.push(graphic(Shape::Rect { a: at(0, 0), b: at(100, 60) }, 200_000, LayerId::EDGE_CUTS));
    let arcs = [
        arc(at(20, 20), 12e6, 10.0, 179.9),
        arc(at(50, 20), 12e6, 30.0, -180.1),
        arc(at(80, 20), 12e6, 0.0, 300.0),
        arc(at(20, 45), 10e6, 200.0, -75.0),
        arc(at(50, 45), 2e6, 0.0, 359.0),
        // Nearly straight.
        arc(at(70, 545), 500e6, 269.0, 2.0),
    ];
    let count = arcs.len();
    for shape in arcs {
        board.graphics.push(graphic(shape, 600_000, layer));
    }
    board.graphics.push(graphic(Shape::Circle { center: at(80, 45), radius: 8_000_000 }, 600_000, layer));
    let snapshot = Snapshot::new(Arc::new(board), "arcs");
    for precision in [3, 6] {
        let plotter = SvgPlotter::new(options(precision, SvgPage::Board, SvgText::Elements));
        let documents = plot_with(&snapshot, &[layer], PlotFiles::PerLayer, plotter);
        let doc = parse(&documents[0]);
        let paths: Vec<&str> = elements(&doc, "path").map(|p| p.attribute("d").unwrap()).collect();
        assert_eq!(paths.iter().filter(|d| d.contains(" A ")).count(), count, "{paths:?}");
        assert!(paths.iter().all(|d| !d.contains(" L ")), "arcs drawn as segments: {paths:?}");
        assert_eq!(elements(&doc, "circle").count(), 1, "the full circle");
        assert_matches_canvas(&snapshot, &[layer], &documents, 1000);
    }
}

/// Text that would be markup, or is not allowed in XML at all.
const HOSTILE: &str = "<script>alert(\"1\")</script> & 'two' ]]> <!-- -->";

#[test]
fn svg_is_well_formed_with_escaped_text_and_no_references() {
    let mut board = Board::new();
    let layer = LayerId::F_SILKS;
    let text = |t: &str, y| TextItem { text: t.into(), at: at(50, y), layer, ..TextItem::default() };
    board.texts.push(text(HOSTILE, 20));
    board.texts.push(text("bell\u{7}nul\u{0}ff\u{ffff}end", 30));
    board.texts.push(text("a  b\tc", 40));
    board.texts.push(TextItem { font: Some("\"/><script href='http://x'/>".into()), ..text("outline", 50) });
    let name = format!("silk {HOSTILE}");
    board.layers.retain(|d| d.id != layer);
    board.layers.push(LayerDef { id: layer, kind: "user".into(), user_name: Some(name.clone()), function: None });
    let snapshot = Snapshot::new(Arc::new(board), "hostile");

    let documents = plot_with(&snapshot, &[layer], PlotFiles::PerLayer, SvgPlotter::new(SvgOptions::default()));
    let doc = parse(&documents[0]);
    let texts: Vec<&str> = elements(&doc, "text").map(|t| t.text().unwrap()).collect();
    assert!(texts.contains(&HOSTILE), "{texts:?}");
    assert!(texts.contains(&"bell nul ff end"), "{texts:?}");
    assert!(texts.contains(&"a  b c"), "{texts:?}");
    let group = elements(&doc, "g").next().expect("a layer group");
    assert_eq!(group.attribute("id"), Some("F.SilkS"));
    assert_eq!(elements(&doc, "title").next().and_then(|t| t.text()), Some(name.as_str()));
    assert!(!documents[0].contains("<script") && !documents[0].contains("<!"), "unescaped markup");
    usvg::Tree::from_str(&documents[0], &usvg::Options::default()).expect("resvg reads the file");
}

/// One text of every style the placement depends on, with the words its elements hold.
fn styled_texts() -> Vec<(TextItem, Vec<&'static str>)> {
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
    let mut t = TextItem { angle: 180.0, h: HAlign::Right, ..item("kept", at(150, 20)) };
    t.style.keep_upright = true;
    add(t, &["kept"]);
    let mut t = item("mirrored U7", at(30, 50));
    t.style.mirrored = true;
    add(t, &["mirrored U7"]);
    let mut t = TextItem { h: HAlign::Left, angle: 15.0, ..item("V_{CC} ~{RESET}", at(70, 50)) };
    t.style.mirrored = true;
    t.style.italic = true;
    add(t, &["V", "CC", " ", "RESET"]);
    add(TextItem { v: VAlign::Top, h: HAlign::Right, ..item("first line\nsecond line", at(130, 50)) }, &["first line", "second line"]);
    let mut t = TextItem { frame: Some((30_000_000, 8_000_000)), h: HAlign::Left, v: VAlign::Top, ..item("boxed", at(20, 70)) };
    t.angle = 10.0;
    add(t, &["boxed"]);
    texts
}

#[test]
fn svg_text_elements_lie_where_the_strokes_do() {
    for (item, words) in styled_texts() {
        let mut board = Board::new();
        board.texts.push(item.clone());
        let snapshot = Snapshot::new(Arc::new(board), "styles");
        let plotter = SvgPlotter::new(options(6, SvgPage::Sheet, SvgText::Elements));
        let documents = plot_with(&snapshot, &[LayerId::F_SILKS], PlotFiles::PerLayer, plotter);
        let doc = parse(&documents[0]);
        let found: Vec<Node> = elements(&doc, "text").collect();
        assert_eq!(found.iter().map(|t| t.text().unwrap()).collect::<Vec<_>>(), words);

        let layout = item.layout(Point::ZERO, 0.0);
        let quad = layout.bbox.map(|p| (ticad_model::to_mm(p.x), ticad_model::to_mm(p.y)));
        // A glyph's advance starts a side bearing outside its ink, which is what the box holds.
        let slack = 0.3 * ticad_model::to_mm(item.size.0);
        // `p` in the stroke layout's box: its distances along the box's two edges.
        let along = |p: (f64, f64), end: (f64, f64)| {
            let (ux, uy) = (end.0 - quad[0].0, end.1 - quad[0].1);
            let length = ux.hypot(uy);
            let t = ((p.0 - quad[0].0) * ux + (p.1 - quad[0].1) * uy) / length;
            (-slack..=length + slack).contains(&t)
        };
        let mut covered = 0.0_f64;
        for node in found {
            let m: Vec<f64> = matrix(node).iter().map(|n| n.parse().unwrap()).collect();
            assert_eq!(m[0] * m[3] - m[1] * m[2] < 0.0, item.style.mirrored, "{}: mirroring", item.text);
            let length: f64 = node.attribute("textLength").unwrap().parse().unwrap();
            covered = covered.max(length);
            for (u, v) in [(0.0, 0.0), (length, 0.0)] {
                let p = (m[0] * u + m[2] * v + m[4], m[1] * u + m[3] * v + m[5]);
                assert!(along(p, quad[1]) && along(p, quad[3]), "{}: baseline end {p:?} outside {quad:?}", item.text);
            }
        }
        // The elements are stretched to the stroke layout's widths.
        let (ux, uy) = (quad[1].0 - quad[0].0, quad[1].1 - quad[0].1);
        if words.len() == 1 {
            let width = ux.hypot(uy) - ticad_model::to_mm(layout.pen);
            assert!((covered - width).abs() < 0.2 * width, "{}: {covered} of {width}", item.text);
        }

        // The fallback draws the same text as strokes.
        let plotter = SvgPlotter::new(options(6, SvgPage::Sheet, SvgText::Strokes));
        let strokes = plot_with(&snapshot, &[LayerId::F_SILKS], PlotFiles::PerLayer, plotter);
        let doc = parse(&strokes[0]);
        assert_eq!(elements(&doc, "text").count(), 0);
        let drawn = elements(&doc, "path").count() + elements(&doc, "line").count() + elements(&doc, "circle").count();
        assert_eq!(drawn, layout.strokes.len() + layout.frame.len(), "{}", item.text);
    }
}

#[test]
fn svg_outline_font_text_names_its_family() {
    let mut board = Board::new();
    let item = TextItem { text: "Outline C3".into(), at: at(40, 40), font: Some("Lato".into()), h: HAlign::Left, angle: 25.0, ..TextItem::default() };
    board.texts.push(item.clone());
    let snapshot = Snapshot::new(Arc::new(board), "outline");
    let fixture = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../ticad-model/tests/fixtures/test-font.ttf");
    let fonts: &'static FontDb = Box::leak(Box::new(FontDb::new(vec![fixture])));
    let plot_as = |text| {
        let plotter = SvgPlotter::with_fonts(options(6, SvgPage::Sheet, text), fonts);
        plot_with(&snapshot, &[LayerId::F_SILKS], PlotFiles::PerLayer, plotter).remove(0)
    };

    let svg = plot_as(SvgText::Elements);
    let doc = parse(&svg);
    let node = elements(&doc, "text").next().expect("a text element");
    assert_eq!((node.text(), node.attribute("font-family")), (Some("Outline C3"), Some("Lato")));

    // The fallback fills the font's own outlines.
    let svg = plot_as(SvgText::Strokes);
    let doc = parse(&svg);
    assert_eq!(elements(&doc, "text").count(), 0);
    let path = elements(&doc, "path").next().expect("the outlines");
    assert!(path.attribute("d").unwrap().contains(" Z") && path.attribute("fill").is_none());
}

#[test]
fn svg_one_file_holds_a_group_per_layer_and_is_deterministic() {
    let Some(snapshot) = load("video", "video") else { return };
    let layers = [LayerId::F_SILKS, LayerId::F_CU, LayerId::EDGE_CUTS];
    let run = |threads: usize| {
        let pool = rayon::ThreadPoolBuilder::new().num_threads(threads).build().unwrap();
        pool.install(|| plot_with(&snapshot, &layers, PlotFiles::MultiPage, SvgPlotter::new(SvgOptions::default())))
    };
    let one = run(1);
    assert_eq!(one.len(), 1);
    for threads in [3, 8] {
        assert!(run(threads) == one, "{threads} threads differ");
    }
    let doc = parse(&one[0]);
    // The first layer of the plot is topmost, so it is drawn last.
    let ids: Vec<&str> = elements(&doc, "g").map(|g| g.attribute("id").unwrap()).collect();
    assert_eq!(ids, ["Edge.Cuts", "F.Cu", "F.SilkS"]);

    let per_layer = plot_with(&snapshot, &layers, PlotFiles::PerLayer, SvgPlotter::new(SvgOptions::default()));
    assert_eq!(per_layer.len(), 3);
    for (document, layer) in per_layer.iter().zip(layers) {
        let doc = parse(document);
        let ids: Vec<&str> = elements(&doc, "g").map(|g| g.attribute("id").unwrap()).collect();
        assert_eq!(ids, [layer.name()]);
    }
}
