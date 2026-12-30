//! T4.045: the PostScript and HPGL plotters (ARCH_OUT_005). PostScript is structure-checked and,
//! where Ghostscript is installed, rasterised against the canvas renderer; HPGL is read back by a
//! small interpreter of the pen commands.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;

use ticad_fab::framework::{run_outputs, OutputDef, Registry, Settings, Snapshot};
use ticad_model::font::FontDb;
use ticad_model::{Board, Graphic, GraphicGeom, LayerId, NetId, Nm, Point, Rect, Shape, Track, TrackGeom};
use ticad_plot::pdf::BOARD_MARGIN;
use ticad_plot::{plot_files, BoardAppearance, Formats, PlotFiles, PlotOptions};
use ticad_render::{Gpu, Scene, SceneLayer, ViewRequest};

/// Nanometres of one plotter unit, 0.025 mm.
const PLU: f64 = 25_000.0;

fn corpus_path(dir: &str, file: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../corpus/boards").join(dir).join(file)
}

/// The corpus board `file` of `dir`. None only when the corpus is switched off.
fn load(dir: &str, file: &str) -> Option<Snapshot> {
    if std::env::var_os("TICAD_NO_CORPUS").is_some() {
        return None;
    }
    let (board, _) = ticad_model::load(corpus_path(dir, &format!("{file}.kicad_pcb"))).unwrap();
    Some(Snapshot::new(Arc::new(board), file))
}

/// A temporary directory, removed when dropped.
struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> TempDir {
        let dir = std::env::temp_dir().join(format!("ticad-legacy-{tag}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        TempDir(dir)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn settings(entries: &[(&str, toml::Value)]) -> Settings {
    let mut s = Settings::new();
    for (k, v) in entries {
        s.set(*k, v.clone());
    }
    s
}

fn text(v: &str) -> toml::Value {
    toml::Value::String(v.into())
}

/// The documents of a plot of `layers` in `format`, as text.
fn plot_text(snapshot: &Snapshot, layers: &[LayerId], files: PlotFiles, format: &str, s: &Settings) -> Vec<String> {
    let formats = Formats::builtin();
    let options = PlotOptions { layers: Some(layers.to_vec()), files, ..PlotOptions::default() };
    plot_files(snapshot, &BoardAppearance, &options, formats.get(format).unwrap(), s)
        .unwrap()
        .into_iter()
        .map(|f| String::from_utf8(f.bytes).expect("ASCII"))
        .collect()
}

/// The part of the board a `page = "board"` plot shows.
fn board_window(board: &Board) -> Rect {
    board.bbox().inflate(BOARD_MARGIN)
}

// ---- HPGL. ----

type Xy = (f64, f64);

/// The pen-down movements of one page, in plotter units.
#[derive(Default)]
struct HpglPage {
    segments: Vec<(Xy, Xy)>,
    /// Number of times the pen was put down.
    downs: usize,
}

struct Hpgl {
    pages: Vec<HpglPage>,
    pens: Vec<u32>,
    thickness: f64,
}

/// Interpret the command stream. An unknown command, a stroke with no pen selected and a pen
/// left selected at the end are failures.
fn interpret(source: &str) -> Hpgl {
    assert!(source.is_ascii());
    let mut out = Hpgl { pages: vec![HpglPage::default()], pens: Vec::new(), thickness: 0.0 };
    let (mut pos, mut pen, mut absolute, mut initialised) = ((0.0, 0.0), 0_u32, false, false);
    for command in source.split(';').map(str::trim).filter(|c| !c.is_empty()) {
        let (name, rest) = command.split_at(2);
        let args: Vec<f64> = rest.split(',').filter(|a| !a.is_empty()).map(|a| a.trim().parse().expect(command)).collect();
        match name {
            "IN" => initialised = true,
            "PA" => absolute = true,
            "SP" => {
                pen = args[0] as u32;
                if pen != 0 {
                    out.pens.push(pen);
                }
            }
            "PT" => out.thickness = args[0],
            "PG" => out.pages.push(HpglPage::default()),
            "PU" | "PD" => {
                assert!(initialised && absolute, "movement before IN and PA");
                assert_eq!(args.len() % 2, 0, "{command}");
                assert!(args.iter().all(|a| a.fract() == 0.0), "plotter units are integers: {command}");
                let down = name == "PD";
                let page = out.pages.last_mut().unwrap();
                if down {
                    assert_ne!(pen, 0, "drawing with no pen");
                    page.downs += 1;
                    if args.is_empty() {
                        page.segments.push((pos, pos));
                    }
                }
                for p in args.chunks(2) {
                    let next = (p[0], p[1]);
                    if down {
                        page.segments.push((pos, next));
                    }
                    pos = next;
                }
            }
            other => panic!("unexpected HPGL command {other}"),
        }
    }
    assert_eq!(pen, 0, "the pen is put away at the end");
    out
}

/// A board point in plotter units on a plot of `window`.
fn plu(window: Rect, p: Point) -> Xy {
    ((p.x - window.min.x) as f64 / PLU, (window.max.y - p.y) as f64 / PLU)
}

fn distance(p: Xy, (a, b): (Xy, Xy)) -> f64 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let length = dx * dx + dy * dy;
    let t = if length == 0.0 { 0.0 } else { (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / length).clamp(0.0, 1.0) };
    (p.0 - a.0 - t * dx).hypot(p.1 - a.1 - t * dy)
}

impl HpglPage {
    fn nearest(&self, p: Xy) -> f64 {
        self.segments.iter().map(|&s| distance(p, s)).fold(f64::INFINITY, f64::min)
    }
}

fn track_ends(t: &Track) -> [Point; 2] {
    match t.geom {
        TrackGeom::Segment { a, b } => [a, b],
        TrackGeom::Arc { start, end, .. } => [start, end],
    }
}

// ---- PostScript. ----

/// The structure of one document: its comments, its pages and nothing but ASCII short lines.
/// Returns the page sizes in points.
fn check_postscript(source: &str, labels: &[&str]) -> Vec<(f64, f64)> {
    assert!(source.starts_with("%!PS-Adobe-3.0\n"), "header");
    assert!(source.is_ascii() && source.lines().all(|l| l.len() <= 255), "7-bit, short lines");
    for comment in ["%%LanguageLevel: 2", "%%BoundingBox: 0 0 ", "%%EndComments", "%%BeginProlog", "%%EndProlog", "%%Trailer"] {
        assert!(source.lines().any(|l| l.starts_with(comment)), "no {comment}");
    }
    assert!(source.ends_with("%%EOF\n"));
    let pages = format!("%%Pages: {}", labels.len());
    assert!(source.lines().any(|l| l == pages), "no {pages}");
    let found: Vec<&str> = source.lines().filter(|l| l.starts_with("%%Page: ")).collect();
    let want: Vec<String> = labels.iter().enumerate().map(|(i, n)| format!("%%Page: ({n}) {}", i + 1)).collect();
    assert_eq!(found, want);
    assert_eq!(source.lines().filter(|l| *l == "showpage").count(), labels.len());
    let count = |word: &str| source.split_whitespace().filter(|w| *w == word).count();
    assert_eq!(count("gsave"), count("grestore"));
    assert_eq!((count("%%BeginPageSetup"), count("%%EndPageSetup")), (labels.len(), labels.len()));
    let sizes: Vec<(f64, f64)> = source
        .lines()
        .filter_map(|l| l.strip_prefix("<< /PageSize [")?.strip_suffix("] >> setpagedevice"))
        .map(|l| {
            let (w, h) = l.split_once(' ').unwrap();
            (w.parse().unwrap(), h.parse().unwrap())
        })
        .collect();
    assert_eq!(sizes.len(), labels.len(), "a page size for every page");
    sizes
}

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

/// The pages of `ps` as Ghostscript draws them at `px_per_mm`, or None without Ghostscript.
fn ghostscript(dir: &Path, ps: &str, px_per_mm: f64) -> Option<Vec<Coverage>> {
    let input = dir.join("plot.ps");
    std::fs::write(&input, ps).unwrap();
    let status = Command::new("gs")
        .args(["-q", "-dSAFER", "-dBATCH", "-dNOPAUSE", "-sDEVICE=pgmraw", "-dGraphicsAlphaBits=4"])
        .arg(format!("-r{}", px_per_mm * 25.4))
        .arg(format!("-sOutputFile={}", dir.join("page-%d.pgm").display()))
        .arg(&input)
        .status();
    let status = match status {
        Ok(s) => s,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return None,
        Err(e) => panic!("gs: {e}"),
    };
    assert!(status.success(), "Ghostscript rejects the file");
    let mut pages = Vec::new();
    loop {
        let path = dir.join(format!("page-{}.pgm", pages.len() + 1));
        let Ok(bytes) = std::fs::read(&path) else { break };
        std::fs::remove_file(path).unwrap();
        pages.push(read_pgm(&bytes));
    }
    Some(pages)
}

/// A binary PGM of 8 bits, as ink on white paper.
fn read_pgm(bytes: &[u8]) -> Coverage {
    let mut at = 0;
    let mut words = Vec::new();
    while words.len() < 4 {
        while bytes[at].is_ascii_whitespace() {
            at += 1;
        }
        let start = at;
        while !bytes[at].is_ascii_whitespace() {
            at += 1;
        }
        if bytes[start] == b'#' {
            while bytes[at] != b'\n' {
                at += 1;
            }
            continue;
        }
        words.push(std::str::from_utf8(&bytes[start..at]).unwrap());
    }
    assert_eq!((words[0], words[3]), ("P5", "255"));
    let (width, height): (usize, usize) = (words[1].parse().unwrap(), words[2].parse().unwrap());
    let ink = bytes[at + 1..].iter().map(|v| 255 - v).collect();
    Coverage { width, height, ink }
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

// req: REQ_OUT_053
#[test]
fn req_out_053_postscript_and_hpgl_plot_files() {
    let Some(snapshot) = load("pic_programmer", "pic_programmer") else { return };
    let board = &*snapshot.board;
    let layers = [LayerId::F_CU, LayerId::B_CU, LayerId::F_SILKS, LayerId::EDGE_CUTS];
    let labels = layers.map(|id| board.layers.iter().find(|d| d.id == id).map_or_else(|| id.name(), |d| d.name()));
    let labels: Vec<&str> = labels.iter().map(String::as_str).collect();
    let window = board_window(board);

    // Both formats come out of the output framework, one file for each layer.
    let mut registry = Registry::new();
    ticad_plot::register(&mut registry).unwrap();
    let run = |format: &str, extra: &[(&str, toml::Value)]| -> Vec<(String, String)> {
        let mut s = settings(extra);
        s.set("format", text(format));
        s.set("page", text("board"));
        s.set("layers", toml::Value::Array(layers.iter().map(|l| l.name().into()).collect()));
        let defs = [OutputDef { generator: "plot".into(), settings: s, name: None }];
        let files = run_outputs(&snapshot, &registry, &defs, None).unwrap();
        files.into_iter().map(|f| (f.name, String::from_utf8(f.bytes).unwrap())).collect()
    };
    let names = |files: &[(String, String)]| files.iter().map(|f| f.0.clone()).collect::<Vec<_>>();

    // PostScript: structure always, the picture where Ghostscript is installed.
    let ps = run("ps", &[]);
    assert_eq!(
        names(&ps),
        ["pic_programmer-F_Cu.ps", "pic_programmer-B_Cu.ps", "pic_programmer-F_SilkS.ps", "pic_programmer-Edge_Cuts.ps"]
    );
    let points = |nm: Nm| ticad_model::to_mm(nm) * 72.0 / 25.4;
    for ((_, source), label) in ps.iter().zip(&labels) {
        let (w, h) = check_postscript(source, &[label])[0];
        assert!((w - points(window.width())).abs() < 0.01 && (h - points(window.height())).abs() < 0.01);
    }
    let multi = run("ps", &[("multi_page", toml::Value::Boolean(true))]);
    assert_eq!(names(&multi), ["pic_programmer.ps"]);
    check_postscript(&multi[0].1, &labels);

    let dir = TempDir::new("gs");
    let ppmm = 16.0;
    if let Some(pages) = ghostscript(&dir.0, &multi[0].1, ppmm) {
        assert_eq!(pages.len(), layers.len(), "a printed page for every layer");
        if let Some(gpu) = gpu() {
            let scene = gpu.upload(&Scene::build(board, FontDb::system()));
            for (&layer, file) in layers.iter().zip(&pages) {
                let screen = canvas(&gpu, &scene, board, layer, window, ppmm);
                assert!(screen.width.abs_diff(file.width) <= 1 && screen.height.abs_diff(file.height) <= 1);
                for (from, to, what) in [(&screen, file, "on screen, not printed"), (file, &screen, "printed, not on screen")] {
                    let (missing, solid) = from.missing_from(to);
                    assert!(solid > 1000, "{}: {solid} solid pixels", layer.name());
                    assert!(missing * 500 < solid, "{}: {missing} of {solid} pixels {what}", layer.name());
                }
            }
        }
    }

    // HPGL: with a pen wider than the tracks and with one they are hatched by.
    let ends: Vec<(LayerId, Point)> =
        board.tracks.iter().flat_map(|t| track_ends(t).map(|p| (t.layer, p))).filter(|e| layers.contains(&e.0)).collect();
    assert!(ends.len() > 100, "the board has tracks");
    for (pen, diameter) in [(1_u32, 0.3_f64), (3, 0.1)] {
        let extra = [("pen", toml::Value::Integer(pen.into())), ("pen_diameter", toml::Value::Float(diameter))];
        let files = run("hpgl", &extra);
        assert_eq!(
            names(&files),
            ["pic_programmer-F_Cu.plt", "pic_programmer-B_Cu.plt", "pic_programmer-F_SilkS.plt", "pic_programmer-Edge_Cuts.plt"]
        );
        let plots: Vec<Hpgl> = files.iter().map(|f| interpret(&f.1)).collect();
        for plot in &plots {
            assert_eq!(plot.pens, [pen]);
            assert_eq!(plot.thickness, diameter);
            assert_eq!(plot.pages.len(), 1);
        }
        // The board outline is on the page, whose bottom left is the origin.
        let (w, h) = (window.width() as f64 / PLU, window.height() as f64 / PLU);
        let on_page = |p: Xy| p.0 >= 0.0 && p.1 >= 0.0 && p.0 <= w && p.1 <= h;
        assert!(plots[3].pages[0].segments.iter().all(|s| on_page(s.0) && on_page(s.1)));
        // Every track end point is under the pen.
        let reach = diameter * 1e6 / 2.0 / PLU + 1.0;
        for &(layer, end) in &ends {
            let index = layers.iter().position(|l| *l == layer).unwrap();
            let near = plots[index].pages[0].nearest(plu(window, end));
            assert!(near <= reach, "pen {diameter}: track end {end:?} on {} is {near} units away", layer.name());
        }
    }
    let multi = run("hpgl", &[("multi_page", toml::Value::Boolean(true))]);
    assert_eq!(names(&multi), ["pic_programmer.plt"]);
    let plot = interpret(&multi[0].1);
    assert_eq!(plot.pages.len(), layers.len());
    assert!(plot.pages.iter().all(|p| p.downs > 0));

    // The command reaches both formats.
    let out = TempDir::new("command");
    let copy = out.0.join("copy.kicad_pcb");
    std::fs::write(&copy, std::fs::read(corpus_path("pic_programmer", "pic_programmer.kicad_pcb")).unwrap()).unwrap();
    let commands = ticad_edit::commands::registry();
    let mut engine = ticad_engine::Engine::new();
    engine.open(&copy).unwrap();
    for (format, file) in [("ps", "copy-F_Cu.ps"), ("hpgl", "copy-F_Cu.plt")] {
        let params = ticad_engine::command::Params::new()
            .text("format", format)
            .text("layers", "F.Cu")
            .text("dir", &out.0.join("out").display().to_string());
        let reply = commands.invoke(&mut engine, "plot.layers", params);
        assert!(!reply.is_error, "{}", reply.text);
        assert!(out.0.join("out").join(file).is_file(), "{}", reply.text);
    }
}

// ---- Synthetic boards. ----

fn mm(x: f64, y: f64) -> Point {
    Point::new((x * 1e6).round() as Nm, (y * 1e6).round() as Nm)
}

fn graphic(geom: GraphicGeom, width: Nm, filled: bool) -> Graphic {
    Graphic { geom, layer: LayerId::F_SILKS, width, filled, net: NetId::default(), uuid: String::new() }
}

fn filled(points: &[Point]) -> Graphic {
    graphic(GraphicGeom::Poly(points.to_vec()), 0, true)
}

fn segment(a: Point, b: Point, width: Nm) -> Graphic {
    graphic(GraphicGeom::Simple(Shape::Segment { a, b }), width, false)
}

/// The HPGL plot of the silk layer of a board holding `graphics` with a 0.3 mm pen.
fn pen_plot(graphics: Vec<Graphic>) -> (HpglPage, Rect) {
    let mut board = Board::new();
    graphics.into_iter().for_each(|g| {
        board.graphics.push(g);
    });
    let window = board_window(&board);
    let snapshot = Snapshot::new(Arc::new(board), "synthetic");
    let s = settings(&[("page", text("board"))]);
    let documents = plot_text(&snapshot, &[LayerId::F_SILKS], PlotFiles::PerLayer, "hpgl", &s);
    let mut plot = interpret(&documents[0]);
    assert_eq!((plot.thickness, &plot.pens[..]), (0.3, &[1][..]), "the default pen");
    (plot.pages.remove(0), window)
}

/// Every point of a fine grid where `inside` holds (in mm) is under the 0.3 mm pen, and the pen
/// never goes where `allowed` does not hold.
fn assert_hatched(page: &HpglPage, window: Rect, inside: impl Fn(f64, f64) -> bool, allowed: impl Fn(f64, f64) -> bool) {
    let radius = 150_000.0 / PLU;
    let mut tested = 0;
    for i in 0..=300 {
        for j in 0..=300 {
            let (x, y) = (f64::from(i) * 0.05, f64::from(j) * 0.05);
            if inside(x, y) {
                tested += 1;
                let near = page.nearest(plu(window, mm(x, y)));
                assert!(near <= radius + 0.8, "({x}, {y}) is {near} units from the pen");
            }
        }
    }
    assert!(tested > 100);
    for &(a, b) in &page.segments {
        for k in 0..=50 {
            let t = f64::from(k) / 50.0;
            let p = (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t);
            let x = ticad_model::to_mm(window.min.x) + p.0 * 0.025;
            let y = ticad_model::to_mm(window.max.y) - p.1 * 0.025;
            assert!(allowed(x, y), "pen at ({x}, {y})");
        }
    }
}

#[test]
fn hpgl_hatches_fills_within_their_outlines() {
    let within = |x: f64, y: f64, x0: f64, y0: f64, x1: f64, y1: f64| x >= x0 && x <= x1 && y >= y0 && y <= y1;

    // A rectangle: covered, never overrun, and drawn without lifting the pen.
    let (page, window) = pen_plot(vec![filled(&[mm(1.0, 1.0), mm(11.0, 1.0), mm(11.0, 5.0), mm(1.0, 5.0)])]);
    assert_hatched(&page, window, |x, y| within(x, y, 1.07, 1.07, 10.93, 4.93), |x, y| within(x, y, 1.13, 1.13, 10.87, 4.87));
    assert_eq!(page.downs, 1, "outline and hatch in one stroke");

    // An L shape: the pen does not cut across the notch.
    let l = [mm(1.0, 1.0), mm(5.0, 1.0), mm(5.0, 9.0), mm(12.0, 9.0), mm(12.0, 13.0), mm(1.0, 13.0)];
    let (page, window) = pen_plot(vec![filled(&l)]);
    assert_hatched(
        &page,
        window,
        |x, y| within(x, y, 1.07, 1.07, 4.93, 12.93) || within(x, y, 1.07, 9.07, 11.93, 12.93),
        |x, y| {
            // The pen rounds the inner corner of the notch.
            let corner = within(x, y, 4.85, 9.0, 5.0, 9.15) && (x - 5.0).hypot(y - 9.0) >= 0.135;
            within(x, y, 1.13, 1.13, 4.87, 12.87) || within(x, y, 1.13, 9.13, 11.87, 12.87) || corner
        },
    );
    assert!(page.downs <= 3, "{} pen strokes", page.downs);

    // A wide ring keeps its hole.
    let ring = GraphicGeom::Simple(Shape::Circle { center: mm(7.0, 7.0), radius: 5_000_000 });
    let (page, window) = pen_plot(vec![graphic(ring, 2_000_000, false)]);
    let r = |x: f64, y: f64| (x - 7.0).hypot(y - 7.0);
    assert_hatched(&page, window, |x, y| (4.07..=5.93).contains(&r(x, y)), |x, y| (4.1..=5.9).contains(&r(x, y)));

    // A wide stroke is filled to its width; a fill narrower than the pen is not lost.
    let (page, window) = pen_plot(vec![segment(mm(2.0, 3.0), mm(12.0, 3.0), 1_000_000)]);
    let near = |x: f64, y: f64| (x - x.clamp(2.0, 12.0)).hypot(y - 3.0);
    assert_hatched(&page, window, |x, y| near(x, y) <= 0.45, |x, y| near(x, y) <= 0.37);
    let (page, window) = pen_plot(vec![filled(&[mm(1.0, 1.0), mm(11.0, 1.0), mm(11.0, 1.1), mm(1.0, 1.1)])]);
    assert!(page.nearest(plu(window, mm(6.0, 1.05))) <= 150_000.0 / PLU);
}

#[test]
fn hpgl_joins_connected_strokes_into_one_pen_stroke() {
    let w = 200_000;
    let (a, b, c, d, e) = (mm(1.0, 1.0), mm(5.0, 1.0), mm(8.0, 4.0), mm(8.0, 9.0), mm(2.0, 9.0));
    // A chain given out of order and in both directions is one stroke.
    let (page, window) = pen_plot(vec![segment(c, b, w), segment(d, e, w), segment(a, b, w), segment(c, d, w)]);
    assert_eq!((page.downs, page.segments.len()), (1, 4));
    for p in [a, b, c, d, e] {
        assert!(page.nearest(plu(window, p)) < 1.0);
    }
    // Four arms from one point need two strokes, and no fewer will do.
    let o = mm(5.0, 5.0);
    let (page, _) = pen_plot([a, b, c, d].map(|p| segment(o, p, w)).to_vec());
    assert_eq!((page.downs, page.segments.len()), (2, 4));
    // Strokes that do not touch stay apart.
    let (page, _) = pen_plot(vec![segment(a, b, w), segment(d, e, w)]);
    assert_eq!(page.downs, 2);
}

#[test]
fn legacy_arcs_go_the_right_way_round() {
    let layer = LayerId::F_SILKS;
    let on = |center: Point, radius: f64, degrees: f64| {
        let (s, c) = degrees.to_radians().sin_cos();
        Point::new(center.x + (radius * c).round() as Nm, center.y + (radius * s).round() as Nm)
    };
    let mut board = Board::new();
    let mut arcs = Vec::new();
    for (center, from, sweep) in [(mm(20.0, 20.0), 10.0, 250.0), (mm(50.0, 20.0), 30.0, -200.0), (mm(80.0, 20.0), 200.0, -75.0)] {
        let shape = Shape::Arc { start: on(center, 12e6, from), mid: on(center, 12e6, from + sweep / 2.0), end: on(center, 12e6, from + sweep) };
        board.graphics.push(graphic(GraphicGeom::Simple(shape), 600_000, false));
        arcs.push((center, from, sweep));
    }
    let window = board_window(&board);
    let snapshot = Snapshot::new(Arc::new(board), "arcs");
    let s = settings(&[("page", text("board"))]);

    let hpgl = plot_text(&snapshot, &[layer], PlotFiles::PerLayer, "hpgl", &s);
    let plot = interpret(&hpgl[0]);
    for &(center, from, sweep) in &arcs {
        for i in 0..=100 {
            let p = on(center, 12e6, from + sweep * f64::from(i) / 100.0);
            assert!(plot.pages[0].nearest(plu(window, p)) <= 7.0, "arc from {from} by {sweep} at step {i}");
        }
        // The other way round is not drawn.
        let other = on(center, 12e6, from + sweep / 2.0 + 180.0);
        assert!(plot.pages[0].nearest(plu(window, other)) > 40.0, "arc from {from} by {sweep} goes the wrong way");
    }

    let ps = plot_text(&snapshot, &[layer], PlotFiles::PerLayer, "ps", &s);
    assert_eq!(ps[0].lines().filter(|l| l.ends_with(" arc S")).count(), 1, "{}", ps[0]);
    assert_eq!(ps[0].lines().filter(|l| l.ends_with(" arcn S")).count(), 2, "{}", ps[0]);
    let dir = TempDir::new("arcs");
    let ppmm = 16.0;
    let (Some(pages), Some(gpu)) = (ghostscript(&dir.0, &ps[0], ppmm), gpu()) else { return };
    let scene = gpu.upload(&Scene::build(&snapshot.board, FontDb::system()));
    let screen = canvas(&gpu, &scene, &snapshot.board, layer, window, ppmm);
    for (from, to) in [(&screen, &pages[0]), (&pages[0], &screen)] {
        let (missing, solid) = from.missing_from(to);
        assert!(solid > 1000 && missing * 500 < solid, "{missing} of {solid} pixels differ");
    }
}

#[test]
fn legacy_plots_are_deterministic_and_check_their_settings() {
    let Some(snapshot) = load("pic_programmer", "pic_programmer") else { return };
    let layers = [LayerId::F_CU, LayerId::F_SILKS];
    for format in ["ps", "hpgl"] {
        let run = |threads: usize| {
            let pool = rayon::ThreadPoolBuilder::new().num_threads(threads).build().unwrap();
            pool.install(|| plot_text(&snapshot, &layers, PlotFiles::MultiPage, format, &Settings::new()))
        };
        assert_eq!(run(1), run(4), "{format}");
    }
    let formats = Formats::builtin();
    let bad = |format: &str, key: &str, value: toml::Value| {
        formats.get(format).unwrap().plotter(&settings(&[(key, value)])).is_err()
    };
    assert!(bad("ps", "page", text("a9")));
    assert!(bad("hpgl", "page", text("a9")));
    for pen in [0, 256, -1] {
        assert!(bad("hpgl", "pen", toml::Value::Integer(pen)), "pen {pen}");
    }
    for diameter in [0.0, -0.3, 11.0, f64::NAN] {
        assert!(bad("hpgl", "pen_diameter", toml::Value::Float(diameter)), "diameter {diameter}");
    }
}
