//! The footprint generator trait, registry and shared drawing helpers (T3.096, ARCH_LIB_004).

use std::path::PathBuf;
use std::sync::Arc;

use ticad_lib::r#gen::{
    add_reference_value, assembly_outline, courtyard, courtyard_rect, footprint_text, mount_from_pads, new_footprint,
    pad_grid, pad_row, pads_extent, pin1_mark, save_footprint, silkscreen_outline, Generator, GeneratorRegistry,
    PadStyle, Param, ParamKind, ParamValue, Params, Schema, SILK_WIDTH,
};
use ticad_lib::{Library, PrettyLibrary};
use ticad_model::footprint::MountType;
use ticad_model::geom::pad_bbox;
use ticad_model::{Footprint, Graphic, GraphicGeom, LayerId, Pad, PadShape, Point, Rect, Shape};

const MM: i64 = 1_000_000;

/// A temporary directory removed on drop.
struct Temp(PathBuf);

impl Temp {
    fn new(tag: &str) -> Temp {
        let dir = std::env::temp_dir().join(format!("ticad_gen_{tag}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Temp(dir)
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A two-row SMD part that uses every helper.
struct Stub(&'static str);

impl Generator for Stub {
    fn id(&self) -> &str {
        self.0
    }
    fn description(&self) -> &str {
        "A two-row test part"
    }
    fn params(&self) -> Schema {
        Schema::new()
            .with(Param::with_default("pins", ParamKind::Int, ParamValue::Int(4)).doc("Pin count, even."))
            .with(Param::with_default("pitch", ParamKind::Length, ParamValue::Length(1_270_000)))
            .with(Param::with_default("shape", ParamKind::Text, ParamValue::Text("rect".into())).choices(["rect", "oval"]))
            .with(Param::omittable("name", ParamKind::Text))
    }
    fn generate(&self, p: &Params) -> Result<Footprint, String> {
        let pins = usize::try_from(p.int("pins").unwrap_or(0)).map_err(|e| e.to_string())?;
        let pitch = p.length("pitch").unwrap_or(0);
        let shape = if p.text("shape") == Some("oval") { PadShape::Oval } else { PadShape::Rect };
        let style = PadStyle::smd(shape, (1_500_000, 600_000));
        let half = pins / 2;
        let numbers = |from: usize| (from..from + half).map(|n| n.to_string()).collect::<Vec<_>>();
        let mut pads = pad_row(&style, Point::new(-2 * MM, 0), Point::new(0, pitch), &numbers(1));
        pads.extend(pad_row(&style, Point::new(2 * MM, 0), Point::new(0, -pitch), &numbers(half + 1)));
        let body = Rect::from_points(Point::new(-2 * MM, -2 * MM), Point::new(2 * MM, 2 * MM));
        let extent = pads_extent(&pads).union(&body);
        let mut fp = new_footprint(p.text("name").unwrap_or("STUB"))?;
        fp.graphics.push(courtyard(extent, 250_000, 50_000));
        fp.graphics.extend(silkscreen_outline(body.inflate(100_000), &pads, 200_000));
        fp.graphics.push(assembly_outline(body, pads[0].pos));
        fp.graphics.push(pin1_mark(body, &pads[0], &pads, 200_000));
        fp.pads = pads;
        mount_from_pads(&mut fp);
        add_reference_value(&mut fp, extent);
        Ok(fp)
    }
}

fn registry() -> GeneratorRegistry {
    let mut r = GeneratorRegistry::new();
    r.register(Arc::new(Stub("stub"))).unwrap();
    r
}

/// A generator that only declares parameters.
struct Declares(&'static str, Vec<Param>);

impl Generator for Declares {
    fn id(&self) -> &str {
        self.0
    }
    fn params(&self) -> Schema {
        Schema { params: self.1.clone() }
    }
    fn generate(&self, _: &Params) -> Result<Footprint, String> {
        new_footprint("X")
    }
}

#[test]
fn generator_registry_lists_and_runs_stub() {
    let mut r = registry();
    r.register(Arc::new(Stub("another"))).unwrap();
    let ids: Vec<&str> = r.iter().map(|g| g.id()).collect();
    assert_eq!(ids, ["another", "stub"], "listed by ID");
    assert!(r.get("stub").is_some() && r.get("nope").is_none());

    let fp = r.generate("stub", &Params::new()).unwrap();
    assert_eq!((fp.lib_id.as_str(), fp.pads.len()), ("STUB", 4), "defaults apply");
    let fp = r.generate("stub", &Params::new().with("pins", ParamValue::Int(8))).unwrap();
    assert_eq!(fp.pads.len(), 8);

    let err = |id: &str, p: Params| r.generate(id, &p).unwrap_err();
    assert!(err("nope", Params::new()).contains("known: another, stub"));
    assert!(err("stub", Params::new().with("pin", ParamValue::Int(8))).contains("unknown parameter 'pin'"));
    assert!(err("stub", Params::new().with("pins", ParamValue::Bool(true))).contains("expects int"));
    assert!(err("stub", Params::new().with("shape", ParamValue::Text("star".into()))).contains("rect, oval"));

    let mut r = registry();
    assert!(r.register(Arc::new(Stub("stub"))).unwrap_err().contains("already"));
    for reserved in ["id", "params", "to", "overwrite"] {
        let e = r.register(Arc::new(Declares("d", vec![Param::required(reserved, ParamKind::Int)]))).unwrap_err();
        assert!(e.contains(reserved), "{e}");
    }
    let twice = vec![Param::required("a", ParamKind::Int), Param::required("a", ParamKind::Int)];
    assert!(r.register(Arc::new(Declares("d", twice))).is_err());
    r.register(Arc::new(Declares("d", vec![Param::required("a", ParamKind::Num)]))).unwrap();
    assert!(r.generate("d", &Params::new()).unwrap_err().contains("missing required parameter 'a'"));
    assert!(r.generate("d", &Params::new().with("a", ParamValue::Int(2))).is_ok(), "an int is a number");
}

/// The gap between a silkscreen stroke (sampled along its length) and a box, in nm.
fn stroke_gap(a: Point, b: Point, width: i64, pad: Rect) -> f64 {
    (0..=1000)
        .map(|i| {
            let t = f64::from(i) / 1000.0;
            let x = a.x as f64 + (b.x - a.x) as f64 * t;
            let y = a.y as f64 + (b.y - a.y) as f64 * t;
            let dx = (pad.min.x as f64 - x).max(x - pad.max.x as f64).max(0.0);
            let dy = (pad.min.y as f64 - y).max(y - pad.max.y as f64).max(0.0);
            dx.hypot(dy) - width as f64 / 2.0
        })
        .fold(f64::INFINITY, f64::min)
}

fn segment(g: &Graphic) -> (Point, Point) {
    match g.geom {
        GraphicGeom::Simple(Shape::Segment { a, b }) => (a, b),
        ref other => panic!("not a segment: {other:?}"),
    }
}

#[test]
fn helper_silkscreen_is_clipped_from_pads() {
    let style = PadStyle::smd(PadShape::Rect, (MM, 500_000));
    // Three pads straddling the left edge, one round pad on the top edge.
    let numbers: Vec<String> = ["1", "2", "3"].map(String::from).to_vec();
    let mut pads = pad_row(&style, Point::new(-2 * MM, 0), Point::new(0, 1_270_000), &numbers);
    pads.push(PadStyle::smd(PadShape::Circle, (600_000, 600_000)).at("4", Point::new(0, -2 * MM)));
    let outline = Rect::from_points(Point::new(-2 * MM, -2 * MM), Point::new(2 * MM, 2 * MM));
    let clearance = 200_000;
    let silk = silkscreen_outline(outline, &pads, clearance);
    // Left edge: four pieces around three pads; top: two around the round pad; right and bottom whole.
    assert_eq!(silk.len(), 8, "{silk:#?}");
    for g in &silk {
        assert_eq!((g.layer, g.width), (LayerId::F_SILKS, SILK_WIDTH));
        let (a, b) = segment(g);
        assert!(a.x == b.x || a.y == b.y);
        for pad in &pads {
            let gap = stroke_gap(a, b, g.width, pad_bbox(pad));
            assert!(gap >= clearance as f64 - 1.0, "{a:?}-{b:?} is {gap} nm from pad {}", pad.number);
        }
    }
    // The cut ends come as close as the clearance allows: nothing more than needed is removed.
    let top_end = silk.iter().map(segment).filter(|(a, b)| a.y == -2 * MM && b.y == -2 * MM).map(|(a, b)| a.x.min(b.x));
    assert_eq!(top_end.max(), Some(300_000 + clearance + SILK_WIDTH / 2));
    assert_eq!(silk, silkscreen_outline(outline, &pads, clearance), "deterministic");
    // With no pads the outline is whole.
    assert_eq!(silkscreen_outline(outline, &[], clearance).len(), 4);
    // A pad over the whole outline leaves nothing.
    let big = PadStyle::smd(PadShape::Rect, (10 * MM, 10 * MM)).at("EP", Point::ZERO);
    assert!(silkscreen_outline(outline, &[big], clearance).is_empty());
}

#[test]
fn helper_courtyard_rounds_outward_to_grid() {
    let extent = Rect::from_points(Point::new(-1_234_567, -500_001), Point::new(1_000_001, 749_999));
    let r = courtyard_rect(extent, 250_000, 50_000);
    assert_eq!((r.min, r.max), (Point::new(-1_500_000, -800_000), Point::new(1_300_000, 1_000_000)));
    // Values already on the grid stay.
    let on = Rect::from_points(Point::new(-MM, -MM), Point::new(MM, MM));
    assert_eq!(courtyard_rect(on, 250_000, 50_000), on.inflate(250_000));
    assert_eq!(courtyard_rect(extent, 0, 0), extent, "no grid, no rounding");

    let g = courtyard(extent, 250_000, 50_000);
    assert_eq!((g.layer, g.width, g.filled), (LayerId::F_CRTYD, 50_000, false));
    assert_eq!(g.geom, GraphicGeom::Simple(Shape::Rect { a: r.min, b: r.max }));
}

#[test]
fn helper_pad_rows_and_grids_are_centred_and_numbered() {
    let style = PadStyle::through_hole(PadShape::Circle, (1_600_000, 1_600_000), MM);
    let grid = pad_grid(&style, Point::new(MM, MM), (2, 3), (2 * MM, 3 * MM), |row, col| {
        (!(row == 1 && col == 1)).then(|| format!("{}{}", ['A', 'B'][row], col + 1))
    });
    let numbers: Vec<&str> = grid.iter().map(|p| p.number.as_str()).collect();
    assert_eq!(numbers, ["A1", "A2", "A3", "B1", "B3"], "row by row, depopulated ones left out");
    assert_eq!(grid[0].pos, Point::new(-MM, -500_000));
    assert_eq!(grid[4].pos, Point::new(3 * MM, 2_500_000));
    assert_eq!(grid[0].drill.as_ref().map(|d| d.size), Some((MM, MM)));
    assert!(grid[0].layers.contains(LayerId::F_CU) && grid[0].layers.contains(LayerId::B_CU));

    let row = pad_row(&style, Point::ZERO, Point::new(MM, 0), &["1", "2", "3", "4"].map(String::from));
    let xs: Vec<i64> = row.iter().map(|p| p.pos.x).collect();
    assert_eq!(xs, [-1_500_000, -500_000, 500_000, 1_500_000]);
}

#[test]
fn helper_assembly_outline_and_pin1_mark_show_pin_one() {
    let body = Rect::from_points(Point::new(-2 * MM, -2 * MM), Point::new(2 * MM, 2 * MM));
    let g = assembly_outline(body, Point::new(-2 * MM, -MM));
    assert_eq!(g.layer, LayerId::F_FAB);
    let GraphicGeom::Poly(points) = &g.geom else { panic!("{g:?}") };
    assert_eq!(points.len(), 5, "one corner is cut");
    assert!(!points.contains(&body.min), "the pin 1 corner is the cut one");
    assert!(points.contains(&body.max));

    let style = PadStyle::smd(PadShape::Rect, (1_500_000, 600_000));
    // Pin 1 at the left, a second pad further out in the way of the mark.
    let pads: Vec<Pad> =
        vec![style.at("1", Point::new(-2 * MM, -MM)), style.at("2", Point::new(-3_900_000, -MM))];
    let mark = pin1_mark(body, &pads[0], &pads, 200_000);
    assert_eq!((mark.layer, mark.filled), (LayerId::F_SILKS, true));
    let GraphicGeom::Simple(Shape::Circle { center, radius }) = mark.geom else { panic!("{mark:?}") };
    assert!(center.x < pads[0].pos.x && center.y == pads[0].pos.y, "{center:?}");
    for pad in &pads {
        let gap = stroke_gap(center, center, 2 * radius + mark.width, pad_bbox(pad));
        assert!(gap >= 200_000.0 - 1.0, "{gap} nm from pad {}", pad.number);
    }
}

/// The layer, width, fill and points of each drawn graphic, in no particular order. The texts the
/// reader derives from the fields are left out.
fn drawn(fp: &Footprint) -> Vec<String> {
    let shapes = fp.graphics.iter().filter(|g| !matches!(g.geom, GraphicGeom::Text { .. }));
    let mut v: Vec<String> = shapes.map(|g| format!("{:?} {} {} {:?}", g.layer, g.width, g.filled, g.geom)).collect();
    v.sort();
    v
}

#[test]
fn lib_generate_writes_to_library() {
    let temp = Temp::new("write");
    let dir = temp.0.join("Gen.pretty");
    std::fs::create_dir(&dir).unwrap();
    let lib = PrettyLibrary::open(&dir);
    let fp = registry().generate("stub", &Params::new()).unwrap();
    save_footprint(&lib, "STUB", &fp, false).unwrap();

    let back = PrettyLibrary::open(&dir).load("STUB").unwrap();
    assert_eq!(back.pads.len(), 4);
    for (a, b) in fp.pads.iter().zip(&back.pads) {
        assert_eq!((&a.number, a.kind, &a.shape, a.pos, a.size, a.layers), (&b.number, b.kind, &b.shape, b.pos, b.size, b.layers));
    }
    assert_eq!(drawn(&back), drawn(&fp), "courtyard, silkscreen, assembly outline and mark");
    assert_eq!(back.attrs.mount, MountType::Smd);
    let field = |name: &str| back.field(name).map(|f| (f.layer, f.visible, f.text.clone()));
    assert_eq!(field("Reference"), Some((LayerId::F_SILKS, true, "REF**".into())));
    assert_eq!(field("Value"), Some((LayerId::F_FAB, true, "STUB".into())));

    // The same writer as hand-made footprints: a header, no board-only nodes; the same bytes each
    // time, and the text given without a library is that file.
    let text = std::fs::read_to_string(dir.join("STUB.kicad_mod")).unwrap();
    assert!(text.starts_with("(footprint \"STUB\"") && text.contains("(generator \"ticad\")"), "{text}");
    assert!(!text.contains("(net ") && !text.contains("(at 0 0 0)"), "{text}");
    assert_eq!(footprint_text(&registry().generate("stub", &Params::new()).unwrap()).unwrap(), text);

    // An existing footprint is replaced only when asked.
    let eight = registry().generate("stub", &Params::new().with("pins", ParamValue::Int(8))).unwrap();
    let refused = save_footprint(&lib, "STUB", &eight, false).unwrap_err().to_string();
    assert!(refused.contains("exists"), "{refused}");
    assert_eq!(std::fs::read_to_string(dir.join("STUB.kicad_mod")).unwrap(), text);
    save_footprint(&lib, "STUB", &eight, true).unwrap();
    assert_eq!(lib.load("STUB").unwrap().pads.len(), 8);
    assert!(save_footprint(&lib, "a/b", &fp, false).is_err());
    assert!(save_footprint(&PrettyLibrary::open(temp.0.join("Missing.pretty")), "STUB", &fp, false).is_err());

    // Through-hole pads survive the file too.
    let mut tht = new_footprint("THT").unwrap();
    tht.pads = vec![PadStyle::through_hole(PadShape::Circle, (1_600_000, 1_600_000), MM).at("1", Point::ZERO)];
    mount_from_pads(&mut tht);
    save_footprint(&lib, "THT", &tht, false).unwrap();
    let back = lib.load("THT").unwrap();
    assert_eq!((back.pads[0].kind, back.pads[0].layers), (tht.pads[0].kind, tht.pads[0].layers));
    assert_eq!(back.attrs.mount, MountType::ThroughHole);
}
