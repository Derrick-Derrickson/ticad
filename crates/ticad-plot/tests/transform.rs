//! T4.046: plot scale, mirroring, scale corrections and line-width adjustment (ARCH_OUT_005).

use std::sync::Arc;

use ticad_fab::framework::{Settings, Snapshot};
use ticad_model::annot::{HAlign, TextItem};
use ticad_model::{LayerId, Nm, Point, Rect};
use ticad_plot::transform::{PlotMirror, PlotScale, PlotTransform, FIT_MARGIN, HAIRLINE};
use ticad_plot::{plot, plot_files, BoardAppearance, Call, Formats, PlotOptions, Primitive, RecordingPlotter};

/// An outline, and on F.Cu one of each stroke and fill: track, arc, via, circle, filled rectangle,
/// three pad shapes, and texts that are justified, turned, mirrored and boxed.
const BOARD: &str = r#"(kicad_pcb (version 20240108) (generator "pcbnew")
  (general (thickness 1.6))
  (layers (0 "F.Cu" signal) (2 "B.Cu" signal) (25 "Edge.Cuts" user))
  (setup (pad_to_mask_clearance 0))
  (net 0 "")
  (gr_rect (start 20 20) (end 60 50) (stroke (width 0.1) (type solid)) (fill no) (layer "Edge.Cuts") (uuid "edge-1"))
  (segment (start 25 25) (end 40 25) (width 0.25) (layer "F.Cu") (net 0) (uuid "seg-1"))
  (arc (start 40 25) (mid 43 28) (end 40 31) (width 0.3) (layer "F.Cu") (net 0) (uuid "arc-1"))
  (via (at 30 30) (size 0.8) (drill 0.4) (layers "F.Cu" "B.Cu") (net 0) (uuid "via-1"))
  (gr_circle (center 50 40) (end 53 40) (stroke (width 0.2) (type solid)) (fill no) (layer "F.Cu") (uuid "circle-1"))
  (gr_rect (start 45 22) (end 49 24) (stroke (width 0.1) (type solid)) (fill yes) (layer "F.Cu") (uuid "rect-1"))
  (footprint "lib:pads" (layer "F.Cu") (uuid "fp-1") (at 30 40)
    (pad "1" smd rect (at 0 0) (size 2 1) (layers "F.Cu") (uuid "pad-1"))
    (pad "2" smd circle (at 3 0) (size 1.5 1.5) (layers "F.Cu") (uuid "pad-2"))
    (pad "3" smd oval (at 6 0) (size 2 1) (layers "F.Cu") (uuid "pad-3")))
  (gr_text "Left" (at 26 34 0) (layer "F.Cu") (effects (font (size 1.5 1.5) (thickness 0.2)) (justify left)) (uuid "text-1"))
  (gr_text "Up" (at 55 30 90) (layer "F.Cu") (effects (font (size 1 1) (thickness 0.15)) (justify right)) (uuid "text-2"))
  (gr_text "Rev" (at 30 46 0) (layer "F.Cu") (effects (font (size 1 1) (thickness 0.15)) (justify left mirror)) (uuid "text-3"))
  (gr_text_box "box" (start 44 44) (end 54 48) (layer "F.Cu") (effects (font (size 1 1) (thickness 0.15)) (justify left top)) (uuid "box-1")))
"#;

/// The centre of the board outline, which scaling and mirroring are about.
const CENTRE: Point = Point { x: 40_000_000, y: 35_000_000 };

fn snapshot(test: &str) -> Snapshot {
    let dir = std::env::temp_dir().join(format!("ticad-plot-transform-{}-{test}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("b.kicad_pcb");
    std::fs::write(&path, BOARD).unwrap();
    let loaded = ticad_model::load(&path);
    let _ = std::fs::remove_dir_all(&dir);
    Snapshot::new(Arc::new(loaded.unwrap().0), "b")
}

fn options(transform: Option<PlotTransform>) -> PlotOptions {
    let mut options = PlotOptions { layers: Some(vec![LayerId::F_CU]), ..PlotOptions::default() };
    if let Some(transform) = transform {
        options.hooks.push(Arc::new(transform));
    }
    options
}

fn record(snapshot: &Snapshot, transform: Option<PlotTransform>) -> Vec<Call> {
    let mut plotter = RecordingPlotter::default();
    plot(snapshot, &BoardAppearance, &options(transform), &mut plotter);
    plotter.calls
}

fn transform(scale: PlotScale, mirror: PlotMirror, correction: (f64, f64), adjust: Nm) -> PlotTransform {
    PlotTransform::new(scale, mirror, correction, adjust).unwrap()
}

fn drawn(calls: &[Call]) -> Vec<&Primitive> {
    calls
        .iter()
        .filter_map(|c| match c {
            Call::Draw(p) => Some(p),
            _ => None,
        })
        .collect()
}

fn page_box(calls: &[Call]) -> Rect {
    calls
        .iter()
        .find_map(|c| match c {
            Call::BeginPage(p) => Some(p.bbox),
            _ => None,
        })
        .expect("a page")
}

fn close(got: Point, want: Point, tolerance: Nm, what: &str) {
    assert!((got.x - want.x).abs() <= tolerance && (got.y - want.y).abs() <= tolerance, "{what}: {got:?} is not {want:?}");
}

fn strokes(t: &TextItem) -> Vec<Point> {
    let points: Vec<Point> = t.layout(Point::ZERO, 0.0).strokes.concat();
    assert!(!points.is_empty());
    points
}

fn bounds(points: &[Point]) -> (Point, Point) {
    let mut r = Rect::EMPTY;
    points.iter().for_each(|&p| r.add_point(p));
    (r.min, r.max)
}

/// `got` must be `plain` with every coordinate put through `at` and every stroke width through
/// `width`, one primitive for one primitive. Texts are compared by the strokes they draw.
fn expect(plain: &[&Primitive], got: &[&Primitive], at: impl Fn(Point) -> Point, width: impl Fn(Nm) -> Nm, tolerance: Nm) {
    assert_eq!(got.len(), plain.len());
    for (p, g) in plain.iter().zip(got) {
        let what = format!("{p:?} -> {g:?}");
        let near = |a: Point, b: Point| close(a, at(b), tolerance, &what);
        match (p, g) {
            (Primitive::Line { a, b, width: w }, Primitive::Line { a: ga, b: gb, width: gw }) => {
                near(*ga, *a);
                near(*gb, *b);
                assert_eq!(*gw, width(*w), "{what}");
            }
            (Primitive::Arc { start, mid, end, width: w }, Primitive::Arc { start: gs, mid: gm, end: ge, width: gw }) => {
                near(*gs, *start);
                near(*gm, *mid);
                near(*ge, *end);
                assert_eq!(*gw, width(*w), "{what}");
            }
            (Primitive::Polygon { rings, filled, width: w }, Primitive::Polygon { rings: gr, filled: gf, width: gw }) => {
                assert_eq!(gf, filled);
                assert_eq!(gr.iter().map(Vec::len).collect::<Vec<_>>(), rings.iter().map(Vec::len).collect::<Vec<_>>());
                gr.iter().flatten().zip(rings.iter().flatten()).for_each(|(g, p)| near(*g, *p));
                // A fill with no outline has no stroke.
                assert_eq!(*gw, if *filled && *w == 0 { 0 } else { width(*w) }, "{what}");
            }
            (Primitive::Text(t), Primitive::Text(g)) => {
                assert_eq!(g.text, t.text);
                let (a, b) = (strokes(t), strokes(g));
                assert_eq!(a.len(), b.len());
                a.iter().zip(&b).for_each(|(&a, &b)| near(b, a));
                assert_eq!(g.layout(Point::ZERO, 0.0).pen, width(t.layout(Point::ZERO, 0.0).pen), "{what}");
            }
            _ => panic!("another kind of primitive: {what}"),
        }
    }
}

fn scaled(to: Point, p: Point, x: f64, y: f64) -> Point {
    let d = p - CENTRE;
    Point::new(to.x + (d.x as f64 * x).round() as Nm, to.y + (d.y as f64 * y).round() as Nm)
}

// req: REQ_OUT_054
#[test]
fn req_out_054_plot_scale_one_to_one_fit_and_custom() {
    let snapshot = snapshot("054");
    let plain = record(&snapshot, None);
    // The made board holds one of each primitive, so the comparisons below mean something.
    let kinds = drawn(&plain);
    assert!(kinds.iter().any(|p| matches!(p, Primitive::Arc { .. })));
    assert!(kinds.iter().any(|p| matches!(p, Primitive::Text(_))));
    assert!(kinds.iter().any(|p| matches!(p, Primitive::Polygon { filled: true, .. })));
    assert!(kinds.iter().any(|p| matches!(p, Primitive::Line { a, b, .. } if a == b)));
    // The board extents, half the outline's width outside it.
    let (bw, bh) = (40_100_000, 30_100_000);
    assert_eq!(page_box(&plain), Rect::from_points(Point::new(19_950_000, 19_950_000), Point::new(60_050_000, 50_050_000)));

    // 1:1 is the default and changes nothing.
    assert_eq!(record(&snapshot, Some(PlotTransform::default())), plain);
    assert_eq!(record(&snapshot, Some(transform(PlotScale::OneToOne, PlotMirror::Off, (1.0, 1.0), 0))), plain);

    // A custom scale, about the centre of the board: lengths, widths and text sizes all by it.
    for factor in [2.0, 0.5] {
        let custom = record(&snapshot, Some(transform(PlotScale::Custom(factor), PlotMirror::Off, (1.0, 1.0), 0)));
        let width = |w: Nm| (w as f64 * factor).round() as Nm;
        expect(&drawn(&plain), &drawn(&custom), |p| scaled(CENTRE, p, factor, factor), width, 3);
        assert_eq!(page_box(&custom).width(), width(bw));
        assert_eq!(page_box(&custom).height(), width(bh));
    }

    // Fit to page: the board centred on the sheet, as large as the margins allow.
    let fit = record(&snapshot, Some(transform(PlotScale::Fit, PlotMirror::Off, (1.0, 1.0), 0)));
    let (w, h) = snapshot.board.sheet.effective_size();
    let factor = ((w - 2 * FIT_MARGIN) as f64 / bw as f64).min((h - 2 * FIT_MARGIN) as f64 / bh as f64);
    assert!(factor > 1.0);
    let middle = Point::new(w / 2, h / 2);
    let width = |v: Nm| (v as f64 * factor).round() as Nm;
    expect(&drawn(&plain), &drawn(&fit), |p| scaled(middle, p, factor, factor), width, 20);
    let page = page_box(&fit);
    assert!(page.min.x >= FIT_MARGIN - 1 && page.max.x <= w - FIT_MARGIN + 1);
    assert!((page.min.y - FIT_MARGIN).abs() <= 1 && (page.max.y - (h - FIT_MARGIN)).abs() <= 1, "{page:?}");

    // Only positive, finite factors within range make a scale.
    for bad in [0.0, -1.0, f64::NAN, f64::INFINITY, 1e9] {
        assert!(PlotTransform::new(PlotScale::Custom(bad), PlotMirror::Off, (1.0, 1.0), 0).is_err(), "{bad}");
        assert!(PlotTransform::new(PlotScale::OneToOne, PlotMirror::Off, (bad, 1.0), 0).is_err(), "{bad}");
        assert!(PlotTransform::new(PlotScale::OneToOne, PlotMirror::Off, (1.0, bad), 0).is_err(), "{bad}");
    }
}

// req: REQ_OUT_055
#[test]
fn req_out_055_plot_mirror() {
    let snapshot = snapshot("055");
    let plain = record(&snapshot, None);
    let flip = |p: Point| Point::new(2 * CENTRE.x - p.x, p.y);

    // Mirrored: the whole drawing, text with it.
    let mirrored = transform(PlotScale::OneToOne, PlotMirror::Mirrored, (1.0, 1.0), 0);
    let calls = record(&snapshot, Some(mirrored));
    expect(&drawn(&plain), &drawn(&calls), flip, |w| w, 2);
    assert_eq!(page_box(&calls), page_box(&plain));

    // Readable text: the same geometry, and every text reads forwards where its mirror image was.
    let readable = transform(PlotScale::OneToOne, PlotMirror::ReadableText, (1.0, 1.0), 0);
    let calls = record(&snapshot, Some(readable));
    let (before, after) = (drawn(&plain), drawn(&calls));
    assert_eq!(before.len(), after.len());
    let mut texts = 0;
    for (p, g) in before.iter().zip(&after) {
        match (p, g) {
            (Primitive::Text(t), Primitive::Text(g)) => {
                texts += 1;
                assert!(!g.style.mirrored, "{g:?}");
                let direction = g.placement(Point::ZERO, 0.0).1.rem_euclid(360.0);
                assert!(!(direction > 90.0 && direction <= 270.0), "upside down: {g:?}");
                let (min, max) = bounds(&strokes(t));
                let (got_min, got_max) = bounds(&strokes(g));
                // The same place; the glyphs are not mirrored, so their side bearings differ.
                close(got_min, Point::new(flip(max).x, min.y), 300_000, &t.text);
                close(got_max, Point::new(flip(min).x, max.y), 300_000, &t.text);
            }
            _ => expect(&[p], &[g], flip, |w| w, 2),
        }
    }
    assert_eq!(texts, 4);
    let text = |calls: &[Call], name: &str| {
        drawn(calls)
            .iter()
            .find_map(|p| match p {
                Primitive::Text(t) if t.text == name => Some((**t).clone()),
                _ => None,
            })
            .expect("the text")
    };
    // Left justified text ends up right justified at the mirrored anchor, still upright.
    let left = text(&calls, "Left");
    assert_eq!((left.h, left.at, left.angle), (HAlign::Right, flip(Point::new(26_000_000, 34_000_000)), 0.0));
    let up = text(&calls, "Up");
    assert_eq!(up.angle.rem_euclid(360.0), 90.0, "vertical text still reads from the bottom");

    // The hook is between the traversal and the plotter, so every format mirrors.
    let appearance = BoardAppearance;
    for id in ["pdf", "svg", "dxf", "ps", "hpgl"] {
        let formats = Formats::builtin();
        let write = |t: Option<PlotTransform>| {
            let files = plot_files(&snapshot, &appearance, &options(t), formats.get(id).unwrap(), &Settings::new()).unwrap();
            files.into_iter().flat_map(|f| f.bytes).collect::<Vec<u8>>()
        };
        assert!(write(Some(mirrored)) != write(None), "{id}");
        assert!(write(Some(readable)) != write(Some(mirrored)), "{id}");
    }
}

// req: REQ_OUT_056
#[test]
fn req_out_056_plot_xy_scale_correction() {
    let snapshot = snapshot("056");
    let plain = record(&snapshot, None);
    let straight: Vec<&Primitive> = drawn(&plain).into_iter().filter(|p| !matches!(p, Primitive::Arc { .. })).collect();

    // Equal corrections keep arcs as arcs; widths are of the pen and are not corrected.
    let calls = record(&snapshot, Some(transform(PlotScale::OneToOne, PlotMirror::Off, (1.002, 1.002), 0)));
    expect(&drawn(&plain), &drawn(&calls), |p| scaled(CENTRE, p, 1.002, 1.002), |w| w, 3);

    // Each axis on its own, and on top of the plot scale.
    for (scale, x, y) in [(1.0, 1.01, 0.98), (1.0, 1.0, 1.005), (2.0, 0.999, 1.0)] {
        let correction = transform(PlotScale::Custom(scale), PlotMirror::Off, (x, y), 0);
        let calls = record(&snapshot, Some(correction));
        let (x, y) = (scale * x, scale * y);
        let width = |w: Nm| (w as f64 * scale).round() as Nm;
        let at = |p: Point| scaled(CENTRE, p, x, y);
        // The track arc and the circle are now parts of ellipses, drawn as chords of their width.
        let mut rest = drawn(&calls);
        let mut chords = |from: Point, to: Point, w: Nm| -> Vec<Point> {
            let begin = rest
                .iter()
                .position(|p| matches!(p, Primitive::Line { a, width: lw, .. } if (a.x - from.x).abs() <= 1 && (a.y - from.y).abs() <= 1 && *lw == w))
                .expect("the first chord");
            let mut points = vec![from];
            loop {
                let Primitive::Line { a, b, width: lw } = rest.remove(begin) else { panic!("not a chord") };
                assert_eq!((*a, *lw), (*points.last().unwrap(), w));
                points.push(*b);
                if (b.x - to.x).abs() <= 1 && (b.y - to.y).abs() <= 1 {
                    return points;
                }
            }
        };
        let p = |x: f64, y: f64| Point::new((x * 1e6) as Nm, (y * 1e6) as Nm);
        let circle = chords(at(p(53.0, 40.0)), at(p(53.0, 40.0)), width(200_000));
        let arc = chords(at(p(40.0, 25.0)), at(p(40.0, 31.0)), width(300_000));
        for (points, centre, radius) in [(&circle, p(50.0, 40.0), 3e6), (&arc, p(40.0, 28.0), 3e6)] {
            assert!(points.len() > 16);
            let centre = at(centre);
            for w in points.windows(2) {
                // Ends on the ellipse, and the chord's middle within a micrometre or so of it.
                let off = |px: f64, py: f64| {
                    let (u, v) = ((px - centre.x as f64) / x, (py - centre.y as f64) / y);
                    (u.hypot(v) - radius).abs()
                };
                assert!(off(w[1].x as f64, w[1].y as f64) <= 3.0, "{:?}", w[1]);
                assert!(off((w[0].x + w[1].x) as f64 / 2.0, (w[0].y + w[1].y) as f64 / 2.0) <= 1_200.0);
            }
        }
        // The arc passes its middle point's side, and the circle goes all the way round.
        let (min, max) = bounds(&circle);
        close(min, at(p(47.0, 37.0)), 2_000, "circle");
        close(max, at(p(53.0, 43.0)), 2_000, "circle");
        close(bounds(&arc).1, at(p(43.0, 31.0)), 2_000, "arc");
        expect(&straight, &rest, at, width, 3);
    }
}

// req: REQ_OUT_057
#[test]
fn req_out_057_plot_line_width_adjustment() {
    let snapshot = snapshot("057");
    let plain = record(&snapshot, None);
    let adjusted = |adjust: Nm| record(&snapshot, Some(transform(PlotScale::OneToOne, PlotMirror::Off, (1.0, 1.0), adjust)));

    // Wider and narrower: every stroke and dot by the amount, centrelines where they were.
    for adjust in [50_000, -50_000] {
        let calls = adjusted(adjust);
        expect(&drawn(&plain), &drawn(&calls), |p| p, |w| w + adjust, 2);
        assert_eq!(page_box(&calls), page_box(&plain));
    }

    // Narrowed past nothing: a hairline, not a missing or negative stroke.
    let calls = adjusted(-5_000_000);
    expect(&drawn(&plain), &drawn(&calls), |p| p, |_| HAIRLINE, 2);

    // Wider than a stroke-font text can draw (a quarter of its size): the text's strokes are lines.
    let adjust = 500_000;
    let calls = adjusted(adjust);
    assert!(drawn(&calls).iter().all(|p| !matches!(p, Primitive::Text(_))));
    let mut got = drawn(&calls).into_iter();
    for p in drawn(&plain) {
        let Primitive::Text(t) = p else {
            expect(&[p], &[got.next().unwrap()], |p| p, |w| w + adjust, 2);
            continue;
        };
        let layout = t.layout(Point::ZERO, 0.0);
        for stroke in &layout.strokes {
            for segment in stroke.windows(2) {
                let Some(Primitive::Line { a, b, width }) = got.next() else { panic!("a line of {}", t.text) };
                close(*a, segment[0], 2, &t.text);
                close(*b, segment[1], 2, &t.text);
                assert_eq!(*width, layout.pen + adjust);
            }
        }
    }
    assert!(got.next().is_none());

    // The adjustment is added after the plot scale, not scaled with it.
    let calls = record(&snapshot, Some(transform(PlotScale::Custom(2.0), PlotMirror::Off, (1.0, 1.0), 50_000)));
    expect(&drawn(&plain), &drawn(&calls), |p| scaled(CENTRE, p, 2.0, 2.0), |w| 2 * w + 50_000, 3);
}
