//! T4.048: colour modes, background and not-fitted display (ARCH_OUT_005).

use std::sync::Arc;

use hayro::hayro_interpret::hayro_syntax::Pdf;
use hayro::hayro_interpret::InterpreterSettings;
use hayro::vello_cpu::color::palette::css::WHITE;
use hayro::{render, PixmapSettings, RenderCache, RenderSettings};
use resvg::{tiny_skia, usvg};

use ticad_edit::appearance::{Appearance, Color};
use ticad_edit::canvas_theme::CanvasTheme;
use ticad_fab::framework::{run_outputs, OutputDef, Registry, Settings, Snapshot};
use ticad_model::{LayerId, Nm, Point, Rect};
use ticad_plot::filter::PlotFilter;
use ticad_plot::pdf::{page_window, PdfPage};
use ticad_plot::style::{NotFitted, PlotColours, PlotStyle, CROSS_WIDTH, SKETCH_PEN};
use ticad_plot::transform::{PlotMirror, PlotScale, PlotTransform};
use ticad_plot::{
    plot, BoardAppearance, Call, Formats, PlotAppearance, PlotFiles, PlotGenerator, PlotOptions, Primitive,
    RecordingPlotter,
};

/// Three parts side by side, 20 mm apart, each a 6 by 4 mm body on F.Fab with a filled pin mark
/// at its left, a silk line and a pad beside the body. R3 is not fitted on the base board.
fn board_text() -> String {
    let part = |reference: &str, x: u32, attr: &str| {
        format!(
            r#"(footprint "lib:r" (layer "F.Cu") (uuid "{reference}-uuid") (at {x} 40) {attr}
    (property "Reference" "{reference}" (at 0 -4 0) (layer "F.Fab") (uuid "{reference}-ref") (effects (font (size 1 1) (thickness 0.15))))
    (property "Value" "10k" (at 0 4 0) (layer "F.SilkS") (uuid "{reference}-val") (effects (font (size 1 1) (thickness 0.15))))
    (fp_rect (start -3 -2) (end 3 2) (stroke (width 0.1) (type solid)) (fill no) (layer "F.Fab") (uuid "{reference}-body"))
    (fp_rect (start -2.5 -0.5) (end -1.5 0.5) (stroke (width 0) (type solid)) (fill yes) (layer "F.Fab") (uuid "{reference}-mark"))
    (fp_line (start -3 3) (end 3 3) (stroke (width 0.12) (type solid)) (layer "F.SilkS") (uuid "{reference}-silk"))
    (pad "1" smd rect (at -4.5 0) (size 1 1) (layers "F.Cu" "F.Mask") (uuid "{reference}-pad")))"#
        )
    };
    format!(
        r##"(kicad_pcb (version 20240108) (generator "pcbnew")
  (general (thickness 1.6))
  (layers (0 "F.Cu" signal) (2 "B.Cu" signal) (1 "F.Mask" user) (3 "B.Mask" user) (5 "F.SilkS" user) (25 "Edge.Cuts" user) (35 "F.Fab" user))
  (setup (stackup
    (layer "F.SilkS" (type "Top Silk Screen") (color "Yellow"))
    (layer "F.Mask" (type "Top Solder Mask") (color "Blue") (thickness 0.01))
    (layer "F.Cu" (type "copper") (thickness 0.035))
    (layer "dielectric 1" (type "core") (thickness 1.51) (material "FR4"))
    (layer "B.Cu" (type "copper") (thickness 0.035))
    (layer "B.Mask" (type "Bottom Solder Mask") (color "#102030FF") (thickness 0.01))
    (copper_finish "ENIG")))
  (net 0 "")
  (gr_rect (start 30 30) (end 90 50) (stroke (width 0.1) (type solid)) (fill no) (layer "Edge.Cuts") (uuid "edge-1"))
  {} {} {})
"##,
        part("R1", 40, ""),
        part("R2", 60, ""),
        part("R3", 80, "(attr smd dnp)"),
    )
}

/// The board with the variants "lite" (R2 not fitted, and R3 as on the base) and "full" (all
/// fitted).
fn snapshot(test: &str) -> Snapshot {
    let dir = std::env::temp_dir().join(format!("ticad-plot-style-{}-{test}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("b.kicad_pcb");
    std::fs::write(&path, board_text()).unwrap();
    let loaded = ticad_model::load(&path);
    let _ = std::fs::remove_dir_all(&dir);
    let mut board = loaded.unwrap().0;
    let lite = board.add_variant("lite");
    board.variant_mut(&lite).unwrap().set_fitted("R2-uuid", Some(false));
    let full = board.add_variant("full");
    board.variant_mut(&full).unwrap().set_fitted("R3-uuid", Some(true));
    Snapshot::new(Arc::new(board), "b")
}

fn options(layers: &[LayerId], style: PlotStyle) -> PlotOptions {
    let mut options = PlotOptions { layers: Some(layers.to_vec()), ..PlotOptions::default() };
    options.hooks.push(Arc::new(style));
    options
}

fn record<A: PlotAppearance>(snapshot: &Snapshot, appearance: &A, options: &PlotOptions) -> Vec<Call> {
    let mut plotter = RecordingPlotter::default();
    plot(snapshot, appearance, options, &mut plotter);
    plotter.calls
}

fn drawn(calls: &[Call]) -> Vec<Primitive> {
    calls
        .iter()
        .filter_map(|c| match c {
            Call::Draw(p) => Some(p.clone()),
            _ => None,
        })
        .collect()
}

/// The layer colours of a plot, page by page.
fn colours(calls: &[Call]) -> Vec<[u8; 4]> {
    calls
        .iter()
        .filter_map(|c| match c {
            Call::BeginLayer(layer) => Some(layer.color),
            _ => None,
        })
        .collect()
}

fn backgrounds(calls: &[Call]) -> Vec<Option<[u8; 3]>> {
    calls
        .iter()
        .filter_map(|c| match c {
            Call::BeginPage(page) => Some(page.background),
            _ => None,
        })
        .collect()
}

/// The documents of a plot in `format`.
fn documents<A: PlotAppearance>(snapshot: &Snapshot, appearance: &A, options: &PlotOptions, format: &str) -> Vec<Vec<u8>> {
    let mut settings = Settings::new();
    settings.set("page", "board".into());
    let formats = Formats::builtin();
    let mut plotter = formats.get(format).unwrap().plotter(&settings).unwrap();
    plot(snapshot, appearance, options, &mut *plotter);
    plotter.finish().unwrap()
}

fn svg<A: PlotAppearance>(snapshot: &Snapshot, appearance: &A, options: &PlotOptions) -> String {
    String::from_utf8(documents(snapshot, appearance, options, "svg").remove(0)).unwrap()
}

/// Run the `plot` output generator with `settings`.
fn output(snapshot: &Snapshot, settings: &[(&str, toml::Value)]) -> Result<String, String> {
    let mut registry = Registry::new();
    ticad_plot::register(&mut registry).unwrap();
    output_of(&registry, snapshot, settings)
}

/// Run the `plot` generator of `registry` with `settings`.
fn output_of(registry: &Registry, snapshot: &Snapshot, settings: &[(&str, toml::Value)]) -> Result<String, String> {
    let mut s = Settings::new();
    for (key, value) in settings {
        s.set(*key, value.clone());
    }
    let defs = [OutputDef { name: Some("p".into()), generator: "plot".into(), settings: s }];
    run_outputs(snapshot, registry, &defs, None)
        .map(|files| files.into_iter().map(|f| String::from_utf8_lossy(&f.bytes).into_owned()).collect())
}

fn rgba([r, g, b]: [u8; 3]) -> [u8; 4] {
    [r, g, b, 255]
}

// req: REQ_OUT_061
#[test]
fn req_out_061_plot_colour_theme_stack_colours_or_monochrome() {
    let mut snapshot = snapshot("colour");
    let layers = [LayerId::F_CU, LayerId::B_CU, LayerId::F_MASK, LayerId::B_MASK, LayerId::F_SILKS, LayerId::EDGE_CUTS];
    let themed = options(&layers, PlotStyle::default());

    // A named theme: the colours of the appearance that names it.
    let mut seen = Vec::new();
    for name in ["standard-light", "standard-dark"] {
        let mut appearance = Appearance::default();
        appearance.set_theme_name(name);
        let theme = CanvasTheme::builtin(name).unwrap();
        let expected: Vec<[u8; 4]> = layers.iter().map(|&l| theme.layer_color(l)).map(|c| [c.r, c.g, c.b, c.a]).collect();
        assert_eq!(colours(&record(&snapshot, &appearance, &themed)), expected, "{name}");
        seen.push(expected);
    }
    assert_ne!(seen[0], seen[1]);

    // The physical colours of the stack: finish, mask and legend. The outline is no material and
    // keeps the appearance's colour.
    let mut light = Appearance::default();
    light.set_theme_name("standard-light");
    let edge = light.color_of(LayerId::EDGE_CUTS);
    let stack = options(&layers, PlotStyle { colours: PlotColours::Stack, ..PlotStyle::default() });
    let gold = rgba([0xD9, 0xAE, 0x43]);
    let blue = rgba([0x02, 0x3B, 0xA2]);
    let custom = rgba([0x10, 0x20, 0x30]);
    let yellow = rgba([0xC2, 0xC3, 0x00]);
    assert_eq!(colours(&record(&snapshot, &light, &stack)), [gold, gold, blue, custom, yellow, edge]);
    assert!(svg(&snapshot, &light, &options(&[LayerId::F_MASK], stack_style())).contains("fill=\"#023ba2\""));
    for (finish, expected) in [("None", [0xB8, 0x73, 0x33]), ("HAL lead-free", [0xC4, 0xC7, 0xCA]), ("OSP", [0xB8, 0x73, 0x33])] {
        let mut board = (*snapshot.board).clone();
        board.stack.copper_finish = finish.into();
        let changed = Snapshot::new(Arc::new(board), "b");
        assert_eq!(colours(&record(&changed, &light, &stack))[0], rgba(expected), "{finish}");
    }

    // Black and white, with the ink that shows on the background.
    let mono = |background| {
        options(&layers, PlotStyle { colours: PlotColours::BlackAndWhite, background, ..PlotStyle::default() })
    };
    let black = rgba([0, 0, 0]);
    let white = rgba([255, 255, 255]);
    assert_eq!(colours(&record(&snapshot, &light, &mono(None))), [black; 6]);
    assert_eq!(colours(&record(&snapshot, &light, &mono(Some([0xE0, 0xF0, 0xFF])))), [black; 6]);
    assert_eq!(colours(&record(&snapshot, &light, &mono(Some([0, 0, 0])))), [white; 6]);
    // Only the colours change: what is drawn does not.
    assert_eq!(drawn(&record(&snapshot, &light, &mono(None))), drawn(&record(&snapshot, &light, &themed)));

    // The settings of an output definition.
    let format = ("format", "svg".into());
    let mask = ("layers", toml::Value::Array(vec!["F.Mask".into()]));
    let run = |colour: &str| output(&snapshot, &[format.clone(), mask.clone(), ("colour", colour.into())]);
    assert!(run("stack").unwrap().contains("fill=\"#023ba2\""));
    assert!(run("black_and_white").unwrap().contains("fill=\"#000000\""));
    assert_eq!(run("theme").unwrap(), output(&snapshot, &[format.clone(), mask.clone()]).unwrap());
    assert!(run("rainbow").unwrap_err().contains("rainbow"));

    // An output definition names the theme: each gives its own layer colours.
    let copper = ("layers", toml::Value::Array(vec!["F.Cu".into(), "B.Cu".into()]));
    let fill = |c: Color| format!("fill=\"#{:02x}{:02x}{:02x}\"", c.r, c.g, c.b);
    let named = |theme: &str, extra: &[(&str, toml::Value)]| {
        let mut all = vec![format.clone(), copper.clone(), ("theme", theme.into())];
        all.extend_from_slice(extra);
        output(&snapshot, &all)
    };
    let (dark, light_theme) = (CanvasTheme::standard_dark(), CanvasTheme::standard_light());
    for (theme, other) in [(&dark, &light_theme), (&light_theme, &dark)] {
        for extra in [vec![], vec![("colour", "theme".into())]] {
            let plotted = named(&theme.name, &extra).unwrap();
            for layer in [LayerId::F_CU, LayerId::B_CU] {
                assert!(plotted.contains(&fill(theme.layer_color(layer))), "{}: {layer:?}", theme.name);
                assert!(!plotted.contains(&fill(other.layer_color(layer))), "{}: {layer:?}", theme.name);
            }
            assert!(!plotted.contains("fill=\"#000000\""), "{}", theme.name);
        }
        // Black and white stays so whatever the theme.
        let mono = named(&theme.name, &[("colour", "black_and_white".into())]).unwrap();
        assert!(mono.contains("fill=\"#000000\"") && !mono.contains(&fill(theme.layer_color(LayerId::F_CU))));
    }
    // Under stack colours a layer that is no material takes the theme's.
    let outline = ("layers", toml::Value::Array(vec!["Edge.Cuts".into()]));
    let stacked = [format.clone(), outline, ("theme", "standard-light".into()), ("colour", "stack".into())];
    let edge = light_theme.layer_color(LayerId::EDGE_CUTS);
    let ink = format!("#{:02x}{:02x}{:02x}\"", edge.r, edge.g, edge.b);
    assert!(output(&snapshot, &stacked).unwrap().contains(&ink));
    for colour in ["theme", "black_and_white"] {
        let extra = [("colour", colour.into())];
        assert!(named("sepia", &extra).unwrap_err().contains("sepia"), "{colour}");
    }

    // With no theme named: black, or white on a dark background, never black on black.
    let on_black = output(&snapshot, &[format.clone(), copper.clone(), ("background", "#000000".into())]).unwrap();
    assert!(on_black.contains("fill=\"#ffffff\""));
    assert_eq!(on_black.matches("#000000").count(), on_black.matches("<rect").count(), "only the background is black");

    // The user's own themes are named the same way.
    let dir = std::env::temp_dir().join(format!("ticad-plot-themes-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut own = CanvasTheme::standard_dark();
    own.name = "workshop".into();
    own.set_layer_color(LayerId::F_CU, Color::rgb(0x12, 0x34, 0x56));
    std::fs::write(dir.join("workshop.toml"), own.to_toml_string().unwrap()).unwrap();
    let mut registry = Registry::new();
    registry.register(PlotGenerator::new(Formats::builtin()).with_themes_dir(dir.clone())).unwrap();
    let plot_own = |theme: &str| output_of(&registry, &snapshot, &[format.clone(), copper.clone(), ("theme", theme.into())]);
    let (plotted, unknown) = (plot_own("workshop"), plot_own("sepia"));
    std::fs::remove_dir_all(&dir).unwrap();
    assert!(plotted.unwrap().contains(&fill(Color::rgb(0x12, 0x34, 0x56))));
    assert!(unknown.unwrap_err().contains("sepia"));

    // An unnamed or unspecified stack colour falls back without failing.
    let board = Arc::make_mut(&mut snapshot.board);
    board.stack.layer_mut("F.Mask").unwrap().slab.color = String::new();
    board.stack.layer_mut("F.SilkS").unwrap().slab.color = "Chartreuse".into();
    let got = colours(&record(&snapshot, &light, &stack));
    assert_eq!(got[2], rgba([0x14, 0x33, 0x24]), "no colour is the usual green mask");
    assert_eq!(got[4], light.color_of(LayerId::F_SILKS), "an unknown colour keeps the appearance's");
}

fn stack_style() -> PlotStyle {
    PlotStyle { colours: PlotColours::Stack, ..PlotStyle::default() }
}

/// Black, see-through by half.
struct HalfBlack;

impl PlotAppearance for HalfBlack {
    fn draw_order(&self) -> Vec<LayerId> {
        Vec::new()
    }
    fn shows_layer(&self, _: LayerId) -> bool {
        true
    }
    fn color_of(&self, _: LayerId) -> [u8; 4] {
        [0, 0, 0, 128]
    }
    fn classes(&self) -> ticad_render::ClassTable {
        ticad_render::ClassTable::default()
    }
}

/// The top left pixel of an SVG drawn on nothing, as RGBA.
fn svg_corner(document: &str) -> [u8; 4] {
    let tree = usvg::Tree::from_str(document, &usvg::Options::default()).unwrap();
    let size = tree.size().to_int_size();
    let mut pixmap = tiny_skia::Pixmap::new(size.width(), size.height()).unwrap();
    resvg::render(&tree, tiny_skia::Transform::identity(), &mut pixmap.as_mut());
    pixmap.data()[..4].try_into().unwrap()
}

/// Every page of a PDF drawn on white at `px_per_mm`: width and RGBA pixels.
fn pdf_pages(bytes: &[u8], px_per_mm: f64) -> Vec<(usize, Vec<u8>)> {
    let pdf = Pdf::new(bytes.to_vec()).unwrap_or_else(|e| panic!("hayro cannot read the file: {e:?}"));
    let scale = (px_per_mm * 25.4 / 72.0) as f32;
    pdf.pages()
        .iter()
        .map(|page| {
            let pixmap = render(
                page,
                &RenderCache::new(),
                &InterpreterSettings::default(),
                &RenderSettings::default(),
                &PixmapSettings { x_scale: scale, y_scale: scale, bg_color: WHITE },
            );
            (pixmap.width() as usize, pixmap.data_as_u8_slice().to_vec())
        })
        .collect()
}

// req: REQ_OUT_062
#[test]
fn req_out_062_plot_background_colour() {
    let snapshot = snapshot("background");
    let layers = [LayerId::F_CU, LayerId::F_FAB];
    let ground = [0x33, 0x66, 0x99];
    let plain = options(&layers, PlotStyle::default());
    let on = options(&layers, PlotStyle { background: Some(ground), ..PlotStyle::default() });
    let multi = PlotOptions { files: PlotFiles::MultiPage, ..on.clone() };

    assert_eq!(backgrounds(&record(&snapshot, &BoardAppearance, &plain)), [None, None]);
    assert_eq!(backgrounds(&record(&snapshot, &BoardAppearance, &on)), [Some(ground); 2]);

    for document in documents(&snapshot, &BoardAppearance, &on, "svg") {
        let document = String::from_utf8(document).unwrap();
        assert_eq!(svg_corner(&document), rgba(ground));
        assert_eq!(document.matches("<rect").count(), 1);
    }
    // One file with both layers has one background, under them all.
    let overlaid = svg(&snapshot, &BoardAppearance, &multi);
    assert_eq!(overlaid.matches("<rect").count(), 1);
    assert!(overlaid.find("<rect").unwrap() < overlaid.find("<g ").unwrap());
    assert_eq!(svg_corner(&svg(&snapshot, &BoardAppearance, &plain))[3], 0, "no background: bare");

    for (options, expected) in [(&multi, ground), (&PlotOptions { files: PlotFiles::MultiPage, ..plain.clone() }, [255; 3])] {
        let pages = pdf_pages(&documents(&snapshot, &BoardAppearance, options, "pdf")[0], 4.0);
        assert_eq!(pages.len(), 2);
        for (_, pixels) in pages {
            assert_eq!(pixels[..3], expected);
        }
    }

    // PostScript fills the page first, and mixes a see-through colour with the background.
    let ps = |options: &PlotOptions| String::from_utf8(documents(&snapshot, &HalfBlack, options, "ps").remove(0)).unwrap();
    let filled = ps(&options(&[LayerId::F_FAB], PlotStyle { background: Some([100, 200, 50]), ..PlotStyle::default() }));
    let background = filled.find("0.3922 0.7843 0.1961 setrgbcolor").expect("the background colour");
    let layer = filled.find("0.1953 0.3906 0.0977 setrgbcolor").expect("the mixed layer colour");
    assert!(background < layer);
    assert!(filled[background..layer].contains("\nf\n"), "the background is filled before the layer");
    assert!(ps(&options(&[LayerId::F_FAB], PlotStyle::default())).contains("0.4980 0.4980 0.4980 setrgbcolor"));

    let settings = |background: &str| {
        output(&snapshot, &[("format", "svg".into()), ("background", background.into())])
    };
    assert!(settings("#336699").unwrap().contains("fill=\"#336699\""));
    for bad in ["blue", "#3366", "#33669g", "#33é69"] {
        assert!(settings(bad).unwrap_err().contains("background"), "{bad}");
    }
}

/// The centre of each part.
const R1: (f64, f64) = (40.0, 40.0);
const R2: (f64, f64) = (60.0, 40.0);
const R3: (f64, f64) = (80.0, 40.0);

fn mm(x: f64, y: f64) -> Point {
    Point::new((x * 1e6).round() as Nm, (y * 1e6).round() as Nm)
}

/// The points that place a primitive.
fn points(shape: &Primitive) -> Vec<Point> {
    match shape {
        Primitive::Line { a, b, .. } => vec![*a, *b],
        Primitive::Arc { start, mid, end, .. } => vec![*start, *mid, *end],
        Primitive::Polygon { rings, .. } => rings.concat(),
        Primitive::Text(t) => vec![t.at],
    }
}

/// What a plot draws of the part about `centre`: all of it within 8 mm.
fn part(calls: &[Call], centre: (f64, f64)) -> Vec<Primitive> {
    let window = Rect::from_points(mm(centre.0 - 8.0, centre.1 - 8.0), mm(centre.0 + 8.0, centre.1 + 8.0));
    drawn(calls)
        .into_iter()
        .filter(|shape| points(shape).into_iter().all(|p| window.contains(p)))
        .collect()
}

fn dnp(not_fitted: NotFitted, variant: Option<&str>) -> PlotStyle {
    PlotStyle { not_fitted, variant: variant.map(str::to_owned), ..PlotStyle::default() }
}

fn fab(snapshot: &Snapshot, style: PlotStyle) -> Vec<Call> {
    record(snapshot, &BoardAppearance, &options(&[LayerId::F_FAB], style))
}

fn assert_crossed(shapes: &[Primitive], before: &[Primitive], centre: (f64, f64)) {
    assert_eq!(&shapes[..before.len()], before, "the part stays as it was, under the cross");
    let (x, y) = centre;
    // The corners of the body, its 0.1 mm stroke with it.
    let line = |a, b| Primitive::Line { a, b, width: CROSS_WIDTH };
    assert_eq!(
        shapes[before.len()..],
        [
            line(mm(x - 3.05, y - 2.05), mm(x + 3.05, y + 2.05)),
            line(mm(x - 3.05, y + 2.05), mm(x + 3.05, y - 2.05)),
        ]
    );
}

// req: REQ_OUT_080
#[test]
fn req_out_080_dnp_hidden_sketched_or_crossed_out() {
    let snapshot = snapshot("dnp");
    let plain = fab(&snapshot, PlotStyle::default());
    for centre in [R1, R2, R3] {
        assert_eq!(part(&plain, centre).len(), 3, "body, mark and reference");
    }
    // Shown is no change, whatever the variant.
    assert_eq!(fab(&snapshot, dnp(NotFitted::Shown, Some("lite"))), plain);

    let hidden = fab(&snapshot, dnp(NotFitted::Hidden, Some("lite")));
    assert_eq!(part(&hidden, R1), part(&plain, R1));
    assert_eq!((part(&hidden, R2), part(&hidden, R3)), (vec![], vec![]));
    assert_eq!(drawn(&hidden).len(), drawn(&plain).len() - 6);

    let sketched = fab(&snapshot, dnp(NotFitted::Sketched, Some("lite")));
    assert_eq!(part(&sketched, R1), part(&plain, R1));
    for centre in [R2, R3] {
        let shapes = part(&sketched, centre);
        assert_eq!(shapes.len(), 3);
        for shape in &shapes {
            match shape {
                Primitive::Polygon { filled, width, .. } => assert_eq!((*filled, *width), (false, SKETCH_PEN)),
                Primitive::Text(_) => assert!(part(&plain, centre).contains(shape), "the reference stays"),
                other => panic!("not sketched: {other:?}"),
            }
        }
    }

    let crossed = fab(&snapshot, dnp(NotFitted::CrossedOut, Some("lite")));
    assert_eq!(part(&crossed, R1), part(&plain, R1));
    for centre in [R2, R3] {
        assert_crossed(&part(&crossed, centre), &part(&plain, centre), centre);
    }

    // The chosen variant says which: none in "full", the base part alone with no variant in use.
    assert_eq!(fab(&snapshot, dnp(NotFitted::Hidden, Some("full"))), plain);
    let base = fab(&snapshot, dnp(NotFitted::Hidden, None));
    assert_eq!((part(&base, R2), part(&base, R3)), (part(&plain, R2), vec![]));
    let mut board = (*snapshot.board).clone();
    let lite = board.variants.iter().find(|v| v.name == "lite").unwrap().uuid.clone();
    assert!(board.set_active_variant(Some(&lite)));
    let active = Snapshot::new(Arc::new(board), "b");
    assert_eq!(part(&fab(&active, dnp(NotFitted::Hidden, None)), R2), vec![]);

    // Only assembly and fabrication layers change.
    for layer in [LayerId::F_SILKS, LayerId::F_CU, LayerId::F_MASK] {
        let on = |style| record(&snapshot, &BoardAppearance, &options(&[layer], style));
        for mode in [NotFitted::Hidden, NotFitted::Sketched, NotFitted::CrossedOut] {
            assert_eq!(on(dnp(mode, Some("lite"))), on(PlotStyle::default()), "{mode:?} on {layer:?}");
        }
    }

    // With the content filter first: its sketched pads and pad numbers go with the part, and the
    // cross follows the plot's scale and mirroring.
    let with = |filter: PlotFilter, style: PlotStyle| {
        let mut options = PlotOptions { layers: Some(vec![LayerId::F_FAB]), ..PlotOptions::default() };
        options.hooks.push(Arc::new(filter));
        options.hooks.push(Arc::new(style));
        record(&snapshot, &BoardAppearance, &options)
    };
    let pads = PlotFilter { sketch_pads: true, pad_numbers: true, ..PlotFilter::default() };
    let shown = with(pads, PlotStyle::default());
    let gone = with(pads, dnp(NotFitted::Hidden, Some("lite")));
    assert_eq!(part(&shown, R2).len(), 5);
    assert_eq!((part(&gone, R1).len(), part(&gone, R2), part(&gone, R3)), (5, vec![], vec![]));
    let transform = PlotTransform::new(PlotScale::Custom(2.0), PlotMirror::Mirrored, (1.0, 1.0), 0).unwrap();
    let scaled = with(PlotFilter { transform, ..PlotFilter::default() }, dnp(NotFitted::CrossedOut, Some("lite")));
    let diagonals: Vec<(Nm, Nm)> = drawn(&scaled)
        .iter()
        .filter_map(|s| match s {
            Primitive::Line { a, b, width } if *width == CROSS_WIDTH => Some(((b.x - a.x).abs(), (b.y - a.y).abs())),
            _ => None,
        })
        .collect();
    assert_eq!(diagonals, [(12_200_000, 8_200_000); 4]);

    // In a raster of the PDF, which shares nothing with the SVG writer.
    const PPM: f64 = 40.0;
    let window = match &plain[0] {
        Call::BeginPage(page) => page_window(page, PdfPage::Board),
        other => panic!("{other:?}"),
    };
    let ink = |style: PlotStyle| {
        let bytes = documents(&snapshot, &BoardAppearance, &options(&[LayerId::F_FAB], style), "pdf").remove(0);
        let (width, pixels) = pdf_pages(&bytes, PPM).remove(0);
        move |centre: (f64, f64), dx: f64, dy: f64| {
            let at = mm(centre.0 + dx, centre.1 + dy) - window.min;
            let (x, y) = ((at.x as f64 / 1e6 * PPM) as usize, (at.y as f64 / 1e6 * PPM) as usize);
            255 - pixels[(y * width + x) * 4] > 64
        }
    };
    // The pin mark, the body's middle, and the middle and the edge of the body's right side.
    let probe = |ink: &dyn Fn((f64, f64), f64, f64) -> bool, centre| {
        let edge = |dx: f64| (-2..=2).any(|i| ink(centre, dx + f64::from(i) / PPM, 1.0));
        [ink(centre, -2.0, 0.0), ink(centre, 0.0, 0.0), ink(centre, 3.0, 1.0), edge(3.05)]
    };
    let solid = [true, false, true, true];
    let cases = [
        (NotFitted::Shown, solid),
        (NotFitted::Hidden, [false; 4]),
        (NotFitted::Sketched, [false, false, false, true]),
        (NotFitted::CrossedOut, [true, true, true, true]),
    ];
    for (mode, expected) in cases {
        let ink = ink(dnp(mode, Some("lite")));
        assert_eq!(probe(&ink, R1), solid, "{mode:?}: the fitted part");
        assert_eq!(probe(&ink, R2), expected, "{mode:?}: R2");
        assert_eq!(probe(&ink, R3), expected, "{mode:?}: R3");
    }

    // The settings of an output definition.
    let run = |settings: &[(&str, toml::Value)]| {
        let mut all: Vec<(&str, toml::Value)> = vec![("format", "svg".into()), ("layers", toml::Value::Array(vec!["F.Fab".into()]))];
        all.extend_from_slice(settings);
        output(&snapshot, &all)
    };
    let shown = run(&[]).unwrap();
    assert_eq!(run(&[("dnp", "shown".into()), ("variant", "lite".into())]).unwrap(), shown);
    for mode in ["hidden", "sketched", "crossed_out"] {
        assert_ne!(run(&[("dnp", mode.into()), ("variant", "lite".into())]).unwrap(), shown, "{mode}");
    }
    assert!(run(&[("dnp", "faded".into())]).unwrap_err().contains("faded"));
    assert!(run(&[("dnp", "hidden".into()), ("variant", "none such".into())]).unwrap_err().contains("none such"));
}
