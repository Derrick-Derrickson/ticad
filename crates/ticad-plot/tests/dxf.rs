//! T4.044: the DXF plotter (ARCH_OUT_005). The graphics importer of ARCH_IO_004 (T3.104) does not
//! exist yet, so files are read back by the strict tag-pair reader below, which also checks the
//! R2000 structure (handles, owners, layer table).

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::Arc;

use ticad_fab::framework::{run_outputs, OutputDef, Registry, Settings, Snapshot};
use ticad_geom::contour::{chain, Body};
use ticad_model::{Board, Graphic, GraphicGeom, LayerId, NetId, Nm, Point, Shape};
use ticad_plot::dxf::{DxfOptions, DxfPlotter};
use ticad_plot::{plot, BoardAppearance, FormatPlotter, PlotAppearance, PlotOptions, Plotter};
use ticad_render::{ClassTable, ObjectClass};

// ---- Reading the file. ----

#[derive(Debug)]
struct Entity {
    kind: String,
    tags: Vec<(u16, String)>,
}

impl Entity {
    fn all(&self, code: u16) -> Vec<&str> {
        self.tags.iter().filter(|t| t.0 == code).map(|t| t.1.as_str()).collect()
    }

    fn text(&self, code: u16) -> &str {
        self.all(code).first().copied().unwrap_or_else(|| panic!("{} has no group {code}", self.kind))
    }

    fn real(&self, code: u16) -> f64 {
        self.text(code).parse().unwrap()
    }

    fn layer(&self) -> &str {
        self.text(8)
    }

    fn point(&self, code: u16) -> (f64, f64) {
        (self.real(code), self.real(code + 10))
    }

    /// The vertices and bulges of an `LWPOLYLINE`.
    fn vertices(&self) -> Vec<((f64, f64), f64)> {
        assert_eq!(self.kind, "LWPOLYLINE");
        let start = self.tags.iter().position(|t| t.0 == 70).unwrap() + 1;
        let out = vertices(&self.tags[start..]);
        assert_eq!(out.len(), self.text(90).parse::<usize>().unwrap(), "vertex count");
        assert_eq!(self.text(70), "1", "closed");
        out
    }

    /// The boundary paths of a solid `HATCH`.
    fn paths(&self) -> Vec<Vec<((f64, f64), f64)>> {
        assert_eq!(self.kind, "HATCH");
        assert_eq!((self.text(2), self.text(70), self.text(75)), ("SOLID", "1", "0"));
        let starts: Vec<usize> = (0..self.tags.len()).filter(|&i| self.tags[i].0 == 92).collect();
        assert_eq!(starts.len(), self.text(91).parse::<usize>().unwrap(), "path count");
        starts
            .iter()
            .map(|&i| {
                assert_eq!(self.tags[i].1, "2", "a polyline path");
                let end = i + self.tags[i..].iter().position(|t| t.0 == 97).unwrap();
                let count = self.tags[i..end].iter().position(|t| t.0 == 93).unwrap() + i;
                let out = vertices(&self.tags[count + 1..end]);
                assert_eq!(out.len(), self.tags[count].1.parse::<usize>().unwrap(), "path vertex count");
                out
            })
            .collect()
    }
}

fn vertices(tags: &[(u16, String)]) -> Vec<((f64, f64), f64)> {
    let mut out: Vec<((f64, f64), f64)> = Vec::new();
    for (code, value) in tags {
        let v: f64 = value.parse().unwrap();
        match code {
            10 => out.push(((v, f64::NAN), 0.0)),
            20 => out.last_mut().unwrap().0 .1 = v,
            42 => out.last_mut().unwrap().1 = v,
            _ => {}
        }
    }
    out
}

struct Dxf {
    header: BTreeMap<String, Vec<(u16, String)>>,
    /// Layer table: name and colour index.
    layers: BTreeMap<String, u8>,
    entities: Vec<Entity>,
}

impl Dxf {
    fn read(bytes: &[u8]) -> Dxf {
        let text = std::str::from_utf8(bytes).expect("UTF-8");
        assert!(text.is_ascii(), "R2000 text is ASCII with \\U+ escapes");
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines.len() % 2, 0, "tag pairs");
        let mut records: Vec<Entity> = Vec::new();
        for pair in lines.chunks(2) {
            let code: u16 = pair[0].trim().parse().expect("group code");
            if code == 0 || records.is_empty() {
                records.push(Entity { kind: pair[1].to_owned(), tags: Vec::new() });
            }
            if code != 0 {
                records.last_mut().unwrap().tags.push((code, pair[1].to_owned()));
            }
        }
        assert_eq!(records.last().unwrap().kind, "EOF");

        let mut dxf = Dxf { header: BTreeMap::new(), layers: BTreeMap::new(), entities: Vec::new() };
        let (mut section, mut sections, mut handles) = (String::new(), Vec::new(), Vec::new());
        for record in records {
            if record.kind == "SECTION" {
                section = record.text(2).to_owned();
                sections.push(section.clone());
                if section == "HEADER" {
                    let mut name = String::new();
                    for (code, value) in &record.tags[1..] {
                        if *code == 9 {
                            name = value.clone();
                        } else {
                            dxf.header.entry(name.clone()).or_default().push((*code, value.clone()));
                        }
                    }
                }
                continue;
            }
            if record.kind == "ENDSEC" {
                section.clear();
                continue;
            }
            let handle_code = if record.kind == "DIMSTYLE" { 105 } else { 5 };
            if record.kind != "ENDTAB" && record.kind != "EOF" {
                handles.push(u32::from_str_radix(record.text(handle_code), 16).expect("handle"));
            }
            if section == "TABLES" && record.kind == "LAYER" {
                let fresh = dxf.layers.insert(record.text(2).to_owned(), record.text(62).parse().unwrap());
                assert!(fresh.is_none(), "duplicate layer");
                assert_eq!(record.text(6), "Continuous");
            }
            if section == "ENTITIES" {
                assert_eq!(record.text(330), "1F", "owned by model space");
                dxf.entities.push(record);
            }
        }
        assert_eq!(sections, ["HEADER", "CLASSES", "TABLES", "BLOCKS", "ENTITIES", "OBJECTS"]);
        let unique: BTreeSet<u32> = handles.iter().copied().collect();
        assert_eq!(unique.len(), handles.len(), "handles are unique");
        let seed = u32::from_str_radix(&dxf.header["$HANDSEED"][0].1, 16).unwrap();
        assert!(handles.iter().all(|&h| h < seed), "$HANDSEED is above every handle");
        assert_eq!(dxf.variable("$ACADVER"), "AC1015");
        for e in &dxf.entities {
            assert!(dxf.layers.contains_key(e.layer()), "layer {} is in the table", e.layer());
        }
        dxf
    }

    fn variable(&self, name: &str) -> &str {
        &self.header[name][0].1
    }

    fn on<'a>(&'a self, layer: &'a str) -> impl Iterator<Item = &'a Entity> {
        self.entities.iter().filter(move |e| e.layer() == layer)
    }

    /// How many entities of each kind are on `layer`.
    fn kinds<'a>(&'a self, layer: &'a str) -> BTreeMap<&'a str, usize> {
        let mut out = BTreeMap::new();
        self.on(layer).for_each(|e| *out.entry(e.kind.as_str()).or_default() += 1);
        out
    }

    /// Millimetres per unit, from the header, which `$MEASUREMENT` must agree with.
    fn unit(&self) -> f64 {
        match (self.variable("$INSUNITS"), self.variable("$MEASUREMENT")) {
            ("4", "1") => 1.0,
            ("1", "0") => 25.4,
            other => panic!("units {other:?}"),
        }
    }

    /// The `LINE`, `ARC`, `CIRCLE` and `LWPOLYLINE` entities of `layer` as board graphics.
    fn graphics(&self, layer: &str) -> Vec<GraphicGeom> {
        let unit = self.unit();
        // Back to nanometres with y down.
        let at = |(x, y): (f64, f64)| Point::new((x * unit * 1e6).round() as Nm, (-y * unit * 1e6).round() as Nm);
        self.on(layer)
            .filter_map(|e| match e.kind.as_str() {
                "LINE" => Some(GraphicGeom::Simple(Shape::Segment { a: at(e.point(10)), b: at(e.point(11)) })),
                "ARC" => {
                    let (c, r) = (e.point(10), e.real(40));
                    let from = e.real(50);
                    let sweep = (e.real(51) - from).rem_euclid(360.0);
                    let on = |deg: f64| at((c.0 + r * deg.to_radians().cos(), c.1 + r * deg.to_radians().sin()));
                    Some(GraphicGeom::Simple(Shape::Arc { start: on(from), mid: on(from + sweep / 2.0), end: on(from + sweep) }))
                }
                "CIRCLE" => Some(GraphicGeom::Simple(Shape::Circle {
                    center: at(e.point(10)),
                    radius: (e.real(40) * unit * 1e6).round() as Nm,
                })),
                "LWPOLYLINE" => {
                    let v = e.vertices();
                    assert!(v.iter().all(|v| v.1 == 0.0), "a board polygon has straight sides");
                    Some(GraphicGeom::Poly(v.into_iter().map(|v| at(v.0)).collect()))
                }
                "TEXT" => None,
                other => panic!("{other} on the outline layer"),
            })
            .collect()
    }

    /// The board outline the file's `layer` describes.
    fn outline(&self, layer: &str) -> Vec<Body> {
        let mut board = Board::new();
        for geom in self.graphics(layer) {
            board.graphics.push(Graphic {
                geom,
                layer: LayerId::EDGE_CUTS,
                width: 50_000,
                filled: false,
                net: NetId::NONE,
                uuid: String::new(),
            });
        }
        chain(&board).bodies
    }
}

/// The area and extents of a ring.
fn measure(ring: &[ticad_geom::prim::P]) -> [f64; 5] {
    let mut area = 0.0;
    let mut out = [0.0, f64::MAX, f64::MAX, f64::MIN, f64::MIN];
    for (i, a) in ring.iter().enumerate() {
        let b = ring[(i + 1) % ring.len()];
        area += a.x * b.y - b.x * a.y;
        out = [0.0, out[1].min(a.x), out[2].min(a.y), out[3].max(a.x), out[4].max(a.y)];
    }
    out[0] = (area / 2.0_f64).abs();
    out
}

fn assert_same_outline(read: &[Body], board: &[Body], what: &str) {
    let rings = |bodies: &[Body]| {
        let mut out: Vec<Vec<[f64; 5]>> = bodies
            .iter()
            .map(|b| {
                let mut holes: Vec<[f64; 5]> = b.holes.iter().map(|h| measure(h)).collect();
                holes.sort_by(|a, b| a.partial_cmp(b).unwrap());
                holes.insert(0, measure(&b.outer));
                holes
            })
            .collect();
        out.sort_by(|a, b| a.partial_cmp(b).unwrap());
        out
    };
    let (read, board) = (rings(read), rings(board));
    let shape = |r: &[Vec<[f64; 5]>]| r.iter().map(Vec::len).collect::<Vec<_>>();
    assert_eq!(shape(&read), shape(&board), "{what}: bodies and holes");
    for (a, b) in read.iter().flatten().zip(board.iter().flatten()) {
        assert!((a[0] - b[0]).abs() <= 1e-5 * b[0] + 1e8, "{what}: area {} not {}", a[0], b[0]);
        // Arcs are flattened from their ends, which round to the nanometre.
        (1..5).for_each(|k| assert!((a[k] - b[k]).abs() <= 3_000.0, "{what}: extent {} not {}", a[k], b[k]));
    }
}

/// Every `Edge.Cuts` graphic of the board, its footprints' too, is in `read` once, and no other.
/// (Outline chaining cannot judge this: it merges points within 10 um, which is more than the
/// sides of some corpus arcs, so its result depends on the direction an arc is stored in.)
fn assert_same_graphics(read: Vec<GraphicGeom>, board: &Board, what: &str) {
    let own = board.graphics.iter().filter(|g| g.layer == LayerId::EDGE_CUTS).cloned();
    let placed = board.footprints.iter().flat_map(|f| f.board_graphics().map(|(_, g)| g.clone()));
    let mut left = read;
    for g in own.chain(placed.filter(|g| g.layer == LayerId::EDGE_CUTS)) {
        if matches!(g.geom, GraphicGeom::Text { .. }) {
            continue;
        }
        let at = left.iter().position(|r| same(r, &g.geom)).unwrap_or_else(|| panic!("{what}: {:?} is missing", g.geom));
        left.swap_remove(at);
    }
    assert!(left.is_empty(), "{what}: not on the board: {left:?}");
}

/// Whether the graphic read from the file is the board's, to the rounding of a few nanometres.
fn same(read: &GraphicGeom, board: &GraphicGeom) -> bool {
    let close = |a: Point, b: Point| (a.x - b.x).abs() <= 2 && (a.y - b.y).abs() <= 2;
    let ends = |a: [Point; 2], b: [Point; 2]| {
        (close(a[0], b[0]) && close(a[1], b[1])) || (close(a[0], b[1]) && close(a[1], b[0]))
    };
    let simple = |g: &GraphicGeom| match g {
        GraphicGeom::Simple(s) => Some(*s),
        _ => None,
    };
    let corners = |g: &GraphicGeom| match g {
        GraphicGeom::Poly(points) => Some(points.clone()),
        GraphicGeom::Simple(Shape::Rect { a, b }) => Some(vec![*a, Point::new(b.x, a.y), *b, Point::new(a.x, b.y)]),
        _ => None,
    };
    if let (Some(a), Some(b)) = (corners(read), corners(board)) {
        return a.len() == b.len() && a.iter().zip(&b).all(|(&a, &b)| close(a, b));
    }
    match (simple(read), simple(board)) {
        (Some(Shape::Segment { a, b }), Some(Shape::Segment { a: c, b: d })) => ends([a, b], [c, d]),
        (Some(Shape::Circle { center: a, radius: r }), Some(Shape::Circle { center: b, radius: q })) => {
            close(a, b) && (r - q).abs() <= 2
        }
        (Some(Shape::Arc { start: a, mid, end: b }), Some(Shape::Arc { start: c, mid: on, end: d })) => {
            // The same ends, turning the same way, through the board's middle point.
            let side = |p: Point| ((b.x - a.x) as f64 * (p.y - a.y) as f64 - (b.y - a.y) as f64 * (p.x - a.x) as f64) > 0.0;
            let centre = circumcentre(a, mid, b);
            let radius = |p: Point| (p.x as f64 - centre.0).hypot(p.y as f64 - centre.1);
            ends([a, b], [c, d]) && side(mid) == side(on) && (radius(on) - radius(a)).abs() < 50.0
        }
        _ => false,
    }
}

fn circumcentre(a: Point, b: Point, c: Point) -> (f64, f64) {
    let (bx, by, cx, cy) = ((b.x - a.x) as f64, (b.y - a.y) as f64, (c.x - a.x) as f64, (c.y - a.y) as f64);
    let d = 2.0 * (bx * cy - by * cx);
    let (bb, cc) = (bx * bx + by * by, cx * cx + cy * cy);
    (a.x as f64 + (cy * bb - by * cc) / d, a.y as f64 + (bx * cc - cx * bb) / d)
}

// ---- The board. ----

/// A rounded rectangle with a round cutout; on the top side a straight and an arc track, a via, a
/// rectangular, a round and an oval pad and a filled zone; a silkscreen text.
const BOARD: &str = r#"(kicad_pcb (version 20240108) (generator "pcbnew") (generator_version "8.0")
  (general (thickness 1.6))
  (paper "A4")
  (layers
    (0 "F.Cu" signal)
    (31 "B.Cu" signal)
    (37 "F.SilkS" user "F.Silkscreen")
    (44 "Edge.Cuts" user))
  (net 0 "")
  (net 1 "N1")
  (footprint "t:pads" (layer "F.Cu") (at 15 20)
    (pad "1" smd rect (at 0 0) (size 2 1) (layers "F.Cu") (net 1 "N1"))
    (pad "2" smd circle (at 3 0) (size 1.5 1.5) (layers "F.Cu") (net 1 "N1"))
    (pad "3" smd oval (at 6 0) (size 2 1) (layers "F.Cu") (net 1 "N1")))
  (gr_line (start 3 0) (end 37 0) (stroke (width 0.1) (type solid)) (layer "Edge.Cuts"))
  (gr_arc (start 37 0) (mid 39.12132 0.87868) (end 40 3) (stroke (width 0.1) (type solid)) (layer "Edge.Cuts"))
  (gr_line (start 40 3) (end 40 27) (stroke (width 0.1) (type solid)) (layer "Edge.Cuts"))
  (gr_arc (start 40 27) (mid 39.12132 29.12132) (end 37 30) (stroke (width 0.1) (type solid)) (layer "Edge.Cuts"))
  (gr_line (start 37 30) (end 3 30) (stroke (width 0.1) (type solid)) (layer "Edge.Cuts"))
  (gr_arc (start 3 30) (mid 0.87868 29.12132) (end 0 27) (stroke (width 0.1) (type solid)) (layer "Edge.Cuts"))
  (gr_line (start 0 27) (end 0 3) (stroke (width 0.1) (type solid)) (layer "Edge.Cuts"))
  (gr_arc (start 0 3) (mid 0.87868 0.87868) (end 3 0) (stroke (width 0.1) (type solid)) (layer "Edge.Cuts"))
  (gr_circle (center 32 8) (end 34 8) (stroke (width 0.1) (type solid)) (fill none) (layer "Edge.Cuts"))
  (gr_text "Rev ^A µ" (at 20 5) (layer "F.SilkS") (effects (font (size 1 1) (thickness 0.15))))
  (segment (start 10 10) (end 20 10) (width 0.25) (layer "F.Cu") (net 1))
  (arc (start 20 10) (mid 23.535534 11.464466) (end 25 15) (width 0.25) (layer "F.Cu") (net 1))
  (via (at 10 10) (size 0.6) (drill 0.3) (layers "F.Cu" "B.Cu") (net 1))
  (zone (net 1) (net_name "N1") (layer "F.Cu") (hatch edge 0.5)
    (connect_pads (clearance 0.2)) (min_thickness 0.2) (fill yes (thermal_gap 0.3) (thermal_bridge_width 0.3))
    (polygon (pts (xy 2 22) (xy 12 22) (xy 12 28) (xy 2 28)))
    (filled_polygon (layer "F.Cu") (pts (xy 2 22) (xy 12 22) (xy 12 28) (xy 2 28))))
)
"#;

fn made() -> Snapshot {
    load(BOARD)
}

fn load(text: &str) -> Snapshot {
    let path = std::env::temp_dir().join(format!("ticad-dxf-{}-{:?}.kicad_pcb", std::process::id(), std::thread::current().id()));
    std::fs::write(&path, text).unwrap();
    let loaded = ticad_model::load(&path);
    std::fs::remove_file(&path).unwrap();
    Snapshot::new(Arc::new(loaded.unwrap().0), "made")
}

const LAYERS: [LayerId; 3] = [LayerId::F_CU, LayerId::F_SILKS, LayerId::EDGE_CUTS];

/// One multi-layer file from the `plot` output generator, with `extra` text settings.
fn generate(snapshot: &Snapshot, extra: &[(&str, &str)], map: &[&str]) -> Result<Vec<u8>, String> {
    let mut registry = Registry::new();
    ticad_plot::register(&mut registry).unwrap();
    let mut settings = Settings::new();
    let list = |items: Vec<String>| toml::Value::Array(items.into_iter().map(toml::Value::String).collect());
    settings.set("format", toml::Value::String("dxf".into()));
    settings.set("layers", list(LAYERS.iter().map(|l| l.name()).collect()));
    settings.set("multi_page", toml::Value::Boolean(true));
    for &(key, value) in extra {
        settings.set(key, toml::Value::String(value.into()));
    }
    if !map.is_empty() {
        settings.set("layer_map", list(map.iter().map(|&s| s.to_owned()).collect()));
    }
    let defs = [OutputDef { generator: "plot".into(), settings, name: None }];
    let mut files = run_outputs(snapshot, &registry, &defs, None).map_err(|e| e.to_string())?;
    assert_eq!(files.len(), 1);
    assert_eq!(files[0].name, "made.dxf");
    Ok(files.remove(0).bytes)
}

fn near(a: (f64, f64), b: (f64, f64)) -> bool {
    (a.0 - b.0).abs() < 1e-6 && (a.1 - b.1).abs() < 1e-6
}

fn bulges(path: &[((f64, f64), f64)]) -> Vec<f64> {
    path.iter().map(|v| v.1).collect()
}

fn has_vertices(path: &[((f64, f64), f64)], want: &[(f64, f64)]) -> bool {
    path.len() == want.len() && want.iter().all(|&w| path.iter().any(|v| near(v.0, w)))
}

fn counts<'a>(list: &[(&'a str, usize)]) -> BTreeMap<&'a str, usize> {
    list.iter().copied().collect()
}

/// Red top copper, everything else black.
struct RedTop;

impl PlotAppearance for RedTop {
    fn draw_order(&self) -> Vec<LayerId> {
        Vec::new()
    }
    fn shows_layer(&self, _: LayerId) -> bool {
        true
    }
    fn color_of(&self, layer: LayerId) -> [u8; 4] {
        if layer == LayerId::F_CU {
            [200, 40, 30, 255]
        } else {
            [0, 0, 0, 255]
        }
    }
    fn classes(&self) -> ClassTable {
        ClassTable::default()
    }
}

// req: REQ_OUT_051
#[test]
fn req_out_051_dxf_layer_mapping_units_outline_or_filled_and_polygon_mode() {
    let snapshot = made();
    let board_outline = chain(&snapshot.board).bodies;
    assert_eq!((board_outline.len(), board_outline[0].holes.len()), (1, 1));

    // Layer mapping: the board's names by default, the user's names and colours when mapped.
    let plain = Dxf::read(&generate(&snapshot, &[], &[]).unwrap());
    let default_layers: BTreeMap<&str, u8> = plain.layers.iter().map(|(n, &c)| (n.as_str(), c)).collect();
    assert_eq!(default_layers, BTreeMap::from([("0", 7), ("Edge.Cuts", 7), ("F.Cu", 7), ("F.Silkscreen", 7)]));
    let mapped = Dxf::read(
        &generate(&snapshot, &[], &["F.Cu=Top Copper:1", "Edge.Cuts=OUTLINE", "F.SilkS=:3"]).unwrap(),
    );
    let layers: BTreeMap<&str, u8> = mapped.layers.iter().map(|(n, &c)| (n.as_str(), c)).collect();
    assert_eq!(layers, BTreeMap::from([("0", 7), ("F.Silkscreen", 3), ("OUTLINE", 7), ("Top Copper", 1)]));
    for (from, to) in [("F.Cu", "Top Copper"), ("F.Silkscreen", "F.Silkscreen"), ("Edge.Cuts", "OUTLINE")] {
        assert_eq!(mapped.kinds(to), plain.kinds(from), "{to}");
    }
    let merged = Dxf::read(&generate(&snapshot, &[], &["F.Cu=ALL:2", "Edge.Cuts=all:5"]).unwrap());
    assert_eq!(merged.layers.get("ALL"), Some(&2));
    assert_eq!(merged.on("ALL").count(), plain.on("F.Cu").count() + plain.on("Edge.Cuts").count());
    let mut coloured = Box::new(DxfPlotter::new(DxfOptions::default()));
    let options = PlotOptions { layers: Some(vec![LayerId::F_CU]), ..PlotOptions::default() };
    plot(&snapshot, &RedTop, &options, &mut *coloured);
    assert_eq!(Dxf::read(&coloured.finish().unwrap()[0]).layers["F.Cu"], 1, "the colour of the appearance");

    // Outline or filled: tracks, the via and the pads only.
    let outline = Dxf::read(&generate(&snapshot, &[("mode", "outline")], &[]).unwrap());
    assert_eq!(plain.kinds("F.Cu"), counts(&[("HATCH", 6), ("LWPOLYLINE", 1)]), "filled is the default");
    assert_eq!(outline.kinds("F.Cu"), counts(&[("CIRCLE", 2), ("LWPOLYLINE", 5)]));
    let circles: Vec<((f64, f64), f64)> =
        outline.on("F.Cu").filter(|e| e.kind == "CIRCLE").map(|e| (e.point(10), e.real(40))).collect();
    assert!(circles.iter().any(|&(c, r)| near(c, (10.0, -10.0)) && r == 0.3), "via: {circles:?}");
    assert!(circles.iter().any(|&(c, r)| near(c, (18.0, -20.0)) && r == 0.75), "round pad: {circles:?}");
    let shapes: Vec<_> = outline.on("F.Cu").filter(|e| e.kind == "LWPOLYLINE").map(Entity::vertices).collect();
    let filled: Vec<_> = plain.on("F.Cu").filter(|e| e.kind == "HATCH").flat_map(Entity::paths).collect();
    assert_eq!(filled.len(), 6);
    let track = [(10.0, -9.875), (20.0, -9.875), (20.0, -10.125), (10.0, -10.125)];
    let rect = [(14.0, -19.5), (16.0, -19.5), (16.0, -20.5), (14.0, -20.5)];
    let oval = [(20.5, -19.5), (21.5, -19.5), (21.5, -20.5), (20.5, -20.5)];
    for set in [&shapes, &filled] {
        for (want, curved) in [(track, true), (rect, false), (oval, true)] {
            let path = set.iter().find(|p| has_vertices(p, &want)).unwrap_or_else(|| panic!("{want:?} in {set:?}"));
            // Round ends are half circles; a rectangle has none.
            assert_eq!(bulges(path).iter().filter(|b| (**b - 1.0).abs() < 1e-9).count(), if curved { 2 } else { 0 });
        }
    }

    // Polygon mode: the zone, whatever the track and pad mode.
    let zone = [(2.0, -22.0), (12.0, -22.0), (12.0, -28.0), (2.0, -28.0)];
    for mode in ["filled", "outline"] {
        let lines = Dxf::read(&generate(&snapshot, &[("mode", mode), ("polygons", "polyline")], &[]).unwrap());
        let hatch = Dxf::read(&generate(&snapshot, &[("mode", mode), ("polygons", "hatch")], &[]).unwrap());
        assert!(lines.on("F.Cu").any(|e| e.kind == "LWPOLYLINE" && has_vertices(&e.vertices(), &zone)));
        assert!(!lines.on("F.Cu").any(|e| e.kind == "HATCH" && has_vertices(&e.paths()[0], &zone)));
        assert!(hatch.on("F.Cu").any(|e| e.kind == "HATCH" && has_vertices(&e.paths()[0], &zone)));
        assert!(!hatch.on("F.Cu").any(|e| e.kind == "LWPOLYLINE" && has_vertices(&e.vertices(), &zone)));
        assert_eq!(lines.entities.len(), hatch.entities.len());
    }

    // Units: the header agrees with the data, and the outline reads back as the board's.
    for (unit, scale) in [("mm", 1.0), ("inch", 25.4)] {
        let dxf = Dxf::read(&generate(&snapshot, &[("units", unit)], &[]).unwrap());
        assert_eq!(dxf.unit(), scale);
        assert_eq!(dxf.kinds("Edge.Cuts"), counts(&[("ARC", 4), ("CIRCLE", 1), ("LINE", 4)]), "arcs stay arcs");
        assert_same_graphics(dxf.graphics("Edge.Cuts"), &snapshot.board, unit);
        assert_same_outline(&dxf.outline("Edge.Cuts"), &board_outline, unit);
        let max: Vec<f64> = dxf.header["$EXTMAX"].iter().map(|t| t.1.parse().unwrap()).collect();
        assert!((max[0] * scale - 40.0).abs() < 0.2, "{max:?}");
        let via = dxf.on("F.Cu").filter(|e| e.kind == "HATCH").flat_map(Entity::paths);
        let via = via.filter(|p| p.len() == 2).collect::<Vec<_>>();
        assert!(via.iter().any(|p| near((p[0].0 .0 * scale, p[0].0 .1 * scale), (9.7, -10.0))), "{via:?}");
        let text = dxf.on("F.Silkscreen").find(|e| e.kind == "TEXT").expect("text stays text");
        assert_eq!(text.text(1), "Rev ^ A \\U+00B5");
        assert!((text.real(40) * scale - 1.0).abs() < 1e-6);
        // Fitted between the two ends of its baseline, which is level.
        assert_eq!((text.text(72), text.real(50)), ("5", 0.0));
        assert!(text.real(11) > text.real(10) && text.real(21) == text.real(20));
    }

    for (extra, map, message) in [
        (("units", "furlong"), "", "unknown DXF unit"),
        (("mode", "sketch"), "", "unknown DXF mode"),
        (("polygons", "none"), "", "unknown DXF polygon mode"),
        (("mode", "filled"), "F.Cu", "bad DXF layer mapping"),
        (("mode", "filled"), "F.Cu=Top:0", "bad DXF layer mapping"),
        (("mode", "filled"), "F.Cu=", "bad DXF layer mapping"),
    ] {
        let map: &[&str] = if map.is_empty() { &[] } else { &[map] };
        let error = generate(&snapshot, &[extra], map).unwrap_err();
        assert!(error.contains(message), "{error}");
    }
}

#[test]
fn dxf_track_arcs_stay_arcs_at_any_width() {
    let mut plotter = Box::new(DxfPlotter::new(DxfOptions {
        fill: ticad_plot::dxf::DxfFill::Outline,
        ..DxfOptions::default()
    }));
    let layer = ticad_plot::PlotLayer { id: LayerId::F_CU, name: "F.Cu".into(), color: [0, 0, 0, 255] };
    plotter.begin_layer(&layer);
    plotter.object(ObjectClass::Track);
    // A quarter circle of radius 2 about the origin, narrower and then wider than twice its radius.
    let mm = |x: f64, y: f64| Point::new((x * 1e6).round() as Nm, (y * 1e6).round() as Nm);
    let (start, mid, end) = (mm(2.0, 0.0), mm(std::f64::consts::SQRT_2, -std::f64::consts::SQRT_2), mm(0.0, -2.0));
    plotter.arc(start, mid, end, 1_000_000);
    plotter.arc(start, mid, end, 6_000_000);
    plotter.end();
    let dxf = Dxf::read(&plotter.finish().unwrap()[0]);
    let paths: Vec<_> = dxf.entities.iter().map(Entity::vertices).collect();
    let quarter = (std::f64::consts::PI / 8.0).tan();
    assert!(has_vertices(&paths[0], &[(2.5, 0.0), (0.0, 2.5), (0.0, 1.5), (1.5, 0.0)]), "{:?}", paths[0]);
    let b = bulges(&paths[0]);
    assert!((b[0] - quarter).abs() < 1e-6 && (b[2] + quarter).abs() < 1e-6 && (b[1] - 1.0).abs() < 1e-9, "{b:?}");
    // Wider than the arc's diameter: the two round ends meet in one point, on both end circles.
    assert_eq!(paths[1].len(), 3);
    let meet = paths[1][2].0;
    for centre in [(2.0, 0.0), (0.0, 2.0)] {
        assert!(((meet.0 - centre.0).hypot(meet.1 - centre.1) - 3.0).abs() < 1e-5, "{meet:?}");
    }
    assert!(meet.0 < 0.0 && meet.1 < 0.0, "opposite the arc: {meet:?}");
}

/// Two custom pads with small round anchors and stroked primitives 0.2 mm wide: a filled polygon
/// at (20, 20) and an unfilled rectangle at (25, 20), both 2 mm by 1 mm about their centre lines.
const CUSTOM_PADS: &str = r#"(kicad_pcb (version 20240108) (generator "pcbnew") (generator_version "8.0")
  (general (thickness 1.6))
  (paper "A4")
  (layers
    (0 "F.Cu" signal)
    (31 "B.Cu" signal)
    (44 "Edge.Cuts" user))
  (net 0 "")
  (footprint "t:custom" (layer "F.Cu") (at 20 20)
    (pad "1" smd custom (at 0 0) (size 0.2 0.2) (layers "F.Cu")
      (options (clearance outline) (anchor circle))
      (primitives (gr_poly (pts (xy -1 -0.5) (xy 1 -0.5) (xy 1 0.5) (xy -1 0.5)) (width 0.2) (fill yes))))
    (pad "2" smd custom (at 5 0) (size 0.2 0.2) (layers "F.Cu")
      (options (clearance outline) (anchor circle))
      (primitives (gr_rect (start -1 -0.5) (end 1 0.5) (width 0.2) (fill none)))))
)
"#;

/// `[min x, min y, max x, max y]` of the vertices of `paths`.
fn extents<'a>(paths: impl IntoIterator<Item = &'a Vec<((f64, f64), f64)>>) -> [f64; 4] {
    paths.into_iter().flatten().fold([f64::MAX, f64::MAX, f64::MIN, f64::MIN], |e, &((x, y), _)| {
        [e[0].min(x), e[1].min(y), e[2].max(x), e[3].max(y)]
    })
}

/// Whether `p` is inside the area a boundary path encloses, its half-circle edges included.
fn covers(path: &[((f64, f64), f64)], p: (f64, f64)) -> bool {
    let mut inside = false;
    for (i, &(a, bulge)) in path.iter().enumerate() {
        let b = path[(i + 1) % path.len()].0;
        if (a.1 > p.1) != (b.1 > p.1) && p.0 < a.0 + (p.1 - a.1) * (b.0 - a.0) / (b.1 - a.1) {
            inside = !inside;
        }
        // A half circle on the edge adds (or, on the other side, removes) its half disc.
        let centre = ((a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0);
        let side = (b.0 - a.0) * (p.1 - a.1) - (b.1 - a.1) * (p.0 - a.0);
        if bulge != 0.0 && (p.0 - centre.0).hypot(p.1 - centre.1) < (b.0 - a.0).hypot(b.1 - a.1) / 2.0 && side * bulge < 0.0 {
            inside = !inside;
        }
    }
    inside
}

#[test]
fn dxf_custom_pad_strokes_widen_the_pad() {
    let snapshot = load(CUSTOM_PADS);
    let same = |a: [f64; 4], b: [f64; 4]| a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-5);
    // Each pad's centre line extents grown by half the stroke width, y up.
    let pads = [[18.9, -20.6, 21.1, -19.4], [23.9, -20.6, 26.1, -19.4]];
    let left = |path: &Vec<((f64, f64), f64)>| path[0].0 .0 < 22.5;

    let filled = Dxf::read(&generate(&snapshot, &[], &[]).unwrap());
    // Each pad's anchor and four edges, and the inside of the filled one only.
    assert_eq!(filled.kinds("F.Cu"), counts(&[("HATCH", 11)]));
    let paths: Vec<_> = filled.on("F.Cu").flat_map(Entity::paths).collect();
    for (i, want) in pads.into_iter().enumerate() {
        let got = extents(paths.iter().filter(|p| left(p) == (i == 0)));
        assert!(same(got, want), "pad {}: {got:?} not {want:?}", i + 1);
    }
    let hatched = |p: (f64, f64)| paths.iter().any(|path| covers(path, p));
    for p in [(20.0, -20.3), (21.05, -20.0), (20.0, -19.45), (26.05, -20.0), (24.05, -20.0), (25.0, -19.55)] {
        assert!(hatched(p), "{p:?} is copper");
    }
    for p in [(21.15, -20.0), (25.0, -20.25), (25.5, -20.0), (26.15, -20.0), (21.09, -19.41)] {
        assert!(!hatched(p), "{p:?} is bare");
    }

    let outline = Dxf::read(&generate(&snapshot, &[("mode", "outline")], &[]).unwrap());
    // Each pad's anchor and outer contour, and the inner one of the unfilled frame.
    assert_eq!(outline.kinds("F.Cu"), counts(&[("LWPOLYLINE", 5)]));
    let paths: Vec<_> = outline.on("F.Cu").map(Entity::vertices).collect();
    for (i, want) in pads.into_iter().enumerate() {
        let got = extents(paths.iter().filter(|p| left(p) == (i == 0)));
        assert!(same(got, want), "pad {}: {got:?} not {want:?}", i + 1);
    }
    let inner = [(24.1, -19.6), (25.9, -19.6), (25.9, -20.4), (24.1, -20.4)];
    assert!(paths.iter().any(|p| has_vertices(p, &inner)), "{paths:?}");
    // The outer corners are rounded about the centre line's.
    for p in paths.iter().filter(|p| p.len() > 4 && extents([*p])[2] - extents([*p])[0] > 1.0) {
        for &((x, y), _) in p {
            let corner = (x - if left(p) { 20.0 } else { 25.0 }).abs() - 1.0;
            let rise = (y + 20.0).abs() - 0.5;
            assert!(corner <= 0.0 || rise <= 0.0 || corner.hypot(rise) < 0.1 + 1e-5, "({x}, {y})");
        }
    }
}

#[test]
fn dxf_outline_round_trips_on_corpus_boards() {
    if std::env::var_os("TICAD_NO_CORPUS").is_some() {
        return;
    }
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../corpus/boards");
    let mut paths: Vec<PathBuf> = std::fs::read_dir(root)
        .expect("corpus/boards")
        .flat_map(|d| std::fs::read_dir(d.unwrap().path()).unwrap())
        .map(|f| f.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "kicad_pcb"))
        .collect();
    paths.sort();
    let mut checked = 0;
    for path in paths {
        let (board, _) = ticad_model::load(&path).unwrap();
        if chain(&board).bodies.is_empty() {
            continue;
        }
        let snapshot = Snapshot::new(Arc::new(board), "board");
        let mut plotter = Box::new(DxfPlotter::new(DxfOptions::default()));
        let options = PlotOptions { layers: Some(vec![LayerId::EDGE_CUTS]), ..PlotOptions::default() };
        plot(&snapshot, &BoardAppearance, &options, &mut *plotter);
        let dxf = Dxf::read(&plotter.finish().unwrap()[0]);
        let layer = dxf.layers.keys().find(|n| *n != "0").expect("the outline layer");
        assert_same_graphics(dxf.graphics(layer), &snapshot.board, &path.display().to_string());
        checked += 1;
    }
    assert!(checked > 0, "no corpus board with an outline");
}

#[test]
fn dxf_bytes_identical_at_1_and_8_threads() {
    let snapshot = made();
    let at = |threads: usize| {
        let pool = rayon::ThreadPoolBuilder::new().num_threads(threads).build().unwrap();
        pool.install(|| generate(&snapshot, &[], &[]).unwrap())
    };
    assert_eq!(at(1), at(8));
}
