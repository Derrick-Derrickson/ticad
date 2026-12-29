//! The array, through-hole and connector family generators (T3.152, ARCH_LIB_004, REQ_LIB_063).

use ticad_lib::check::{LibRules, check_footprint};
use ticad_lib::r#gen::{GeneratorRegistry, ParamValue, Params, footprint_text};
use ticad_model::footprint::MountType;
use ticad_model::geom::pad_bbox;
use ticad_model::pad::FabProperty;
use ticad_model::{Footprint, GraphicGeom, LayerId, Pad, PadKind, PadShape, Point, Shape};

const FAMILIES: [&str; 7] = ["bga", "pga", "dip", "sip", "pin_header", "connector", "fpc"];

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

fn pad<'a>(fp: &'a Footprint, number: &str) -> &'a Pad {
    fp.pads.iter().find(|p| p.number == number).unwrap_or_else(|| panic!("{}: no pad {number}", fp.lib_id))
}

fn has(fp: &Footprint, number: &str) -> bool {
    fp.pads.iter().any(|p| p.number == number)
}

fn at(fp: &Footprint, number: &str) -> (i64, i64) {
    let p = pad(fp, number).pos;
    (p.x, p.y)
}

fn numbers(fp: &Footprint) -> Vec<String> {
    fp.pads.iter().map(|p| p.number.clone()).collect()
}

fn one_to(n: usize) -> Vec<String> {
    (1..=n).map(|i| i.to_string()).collect()
}

fn pin1_dots(fp: &Footprint) -> usize {
    fp.graphics.iter().filter(|g| g.layer == LayerId::F_SILKS && g.filled).count()
}

fn drill(p: &Pad) -> i64 {
    let d = p.drill.as_ref().expect("a hole");
    assert_eq!(d.size.0, d.size.1);
    d.size.0
}

fn courtyard(fp: &Footprint) -> (Point, Point) {
    let court = fp.graphics.iter().find(|g| g.layer == LayerId::F_CRTYD).unwrap();
    let GraphicGeom::Simple(Shape::Rect { a, b }) = court.geom else {
        panic!("{}: courtyard is a rectangle", fp.lib_id);
    };
    (a, b)
}

/// What every generated part has beside its pads.
fn assert_drawn(fp: &Footprint) {
    let on = |layer| fp.graphics.iter().filter(|g| g.layer == layer).count();
    assert_eq!(on(LayerId::F_CRTYD), 1, "{}", fp.lib_id);
    assert!(on(LayerId::F_FAB) >= 1, "{}", fp.lib_id);
    assert!(on(LayerId::F_SILKS) > 1, "{}: no silkscreen outline", fp.lib_id);
    assert_eq!(pin1_dots(fp), 1, "{}", fp.lib_id);
    assert_eq!(fp.value, fp.lib_id);
    let field = |name: &str| fp.fields.iter().find(|f| f.name == name).unwrap();
    assert_eq!(field("Reference").layer, LayerId::F_SILKS);
    assert_eq!(field("Value").layer, LayerId::F_FAB);
}

fn assert_refused(id: &str, words: &str, why: &str) {
    let e = try_gen(id, words).expect_err(words);
    assert!(e.contains(why), "{id} {words}: {e}");
}

// req: REQ_LIB_063
#[test]
fn req_lib_063_bga_full_perimeter_and_depopulated() {
    // Full: letters for the rows from the top, numbers for the columns from the left.
    let fp = generate("bga", "");
    assert_eq!(fp.lib_id, "BGA-64_9x9mm_8x8_P1mm");
    assert_eq!(fp.pads.len(), 64);
    assert_eq!(at(&fp, "A1"), (mm(-3.5), mm(-3.5)));
    assert_eq!(at(&fp, "A8"), (mm(3.5), mm(-3.5)));
    assert_eq!(at(&fp, "H1"), (mm(-3.5), mm(3.5)));
    for p in &fp.pads {
        assert_eq!((p.kind, &p.shape, p.fab_property), (PadKind::Smd, &PadShape::Circle, FabProperty::Bga));
        // 80 % of a ball of half the pitch.
        assert_eq!(p.size, (mm(0.4), mm(0.4)));
        assert!(p.layers.contains(LayerId::F_PASTE) && p.layers.contains(LayerId::F_MASK));
    }
    assert_eq!(fp.attrs.mount, MountType::Smd);
    assert_drawn(&fp);

    // I, O, Q, S, X and Z are skipped, and after Y come AA and AB.
    let fp = generate("bga", "rows=22 columns=2");
    let rows: Vec<String> = fp.pads.iter().filter_map(|p| p.number.strip_suffix('1')).map(str::to_owned).collect();
    let wanted = "A B C D E F G H J K L M N P R T U V W Y AA AB";
    assert_eq!(rows, wanted.split(' ').collect::<Vec<_>>());

    // Perimeter: two rows of balls in from each edge.
    let fp = generate("bga", "rows=10 pitch=0.8 perimeter=2");
    assert_eq!(fp.pads.len(), 100 - 36);
    assert!(has(&fp, "B2") && has(&fp, "K10") && !has(&fp, "C3") && !has(&fp, "H8"));
    assert!(fp.lib_id.starts_with("BGA-64_"), "{}", fp.lib_id);

    // Depopulated from a list of balls and rectangles of balls.
    let fp = generate("bga", "rows=6 depopulate=a1,C3:D4,F6");
    assert_eq!(fp.pads.len(), 36 - 6);
    for gone in ["A1", "C3", "C4", "D3", "D4", "F6"] {
        assert!(!has(&fp, gone), "{gone}");
    }
    assert!(has(&fp, "A2") && has(&fp, "E5"));
    // The pin 1 mark still stands at the A1 corner.
    assert_drawn(&fp);
    let dot = fp.graphics.iter().find(|g| g.layer == LayerId::F_SILKS && g.filled).unwrap();
    let GraphicGeom::Simple(Shape::Circle { center, .. }) = dot.geom else { panic!("a dot") };
    assert!(center.x < mm(-2.5) && center.y == mm(-2.5), "{center:?}");

    // Depopulated from a mask, and a list and a perimeter go with it.
    let fp = generate("bga", "rows=3 mask=X.X/.X./X.X");
    assert_eq!(numbers(&fp), ["A1", "A3", "B2", "C1", "C3"]);
    let fp = generate("bga", "rows=3 mask=XXX/X1X/000 perimeter=1 depopulate=A1");
    assert_eq!(numbers(&fp), ["A2", "A3", "B1", "B3"]);

    // A grid that is not square, with its own pitches, ball and pad.
    let fp = generate("bga", "rows=4 columns=6 pitch=0.8 pitch_y=0.65 ball_diameter=0.4 pad_diameter=0.3");
    assert_eq!(fp.lib_id, "BGA-24_5.6x3.25mm_6x4_P0.8x0.65mm");
    assert_eq!(at(&fp, "A1"), (mm(-2.0), mm(-0.975)));
    assert_eq!(pad(&fp, "D6").size, (mm(0.3), mm(0.3)));

    // The same parameters give the same file.
    let text = |fp: Footprint| footprint_text(&fp).unwrap();
    assert_eq!(text(generate("bga", "perimeter=2")), text(generate("bga", "perimeter=2")));

    for (words, why) in [
        ("depopulate=I1", "not a ball"),
        ("depopulate=A0", "not a ball"),
        ("depopulate=J1", "outside"),
        ("depopulate=A9", "outside"),
        ("rows=2 depopulate=A1:B2", "no balls"),
        ("rows=3 mask=XXX/XXX", "mask"),
        ("rows=2 mask=XX/X?", "mask"),
        ("perimeter=-1", "perimeter"),
        ("rows=0", "rows"),
        ("columns=1000", "columns"),
        ("pitch=0", "pitch"),
        ("pad_diameter=1.0", "touch"),
    ] {
        assert_refused("bga", words, why);
    }
}

// req: REQ_LIB_063
#[test]
fn req_lib_063_pga_dip_sip_generated() {
    let registry = GeneratorRegistry::builtin();
    for id in FAMILIES {
        let g = registry.get(id).unwrap_or_else(|| panic!("no generator {id}"));
        assert!(!g.description().is_empty(), "{id}");
    }
    for id in ["pga", "dip", "sip", "pin_header", "connector"] {
        let names: Vec<String> = registry.get(id).unwrap().params().params.into_iter().map(|p| p.name).collect();
        for wanted in ["lead_diameter", "hole_allowance", "annular_ring", "fab_allowance"] {
            assert!(names.iter().any(|n| n == wanted), "{id} has no {wanted}");
        }
    }

    // PGA: lettered like a BGA; holes from the lead diameter, 0.46 + 0.2 up to 0.7.
    let fp = generate("pga", "rows=9 perimeter=2");
    assert_eq!(fp.lib_id, "PGA-56_9x9_P2.54mm");
    assert_eq!(fp.pads.len(), 56);
    assert_eq!(at(&fp, "A1"), (mm(-10.16), mm(-10.16)));
    assert!(has(&fp, "J9") && !has(&fp, "I9"));
    for p in &fp.pads {
        assert_eq!((p.kind, drill(p), p.size), (PadKind::ThruHole, mm(0.7), (mm(1.3), mm(1.3))));
        let shape = if p.number == "A1" { PadShape::Rect } else { PadShape::Circle };
        assert_eq!(p.shape, shape, "{}", p.number);
    }
    assert_eq!(fp.attrs.mount, MountType::ThroughHole);
    assert_drawn(&fp);
    let fp = generate("pga", "rows=4 mask=XX.X/XXXX/XXXX/XXXX depopulate=B2:C3");
    assert_eq!(fp.pads.len(), 11);

    // The allowances are parameters.
    let fp = generate("pga", "hole_allowance=0.25 annular_ring=0.1 fab_allowance=0.6");
    assert_eq!((drill(&fp.pads[0]), fp.pads[0].size.0), (mm(0.75), mm(1.55)));

    // DIP: counter-clockwise from the top left.
    let fp = generate("dip", "");
    assert_eq!(fp.lib_id, "DIP-8_W7.62mm_P2.54mm");
    assert_eq!(numbers(&fp), one_to(8));
    assert_eq!(at(&fp, "1"), (mm(-3.81), mm(-3.81)));
    assert_eq!(at(&fp, "4"), (mm(-3.81), mm(3.81)));
    assert_eq!(at(&fp, "5"), (mm(3.81), mm(3.81)));
    assert_eq!(at(&fp, "8"), (mm(3.81), mm(-3.81)));
    assert_eq!(pad(&fp, "1").shape, PadShape::Rect);
    assert_eq!(pad(&fp, "2").shape, PadShape::Circle);
    assert_eq!((drill(pad(&fp, "2")), pad(&fp, "2").size), (mm(0.8), (mm(1.4), mm(1.4))));
    assert_eq!(fp.attrs.mount, MountType::ThroughHole);
    assert_drawn(&fp);
    let fp = generate("dip", "pins=28 row_spacing=15.24");
    assert_eq!(fp.lib_id, "DIP-28_W15.24mm_P2.54mm");
    assert_eq!(numbers(&fp), one_to(28));

    // SIP: one row downward.
    let fp = generate("sip", "");
    assert_eq!(fp.lib_id, "SIP-4_P2.54mm");
    assert_eq!(numbers(&fp), one_to(4));
    for (i, p) in fp.pads.iter().enumerate() {
        assert_eq!((p.pos.x, p.pos.y), (0, mm(2.54 * i as f64 - 3.81)));
    }
    assert_drawn(&fp);

    // A pitch too small for a round pad narrows it into an oval.
    let fp = generate("sip", "pitch=1.27");
    assert_eq!((&pad(&fp, "2").shape, pad(&fp, "2").size), (&PadShape::Oval, (mm(1.4), mm(1.07))));

    for (id, words, why) in [
        ("dip", "pins=7", "even"),
        ("dip", "pins=0", "pins"),
        ("dip", "row_spacing=0.5", "do not fit"),
        ("sip", "pitch=1.0 lead_diameter=1.0", "do not fit"),
        ("sip", "lead_diameter=0", "lead_diameter"),
        ("sip", "hole_allowance=-0.1", "hole_allowance"),
        ("pga", "rows=101", "rows"),
    ] {
        assert_refused(id, words, why);
    }
}

// req: REQ_LIB_063
#[test]
fn req_lib_063_pin_header_connector_and_fpc_generated() {
    // A single straight row.
    let fp = generate("pin_header", "");
    assert_eq!(fp.lib_id, "PinHeader_1x05_P2.54mm_Vertical");
    assert_eq!(numbers(&fp), one_to(5));
    assert_eq!(at(&fp, "1"), (0, mm(-5.08)));
    assert_eq!((drill(pad(&fp, "2")), pad(&fp, "2").size.0), (mm(1.1), mm(1.7)));
    assert_eq!(fp.attrs.mount, MountType::ThroughHole);
    assert_drawn(&fp);

    // Two rows, numbered across then down.
    let fp = generate("pin_header", "rows=2 positions=3");
    assert_eq!(numbers(&fp), one_to(6));
    assert_eq!(at(&fp, "1"), (mm(-1.27), mm(-2.54)));
    assert_eq!(at(&fp, "2"), (mm(1.27), mm(-2.54)));
    assert_eq!(at(&fp, "3"), (mm(-1.27), 0));

    // Other pitches have lead diameters that fit them.
    for pitch in ["2.0", "1.27"] {
        let fp = generate("pin_header", &format!("rows=2 positions=10 pitch={pitch}"));
        assert_eq!(fp.pads.len(), 20);
        assert!(fp.lib_id.contains(&format!("P{}mm", pitch.trim_end_matches(".0"))), "{}", fp.lib_id);
    }

    // Angled: the same holes, the body and the mating pins off to the right.
    let straight = generate("pin_header", "rows=2");
    let angled = generate("pin_header", "rows=2 angled=true");
    assert_eq!(angled.lib_id, "PinHeader_2x05_P2.54mm_Horizontal");
    let places = |fp: &Footprint| fp.pads.iter().map(|p| (p.number.clone(), p.pos)).collect::<Vec<_>>();
    assert_eq!(places(&straight), places(&angled));
    // Body offset 1.524 and depth 2.54 past the second row, then 6 mm of pin and the excess.
    assert!(courtyard(&angled).1.x >= mm(1.27 + 1.524 + 2.54 + 6.0 + 0.5));
    assert!(courtyard(&straight).1.x < mm(4.0));
    assert_drawn(&angled);
    let long = generate("pin_header", "rows=2 angled=true mating_length=8");
    assert_eq!(courtyard(&long).1.x - courtyard(&angled).1.x, mm(2.0));

    // Generic connectors, one and two rows, in each numbering.
    let fp = generate("connector", "");
    assert_eq!(fp.lib_id, "Connector_1x10_P2.54mm");
    assert_eq!(numbers(&fp), one_to(10));
    assert_drawn(&fp);
    for (numbering, second, third) in [
        ("zigzag", (mm(1.27), mm(-2.54)), (mm(-1.27), 0)),
        ("by_row", (mm(-1.27), 0), (mm(-1.27), mm(2.54))),
        ("circular", (mm(-1.27), 0), (mm(-1.27), mm(2.54))),
    ] {
        let fp = generate("connector", &format!("rows=2 positions=3 numbering={numbering}"));
        assert_eq!(numbers(&fp), one_to(6), "{numbering}");
        assert_eq!((at(&fp, "2"), at(&fp, "3")), (second, third), "{numbering}");
        let fourth = if numbering == "circular" { (mm(1.27), mm(2.54)) } else { at(&fp, "4") };
        assert_eq!(at(&fp, "4"), fourth, "{numbering}");
    }
    assert_eq!(at(&generate("connector", "rows=2 positions=3 numbering=by_row"), "4"), (mm(1.27), mm(-2.54)));

    // Mounting holes beyond both ends.
    let fp = generate("connector", "positions=4 mount_drill=3.2");
    let holes: Vec<&Pad> = fp.pads.iter().filter(|p| p.kind == PadKind::NpThruHole).collect();
    assert_eq!(holes.len(), 2);
    assert!(holes.iter().all(|h| h.number.is_empty() && drill(h) == mm(3.2) && h.pos.x == 0));
    assert_eq!(holes[0].pos.y, -holes[1].pos.y);
    assert!(holes[1].pos.y - holes[1].size.1 / 2 > at(&fp, "4").1);
    let fp = generate("connector", "positions=4 mount_drill=2.0 mount_spacing=15");
    assert_eq!(fp.pads.iter().filter(|p| p.number.is_empty()).map(|p| p.pos.y).collect::<Vec<_>>(), [mm(-7.5), mm(7.5)]);

    // FPC: a row of contacts and a mounting pad at each end, on one side of it.
    let fp = generate("fpc", "");
    assert_eq!(fp.lib_id, "FPC-10_P0.5mm");
    assert_eq!(fp.pads.len(), 12);
    let contacts: Vec<&Pad> = fp.pads.iter().filter(|p| p.number != "MP").collect();
    assert_eq!(contacts.iter().map(|p| p.number.clone()).collect::<Vec<_>>(), one_to(10));
    assert!(contacts.windows(2).all(|w| w[1].pos.x - w[0].pos.x == mm(0.5) && w[1].pos.y == w[0].pos.y));
    assert!(contacts.iter().all(|p| p.kind == PadKind::Smd && p.size == (mm(0.3), mm(1.3))));
    let mounts: Vec<&Pad> = fp.pads.iter().filter(|p| p.number == "MP").collect();
    assert_eq!(mounts.len(), 2);
    assert!(mounts.iter().all(|m| m.kind == PadKind::Smd && m.size == (mm(1.8), mm(2.2))));
    assert_eq!(mounts[0].pos, Point::new(mm(-4.15), mm(1.375)));
    assert_eq!(mounts[1].pos, Point::new(mm(4.15), mm(1.375)));
    assert_eq!(contacts[0].pos.y, mm(-1.375));
    assert_eq!(fp.attrs.mount, MountType::Smd);
    assert_drawn(&fp);
    let fp = generate("fpc", "pins=30 pitch=1.0 pad_width=0.6 pad_length=2 mount_x=2 mount_y=3 mount_gap=3 mount_offset=4");
    assert_eq!(fp.lib_id, "FPC-30_P1mm");
    assert_eq!(pad(&fp, "30").size, (mm(0.6), mm(2.0)));
    assert_eq!(at(&fp, "MP"), (mm(-17.5), mm(2.0)));

    for (id, words, why) in [
        ("pin_header", "rows=0", "rows"),
        ("pin_header", "positions=0", "positions"),
        ("connector", "rows=3", "rows"),
        ("connector", "mount_drill=2 mount_spacing=5", "mounting hole"),
        ("connector", "mount_spacing=20", "mount_drill"),
        ("fpc", "pins=1", "pins"),
        ("fpc", "pad_width=0.5", "touch"),
        ("fpc", "mount_gap=0.5 mount_offset=0.5", "mounting pad"),
    ] {
        assert_refused(id, words, why);
    }
}

// req: REQ_LIB_063
#[test]
fn req_lib_063_array_generated_footprints_pass_footprint_check() {
    let cases = [
        ("bga", ""),
        ("bga", "rows=4 pitch=0.4"),
        ("bga", "rows=16 pitch=0.8 perimeter=4"),
        ("bga", "rows=26 pitch=0.5 depopulate=A1:C3"),
        ("bga", "rows=3 columns=5 mask=X...X/.XXX./X...X"),
        ("bga", "rows=1 columns=1"),
        ("pga", ""),
        ("pga", "rows=17 perimeter=3"),
        ("pga", "rows=5 columns=8 pitch=1.27 depopulate=A1"),
        ("dip", ""),
        ("dip", "pins=2"),
        ("dip", "pins=40 row_spacing=15.24"),
        ("dip", "pins=16 pitch=1.778"),
        ("sip", ""),
        ("sip", "pins=1"),
        ("sip", "pins=12 pitch=1.27"),
        ("pin_header", ""),
        ("pin_header", "rows=2 positions=20"),
        ("pin_header", "rows=2 positions=10 pitch=1.27"),
        ("pin_header", "rows=3 positions=4 pitch=2.0"),
        ("pin_header", "positions=1"),
        ("pin_header", "angled=true"),
        ("pin_header", "rows=2 angled=true"),
        ("pin_header", "rows=2 positions=10 pitch=1.27 angled=true"),
        ("connector", ""),
        ("connector", "rows=2 numbering=circular"),
        ("connector", "positions=2 pitch=5.08 lead_diameter=1.3"),
        ("connector", "positions=4 mount_drill=3.2"),
        ("connector", "rows=2 positions=8 mount_drill=2.5"),
        ("fpc", ""),
        ("fpc", "pins=2"),
        ("fpc", "pins=60 pitch=0.3 pad_width=0.15"),
        ("fpc", "pins=30 pitch=1.0"),
    ];
    for (id, words) in cases {
        let fp = generate(id, words);
        let found = check_footprint(&fp, &LibRules::default());
        assert!(found.is_empty(), "{id} {words}: {:?}", found.iter().map(|v| (&v.rule, v.pos)).collect::<Vec<_>>());
        // The courtyard holds every pad.
        let (a, b) = courtyard(&fp);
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
