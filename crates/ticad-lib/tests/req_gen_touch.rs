//! The touch button, slider and wheel generators (T3.153, ARCH_LIB_004, REQ_LIB_066).

use ticad_geom::index::pad_prims;
use ticad_geom::prim::gap;
use ticad_lib::check::{LibRules, check_footprint};
use ticad_lib::r#gen::{GeneratorRegistry, ParamValue, Params, footprint_text};
use ticad_model::footprint::MountType;
use ticad_model::{Footprint, GraphicGeom, LayerId, LayerSet, Pad, PadKind, PadShape, Point, Shape};

const TOUCH: [&str; 3] = ["touch_button", "touch_slider", "touch_wheel"];

/// The footprint of generator `id` with the space-separated `name=value` words of `words`, each
/// typed as the generator's schema says (lengths in mm).
fn try_gen(id: &str, words: &str) -> Result<Footprint, String> {
    let registry = GeneratorRegistry::builtin();
    let schema = registry.find(id)?.params();
    let params = words.split_whitespace().fold(Params::new(), |p, word| {
        let (name, text) = word.split_once('=').unwrap();
        let kind = schema.params.iter().find(|s| s.name == name).unwrap_or_else(|| panic!("{id}: no {name}")).kind;
        let value = match kind.name() {
            "int" => ParamValue::Int(text.parse().unwrap()),
            "bool" => ParamValue::Bool(text.parse().unwrap()),
            "length" => ParamValue::Length(mm(text.parse().unwrap())),
            _ => ParamValue::Text(text.to_owned()),
        };
        p.with(name, value)
    });
    registry.generate(id, &params)
}

fn generate(id: &str, words: &str) -> Footprint {
    try_gen(id, words).unwrap_or_else(|e| panic!("{id} {words}: {e}"))
}

fn mm(v: f64) -> i64 {
    (v * 1e6).round() as i64
}

fn numbers(fp: &Footprint) -> Vec<String> {
    fp.pads.iter().map(|p| p.number.clone()).collect()
}

fn one_to(n: usize) -> Vec<String> {
    (1..=n).map(|i| i.to_string()).collect()
}

/// The filled outline of a segment pad.
fn outline(p: &Pad) -> &[Point] {
    let PadShape::Custom { prims, .. } = &p.shape else { panic!("pad {}: not a custom pad", p.number) };
    assert_eq!(prims.len(), 1, "pad {}", p.number);
    assert!(prims[0].filled && prims[0].layer == LayerId::F_CU);
    let GraphicGeom::Poly(points) = &prims[0].geom else { panic!("pad {}: not a polygon", p.number) };
    points
}

fn xy(p: Point) -> (f64, f64) {
    (p.x as f64, p.y as f64)
}

/// The distance from `p` to the segment `a` to `b`.
fn to_segment(p: Point, a: Point, b: Point) -> f64 {
    let ((px, py), (ax, ay), (bx, by)) = (xy(p), xy(a), xy(b));
    let (dx, dy) = (bx - ax, by - ay);
    let len = dx * dx + dy * dy;
    let t = if len == 0.0 { 0.0 } else { (((px - ax) * dx + (py - ay) * dy) / len).clamp(0.0, 1.0) };
    (px - ax - t * dx).hypot(py - ay - t * dy)
}

fn inside(p: Point, ring: &[Point]) -> bool {
    let (px, py) = xy(p);
    let mut within = false;
    for i in 0..ring.len() {
        let ((ax, ay), (bx, by)) = (xy(ring[i]), xy(ring[(i + 1) % ring.len()]));
        if (ay > py) != (by > py) && px < ax + (py - ay) / (by - ay) * (bx - ax) {
            within = !within;
        }
    }
    within
}

/// Whether no two edges of `ring` that are not neighbours meet, and no vertex repeats.
fn is_simple(ring: &[Point]) -> bool {
    let n = ring.len();
    let side = |a: Point, b: Point, c: Point| {
        ((b.x - a.x) as i128 * (c.y - a.y) as i128 - (b.y - a.y) as i128 * (c.x - a.x) as i128).signum()
    };
    (0..n).all(|i| {
        let (a, b) = (ring[i], ring[(i + 1) % n]);
        a != b
            && (i + 2..n).filter(|&j| (j + 1) % n != i).all(|j| {
                let (c, d) = (ring[j], ring[(j + 1) % n]);
                let crosses = side(a, b, c) * side(a, b, d) < 0 && side(c, d, a) * side(c, d, b) < 0;
                let touches = to_segment(a, c, d) == 0.0 || to_segment(c, a, b) == 0.0;
                !crosses && !touches
            })
    })
}

/// The anchor of a segment pad lies wholly within its outline, which does not cross itself.
fn assert_valid_custom(fp: &Footprint, p: &Pad) {
    let ring = outline(p);
    let PadShape::Custom { anchor_circle, .. } = &p.shape else { unreachable!() };
    assert!(*anchor_circle && p.size.0 == p.size.1 && p.size.0 >= mm(0.05), "{}: {:?}", fp.lib_id, p.size);
    assert!(inside(p.pos, ring), "{}: pad {} anchor outside", fp.lib_id, p.number);
    let edge = (0..ring.len()).map(|i| to_segment(p.pos, ring[i], ring[(i + 1) % ring.len()])).fold(f64::MAX, f64::min);
    assert!(edge >= (p.size.0 / 2) as f64, "{}: pad {} anchor reaches over the edge", fp.lib_id, p.number);
    assert!(is_simple(ring), "{}: pad {} outline crosses itself", fp.lib_id, p.number);
}

/// The least copper to copper distance between two pads.
fn distance(a: &Pad, b: &Pad) -> f64 {
    let (a, b) = (pad_prims(a), pad_prims(b));
    a.iter().flat_map(|p| b.iter().map(move |q| gap(p, q))).fold(f64::MAX, f64::min)
}

/// Every pair of pads is at least `clearance` apart, and neighbours are no farther than that.
fn assert_clearance(fp: &Footprint, clearance: f64, ring: bool) {
    let n = fp.pads.len();
    for i in 0..n {
        for j in i + 1..n {
            let d = distance(&fp.pads[i], &fp.pads[j]);
            let neighbours = j == i + 1 || (ring && i == 0 && j == n - 1);
            assert!(d >= clearance - 1.0, "{}: pads {} and {} are {d} nm apart", fp.lib_id, i + 1, j + 1);
            if neighbours {
                assert!(d <= clearance + 2_000.0, "{}: pads {} and {} are {d} nm apart", fp.lib_id, i + 1, j + 1);
            }
        }
    }
}

/// How far the outline of `p` reaches in x.
fn x_range(p: &Pad) -> (i64, i64) {
    let xs = outline(p).iter().map(|q| q.x);
    (xs.clone().min().unwrap(), xs.max().unwrap())
}

/// The lines, circles and rectangles of the ground ring.
fn ring_prims(p: &Pad) -> &[ticad_model::Graphic] {
    let PadShape::Custom { prims, .. } = &p.shape else { panic!("the ring is a custom pad") };
    prims
}

/// Every primitive of a ground ring joins the others and the anchor.
fn assert_connected(p: &Pad) {
    let mut anchor = p.clone();
    anchor.shape = PadShape::Circle;
    let parts: Vec<_> = std::iter::once(pad_prims(&anchor))
        .chain(ring_prims(p).iter().map(ticad_geom::index::graphic_prims))
        .collect();
    let mut joined = vec![false; parts.len()];
    joined[0] = true;
    let mut todo = vec![0];
    while let Some(i) = todo.pop() {
        for j in 0..parts.len() {
            if !joined[j] && parts[i].iter().any(|a| parts[j].iter().any(|b| gap(a, b) <= 0.0)) {
                joined[j] = true;
                todo.push(j);
            }
        }
    }
    assert!(joined.iter().all(|&j| j), "the ring is in pieces: {joined:?}");
}

/// What every touch footprint has: unsoldered front copper that is left out of the BOM.
fn assert_sensor(fp: &Footprint) {
    for p in &fp.pads {
        assert_eq!(p.kind, PadKind::Connect, "{}", fp.lib_id);
        assert_eq!(p.layers, LayerSet::single(LayerId::F_CU), "{}", fp.lib_id);
        assert!(p.drill.is_none());
    }
    assert!(fp.attrs.exclude_from_bom && fp.attrs.exclude_from_pos_files);
    assert_eq!(fp.attrs.mount, MountType::Other);
    let on = |layer| fp.graphics.iter().filter(|g| g.layer == layer).count();
    assert_eq!(on(LayerId::F_CRTYD), 1, "{}", fp.lib_id);
    assert!(on(LayerId::F_FAB) >= 1, "{}", fp.lib_id);
    assert_eq!(fp.value, fp.lib_id);
}

// req: REQ_LIB_066
#[test]
fn req_lib_066_button_slider_and_wheel_generated() {
    let registry = GeneratorRegistry::builtin();
    for id in TOUCH {
        let g = registry.get(id).unwrap_or_else(|| panic!("no generator {id}"));
        assert!(!g.description().is_empty(), "{id}");
        assert_sensor(&generate(id, ""));
    }

    // A round button.
    let fp = generate("touch_button", "diameter=12");
    assert_eq!(fp.lib_id, "TouchButton_Round_D12mm");
    assert_eq!(numbers(&fp), ["1"]);
    let p = &fp.pads[0];
    assert_eq!((&p.shape, p.size, p.pos), (&PadShape::Circle, (mm(12.0), mm(12.0)), Point::ZERO));

    // A rectangular one, with its hatched ground ring as pad 2.
    let fp = generate("touch_button", "shape=rect width=10 height=6 ground_ring=true ring_gap=1 ring_width=2");
    assert_eq!(fp.lib_id, "TouchButton_Rect_10x6mm_GndRing");
    assert_eq!(numbers(&fp), ["1", "2"]);
    assert_eq!((&fp.pads[0].shape, fp.pads[0].size), (&PadShape::Rect, (mm(10.0), mm(6.0))));
    let lines = ring_prims(&fp.pads[1]);
    let outlines: Vec<_> = lines
        .iter()
        .filter_map(|g| match g.geom {
            GraphicGeom::Simple(Shape::Rect { a, b }) => Some((a, b)),
            _ => None,
        })
        .collect();
    // Centre lines half a stroke inside the ring's edges, 6 to 8 mm by 4 to 6 mm from the middle.
    assert_eq!(
        outlines,
        [
            (Point::new(mm(-6.1), mm(-4.1)), Point::new(mm(6.1), mm(4.1))),
            (Point::new(mm(-7.9), mm(-5.9)), Point::new(mm(7.9), mm(5.9))),
        ]
    );
    // Hatched: strokes both ways at 45 degrees.
    let slopes: Vec<i64> = lines
        .iter()
        .filter_map(|g| match g.geom {
            GraphicGeom::Simple(Shape::Segment { a, b }) => {
                assert!(((b.x - a.x).abs() - (b.y - a.y).abs()).abs() <= 2, "not at 45 degrees: {a:?} {b:?}");
                Some((b.x - a.x).signum() * (b.y - a.y).signum())
            }
            _ => None,
        })
        .collect();
    assert!(slopes.iter().filter(|&&s| s > 0).count() > 5 && slopes.iter().filter(|&&s| s < 0).count() > 5);
    assert!(lines.iter().all(|g| !g.filled && g.width == mm(0.2) && g.layer == LayerId::F_CU));
    assert_connected(&fp.pads[1]);

    // A round ring keeps to its annulus.
    let fp = generate("touch_button", "diameter=10 ground_ring=true ring_gap=0.8 ring_width=1.5 hatch_width=0.25");
    assert_eq!(fp.lib_id, "TouchButton_Round_D10mm_GndRing");
    let (least, most) = (mm(5.8) as f64, mm(7.3) as f64);
    let mut arcs = Vec::new();
    for g in ring_prims(&fp.pads[1]) {
        match g.geom {
            GraphicGeom::Simple(Shape::Arc { start, mid, end }) => {
                let radius = start.dist(Point::ZERO);
                assert!((mid.dist(Point::ZERO) - radius).abs() < 2.0 && (end.dist(Point::ZERO) - radius).abs() < 2.0);
                arcs.push(radius.round() as i64);
            }
            GraphicGeom::Simple(Shape::Segment { a, b }) => {
                let nearest = to_segment(Point::ZERO, a, b);
                let farthest = a.dist(Point::ZERO).max(b.dist(Point::ZERO));
                assert!(nearest >= least + mm(0.125) as f64 - 2.0 && farthest <= most - mm(0.125) as f64 + 2.0);
            }
            _ => panic!("unexpected {:?}", g.geom),
        }
    }
    // Each outline is four quarter arcs.
    assert_eq!(arcs, [[mm(5.925); 4], [mm(7.175); 4]].concat());
    assert_connected(&fp.pads[1]);

    // A slider: segments in a row, their chevrons reaching into each other.
    let fp = generate("touch_slider", "segments=4 segment_width=8 height=12 tooth_depth=3 clearance=0.5");
    assert!(fp.lib_id.starts_with("TouchSlider_4x_") && fp.lib_id.ends_with("x12mm"), "{}", fp.lib_id);
    assert_eq!(numbers(&fp), one_to(4));
    for pair in fp.pads.windows(2) {
        let (left, right) = (x_range(&pair[0]), x_range(&pair[1]));
        assert!(right.0 < left.1, "segments do not interdigitate: {left:?} {right:?}");
    }
    // Both ends are straight, the slider is centred and the segments are of one area.
    let (from, to) = (x_range(&fp.pads[0]).0, x_range(&fp.pads[3]).1);
    assert!((from + to).abs() <= 1, "{from} {to}");
    assert!((to - from - 4 * mm(8.0) - 3 * mm(0.56)).abs() < mm(0.01), "{from} {to}");
    let area = |p: &Pad| {
        let r = outline(p);
        let twice: i128 = (0..r.len())
            .map(|i| {
                let (a, b) = (r[i], r[(i + 1) % r.len()]);
                a.x as i128 * b.y as i128 - b.x as i128 * a.y as i128
            })
            .sum();
        twice.unsigned_abs() as f64 / 2.0
    };
    for p in &fp.pads {
        assert!((area(p) / (mm(8.0) as f64 * mm(12.0) as f64) - 1.0).abs() < 1e-4, "pad {}", p.number);
    }

    // A wheel: segments round a ring.
    let fp = generate("touch_wheel", "segments=6 outer_diameter=30 inner_diameter=12 tooth_depth=1.5");
    assert_eq!(fp.lib_id, "TouchWheel_6x_D30x12mm");
    assert_eq!(numbers(&fp), one_to(6));
    for (i, p) in fp.pads.iter().enumerate() {
        for q in outline(p) {
            let r = q.dist(Point::ZERO);
            assert!(r >= mm(6.0) as f64 - 2.0 && r <= mm(15.0) as f64 + 2.0, "{q:?}");
        }
        // Segment 1 starts at the top and they follow clockwise on the screen.
        let angle = (p.pos.x as f64).atan2(-p.pos.y as f64).to_degrees().rem_euclid(360.0);
        assert!(angle > 60.0 * i as f64 && angle < 60.0 * (i + 1) as f64, "pad {}: {angle}", p.number);
    }

    // The same parameters give the same file.
    for id in TOUCH {
        let text = || footprint_text(&generate(id, "")).unwrap();
        assert_eq!(text(), text(), "{id}");
    }
}

// req: REQ_LIB_066
#[test]
fn req_lib_066_segments_keep_clearance_and_have_own_pad_numbers() {
    let sliders = [
        "",
        "segments=2 clearance=0.2",
        "segments=8 segment_width=4 height=8 tooth_depth=4 teeth=1 clearance=0.3",
        "segments=3 segment_width=6 height=20 tooth_depth=2.5 teeth=4",
        "segments=3 segment_width=2 height=10 tooth_depth=2 teeth=3 clearance=1",
    ];
    for words in sliders {
        let fp = generate("touch_slider", words);
        assert_eq!(numbers(&fp), one_to(fp.pads.len()), "{words}");
        fp.pads.iter().for_each(|p| assert_valid_custom(&fp, p));
        let clearance = words.split_whitespace().find_map(|w| w.strip_prefix("clearance=")).unwrap_or("0.5");
        assert_clearance(&fp, mm(clearance.parse().unwrap()) as f64, false);
    }
    let wheels = [
        "",
        "segments=3 clearance=0.2",
        "segments=3 outer_diameter=20 inner_diameter=8 tooth_depth=4 teeth=1",
        "segments=4 outer_diameter=50 inner_diameter=20 tooth_depth=3 teeth=3 clearance=1",
        "segments=16 outer_diameter=60 inner_diameter=30 tooth_depth=2 teeth=2 clearance=0.3",
    ];
    for words in wheels {
        let fp = generate("touch_wheel", words);
        assert_eq!(numbers(&fp), one_to(fp.pads.len()), "{words}");
        fp.pads.iter().for_each(|p| assert_valid_custom(&fp, p));
        let clearance = words.split_whitespace().find_map(|w| w.strip_prefix("clearance=")).unwrap_or("0.5");
        assert_clearance(&fp, mm(clearance.parse().unwrap()) as f64, true);
    }
    // The ground ring keeps its gap from the button.
    let fp = generate("touch_button", "shape=rect width=10 height=6 ground_ring=true ring_gap=0.6");
    assert!((distance(&fp.pads[0], &fp.pads[1]) - mm(0.6) as f64).abs() < 2.0);
    // A large round button keeps a small gap just as well.
    let fp = generate("touch_button", "diameter=80 ground_ring=true ring_gap=0.2");
    assert!((distance(&fp.pads[0], &fp.pads[1]) - mm(0.2) as f64).abs() < 2.0);

    for (id, words, why) in [
        ("touch_slider", "segments=1", "segments"),
        ("touch_slider", "teeth=0", "teeth"),
        ("touch_slider", "clearance=0", "clearance"),
        ("touch_slider", "tooth_depth=9", "tooth_depth"),
        ("touch_slider", "segment_width=0.01 tooth_depth=0.01", "narrow"),
        ("touch_wheel", "segments=2", "segments"),
        ("touch_wheel", "inner_diameter=40", "inner_diameter"),
        ("touch_wheel", "tooth_depth=7", "tooth_depth"),
        ("touch_wheel", "outer_diameter=20 inner_diameter=16 tooth_depth=5", "tooth_depth"),
        ("touch_button", "diameter=0", "diameter"),
        ("touch_button", "shape=oval", "shape"),
        ("touch_button", "ground_ring=true ring_width=0.1", "ring_width"),
        ("touch_button", "ground_ring=true hatch_pitch=0.2", "hatch_pitch"),
        ("touch_button", "ground_ring=true ring_gap=0", "ring_gap"),
    ] {
        let e = try_gen(id, words).expect_err(words);
        assert!(e.contains(why), "{id} {words}: {e}");
    }
}

// req: REQ_LIB_066
#[test]
fn req_lib_066_generated_touch_footprints_pass_footprint_check() {
    for (id, words) in [
        ("touch_button", ""),
        ("touch_button", "ground_ring=true"),
        ("touch_button", "shape=rect ground_ring=true"),
        ("touch_slider", ""),
        ("touch_slider", "segments=6 teeth=3"),
        ("touch_wheel", ""),
        ("touch_wheel", "segments=3 teeth=2"),
    ] {
        let fp = generate(id, words);
        assert_eq!(check_footprint(&fp, &LibRules::default()), [], "{id} {words}");

        // And so does what is written to the library, with every custom shape still there.
        let text = footprint_text(&fp).unwrap();
        let (read, _) = ticad_model::read::read_footprint_file(&text).unwrap();
        assert_eq!(check_footprint(&read, &LibRules::default()), [], "{id} {words}");
        assert_eq!(read.pads.len(), fp.pads.len());
        for (a, b) in fp.pads.iter().zip(&read.pads) {
            assert_eq!((&a.number, a.kind, a.pos, a.size, a.layers), (&b.number, b.kind, b.pos, b.size, b.layers));
            match (&a.shape, &b.shape) {
                (PadShape::Custom { prims: x, .. }, PadShape::Custom { prims: y, anchor_circle }) => {
                    assert!(*anchor_circle);
                    // A primitive has no layer in a file, so its layer is not compared.
                    let geometry = |g: &ticad_model::Graphic| (g.geom.clone(), g.width, g.filled);
                    assert_eq!(x.iter().map(geometry).collect::<Vec<_>>(), y.iter().map(geometry).collect::<Vec<_>>());
                }
                (a, b) => assert_eq!(a, b),
            }
        }
    }
}
