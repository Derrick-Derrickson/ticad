//! T4.047: drill marks, content filters and sketch mode (ARCH_OUT_005).

use std::sync::Arc;

use ticad_fab::framework::{run_outputs, OutputDef, Registry, Settings, Snapshot};
use ticad_model::{LayerId, Nm, Point, Rect};
use ticad_plot::filter::{DrillMarks, PlotFilter, SMALL_MARK};
use ticad_plot::transform::{PlotMirror, PlotScale, PlotTransform};
use ticad_plot::{plot, BoardAppearance, Call, PlotOptions, Primitive, RecordingPlotter};

/// R1 has one of each hole (round, slot, non-plated) and a surface pad; its texts include user
/// texts that read like its reference and value. U2 is turned a quarter. J3 is on the back. A
/// track runs into the via, and a board text reads "R1".
const BOARD: &str = r#"(kicad_pcb (version 20240108) (generator "pcbnew")
  (general (thickness 1.6))
  (layers (0 "F.Cu" signal) (2 "B.Cu" signal) (5 "F.SilkS" user) (25 "Edge.Cuts" user) (35 "F.Fab" user) (33 "B.Fab" user))
  (setup (pad_to_mask_clearance 0))
  (net 0 "")
  (title_block (title "Filter test") (rev "B") (date "2026-01-02") (company "Acme"))
  (gr_rect (start 20 20) (end 80 70) (stroke (width 0.1) (type solid)) (fill no) (layer "Edge.Cuts") (uuid "edge-1"))
  (segment (start 24 30) (end 30 30) (width 0.5) (layer "F.Cu") (net 0) (uuid "seg-1"))
  (via (at 30 30) (size 1.2) (drill 0.6) (layers "F.Cu" "B.Cu") (net 0) (uuid "via-1"))
  (gr_text "R1" (at 70 60 0) (layer "F.SilkS") (effects (font (size 1 1) (thickness 0.15))) (uuid "board-text"))
  (footprint "lib:r" (layer "F.Cu") (uuid "fp-1") (at 40 40)
    (property "Reference" "R1" (at 0 -3 0) (layer "F.SilkS") (uuid "r1-ref") (effects (font (size 1 1) (thickness 0.15))))
    (property "Value" "10k" (at 0 3 0) (layer "F.Fab") (uuid "r1-value") (effects (font (size 1 1) (thickness 0.15))))
    (fp_text user "${REFERENCE}" (at 5 3 0) (layer "F.Fab") (uuid "r1-t1") (effects (font (size 1 1) (thickness 0.15))))
    (fp_text user "10k" (at 5 -3 0) (layer "F.SilkS") (uuid "r1-t2") (effects (font (size 1 1) (thickness 0.15))))
    (fp_text user "R1" (at 10 -3 0) (layer "F.SilkS") (uuid "r1-t3") (effects (font (size 1 1) (thickness 0.15))))
    (fp_line (start -2 -1.5) (end 12 -1.5) (stroke (width 0.12) (type solid)) (layer "F.SilkS") (uuid "r1-line"))
    (pad "1" thru_hole circle (at 0 0) (size 2 2) (drill 1) (layers "*.Cu" "*.Mask") (uuid "p1"))
    (pad "2" thru_hole oval (at 5 0) (size 3.4 2) (drill oval 1.8 0.8) (layers "*.Cu" "*.Mask") (uuid "p2"))
    (pad "" np_thru_hole circle (at 10 0) (size 1.5 1.5) (drill 1.5) (layers "*.Cu" "*.Mask") (uuid "p3"))
    (pad "3" smd rect (at 15 0) (size 2 1) (layers "F.Cu" "F.Mask") (uuid "p4")))
  (footprint "lib:u" (layer "F.Cu") (uuid "fp-2") (at 40 55 90)
    (property "Reference" "U2" (at 0 -3 90) (layer "F.SilkS") (uuid "u2-ref") (effects (font (size 1 1) (thickness 0.15))))
    (property "Value" "amp" (at 0 3 90) (layer "F.Fab") (uuid "u2-value") (effects (font (size 1 1) (thickness 0.15))))
    (fp_text user "amp" (at 4 3 90) (layer "F.Fab") (uuid "u2-t1") (effects (font (size 1 1) (thickness 0.15))))
    (pad "1" smd custom (at 0 0 90) (size 1 1) (layers "F.Cu" "F.Mask")
      (options (clearance outline) (anchor rect))
      (primitives (gr_poly (pts (xy 0 -0.5) (xy 2 -0.5) (xy 2 0.5) (xy 0 0.5)) (width 0) (fill yes))) (uuid "c1"))
    (pad "2" smd rect (at 0 4 90) (size 2 1) (layers "F.Fab") (uuid "c2")))
  (footprint "lib:j" (layer "B.Cu") (uuid "fp-3") (at 65 40)
    (pad "7" smd rect (at 0 0) (size 2 1) (layers "B.Cu" "B.Mask") (uuid "j1"))))
"#;

fn mm(x: f64, y: f64) -> Point {
    Point::new((x * 1e6).round() as Nm, (y * 1e6).round() as Nm)
}

fn snapshot(test: &str) -> Snapshot {
    let dir = std::env::temp_dir().join(format!("ticad-plot-filter-{}-{test}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("b.kicad_pcb");
    std::fs::write(&path, BOARD).unwrap();
    let loaded = ticad_model::load(&path);
    let _ = std::fs::remove_dir_all(&dir);
    Snapshot::new(Arc::new(loaded.unwrap().0), "b")
}

fn record(snapshot: &Snapshot, layer: LayerId, filter: Option<PlotFilter>) -> Vec<Call> {
    let mut options = PlotOptions { layers: Some(vec![layer]), ..PlotOptions::default() };
    if let Some(filter) = filter {
        options.hooks.push(Arc::new(filter));
    }
    let mut plotter = RecordingPlotter::default();
    plot(snapshot, &BoardAppearance, &options, &mut plotter);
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

/// What `a` draws and `b` does not, counting repeats.
fn minus(a: &[Primitive], b: &[Primitive]) -> Vec<Primitive> {
    let mut rest = b.to_vec();
    a.iter()
        .filter(|p| match rest.iter().position(|q| q == *p) {
            Some(i) => {
                rest.remove(i);
                false
            }
            None => true,
        })
        .cloned()
        .collect()
}

fn distance(p: Point, a: Point, b: Point) -> f64 {
    let (px, py) = ((p.x - a.x) as f64, (p.y - a.y) as f64);
    let (dx, dy) = ((b.x - a.x) as f64, (b.y - a.y) as f64);
    let len = dx * dx + dy * dy;
    let t = if len == 0.0 { 0.0 } else { ((px * dx + py * dy) / len).clamp(0.0, 1.0) };
    (px - t * dx).hypot(py - t * dy)
}

/// Whether the filled drawing covers `p`: a stroke reaches it, or a filled polygon's rings wind
/// about it.
fn inked(calls: &[Call], p: Point) -> bool {
    drawn(calls).iter().any(|shape| match shape {
        Primitive::Line { a, b, width } => distance(p, *a, *b) <= *width as f64 / 2.0,
        Primitive::Polygon { rings, filled: true, .. } => {
            let mut winding = 0;
            for ring in rings {
                for (a, b) in ring.iter().zip(ring.iter().cycle().skip(1)) {
                    let side = i128::from(b.x - a.x) * i128::from(p.y - a.y) - i128::from(p.x - a.x) * i128::from(b.y - a.y);
                    if a.y <= p.y && b.y > p.y && side > 0 {
                        winding += 1;
                    } else if a.y > p.y && b.y <= p.y && side < 0 {
                        winding -= 1;
                    }
                }
            }
            winding != 0
        }
        _ => false,
    })
}

fn marks(drill_marks: DrillMarks) -> PlotFilter {
    PlotFilter { drill_marks, ..PlotFilter::default() }
}

/// The hole about `centre` reaches `radius` mm along (dx, dy): bare within it, ink beyond.
#[track_caller]
fn assert_hole(calls: &[Call], centre: Point, (dx, dy): (f64, f64), radius: f64) {
    let at = |r: f64| Point::new(centre.x + (r * dx * 1e6) as Nm, centre.y + (r * dy * 1e6) as Nm);
    assert!(!inked(calls, centre), "ink at the centre of the hole at {centre}");
    assert!(!inked(calls, at(radius - 0.01)), "ink inside the {radius} mm hole at {centre}");
    assert!(inked(calls, at(radius + 0.01)), "no ink outside the {radius} mm hole at {centre}");
}

// req: REQ_OUT_058
#[test]
fn req_out_058_drill_marks_none_small_actual() {
    let snapshot = snapshot("drill");
    for layer in [LayerId::F_CU, LayerId::B_CU] {
        let plain = record(&snapshot, layer, None);
        assert_eq!(record(&snapshot, layer, Some(PlotFilter::default())), plain);
        assert_eq!(record(&snapshot, layer, Some(marks(DrillMarks::Off))), plain);
        for centre in [mm(40.0, 40.0), mm(45.0, 40.0), mm(30.0, 30.0)] {
            assert!(inked(&plain, centre), "no mark leaves {centre} covered");
        }

        let small = record(&snapshot, layer, Some(marks(DrillMarks::Small)));
        let actual = record(&snapshot, layer, Some(marks(DrillMarks::Actual)));
        let radius = SMALL_MARK as f64 / 2e6;
        for centre in [mm(40.0, 40.0), mm(45.0, 40.0), mm(30.0, 30.0)] {
            assert_hole(&small, centre, (0.0, 1.0), radius);
        }
        assert_hole(&actual, mm(40.0, 40.0), (0.0, 1.0), 0.5);
        assert_hole(&actual, mm(30.0, 30.0), (0.0, -1.0), 0.3);
        // The slot is 1.8 by 0.8.
        assert_hole(&actual, mm(45.0, 40.0), (0.0, 1.0), 0.4);
        assert_hole(&actual, mm(45.0, 40.0), (1.0, 0.0), 0.9);
        // Nothing but what the holes touch is redrawn: the side's surface pad stays as it was.
        let surface = if layer == LayerId::F_CU { mm(55.0, 40.0) } else { mm(65.0, 40.0) };
        let over = |calls: &[Call]| -> Vec<Primitive> {
            drawn(calls).into_iter().filter(|s| inked(&[Call::Draw(s.clone())], surface)).collect()
        };
        assert!(!over(&plain).is_empty());
        assert_eq!(over(&actual), over(&plain), "the surface pad at {surface} keeps its form");
    }
    // The track into the via is cut by its hole, and stays elsewhere.
    let actual = record(&snapshot, LayerId::F_CU, Some(marks(DrillMarks::Actual)));
    assert!(!inked(&actual, mm(29.8, 30.0)));
    assert!(inked(&actual, mm(25.0, 30.0)));
    // The mask openings show their holes too; the non-plated one is drawn there.
    let mask = record(&snapshot, LayerId::F_MASK, Some(marks(DrillMarks::Small)));
    assert_hole(&mask, mm(50.0, 40.0), (1.0, 0.0), 0.175);
    // A layer without the pads is left alone.
    let edge = record(&snapshot, LayerId::EDGE_CUTS, Some(marks(DrillMarks::Actual)));
    assert_eq!(edge, record(&snapshot, LayerId::EDGE_CUTS, None));

    // Holes follow the plot transform: mirrored about x = 50 and twice the size.
    let transform = PlotTransform::new(PlotScale::Custom(2.0), PlotMirror::Mirrored, (1.0, 1.0), 0).unwrap();
    let both = record(&snapshot, LayerId::F_CU, Some(PlotFilter { transform, ..marks(DrillMarks::Actual) }));
    assert_hole(&both, mm(50.0 + 2.0 * 10.0, 45.0 - 2.0 * 5.0), (0.0, 1.0), 1.0);
}

/// Every filter switched on.
fn everything() -> PlotFilter {
    PlotFilter { pad_numbers: true, sheet_frame: true, ..PlotFilter::default() }
}

/// The texts of `shapes` with where they are, sorted.
fn texts(shapes: &[Primitive]) -> Vec<(String, Nm, Nm)> {
    let mut out: Vec<_> = shapes
        .iter()
        .filter_map(|s| match s {
            Primitive::Text(t) => Some((t.text.clone(), t.at.x, t.at.y)),
            _ => None,
        })
        .collect();
    out.sort();
    out
}

fn text_at(text: &str, x: f64, y: f64) -> (String, Nm, Nm) {
    let p = mm(x, y);
    (text.to_owned(), p.x, p.y)
}

/// What switching one filter off takes away from the plot of `layer`; it must add nothing.
fn removed(snapshot: &Snapshot, layer: LayerId, without: PlotFilter) -> Vec<Primitive> {
    let all = drawn(&record(snapshot, layer, Some(everything())));
    let fewer = drawn(&record(snapshot, layer, Some(without)));
    assert_eq!(minus(&fewer, &all), Vec::new(), "switching a filter off adds nothing");
    minus(&all, &fewer)
}

// req: REQ_OUT_059
#[test]
fn req_out_059_content_filters_per_plot() {
    let snapshot = snapshot("content");
    let (silk, fab) = (LayerId::F_SILKS, LayerId::F_FAB);
    // The defaults are the unfiltered plot.
    for layer in [LayerId::F_CU, silk, fab] {
        assert_eq!(record(&snapshot, layer, Some(PlotFilter::default())), record(&snapshot, layer, None));
    }

    let no_references = PlotFilter { references: false, ..everything() };
    let gone = removed(&snapshot, silk, no_references);
    assert_eq!(texts(&gone), [text_at("R1", 40.0, 37.0), text_at("U2", 37.0, 55.0)]);
    assert_eq!(gone.len(), 2);
    let gone = removed(&snapshot, fab, no_references);
    assert_eq!(texts(&gone), [text_at("R1", 45.0, 43.0)], "the ${{REFERENCE}} text");
    assert_eq!(gone.len(), 1);

    let no_values = PlotFilter { values: false, ..everything() };
    let gone = removed(&snapshot, fab, no_values);
    assert_eq!(texts(&gone), [text_at("10k", 40.0, 43.0), text_at("amp", 43.0, 55.0)]);
    assert_eq!(gone.len(), 2);
    assert_eq!(removed(&snapshot, silk, no_values), Vec::new(), "a user text reading 10k is no value");

    // User texts reading like the value or the reference are other text, whatever they say.
    let no_text = PlotFilter { footprint_text: false, ..everything() };
    let gone = removed(&snapshot, silk, no_text);
    assert_eq!(texts(&gone), [text_at("10k", 45.0, 37.0), text_at("R1", 50.0, 37.0)]);
    assert_eq!(gone.len(), 2);
    let gone = removed(&snapshot, fab, no_text);
    assert_eq!(texts(&gone), [text_at("amp", 43.0, 51.0)]);
    assert_eq!(gone.len(), 1);

    let no_numbers = PlotFilter { pad_numbers: false, ..everything() };
    let gone = removed(&snapshot, LayerId::F_CU, no_numbers);
    // The non-plated pad has no copper and no number.
    let numbers = [
        text_at("1", 40.0, 40.0),
        text_at("1", 40.0, 55.0),
        text_at("2", 45.0, 40.0),
        text_at("3", 55.0, 40.0),
    ];
    assert_eq!(texts(&gone), numbers);
    assert_eq!(gone.len(), 4);
    let gone = removed(&snapshot, fab, no_numbers);
    assert_eq!(texts(&gone).len(), 5, "the front pads and the fab pad are numbered on F.Fab");
    assert_eq!(gone.len(), 5);
    assert_eq!(removed(&snapshot, silk, no_numbers), Vec::new());

    let no_frame = PlotFilter { sheet_frame: false, ..everything() };
    for layer in [LayerId::F_CU, silk, fab] {
        let gone = removed(&snapshot, layer, no_frame);
        let lines = gone.iter().filter(|p| matches!(p, Primitive::Line { .. })).count();
        assert!(lines >= 8, "a border and a title block, not {lines} lines");
        let words: Vec<String> = texts(&gone).into_iter().map(|t| t.0).collect();
        assert_eq!(words.len(), gone.len() - lines);
        for part in ["Filter test", "Acme", "B", "2026-01-02", "A4"] {
            assert!(words.iter().any(|w| w.contains(part)), "{part} in the title block: {words:?}");
        }
    }
    // The frame belongs to the sheet: the plot scale and mirror leave it in place, and the page
    // takes in the whole sheet.
    let transform = PlotTransform::new(PlotScale::Custom(2.0), PlotMirror::Mirrored, (1.0, 1.0), 0).unwrap();
    let frame = |transform| {
        let with = drawn(&record(&snapshot, silk, Some(PlotFilter { transform, ..everything() })));
        let without = drawn(&record(&snapshot, silk, Some(PlotFilter { transform, ..no_frame })));
        minus(&with, &without)
    };
    assert_eq!(frame(transform), frame(PlotTransform::default()));
    let page = record(&snapshot, silk, Some(everything()))
        .into_iter()
        .find_map(|c| match c {
            Call::BeginPage(p) => Some(p.bbox),
            _ => None,
        })
        .unwrap();
    assert_eq!(page, Rect::from_points(Point::ZERO, mm(297.0, 210.0)));
}

/// The extents of each unfilled polygon, and how many filled shapes there are.
fn outlines(calls: &[Call]) -> (Vec<Rect>, usize) {
    let mut boxes = Vec::new();
    let mut filled = 0;
    for shape in drawn(calls) {
        match shape {
            Primitive::Polygon { rings, filled: false, width } => {
                assert!(width > 0);
                let mut r = Rect::EMPTY;
                rings.iter().flatten().for_each(|&p| r.add_point(p));
                boxes.push(r);
            }
            Primitive::Polygon { filled: true, .. } => filled += 1,
            Primitive::Line { a, b, .. } if a == b => filled += 1,
            _ => {}
        }
    }
    (boxes, filled)
}

#[track_caller]
fn assert_outline(boxes: &[Rect], (x, y): (f64, f64), (w, h): (f64, f64)) {
    let want = Rect::from_points(mm(x - w / 2.0, y - h / 2.0), mm(x + w / 2.0, y + h / 2.0));
    let near = |a: Point, b: Point| (a.x - b.x).abs() <= 3_000 && (a.y - b.y).abs() <= 3_000;
    let found = boxes.iter().filter(|r| near(r.min, want.min) && near(r.max, want.max)).count();
    assert_eq!(found, 1, "one outline {want:?} among {boxes:?}");
}

// req: REQ_OUT_060
#[test]
fn req_out_060_sketch_mode_draws_pad_outlines() {
    let snapshot = snapshot("sketch");
    let sketch = PlotFilter { sketch_pads: true, ..PlotFilter::default() };

    let plain = record(&snapshot, LayerId::F_FAB, None);
    assert_eq!(outlines(&plain), (Vec::new(), 1), "only the pad on F.Fab, filled");
    let fab = record(&snapshot, LayerId::F_FAB, Some(sketch));
    let (boxes, filled) = outlines(&fab);
    assert_eq!(filled, 0, "no filled shape is left");
    assert_eq!(boxes.len(), 6, "every front pad and the fab pad: {boxes:?}");
    assert_outline(&boxes, (40.0, 40.0), (2.0, 2.0));
    assert_outline(&boxes, (45.0, 40.0), (3.4, 2.0));
    assert_outline(&boxes, (50.0, 40.0), (1.5, 1.5));
    assert_outline(&boxes, (55.0, 40.0), (2.0, 1.0));
    // The custom pad, turned a quarter, is one outline around its anchor and its polygon.
    assert_outline(&boxes, (40.0, 54.25), (1.0, 2.5));
    assert_outline(&boxes, (44.0, 55.0), (1.0, 2.0));
    // The texts and graphics of the layer stay.
    assert_eq!(texts(&drawn(&fab)), texts(&drawn(&plain)));

    let (back, filled) = outlines(&record(&snapshot, LayerId::B_FAB, Some(sketch)));
    assert_eq!((back.len(), filled), (4, 0), "the back pad and the three through-hole pads");
    assert_outline(&back, (65.0, 40.0), (2.0, 1.0));

    // Only fabrication layers are sketched.
    for layer in [LayerId::F_CU, LayerId::F_MASK, LayerId::F_SILKS] {
        assert_eq!(record(&snapshot, layer, Some(sketch)), record(&snapshot, layer, None));
    }

    // A drill mark in a sketched pad is an outline too.
    let holes = record(&snapshot, LayerId::F_FAB, Some(PlotFilter { drill_marks: DrillMarks::Actual, ..sketch }));
    let (boxes, filled) = outlines(&holes);
    assert_eq!((boxes.len(), filled), (9, 0));
    assert_outline(&boxes, (40.0, 40.0), (1.0, 1.0));
    assert_outline(&boxes, (45.0, 40.0), (1.8, 0.8));
}

#[test]
fn plot_output_takes_filter_settings() {
    let snapshot = snapshot("settings");
    let mut registry = Registry::new();
    ticad_plot::register(&mut registry).unwrap();
    let run = |values: &[(&str, toml::Value)]| {
        let mut settings = Settings::new();
        settings.set("format", "svg".into());
        settings.set("layers", toml::Value::Array(vec!["F.SilkS".into(), "F.Cu".into(), "F.Fab".into()]));
        values.iter().for_each(|(k, v)| settings.set(*k, v.clone()));
        let defs = [OutputDef { generator: "plot".into(), settings, name: None }];
        run_outputs(&snapshot, &registry, &defs, None).map(|files| files.into_iter().flat_map(|f| f.bytes).collect::<Vec<u8>>())
    };
    let plain = run(&[]).unwrap();
    let defaults: [(&str, toml::Value); 3] = [("drill_marks", "none".into()), ("references", true.into()), ("values", true.into())];
    assert!(run(&defaults).unwrap() == plain);
    let changes: [(&str, toml::Value); 7] = [
        ("drill_marks", "small".into()),
        ("references", false.into()),
        ("values", false.into()),
        ("footprint_text", false.into()),
        ("pad_numbers", true.into()),
        ("sheet_frame", true.into()),
        ("sketch_pads", true.into()),
    ];
    for one in changes {
        assert!(run(std::slice::from_ref(&one)).unwrap() != plain, "{} changes the plot", one.0);
    }
    assert!(run(&[("drill_marks", "huge".into())]).is_err());
}
