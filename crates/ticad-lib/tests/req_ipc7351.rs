//! The IPC-7351 land pattern calculator (T3.097, ARCH_LIB_004).
//!
//! The expected sizes are worked by hand with F = 0.10 and P = 0.05 mm:
//! Z = Lmin + 2 toe + rss(CL, F, P), G = Smax - 2 heel - rss(CS, F, P),
//! X = Wmin + 2 side + rss(CW, F, P), each rounded to 0.05 mm, where S = L - 2 T and its
//! tolerance CS is rss(CL, CT, CT). The nominal SOIC-8 and QFN-32 pads are also those of the
//! KiCad library footprints of the same packages.

use ticad_lib::r#gen::footprint_text;
use ticad_lib::r#gen::ipc7351::{
    fillet_goals, ipc_footprint, land_pattern, Density, LeadFamily, PackageDims, SideRows, Toleranced,
};
use ticad_model::footprint::MountType;
use ticad_model::geom::pad_bbox;
use ticad_model::{Footprint, GraphicGeom, LayerId, Pad, PadKind, Point, Rect, Shape};

fn mm(v: f64) -> i64 {
    (v * 1e6).round() as i64
}

fn tol(min: f64, max: f64) -> Toleranced {
    Toleranced::new(mm(min), mm(max))
}

/// SOIC-8, JEDEC MS-012 AA.
fn soic8() -> PackageDims {
    PackageDims {
        prefix: "SOIC".into(),
        family: LeadFamily::GullWing,
        body_x: tol(3.8, 4.0),
        body_y: tol(4.8, 5.0),
        height: mm(1.75),
        lead_span: tol(5.8, 6.2),
        terminal_length: tol(0.4, 1.27),
        terminal_width: tol(0.31, 0.51),
        pins: 8,
        pitch: mm(1.27),
        top_bottom: None,
        fabrication_tolerance: None,
        placement_tolerance: None,
    }
}

fn chip_0603() -> PackageDims {
    PackageDims {
        prefix: "RESC".into(),
        family: LeadFamily::Chip,
        body_x: tol(1.45, 1.75),
        body_y: tol(0.65, 0.95),
        height: mm(0.55),
        lead_span: tol(1.45, 1.75),
        terminal_length: tol(0.15, 0.45),
        terminal_width: tol(0.65, 0.95),
        pins: 2,
        pitch: 0,
        top_bottom: None,
        fabrication_tolerance: None,
        placement_tolerance: None,
    }
}

fn chip_0402() -> PackageDims {
    PackageDims {
        body_x: tol(0.95, 1.05),
        body_y: tol(0.45, 0.55),
        height: mm(0.4),
        lead_span: tol(0.95, 1.05),
        terminal_length: tol(0.15, 0.35),
        terminal_width: tol(0.45, 0.55),
        ..chip_0603()
    }
}

/// QFN-32, 5 x 5 mm, 0.5 mm pitch.
fn qfn32() -> PackageDims {
    PackageDims {
        prefix: "QFN".into(),
        family: LeadFamily::NoLead,
        body_x: tol(4.9, 5.1),
        body_y: tol(4.9, 5.1),
        height: mm(0.8),
        lead_span: tol(4.9, 5.1),
        terminal_length: tol(0.3, 0.5),
        terminal_width: tol(0.18, 0.3),
        pins: 32,
        pitch: mm(0.5),
        top_bottom: Some(SideRows { lead_span: tol(4.9, 5.1), pins_per_side: 8 }),
        fabrication_tolerance: None,
        placement_tolerance: None,
    }
}

/// LQFP-48, 7 x 7 mm, 0.5 mm pitch.
fn lqfp48() -> PackageDims {
    PackageDims {
        prefix: "QFP".into(),
        family: LeadFamily::GullWing,
        body_x: tol(6.8, 7.2),
        body_y: tol(6.8, 7.2),
        height: mm(1.6),
        lead_span: tol(8.8, 9.2),
        terminal_length: tol(0.45, 0.75),
        terminal_width: tol(0.17, 0.27),
        pins: 48,
        pitch: mm(0.5),
        top_bottom: Some(SideRows { lead_span: tol(8.8, 9.2), pins_per_side: 12 }),
        fabrication_tolerance: None,
        placement_tolerance: None,
    }
}

/// (outer span Z, inner span G, pad width X) of the left and right pads, in mm.
fn zgx(dims: &PackageDims, level: Density) -> (i64, i64, i64) {
    let row = land_pattern(dims, level).unwrap().x;
    (row.outer, row.inner, row.pad_width)
}

fn pad<'a>(fp: &'a Footprint, number: &str) -> &'a Pad {
    fp.pads.iter().find(|p| p.number == number).unwrap()
}

/// Every pad is at `pos` (mm) with size `size` (mm).
fn assert_pad(fp: &Footprint, number: &str, pos: (f64, f64), size: (f64, f64)) {
    let p = pad(fp, number);
    assert_eq!(p.pos, Point::new(mm(pos.0), mm(pos.1)), "pad {number} position");
    assert_eq!(p.size, (mm(size.0), mm(size.1)), "pad {number} size");
}

// req: REQ_LIB_062
#[test]
fn req_lib_062_gull_wing_pads_match_worked_example_at_three_densities() {
    let dims = soic8();
    for (level, z, g, x, courtyard, name) in [
        (Density::Most, 7.30, 2.80, 0.65, 0.50, "SOIC127P600X175-8M"),
        (Density::Nominal, 6.90, 3.00, 0.60, 0.25, "SOIC127P600X175-8N"),
        (Density::Least, 6.50, 3.20, 0.55, 0.10, "SOIC127P600X175-8L"),
    ] {
        let pattern = land_pattern(&dims, level).unwrap();
        assert_eq!(zgx(&dims, level), (mm(z), mm(g), mm(x)), "{name}");
        assert_eq!(pattern.x.pad_length, mm((z - g) / 2.0), "{name}");
        assert_eq!(pattern.x.spacing, mm((z + g) / 2.0), "{name}");
        assert_eq!(pattern.y, None);
        assert_eq!(pattern.courtyard_excess, mm(courtyard), "{name}");
        assert_eq!(pattern.name, name);
    }
    // Pin 1 top left, counting down the left side and up the right.
    let fp = ipc_footprint(&dims, Density::Nominal).unwrap();
    assert_pad(&fp, "1", (-2.475, -1.905), (1.95, 0.6));
    assert_pad(&fp, "4", (-2.475, 1.905), (1.95, 0.6));
    assert_pad(&fp, "5", (2.475, 1.905), (1.95, 0.6));
    assert_pad(&fp, "8", (2.475, -1.905), (1.95, 0.6));

    // Fine pitch (0.625 mm or less) narrows the side fillet.
    assert_eq!(fillet_goals(&lqfp48(), Density::Nominal).unwrap().side, mm(-0.02));
    assert_eq!(fillet_goals(&dims, Density::Nominal).unwrap().side, mm(0.03));
    let qfp = ipc_footprint(&lqfp48(), Density::Nominal).unwrap();
    assert_eq!(qfp.lib_id, "QFP50P900X900X160-48N");
    assert_eq!(qfp.pads.len(), 48);
    assert_pad(&qfp, "1", (-4.175, -2.75), (1.55, 0.3));
    assert_pad(&qfp, "13", (-2.75, 4.175), (0.3, 1.55));
    assert_pad(&qfp, "25", (4.175, 2.75), (1.55, 0.3));
    assert_pad(&qfp, "37", (2.75, -4.175), (0.3, 1.55));
}

// req: REQ_LIB_062
#[test]
fn req_lib_062_chip_and_no_lead_families() {
    let chip = chip_0603();
    assert_eq!(zgx(&chip, Density::Nominal), (mm(2.45), mm(0.75), mm(0.95)));
    let fp = ipc_footprint(&chip, Density::Nominal).unwrap();
    assert_eq!(fp.lib_id, "RESC1608X55N");
    assert_eq!(fp.pads.len(), 2);
    assert_pad(&fp, "1", (-0.8, 0.0), (0.85, 0.95));
    assert_pad(&fp, "2", (0.8, 0.0), (0.85, 0.95));

    // Chips shorter than 1.6 mm have their own goals.
    let small = chip_0402();
    assert_eq!(fillet_goals(&small, Density::Nominal).unwrap().toe, mm(0.2));
    assert_eq!(zgx(&small, Density::Nominal), (mm(1.5), mm(0.35), mm(0.6)));
    assert_eq!(land_pattern(&small, Density::Nominal).unwrap().name, "RESC1005X40N");

    let qfn = ipc_footprint(&qfn32(), Density::Nominal).unwrap();
    assert_eq!(qfn.lib_id, "QFN50P500X500X80-32N");
    assert_eq!(qfn.pads.len(), 32);
    assert_pad(&qfn, "1", (-2.4375, -1.75), (0.875, 0.25));
    assert_pad(&qfn, "9", (-1.75, 2.4375), (0.25, 0.875));
    assert_eq!(fillet_goals(&qfn32(), Density::Most).unwrap().heel, 0);

    // A two-sided no-lead package (DFN).
    let dfn = PackageDims { prefix: "DFN".into(), pins: 16, top_bottom: None, ..qfn32() };
    let dfn = ipc_footprint(&dfn, Density::Nominal).unwrap();
    assert_eq!(dfn.lib_id, "DFN50P500X500X80-16N");
    assert_pad(&dfn, "16", (2.4375, -1.75), (0.875, 0.25));
}

/// The segments of a footprint's graphics on `layer`.
fn segments(fp: &Footprint, layer: LayerId) -> Vec<(Point, Point)> {
    fp.graphics
        .iter()
        .filter(|g| g.layer == layer)
        .filter_map(|g| match g.geom {
            GraphicGeom::Simple(Shape::Segment { a, b }) => Some((a, b)),
            _ => None,
        })
        .collect()
}

fn courtyard_of(fp: &Footprint) -> Rect {
    let mut found = fp.graphics.iter().filter(|g| g.layer == LayerId::F_CRTYD);
    let Some(GraphicGeom::Simple(Shape::Rect { a, b })) = found.next().map(|g| &g.geom) else {
        panic!("no courtyard rectangle");
    };
    assert!(found.next().is_none());
    Rect::from_points(*a, *b)
}

// req: REQ_LIB_062
#[test]
fn req_lib_062_footprint_has_pads_courtyard_silk_assembly_and_name() {
    for dims in [soic8(), qfn32(), lqfp48(), chip_0603(), chip_0402()] {
        for level in [Density::Most, Density::Nominal, Density::Least] {
            let fp = ipc_footprint(&dims, level).unwrap();
            let name = &fp.lib_id;
            assert_eq!(*name, land_pattern(&dims, level).unwrap().name);
            assert_eq!((&*fp.value, &*fp.reference), (&**name, "REF**"));
            assert_eq!(fp.attrs.mount, MountType::Smd);
            assert_eq!(fp.pads.len(), dims.pins as usize);
            assert!(fp.pads.iter().all(|p| p.kind == PadKind::Smd
                && p.layers.contains(LayerId::F_CU)
                && p.layers.contains(LayerId::F_MASK)
                && p.layers.contains(LayerId::F_PASTE)));
            assert!(fp.fields.iter().any(|f| f.name == "Reference" && f.layer == LayerId::F_SILKS));
            assert!(fp.fields.iter().any(|f| f.name == "Value" && f.layer == LayerId::F_FAB));

            let courtyard = courtyard_of(&fp);
            let excess = land_pattern(&dims, level).unwrap().courtyard_excess;
            for p in &fp.pads {
                let b = pad_bbox(p).inflate(excess);
                assert!(courtyard.contains(b.min) && courtyard.contains(b.max), "{name}: pad in courtyard");
            }
            let body = (dims.body_x.max / 2 + excess, dims.body_y.max / 2 + excess);
            assert!(courtyard.max.x >= body.0 && courtyard.max.y >= body.1, "{name}: body in courtyard");
            assert_eq!(courtyard.max.x % mm(0.05), 0);
            assert_eq!(courtyard.max.y % mm(0.05), 0);

            // Silkscreen: its strokes stay 0.2 mm from every pad. A 0402 has no room for a line
            // between its pads; every other package here has some.
            let silk = segments(&fp, LayerId::F_SILKS);
            assert_eq!(silk.is_empty(), dims == chip_0402(), "{name}: silkscreen");
            for (a, b) in silk {
                let stroke = Rect::from_points(a, b).inflate(mm(0.06));
                for p in &fp.pads {
                    let keep = pad_bbox(p).inflate(mm(0.2) - 1);
                    assert!(!keep.intersects(&stroke), "{name}: silk near pad {}", p.number);
                }
            }
            // A pin 1 dot on every part but the unpolarised chip, clear of the pads.
            let dots: Vec<Point> = fp
                .graphics
                .iter()
                .filter(|g| g.layer == LayerId::F_SILKS && g.filled)
                .filter_map(|g| match g.geom {
                    GraphicGeom::Simple(Shape::Circle { center, .. }) => Some(center),
                    _ => None,
                })
                .collect();
            assert_eq!(dots.len(), usize::from(dims.family != LeadFamily::Chip), "{name}: pin 1 mark");
            for dot in dots {
                assert!(dot.x < 0 && dot.y < pad(&fp, "1").pos.y && courtyard.contains(dot));
                assert!(fp.pads.iter().all(|p| !pad_bbox(p).inflate(mm(0.38) - 1).contains(dot)));
            }
            // The assembly outline is the nominal body, pin 1 corner cut off.
            let outline: Vec<&Vec<Point>> = fp
                .graphics
                .iter()
                .filter(|g| g.layer == LayerId::F_FAB)
                .filter_map(|g| match &g.geom {
                    GraphicGeom::Poly(points) => Some(points),
                    _ => None,
                })
                .collect();
            assert_eq!(outline.len(), 1);
            assert_eq!(outline[0].len(), if dims.family == LeadFamily::Chip { 4 } else { 5 });
            let drawn = outline[0].iter().fold(Rect::EMPTY, |mut r, p| {
                r.add_point(*p);
                r
            });
            assert_eq!(drawn.width(), (dims.body_x.min + dims.body_x.max) / 2);
            assert_eq!(drawn.height(), (dims.body_y.min + dims.body_y.max) / 2);

            // The same dimensions give the same file, and it reads back with the same pads.
            let text = footprint_text(&fp).unwrap();
            assert_eq!(text, footprint_text(&ipc_footprint(&dims, level).unwrap()).unwrap());
            let (read, _) = ticad_model::read::read_footprint_file(&text).unwrap();
            let pads = |f: &Footprint| f.pads.iter().map(|p| (p.number.clone(), p.pos, p.size)).collect::<Vec<_>>();
            assert_eq!(pads(&read), pads(&fp));
        }
    }
}

// req: REQ_LIB_062
#[test]
fn req_lib_062_tolerances_change_result_as_expected() {
    let nominal = zgx(&soic8(), Density::Nominal);

    // Fabrication and placement tolerances: longer, wider pads, closer together.
    let loose = PackageDims { fabrication_tolerance: Some(mm(0.2)), placement_tolerance: Some(mm(0.1)), ..soic8() };
    assert_eq!(zgx(&loose, Density::Nominal), (mm(6.95), mm(2.95), mm(0.65)));
    let exact = PackageDims { fabrication_tolerance: Some(0), placement_tolerance: Some(0), ..soic8() };
    assert_eq!(zgx(&exact, Density::Nominal), (mm(6.90), mm(3.00), mm(0.55)));
    // The data file's defaults are F = 0.1 and P = 0.05.
    let stated = PackageDims { fabrication_tolerance: Some(mm(0.1)), placement_tolerance: Some(mm(0.05)), ..soic8() };
    assert_eq!(zgx(&stated, Density::Nominal), nominal);

    // A looser lead span reaches further out; a looser lead width makes a wider pad.
    let span = PackageDims { lead_span: tol(5.8, 6.6), ..soic8() };
    assert!(zgx(&span, Density::Nominal).0 > nominal.0);
    let width = PackageDims { terminal_width: tol(0.31, 0.71), ..soic8() };
    assert!(zgx(&width, Density::Nominal).2 > nominal.2);
    // Terminal length acts on the heel only: exact lengths at the longest move it inward.
    let long = PackageDims { terminal_length: tol(1.27, 1.27), ..soic8() };
    let long = zgx(&long, Density::Nominal);
    assert_eq!((long.0, long.2), (nominal.0, nominal.2));
    assert!(long.1 < nominal.1);
}

/// Dimensions that cannot make a land pattern are refused.
#[test]
fn ipc_rejects_unusable_dimensions() {
    let refused = |dims: PackageDims, say: &str| {
        let error = ipc_footprint(&dims, Density::Nominal).unwrap_err();
        assert!(error.contains(say), "{error}");
    };
    refused(PackageDims { lead_span: tol(6.2, 5.8), ..soic8() }, "lead span");
    refused(PackageDims { terminal_width: tol(0.0, 0.0), ..soic8() }, "terminal width");
    refused(PackageDims { height: 0, ..soic8() }, "height");
    refused(PackageDims { pins: 7, ..soic8() }, "pins");
    refused(PackageDims { pins: 4, ..chip_0603() }, "pins");
    refused(PackageDims { pitch: mm(0.5), ..soic8() }, "pitch");
    refused(PackageDims { terminal_length: tol(2.5, 3.0), ..soic8() }, "overlap");
    refused(PackageDims { prefix: "SO IC".into(), ..soic8() }, "prefix");
    refused(PackageDims { fabrication_tolerance: Some(-1), ..soic8() }, "tolerance");
    let crowded = SideRows { lead_span: tol(4.9, 5.1), pins_per_side: 10 };
    refused(PackageDims { pins: 40, top_bottom: Some(crowded), ..qfn32() }, "overlap");
}
