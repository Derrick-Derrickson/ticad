//! T4.002: the one board traversal behind every vector plot (ARCH_OUT_005).

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

use ticad_edit::appearance::{Appearance, ZoneDisplayMode};
use ticad_fab::framework::{run_outputs, OutputDef, Registry, Settings, Snapshot};
use ticad_model::annot::anchor::Anchor;
use ticad_model::annot::table::{Cell, Table};
use ticad_model::annot::vars::{resolved_graphic, resolved_text};
use ticad_model::annot::{Barcode, DimKind, Dimension, Leader, TextItem};
use ticad_model::{Board, Graphic, GraphicGeom, LayerId, PadShape, Point, Shape, TrackGeom};
use ticad_plot::{
    plot, Call, Formats, FormatPlotter, PlotFiles, PlotFormat, PlotGenerator, PlotOptions, Plotter,
    Primitive, RecordingPlotter,
};

fn corpus() -> Vec<PathBuf> {
    if std::env::var_os("TICAD_NO_CORPUS").is_some() {
        return Vec::new();
    }
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../corpus/boards");
    let mut out = Vec::new();
    for dir in std::fs::read_dir(root).expect("corpus/boards") {
        for file in std::fs::read_dir(dir.unwrap().path()).unwrap() {
            let path = file.unwrap().path();
            if path.extension().is_some_and(|e| e == "kicad_pcb") {
                out.push(path);
            }
        }
    }
    out.sort();
    assert!(!out.is_empty(), "no corpus boards");
    out
}

/// The corpus board `name`. None only when the corpus is switched off.
fn load(name: &str) -> Option<Snapshot> {
    let boards = corpus();
    if boards.is_empty() {
        return None;
    }
    let path = boards.into_iter().find(|p| p.file_stem().is_some_and(|s| s == name)).expect(name);
    let (board, _) = ticad_model::load(&path).unwrap();
    Some(Snapshot::new(Arc::new(board), name))
}

/// Lines, arcs, polygons and texts.
type Counts = [usize; 4];

fn counted(calls: &[Call]) -> BTreeMap<LayerId, Counts> {
    let mut out: BTreeMap<LayerId, Counts> = BTreeMap::new();
    let mut layer = None;
    for call in calls {
        match call {
            Call::BeginLayer(l) => {
                layer = Some(l.id);
                out.entry(l.id).or_default();
            }
            Call::Draw(p) => {
                let kind = match p {
                    Primitive::Line { .. } => 0,
                    Primitive::Arc { .. } => 1,
                    Primitive::Polygon { .. } => 2,
                    Primitive::Text(_) => 3,
                };
                out.get_mut(&layer.expect("a layer before drawing")).unwrap()[kind] += 1;
            }
            _ => {}
        }
    }
    out
}

fn graphic(c: &mut Counts, g: &Graphic) {
    match &g.geom {
        GraphicGeom::Simple(Shape::Segment { .. }) => c[0] += 1,
        GraphicGeom::Simple(Shape::Arc { .. }) => c[1] += 1,
        GraphicGeom::Simple(Shape::Circle { .. }) => c[if g.filled { 0 } else { 1 }] += 1,
        GraphicGeom::Simple(Shape::Rect { .. }) | GraphicGeom::Poly(_) => c[2] += 1,
        GraphicGeom::Text { item, .. } => {
            if !item.text.is_empty() {
                c[3] += 1;
                c[0] += if item.frame.is_some() { 4 } else { 0 };
            }
        }
    }
}

/// What the plot of `layers` must hold, counted from the model alone.
fn expected(b: &Board, layers: &[LayerId]) -> BTreeMap<LayerId, Counts> {
    let conn = ticad_conn::any_unused_pad_removal(b).then(|| {
        let idx = ticad_geom::CopperIndex::build(b);
        ticad_conn::compute(b, &idx)
    });
    let copper = b.copper_stack();
    let mut out = BTreeMap::new();
    for &l in layers {
        let mut c = Counts::default();
        for t in &b.tracks {
            if t.layer == l {
                c[if matches!(t.geom, TrackGeom::Arc { .. }) { 1 } else { 0 }] += 1;
            }
        }
        for (i, v) in b.vias.iter().enumerate() {
            let at = |x| copper.iter().position(|c| *c == x);
            let (a, z) = (at(v.layers.0).unwrap_or(0), at(v.layers.1).unwrap_or(copper.len() - 1));
            let spans = at(l).is_some_and(|k| k >= a.min(z) && k <= a.max(z));
            if spans && ticad_conn::copper_on(b, ticad_geom::ItemRef::Via(i as u32), l, conn.as_ref()) {
                c[0] += 1;
            }
        }
        for (fi, f) in b.footprints.iter().enumerate() {
            for (_, g) in f.board_graphics().filter(|(_, g)| g.layer == l) {
                graphic(&mut c, &resolved_graphic(b, Some(f), g));
            }
            for (pi, p) in f.pads.iter().enumerate() {
                let item = ticad_geom::ItemRef::Pad { fp: fi as u32, pad: pi as u32 };
                if !p.layers.contains(l) || (l.is_copper() && !ticad_conn::copper_on(b, item, l, conn.as_ref())) {
                    continue;
                }
                let p = if p.padstack.is_per_layer() { p.on_layer(l) } else { p.clone() };
                match &p.shape {
                    PadShape::Circle | PadShape::Oval => c[0] += 1,
                    PadShape::Custom { prims, .. } => {
                        c[2] += 1;
                        prims.iter().for_each(|g| graphic(&mut c, g));
                    }
                    _ => c[2] += 1,
                }
            }
            c[2] += f.barcodes.iter().filter(|x| x.layer == l && !f.is_private(l) && x.layout_in(b, Some(f)).is_ok()).count();
        }
        for g in b.graphics.iter().filter(|g| g.layer == l) {
            graphic(&mut c, &resolved_graphic(b, None, g));
        }
        for t in b.texts.iter().filter(|t| t.layer == l) {
            if !resolved_text(b, None, t).text.is_empty() {
                c[3] += 1;
                c[0] += if t.frame.is_some() { 4 } else { 0 };
            }
        }
        for t in b.tables.iter().filter(|t| t.layer == l) {
            let lay = t.layout(b);
            c[0] += lay.lines.len();
            c[3] += t.cell_texts(b).iter().filter(|t| !t.text.is_empty()).count();
        }
        for d in b.dimensions.iter().filter(|d| d.layer == l) {
            let lay = d.layout(b);
            c[0] += lay.lines.len();
            c[3] += lay.texts.iter().filter(|(_, s)| !s.is_empty()).count();
        }
        for d in b.leaders.iter().filter(|d| d.callout.layer == l) {
            c[0] += d.layout(b).lines.len();
            if !resolved_text(b, None, &d.callout).text.is_empty() {
                c[3] += 1;
                c[0] += if d.callout.frame.is_some() { 4 } else { 0 };
            }
        }
        c[2] += b.barcodes.iter().filter(|x| x.layer == l && x.layout_in(b, None).is_ok()).count();
        for z in b.zones.iter().filter(|z| z.keepout.is_none()) {
            c[2] += z.fills.iter().filter(|(zl, _)| *zl == l).count();
        }
        out.insert(l, c);
    }
    out
}

fn record(snapshot: &Snapshot, appearance: &Appearance, options: &PlotOptions) -> Vec<Call> {
    let mut rec = RecordingPlotter::default();
    plot(snapshot, appearance, options, &mut rec);
    rec.calls
}

fn options(layers: &[LayerId]) -> PlotOptions {
    PlotOptions { layers: Some(layers.to_vec()), ..PlotOptions::default() }
}

#[test]
fn plot_traversal_visits_every_visible_object() {
    let appearance = Appearance::default();
    let mut total = Counts::default();
    for path in corpus() {
        let (board, _) = ticad_model::load(&path).unwrap();
        let layers: Vec<LayerId> = board.layers.iter().map(|l| l.id).collect();
        let want = expected(&board, &layers);
        let snapshot = Snapshot::new(Arc::new(board), "board");
        let got = counted(&record(&snapshot, &appearance, &options(&layers)));
        assert_eq!(got, want, "{}", path.display());
        for c in got.values() {
            (0..4).for_each(|k| total[k] += c[k]);
        }
    }
    if !corpus().is_empty() {
        assert!(total.iter().all(|&n| n > 0), "every primitive kind occurs: {total:?}");
    }
}

#[test]
fn plot_uses_appearance_layer_set() {
    let Some(snapshot) = load("pic_programmer") else { return };
    let mut appearance = Appearance::default();
    let all: Vec<LayerId> = snapshot.board.layers.iter().map(|l| l.id).collect();
    for &l in &all {
        appearance.set_layer_visible(l, matches!(l, LayerId::F_CU | LayerId::EDGE_CUTS));
    }
    let red = ticad_edit::appearance::Color::rgb(255, 0, 0);
    appearance.set_layer_color(LayerId::F_CU, red);

    let calls = record(&snapshot, &appearance, &PlotOptions::default());
    let pages: Vec<_> = calls
        .iter()
        .filter_map(|c| match c {
            Call::BeginLayer(l) => Some((l.id, l.color)),
            _ => None,
        })
        .collect();
    assert_eq!(pages.iter().map(|p| p.0).collect::<Vec<_>>(), [LayerId::F_CU, LayerId::EDGE_CUTS]);
    assert_eq!(pages[0].1, [255, 0, 0, 255]);
    assert_eq!(counted(&calls), expected(&snapshot.board, &[LayerId::F_CU, LayerId::EDGE_CUTS]));

    // A hidden object class is not plotted.
    appearance.set_class_visible(ticad_edit::appearance::ObjectClass::Track, false);
    let without = counted(&record(&snapshot, &appearance, &PlotOptions::default()));
    let tracks = snapshot.board.tracks.iter().filter(|t| t.layer == LayerId::F_CU).count();
    assert!(tracks > 0);
    let sum = |c: &BTreeMap<LayerId, Counts>| c[&LayerId::F_CU].iter().sum::<usize>();
    assert_eq!(sum(&without), sum(&counted(&calls)) - tracks);
}

#[test]
fn plot_is_deterministic_across_thread_counts() {
    let appearance = Appearance::default();
    for name in ["pic_programmer", "video"] {
        let Some(snapshot) = load(name) else { return };
        let run = |threads: usize| {
            let pool = rayon::ThreadPoolBuilder::new().num_threads(threads).build().unwrap();
            pool.install(|| record(&snapshot, &appearance, &PlotOptions::default()))
        };
        let one = run(1);
        assert!(one.len() > 100);
        for threads in [2, 5, 16] {
            assert!(run(threads) == one, "{name}: {threads} threads differ");
        }
    }
}

/// The corpus has few or none of these objects, so a made board holds one of each.
#[test]
fn plot_carries_annotations_as_lines_polygons_and_text() {
    let layer = LayerId::CMTS_USER;
    let mut board = Board::new();
    board.texts.push(TextItem { text: "hello".into(), layer, ..TextItem::default() });
    let table = Table {
        layer,
        column_widths: vec![5_000_000, 5_000_000],
        row_heights: vec![2_000_000],
        cells: vec![Cell::new("left"), Cell::new("right")],
        ..Table::default()
    };
    let rules = table.layout(&board).lines.len();
    assert!(rules > 0);
    board.tables.push(table);
    let anchor = |name: &str| Anchor::RefPoint { name: name.into() };
    let mut dimension = Dimension::new("d", DimKind::Aligned, anchor("a"), anchor("b"), 2_000_000);
    dimension.layer = layer;
    dimension.last = [Point::new(0, 0), Point::new(0, 10_000_000)];
    let drawn = dimension.layout(&board);
    board.dimensions.push(dimension);
    let callout = TextItem { text: "note".into(), layer, frame: Some((4_000_000, 2_000_000)), ..TextItem::default() };
    let leader = Leader { uuid: "l".into(), target: None, callout, last: Point::new(9_000_000, 9_000_000) };
    let arrow = leader.layout(&board).lines.len();
    assert!(arrow > 0);
    board.leaders.push(leader);
    // A barcode sits on silkscreen or copper only.
    board.barcodes.push(Barcode { content: "TICAD".into(), layer: LayerId::F_SILKS, ..Barcode::default() });

    let snapshot = Snapshot::new(Arc::new(board), "made");
    let calls = record(&snapshot, &Appearance::default(), &options(&[layer]));
    let texts: Vec<&TextItem> = calls
        .iter()
        .filter_map(|c| match c {
            Call::Draw(Primitive::Text(t)) => Some(&**t),
            _ => None,
        })
        .collect();
    let words: Vec<&str> = texts.iter().map(|t| t.text.as_str()).collect();
    assert_eq!(words, ["hello", "left", "right", drawn.texts[0].1.as_str(), "note"]);
    // The text of an aligned dimension runs along it, here straight down the board.
    assert_eq!(texts[3].angle, -90.0);
    let [lines, arcs, polygons, _] = counted(&calls)[&layer];
    // The leader's frame has four sides.
    assert_eq!((lines, arcs), (rules + drawn.lines.len() + arrow + 4, 0));
    assert_eq!(polygons, 0);
    let barcode = counted(&record(&snapshot, &Appearance::default(), &options(&[LayerId::F_SILKS])));
    let [lines, arcs, polygons, texts] = barcode[&LayerId::F_SILKS];
    assert_eq!((lines, arcs, texts), (0, 0, 0));
    assert!(polygons > 0, "the barcode");
}

#[test]
fn plot_follows_the_zone_display_mode() {
    let Some(snapshot) = load("pic_programmer") else { return };
    let zones: Vec<_> = snapshot.board.zones.iter().filter(|z| z.keepout.is_none()).collect();
    let layer = zones.iter().find_map(|z| z.fills.first()).expect("a filled zone").0;
    let fills = zones.iter().flat_map(|z| z.fills.iter()).filter(|f| f.0 == layer).count();
    let outlines = zones.iter().filter(|z| z.layers.contains(layer)).count();
    let mut appearance = Appearance::default();
    // Polygons as (filled, not filled).
    let polygons = |appearance: &Appearance| {
        let calls = record(&snapshot, appearance, &options(&[layer]));
        let count = |want: bool| {
            calls.iter().filter(|c| matches!(c, Call::Draw(Primitive::Polygon { filled, .. }) if *filled == want)).count()
        };
        (count(true), count(false))
    };
    let (filled, open) = polygons(&appearance);
    appearance.set_zone_display(ZoneDisplayMode::Outline);
    assert_eq!(polygons(&appearance), (filled - fills, open + outlines));
    appearance.set_zone_display(ZoneDisplayMode::Hidden);
    assert_eq!(polygons(&appearance), (filled - fills, open));
}

/// A format that writes the number of drawing calls of each finished document.
struct CountFormat;

#[derive(Default)]
struct CountPlotter(RecordingPlotter);

impl Plotter for CountPlotter {
    fn begin_page(&mut self, page: &ticad_plot::Page) {
        self.0.begin_page(page);
    }
    fn begin_layer(&mut self, layer: &ticad_plot::PlotLayer) {
        self.0.begin_layer(layer);
    }
    fn line(&mut self, a: Point, b: Point, width: ticad_model::Nm) {
        self.0.line(a, b, width);
    }
    fn arc(&mut self, start: Point, mid: Point, end: Point, width: ticad_model::Nm) {
        self.0.arc(start, mid, end, width);
    }
    fn polygon(&mut self, rings: &[Vec<Point>], filled: bool, width: ticad_model::Nm) {
        self.0.polygon(rings, filled, width);
    }
    fn text(&mut self, text: &TextItem) {
        self.0.text(text);
    }
    fn end(&mut self) {
        self.0.end();
    }
}

impl FormatPlotter for CountPlotter {
    fn finish(self: Box<Self>) -> Result<Vec<Vec<u8>>, String> {
        let documents = self.0.calls.split_inclusive(|c| *c == Call::End);
        Ok(documents
            .map(|d| d.iter().filter(|c| matches!(c, Call::Draw(_))).count().to_string().into_bytes())
            .collect())
    }
}

impl PlotFormat for CountFormat {
    fn id(&self) -> &str {
        "count"
    }
    fn extension(&self) -> &str {
        "txt"
    }
    fn plotter(&self, _: &Settings) -> Result<Box<dyn FormatPlotter>, String> {
        Ok(Box::new(CountPlotter::default()))
    }
}

fn count_formats() -> Formats {
    let mut formats = Formats::builtin();
    formats.add(Arc::new(CountFormat)).unwrap();
    formats
}

#[test]
fn plot_generator_writes_a_file_per_layer_or_one_for_all() {
    let Some(snapshot) = load("pic_programmer") else { return };
    let mut registry = Registry::new();
    registry.register(PlotGenerator::new(count_formats())).unwrap();
    let run = |multi_page: bool| {
        let mut settings = Settings::new();
        settings.set("format", toml::Value::String("count".into()));
        settings.set("layers", toml::Value::Array(vec!["F.Cu".into(), "Edge.Cuts".into()]));
        settings.set("multi_page", toml::Value::Boolean(multi_page));
        let defs = [OutputDef { generator: "plot".into(), settings, name: None }];
        run_outputs(&snapshot, &registry, &defs, None).unwrap()
    };
    let per_layer = run(false);
    assert_eq!(per_layer.iter().map(|f| f.name.as_str()).collect::<Vec<_>>(), ["pic_programmer-F_Cu.txt", "pic_programmer-Edge_Cuts.txt"]);
    let multi = run(true);
    assert_eq!(multi.iter().map(|f| f.name.as_str()).collect::<Vec<_>>(), ["pic_programmer.txt"]);
    let number = |bytes: &[u8]| std::str::from_utf8(bytes).unwrap().parse::<usize>().unwrap();
    assert_eq!(number(&multi[0].bytes), per_layer.iter().map(|f| number(&f.bytes)).sum::<usize>());

    let calls = record(&snapshot, &Appearance::default(), &PlotOptions {
        files: PlotFiles::MultiPage,
        ..options(&[LayerId::F_CU, LayerId::EDGE_CUTS])
    });
    assert_eq!(calls.iter().filter(|c| **c == Call::End).count(), 1);
}

#[test]
fn plot_layers_command_lists_and_writes_the_appearance_layers() {
    let Some(path) = corpus().into_iter().find(|p| p.ends_with("pic_programmer/pic_programmer.kicad_pcb")) else { return };
    let mut registry = ticad_edit::Registry::new();
    ticad_edit::commands::plot::register_with(&mut registry, count_formats()).unwrap();
    let mut engine = ticad_engine::Engine::new();
    engine.open(&path).unwrap();

    let dir = std::env::temp_dir().join(format!("ticad-plot-test-{}", std::process::id()));
    let text = |v: &str| ticad_engine::command::Params::new().text("layers", v);
    let listed = registry.invoke(&mut engine, "plot.layers", text("F.Cu,Edge.Cuts"));
    assert!(!listed.is_error, "{}", listed.text);
    assert_eq!(listed.text.lines().count(), 2, "{}", listed.text);

    let params = text("F.Cu,Edge.Cuts").text("format", "count").text("dir", &dir.display().to_string());
    let written = registry.invoke(&mut engine, "plot.layers", params);
    let count = std::fs::read_dir(&dir).map(|d| d.count()).unwrap_or(0);
    let _ = std::fs::remove_dir_all(&dir);
    assert!(!written.is_error, "{}", written.text);
    assert_eq!(count, 2);

    let unknown = registry.invoke(&mut engine, "plot.layers", ticad_engine::command::Params::new().text("format", "nope"));
    assert!(unknown.is_error);
}

const MARKED_BOARD: &str = r#"(kicad_pcb (version 20240108) (generator "pcbnew")
  (general (thickness 1.6))
  (layers (0 "F.Cu" signal) (2 "B.Cu" signal) (25 "Edge.Cuts" user))
  (setup (pad_to_mask_clearance 0))
  (net 0 "")
  (gr_rect (start 0 0) (end 40 30) (stroke (width 0.1) (type solid)) (fill no) (layer "Edge.Cuts") (uuid "edge-1"))
  (segment (start 10 10) (end 30 10) (width 0.25) (layer "F.Cu") (net 0) (uuid "seg-1")))
"#;

#[test]
fn plot_leaves_out_the_review_markup_layer() {
    let dir = std::env::temp_dir().join(format!("ticad-plot-markup-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("b.kicad_pcb");
    std::fs::write(&path, MARKED_BOARD).unwrap();
    let commands = Arc::new(ticad_edit::commands::registry());
    let mut engine = ticad_engine::Engine::new();
    engine.set_dispatch(commands.clone());
    let opened = engine.open(&path);
    let _ = std::fs::remove_dir_all(&dir);
    opened.unwrap();
    let plain = engine.board().unwrap().clone();
    let mut run = |line: &str| {
        let (id, params) = ticad_edit::tl::parse_line(&commands, line).unwrap().expect("a command line");
        let reply = commands.invoke(&mut engine, &id, params);
        assert!(!reply.is_error, "{line}: {}", reply.text);
    };
    run("markup.line 2,4 12,4");
    run("markup.text \"check this\" 15mm 15mm");
    let layer = engine.board().unwrap().review_markup_layer().expect("a markup layer");
    // Renamed, to show that the function and not the name keeps it out.
    let (id, params) = ticad_edit::tl::parse_line(&commands, &format!("layer.rename {} Fab-notes", layer.name()))
        .unwrap()
        .expect("a command line");
    assert!(!commands.invoke(&mut engine, &id, params).is_error);
    let marked = engine.board().unwrap().clone();

    // The fabrication engine's registry, with a test format so that `plot` writes files.
    let mut registry = Registry::with_defaults();
    registry.register(PlotGenerator::new(count_formats())).unwrap();
    let files = |board: &Board, layers: Option<&[LayerId]>, multi_page: bool| {
        let snapshot = Snapshot::new(Arc::new(board.clone()), "b");
        let mut settings = Settings::new();
        settings.set("format", toml::Value::String("count".into()));
        if let Some(layers) = layers {
            settings.set("layers", toml::Value::Array(layers.iter().map(|l| l.name().into()).collect()));
        }
        settings.set("multi_page", toml::Value::Boolean(multi_page));
        let defs = [OutputDef { generator: "plot".into(), settings, name: None }];
        let written = run_outputs(&snapshot, &registry, &defs, None).unwrap();
        written.into_iter().map(|f| (f.name, f.bytes)).collect::<Vec<_>>()
    };
    for multi_page in [false, true] {
        assert_eq!(files(&marked, None, multi_page), files(&plain, None, multi_page));
        assert_eq!(files(&marked, Some(&[LayerId::F_CU, layer]), multi_page), files(&plain, Some(&[LayerId::F_CU]), multi_page));
    }
    // A run naming only the markup layer has nothing left to plot.
    let mut settings = Settings::new();
    settings.set("format", toml::Value::String("count".into()));
    settings.set("layers", toml::Value::Array(vec![layer.name().into()]));
    let defs = [OutputDef { generator: "plot".into(), settings, name: None }];
    let error = run_outputs(&Snapshot::new(Arc::new(marked.clone()), "b"), &registry, &defs, None).unwrap_err();
    assert!(error.contains("no layer to plot"), "{error}");
}
