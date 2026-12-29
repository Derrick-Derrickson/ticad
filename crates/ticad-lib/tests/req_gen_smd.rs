//! The surface-mount family generators (T3.151, ARCH_LIB_004, REQ_LIB_063).

use ticad_lib::check::{LibRules, check_footprint};
use ticad_lib::r#gen::{GeneratorRegistry, ParamValue, Params, footprint_text};
use ticad_model::footprint::MountType;
use ticad_model::geom::pad_bbox;
use ticad_model::pad::FabProperty;
use ticad_model::{Footprint, LayerId, Pad, PadKind, Point};

const FAMILIES: [&str; 8] = ["chip", "sot", "soic", "ssop", "tssop", "qfp", "qfn", "dfn"];

/// One parameter as written in a case: a whole number is a count, one with a point is in mm
/// (`coverage` in per cent) and anything else is text.
fn value(name: &str, text: &str) -> ParamValue {
    if name == "paste_coverage" {
        ParamValue::Num(text.parse().unwrap())
    } else if let Ok(i) = text.parse::<i64>() {
        ParamValue::Int(i)
    } else if let Ok(v) = text.parse::<f64>() {
        ParamValue::Length(mm(v))
    } else {
        ParamValue::Text(text.to_owned())
    }
}

/// The footprint of generator `id` with the space-separated `name=value` words of `words`.
fn try_gen(id: &str, words: &str) -> Result<Footprint, String> {
    let params = words.split_whitespace().fold(Params::new(), |p, word| {
        let (name, text) = word.split_once('=').unwrap();
        p.with(name, value(name, text))
    });
    GeneratorRegistry::builtin().generate(id, &params)
}

fn generate(id: &str, words: &str) -> Footprint {
    try_gen(id, words).unwrap_or_else(|e| panic!("{id} {words}: {e}"))
}

fn mm(v: f64) -> i64 {
    (v * 1e6).round() as i64
}

fn numbered<'a>(fp: &'a Footprint, number: &str) -> Vec<&'a Pad> {
    fp.pads.iter().filter(|p| p.number == number).collect()
}

fn pad<'a>(fp: &'a Footprint, number: &str) -> &'a Pad {
    numbered(fp, number).first().copied().unwrap_or_else(|| panic!("{}: no pad {number}", fp.lib_id))
}

fn numbers(fp: &Footprint) -> Vec<String> {
    fp.pads.iter().map(|p| p.number.clone()).collect()
}

fn one_to(n: usize) -> Vec<String> {
    (1..=n).map(|i| i.to_string()).collect()
}

fn on_layer(fp: &Footprint, layer: LayerId) -> usize {
    fp.graphics.iter().filter(|g| g.layer == layer).count()
}

/// Pin 1 is on the left, at the top of it, and the pins run counter-clockwise about the origin
/// (with y down the angle falls all the way round).
fn assert_counter_clockwise(fp: &Footprint, pins: usize) {
    let pads: Vec<&Pad> = (1..=pins).map(|n| pad(fp, &n.to_string())).collect();
    let first = pads[0].pos;
    assert!(first.x < 0 && first.y <= 0, "{}: pin 1 at {first:?}", fp.lib_id);
    let angle = |p: Point| (-p.y as f64).atan2(p.x as f64);
    let turned: f64 = pads
        .windows(2)
        .map(|w| (angle(w[1].pos) - angle(w[0].pos)).rem_euclid(std::f64::consts::TAU))
        .inspect(|step| assert!(*step > 0.0 && *step <= std::f64::consts::PI, "{}: step {step}", fp.lib_id))
        .sum();
    assert!(turned < std::f64::consts::TAU, "{}: more than one turn", fp.lib_id);
}

/// What every generated part has beside its pads.
fn assert_drawn(fp: &Footprint) {
    assert_eq!(fp.attrs.mount, MountType::Smd, "{}", fp.lib_id);
    assert_eq!(on_layer(fp, LayerId::F_CRTYD), 1, "{}", fp.lib_id);
    assert_eq!(on_layer(fp, LayerId::F_FAB), 1, "{}", fp.lib_id);
    assert_eq!(fp.value, fp.lib_id);
    let field = |name: &str| fp.fields.iter().find(|f| f.name == name).unwrap();
    assert_eq!(field("Reference").layer, LayerId::F_SILKS);
    assert_eq!(field("Value").layer, LayerId::F_FAB);
}

fn pin1_dots(fp: &Footprint) -> usize {
    fp.graphics.iter().filter(|g| g.layer == LayerId::F_SILKS && g.filled).count()
}

// req: REQ_LIB_063
#[test]
fn req_lib_063_chip_sot_soic_ssop_tssop_qfp_generated() {
    let registry = GeneratorRegistry::builtin();
    for id in FAMILIES {
        let g = registry.get(id).unwrap_or_else(|| panic!("no generator {id}"));
        assert!(!g.description().is_empty() && g.params().params.iter().any(|p| p.name == "density"), "{id}");
    }

    // Chips: resistors, capacitors and inductors; two pads, no pin 1 mark.
    for (kind, name) in [("resistor", "RESC1608X55N"), ("capacitor", "CAPC1608X55N"), ("inductor", "INDC1608X55N")] {
        let fp = generate("chip", &format!("type={kind}"));
        assert_eq!(fp.lib_id, name);
        assert_eq!(numbers(&fp), one_to(2));
        assert_eq!(pin1_dots(&fp), 0, "a chip has no polarity");
        assert_eq!((pad(&fp, "1").pos.x, pad(&fp, "1").pos.y), (-pad(&fp, "2").pos.x, 0));
        assert!(pad(&fp, "1").pos.x < 0);
        assert_drawn(&fp);
    }

    for (id, words, name, pins) in [
        ("sot", "", "SOT95P237X112-3N", 3),
        ("sot", "pins=5", "SOT95P237X112-5N", 5),
        ("sot", "pins=6", "SOT95P237X112-6N", 6),
        ("sot", "pins=8 pitch=0.65", "SOT65P237X112-8N", 8),
        ("soic", "", "SOIC127P600X175-8N", 8),
        ("soic", "pins=14", "SOIC127P600X175-14N", 14),
        ("ssop", "", "SOP65P780X200-20N", 20),
        ("tssop", "", "SOP65P640X120-14N", 14),
        ("qfp", "", "QFP50P900X900X160-48N", 48),
    ] {
        let fp = generate(id, words);
        assert_eq!(fp.lib_id, name, "{id} {words}");
        assert_eq!(numbers(&fp), one_to(pins), "{name}");
        assert_counter_clockwise(&fp, pins);
        assert_eq!(pin1_dots(&fp), 1, "{name}");
        assert!(on_layer(&fp, LayerId::F_SILKS) > 1, "{name}: no silkscreen outline");
        assert_drawn(&fp);
    }

    // SOT-23: two pins on the left, pin 3 opposite the middle.
    let fp = generate("sot", "");
    let at = |n| (pad(&fp, n).pos.x.signum(), pad(&fp, n).pos.y);
    assert_eq!([at("1"), at("2"), at("3")], [(-1, mm(-0.95)), (-1, mm(0.95)), (1, 0)]);
    // SOT-23-5: the middle of the right side is empty.
    let fp = generate("sot", "pins=5");
    let at = |n| (pad(&fp, n).pos.x.signum(), pad(&fp, n).pos.y);
    assert_eq!([at("3"), at("4"), at("5")], [(-1, mm(0.95)), (1, mm(0.95)), (1, mm(-0.95))]);
    // SOT-223: three leads and one wide tab.
    let fp = generate(
        "sot",
        "pins=4 pitch=2.3 span_min=6.7 span_max=7.3 body_width_min=3.3 body_width_max=3.7 \
         body_length_min=6.3 body_length_max=6.7 lead_length_min=0.75 lead_length_max=1.15 \
         lead_width_min=0.66 lead_width_max=0.84 tab_width_min=2.9 tab_width_max=3.1 height=1.8",
    );
    assert_eq!(fp.lib_id, "SOT230P700X180-4N");
    assert_eq!(numbers(&fp), one_to(4));
    assert_counter_clockwise(&fp, 4);
    let tab = pad(&fp, "4");
    assert!(tab.pos.x > 0 && tab.pos.y == 0 && tab.size.1 > 3 * pad(&fp, "1").size.1);

    // A rectangular QFP with its own counts and spans.
    let fp = generate(
        "qfp",
        "pins=32 pins_top=10 pitch=0.8 body_x_min=9.8 body_x_max=10.2 span_x_min=11.8 span_x_max=12.2 \
         body_y_min=6.8 body_y_max=7.2 span_y_min=8.8 span_y_max=9.2",
    );
    assert_eq!(numbers(&fp), one_to(32));
    assert!(fp.lib_id.starts_with("QFP80P1200X900X160-32"), "{}", fp.lib_id);
    let left = fp.pads.iter().filter(|p| p.pos.x < 0 && p.size.0 > p.size.1).count();
    let top = fp.pads.iter().filter(|p| p.pos.y < 0 && p.size.1 > p.size.0).count();
    assert_eq!((left, top), (6, 10));

    // The density level changes the pads and the name.
    let size = |level: &str| {
        let fp = generate("soic", &format!("density={level}"));
        assert!(fp.lib_id.ends_with(&level[..1].to_uppercase()), "{}", fp.lib_id);
        pad(&fp, "1").size
    };
    assert!(size("most").0 > size("nominal").0 && size("nominal").0 > size("least").0);

    // The same parameters give the same file.
    let text = |fp: Footprint| footprint_text(&fp).unwrap();
    assert_eq!(text(generate("qfp", "")), text(generate("qfp", "")));

    for (id, words, why) in [
        ("sot", "pins=4", "3, 5, 6 or 8"),
        ("soic", "pins=7", "even"),
        ("soic", "pins=-2", "pins"),
        ("qfp", "pins=50", "pins_top"),
        ("chip", "length_min=2.0", "largest"),
        ("soic", "pins=100000", "pins"),
    ] {
        let e = try_gen(id, words).expect_err(words);
        assert!(e.contains(why), "{id} {words}: {e}");
    }
}

// req: REQ_LIB_063
#[test]
fn req_lib_063_qfn_dfn_with_exposed_pad() {
    // The exposed pad is optional.
    for (id, name, pins) in [("qfn", "QFN50P500X500X80-32N", 32), ("dfn", "SON65P300X300X80-8N", 8)] {
        let fp = generate(id, "");
        assert_eq!(fp.lib_id, name);
        assert_eq!(numbers(&fp), one_to(pins));
        assert_counter_clockwise(&fp, pins);
        assert_drawn(&fp);
    }

    let fp = generate("qfn", "ep_x=3.45");
    assert_eq!(fp.lib_id, "QFN50P500X500X80-33N");
    let ep = numbered(&fp, "33");
    assert_eq!(ep.len(), 1);
    assert_eq!((ep[0].pos, ep[0].size, ep[0].kind), (Point::ZERO, (mm(3.45), mm(3.45)), PadKind::Smd));
    assert_eq!(ep[0].fab_property, FabProperty::Heatsink);
    assert!(ep[0].layers.contains(LayerId::F_MASK) && !ep[0].layers.contains(LayerId::F_PASTE));

    // Paste windows: unnumbered apertures on the paste layer, 65 % of the land by default.
    let windows = |fp: &Footprint| -> Vec<Pad> { numbered(fp, "").into_iter().cloned().collect() };
    let paste = windows(&fp);
    assert_eq!(paste.len(), 9);
    for p in &paste {
        assert_eq!(p.kind, PadKind::Aperture);
        assert!(p.layers.contains(LayerId::F_PASTE) && !p.layers.contains(LayerId::F_CU));
        assert_eq!(p.size, (mm(0.93), mm(0.93)));
    }
    let area: f64 = paste.iter().map(|p| p.size.0 as f64 * p.size.1 as f64).sum();
    assert!((area / (mm(3.45) as f64).powi(2) - 0.65).abs() < 0.02);

    // Chosen window counts and coverage, on a DFN with a rectangular land.
    let fp = generate("dfn", "ep_x=1.5 ep_y=2.4 paste_columns=1 paste_rows=3 paste_coverage=50");
    assert_eq!(numbers(&fp).iter().filter(|n| *n == "9").count(), 1);
    assert_eq!(pad(&fp, "9").size, (mm(1.5), mm(2.4)));
    let paste = windows(&fp);
    assert_eq!(paste.len(), 3);
    assert!(paste.iter().all(|p| p.pos.x == 0 && p.size == (mm(1.06), mm(0.57))), "{:?}", paste[0].size);

    // Thermal vias carry the pad's number, so they are one pin with it.
    let fp = generate("qfn", "ep_x=3.45 via_rows=3 via_columns=2 via_drill=0.3 via_size=0.6");
    let vias: Vec<&Pad> = numbered(&fp, "33").into_iter().filter(|p| p.kind == PadKind::ThruHole).collect();
    assert_eq!(vias.len(), 6);
    for v in &vias {
        assert_eq!(v.drill.as_ref().unwrap().size, (mm(0.3), mm(0.3)));
        assert_eq!(v.size, (mm(0.6), mm(0.6)));
        assert_eq!(v.fab_property, FabProperty::Heatsink);
        assert!(v.layers.contains(LayerId::B_CU) && !v.layers.contains(LayerId::F_MASK));
        assert!(v.pos.x.abs() + v.size.0 / 2 <= mm(1.725) && v.pos.y.abs() + v.size.1 / 2 <= mm(1.725));
    }
    assert_eq!(fp.attrs.mount, MountType::Smd, "thermal vias leave the part surface mounted");
    assert!(windows(&fp).len() == 9);

    for (words, why) in [
        ("ep_x=4.0", "exposed pad"),
        ("ep_x=3.0 ep_y=4.5", "exposed pad"),
        ("ep_y=2.0", "ep_x"),
        ("via_rows=2 via_columns=2", "ep_x"),
        ("ep_x=3.0 via_rows=2", "via_columns"),
        ("ep_x=3.0 via_rows=9 via_columns=9", "overlap"),
        ("ep_x=3.0 via_rows=2 via_columns=2 via_drill=0.5", "drill"),
        ("ep_x=3.0 paste_coverage=120", "paste_coverage"),
        ("ep_x=3.0 paste_rows=0", "paste_rows"),
    ] {
        let e = try_gen("qfn", words).expect_err(words);
        assert!(e.contains(why), "{words}: {e}");
    }
}

// req: REQ_LIB_063
#[test]
fn req_lib_063_generated_footprints_pass_footprint_check() {
    let cases = [
        ("chip", ""),
        (
            "chip",
            "length_min=0.55 length_max=0.65 width_min=0.27 width_max=0.33 terminal_min=0.1 terminal_max=0.2 height=0.33",
        ),
        (
            "chip",
            "length_min=0.95 length_max=1.05 width_min=0.45 width_max=0.55 terminal_min=0.15 terminal_max=0.35 height=0.4",
        ),
        (
            "chip",
            "type=capacitor length_min=3.0 length_max=3.4 width_min=1.4 width_max=1.8 terminal_min=0.3 terminal_max=0.7",
        ),
        ("sot", ""),
        ("sot", "pins=5"),
        ("sot", "pins=6"),
        ("sot", "pins=8 pitch=0.65 lead_width_min=0.22 lead_width_max=0.38"),
        (
            "sot",
            "pins=4 pitch=2.3 span_min=6.7 span_max=7.3 body_width_min=3.3 body_width_max=3.7 body_length_min=6.3 body_length_max=6.7 lead_length_min=0.75 lead_length_max=1.15 lead_width_min=0.66 lead_width_max=0.84 tab_width_min=2.9 tab_width_max=3.1",
        ),
        ("soic", ""),
        ("soic", "pins=16 span_min=10.0 span_max=10.65 body_width_min=7.4 body_width_max=7.6"),
        ("ssop", ""),
        ("ssop", "pins=8"),
        ("tssop", ""),
        ("tssop", "pins=38 pitch=0.5 lead_width_min=0.17 lead_width_max=0.27"),
        ("qfp", ""),
        ("qfp", "pins=144 body_x_min=19.8 body_x_max=20.2 span_x_min=21.8 span_x_max=22.2"),
        ("qfn", ""),
        ("qfn", "ep_x=3.45"),
        ("qfn", "ep_x=3.45 via_rows=3 via_columns=3"),
        ("qfn", "pins=16 body_x_min=2.9 body_x_max=3.1 ep_x=1.7 via_rows=2 via_columns=2"),
        ("dfn", ""),
        ("dfn", "ep_x=1.55 ep_y=2.4 via_rows=3 via_columns=2"),
        ("dfn", "pins=6 pitch=0.5 body_x_min=1.9 body_x_max=2.1 body_y_min=1.9 body_y_max=2.1 ep_x=0.8 ep_y=1.4"),
    ];
    for (id, words) in cases {
        for level in ["most", "nominal", "least"] {
            let words = format!("{words} density={level}");
            let fp = generate(id, &words);
            let found = check_footprint(&fp, &LibRules::default());
            assert!(found.is_empty(), "{id} {words}: {:?}", found.iter().map(|v| (&v.rule, v.pos)).collect::<Vec<_>>());
            // The courtyard holds every pad.
            let court = fp.graphics.iter().find(|g| g.layer == LayerId::F_CRTYD).unwrap();
            let ticad_model::GraphicGeom::Simple(ticad_model::Shape::Rect { a, b }) = court.geom else {
                panic!("{id}: courtyard is a rectangle");
            };
            for p in &fp.pads {
                let r = pad_bbox(p);
                assert!(a.x < r.min.x && a.y < r.min.y && b.x > r.max.x && b.y > r.max.y, "{id} {words}");
            }
            // And the file reads back as it was checked.
            let (read, _) = ticad_model::read::read_footprint_file(&footprint_text(&fp).unwrap()).unwrap();
            assert_eq!(read.pads.len(), fp.pads.len(), "{id} {words}");
            assert!(read.pads.iter().zip(&fp.pads).all(|(a, b)| {
                (&a.number, a.kind, a.pos, a.size, a.fab_property) == (&b.number, b.kind, b.pos, b.size, b.fab_property)
            }));
            assert!(check_footprint(&read, &LibRules::default()).is_empty(), "{id} {words} read back");
        }
    }
}

/// A pad of a KiCad library footprint: number, centre and size in mm.
type Reference = (&'static str, (f64, f64), (f64, f64));

// req: REQ_LIB_063
#[test]
fn smd_generators_match_kicad_library_reference_within_tolerance() {
    /// On a pad's centre and size.
    const TOLERANCE_MM: f64 = 0.1;
    // Pads of the KiCad library footprint named, for the dimensions of the same package. KiCad's
    // DFN and SOT-223 footprints follow their makers' land patterns, not IPC-7351, so none of
    // those is a reference.
    let cases: [(&str, &str, &str, &[Reference]); 10] = [
        (
            "Resistor_SMD:R_0402_1005Metric",
            "chip",
            "length_min=0.95 length_max=1.05 width_min=0.45 width_max=0.55 terminal_min=0.15 terminal_max=0.35 height=0.4",
            &[("1", (-0.51, 0.0), (0.54, 0.64)), ("2", (0.51, 0.0), (0.54, 0.64))],
        ),
        (
            "Resistor_SMD:R_0603_1608Metric",
            "chip",
            "",
            &[("1", (-0.825, 0.0), (0.8, 0.95)), ("2", (0.825, 0.0), (0.8, 0.95))],
        ),
        (
            "Package_TO_SOT_SMD:SOT-23",
            "sot",
            "",
            &[
                ("1", (-0.9375, -0.95), (1.475, 0.6)),
                ("2", (-0.9375, 0.95), (1.475, 0.6)),
                ("3", (0.9375, 0.0), (1.475, 0.6)),
            ],
        ),
        (
            "Package_TO_SOT_SMD:SOT-23-5",
            "sot",
            "pins=5 span_min=2.6 span_max=3.0 body_width_min=1.45 body_width_max=1.75 lead_length_min=0.3 lead_length_max=0.6 height=1.45",
            &[
                ("1", (-1.1375, -0.95), (1.325, 0.6)),
                ("3", (-1.1375, 0.95), (1.325, 0.6)),
                ("4", (1.1375, 0.95), (1.325, 0.6)),
                ("5", (1.1375, -0.95), (1.325, 0.6)),
            ],
        ),
        (
            "Package_SO:SOIC-8_3.9x4.9mm_P1.27mm",
            "soic",
            "",
            &[
                ("1", (-2.475, -1.905), (1.95, 0.6)),
                ("4", (-2.475, 1.905), (1.95, 0.6)),
                ("8", (2.475, -1.905), (1.95, 0.6)),
            ],
        ),
        (
            "Package_SO:SSOP-20_5.3x7.2mm_P0.65mm",
            "ssop",
            "",
            &[("1", (-3.5, -2.925), (1.9, 0.4)), ("10", (-3.5, 2.925), (1.9, 0.4)), ("20", (3.5, -2.925), (1.9, 0.4))],
        ),
        (
            "Package_SO:TSSOP-14_4.4x5mm_P0.65mm",
            "tssop",
            "",
            &[
                ("1", (-2.8625, -1.95), (1.475, 0.4)),
                ("7", (-2.8625, 1.95), (1.475, 0.4)),
                ("14", (2.8625, -1.95), (1.475, 0.4)),
            ],
        ),
        (
            "Package_QFP:LQFP-48_7x7mm_P0.5mm",
            "qfp",
            "",
            &[
                ("1", (-4.1625, -2.75), (1.475, 0.3)),
                ("13", (-2.75, 4.1625), (0.3, 1.475)),
                ("25", (4.1625, 2.75), (1.475, 0.3)),
                ("37", (2.75, -4.1625), (0.3, 1.475)),
            ],
        ),
        (
            "Package_DFN_QFN:QFN-32-1EP_5x5mm_P0.5mm_EP3.45x3.45mm",
            "qfn",
            "ep_x=3.45",
            &[
                ("1", (-2.4375, -1.75), (0.875, 0.25)),
                ("9", (-1.75, 2.4375), (0.25, 0.875)),
                ("17", (2.4375, 1.75), (0.875, 0.25)),
                ("33", (0.0, 0.0), (3.45, 3.45)),
            ],
        ),
        (
            "Package_DFN_QFN:QFN-16-1EP_3x3mm_P0.5mm_EP1.7x1.7mm",
            "qfn",
            "pins=16 body_x_min=2.9 body_x_max=3.1 ep_x=1.7",
            &[
                ("1", (-1.4625, -0.75), (0.825, 0.25)),
                ("8", (0.75, 1.4625), (0.25, 0.825)),
                ("9", (1.4625, 0.75), (0.825, 0.25)),
                ("17", (0.0, 0.0), (1.7, 1.7)),
            ],
        ),
    ];
    for (reference, id, words, pads) in cases {
        let fp = generate(id, words);
        for &(number, pos, size) in pads {
            let p = pad(&fp, number);
            let near = |got: i64, want: f64| (got - mm(want)).abs() <= mm(TOLERANCE_MM);
            assert!(
                near(p.pos.x, pos.0) && near(p.pos.y, pos.1) && near(p.size.0, size.0) && near(p.size.1, size.1),
                "{reference} pad {number}: at {:?} size {:?}, KiCad at {pos:?} size {size:?}",
                p.pos,
                p.size,
            );
        }
    }

    // The paste windows of KiCad's exposed pads.
    for (words, size, centre) in
        [("ep_x=3.45", 0.93, 1.15), ("pins=16 body_x_min=2.9 body_x_max=3.1 ep_x=1.7", 0.69, 0.425)]
    {
        let fp = generate("qfn", words);
        let first = numbered(&fp, "")[0];
        assert_eq!((first.pos, first.size), (Point::new(mm(-centre), mm(-centre)), (mm(size), mm(size))));
    }
}
