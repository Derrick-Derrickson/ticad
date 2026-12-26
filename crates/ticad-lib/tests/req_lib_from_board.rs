//! T3.090: a library from a board's footprints (REQ_LIB_078, ARCH_LIB_001).

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use ticad_core::session::Session;
use ticad_lib::harvest::{harvest, normalise, ClashPolicy, HarvestReport};
use ticad_lib::{Library, PrettyLibrary};
use ticad_model::{Footprint, GraphicGeom, LayerId, PadShape, Point, Shape};

struct Temp(PathBuf);

impl Temp {
    fn new(tag: &str) -> Temp {
        let dir = std::env::temp_dir().join(format!("ticad_t3090_{tag}_{}", std::process::id()));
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

/// A two-pad part as KiCad places it at `angle`, on the front or (mirrored in y) on the back.
fn part(reference: &str, lib_id: &str, back: bool, angle: f64, width: f64) -> String {
    let side = if back { "B" } else { "F" };
    let s = if back { -1.0 } else { 1.0 };
    let pad_angle = angle + s * 90.0;
    let text_angle = if back { angle + 180.0 } else { angle };
    let mirror = if back { " (justify mirror)" } else { "" };
    // KiCad swaps the ends of an arc when it mirrors it.
    let (start, end) = if back { (1.0, -1.0) } else { (-1.0, 1.0) };
    let (p, q) = (0.3 * s, -1.5 * s);
    format!(
        r#"  (footprint "{lib_id}" (layer "{side}.Cu") (uuid "{reference}-fp") (at 50 40 {angle})
    (descr "a part") (path "/sym-{reference}") (sheetname "/") (sheetfile "a.kicad_sch")
    (property "Reference" "{reference}" (at 0 {q} {text_angle}) (layer "{side}.SilkS") (uuid "{reference}-r") (effects (font (size 1 1) (thickness 0.15)){mirror}))
    (property "Value" "value-of-{reference}" (at 0 {p} {text_angle}) (layer "{side}.Fab") (uuid "{reference}-v") (effects (font (size 1 1) (thickness 0.15)){mirror}))
    (property "MPN" "mpn-{reference}" (at 0 0 {text_angle}) (layer "{side}.Fab") (hide yes) (uuid "{reference}-m"))
    (attr smd dnp)
    (fp_line (start -1.5 {q}) (end 1.5 {q}) (stroke (width 0.12) (type solid)) (layer "{side}.SilkS") (uuid "{reference}-l"))
    (fp_arc (start {start} {p}) (mid 0 {q}) (end {end} {p}) (stroke (width 0.12) (type solid)) (layer "{side}.Fab") (uuid "{reference}-a"))
    (pad "1" smd rect (at -0.8 {p} {angle}) (size {width} 0.95) (layers "{side}.Cu" "{side}.Paste" "{side}.Mask") (net 1 "N-{reference}") (pinfunction "A") (pintype "passive") (uuid "{reference}-1"))
    (pad "2" smd roundrect (at 0.8 0 {pad_angle}) (size 0.9 0.5) (layers "{side}.Cu" "{side}.Mask") (roundrect_rratio 0.25) (chamfer_ratio 0.2) (chamfer {chamfer}) (uuid "{reference}-2"))
    (pad "3" smd custom (at 0 {p} {angle}) (size 0.3 0.3) (layers "{side}.Cu") (options (clearance outline) (anchor rect))
      (primitives (gr_poly (pts (xy 0 0) (xy 0.5 {p}) (xy 0.5 0)) (width 0.1) (fill yes))) (uuid "{reference}-3"))
    (model "${{KICAD8_3DMODEL_DIR}}/part.step" (offset (xyz 0 1 0)) (scale (xyz 1 1 1)) (rotate (xyz 0 0 90)))
  )
"#,
        chamfer = if back { "bottom_left" } else { "top_left" },
    )
}

fn board(dir: &Path, footprints: &[String]) -> Session {
    let path = dir.join("board.kicad_pcb");
    let text = format!(
        "(kicad_pcb (version 20241229) (generator \"pcbnew\")\n  (layers (0 \"F.Cu\" signal) (2 \"B.Cu\" signal) (25 \"Edge.Cuts\" user))\n  (net 0 \"\")\n  (net 1 \"N\")\n{})\n",
        footprints.concat()
    );
    std::fs::write(&path, text).unwrap();
    Session::open(&path).unwrap()
}

fn export(s: &Session, only: Option<&[&str]>, dir: &Path, clash: ClashPolicy) -> HarvestReport {
    std::fs::create_dir_all(dir).unwrap();
    let only: Option<BTreeSet<String>> = only.map(|o| o.iter().map(|r| format!("{r}-fp")).collect());
    harvest(s, only.as_ref(), &PrettyLibrary::open(dir), clash).unwrap()
}

fn files(dir: &Path) -> Vec<String> {
    PrettyLibrary::open(dir).list().unwrap()
}

fn name_of<'a>(report: &'a HarvestReport, reference: &str) -> &'a str {
    &report.placed.iter().find(|p| p.reference == reference).unwrap_or_else(|| panic!("{reference} not in {report:?}")).name
}

// req: REQ_LIB_078
#[test]
fn req_lib_078_all_footprints_exported_once_each() {
    let tmp = Temp::new("all");
    let s = board(
        &tmp.0,
        &[
            part("R1", "A:Part", false, 0.0, 0.9),
            part("R2", "B:Part", false, 33.0, 0.9),
            part("R3", "A:Part", true, 135.0, 0.9),
            part("R4", "A:Part", false, 90.0, 1.2),
            part("R5", "A:Other", true, 0.0, 0.9),
        ],
    );
    let lib = tmp.0.join("out.pretty");
    let report = export(&s, None, &lib, ClashPolicy::Rename);
    assert!(report.failed.is_empty(), "{report:?}");
    assert_eq!(files(&lib), ["Other", "Part", "Part_2"]);
    for r in ["R1", "R2", "R3"] {
        assert_eq!(name_of(&report, r), "Part", "{r}");
    }
    assert_eq!(name_of(&report, "R4"), "Part_2", "different content under one name is kept");
    assert_eq!(report.renamed.len(), 1, "and reported: {report:?}");
    assert_eq!((report.renamed[0].from.as_str(), report.renamed[0].to.as_str()), ("Part", "Part_2"));
    assert_eq!(report.renamed[0].references, ["R4"]);

    for name in files(&lib) {
        let text = std::fs::read_to_string(lib.join(format!("{name}.kicad_mod"))).unwrap();
        for gone in ["(net ", "pinfunction", "pintype", "(path ", "sheetname", "sheetfile", "value-of-", "mpn-", "dnp", "-fp\""] {
            assert!(!text.contains(gone), "{name} keeps {gone}:\n{text}");
        }
        assert!(text.contains("\"REF**\"") && text.contains("part.step") && text.contains("(version 20241229)"), "{text}");
    }

    // The back-side instance alone gives, exactly, the front-side part in its own frame.
    let back = tmp.0.join("back.pretty");
    export(&s, Some(&["R3"]), &back, ClashPolicy::Rename);
    let fp = PrettyLibrary::open(&back).load("Part").unwrap();
    assert_eq!((fp.layer, fp.pos, fp.angle), (LayerId::F_CU, Point::default(), 0.0));
    let at: Vec<(Point, f64)> = fp.pads.iter().map(|p| (p.pos, p.angle)).collect();
    assert_eq!(at, [(Point::new(-800_000, 300_000), 0.0), (Point::new(800_000, 0), 90.0), (Point::new(0, 300_000), 0.0)]);
    assert!(matches!(fp.pads[1].shape, PadShape::ChamferedRect { corners: 1, .. }), "{:?}", fp.pads[1].shape);
    assert!(fp.pads[0].layers.contains(LayerId::F_CU) && !fp.pads[0].layers.contains(LayerId::B_CU));
    let front = tmp.0.join("front.pretty");
    export(&s, Some(&["R1"]), &front, ClashPolicy::Rename);
    same(&fp, &PrettyLibrary::open(&front).load("Part").unwrap(), "back against front");
    same(&normalise(&s.board.footprints[2]), &normalise(&s.board.footprints[0]), "normalised back against front");
    let text = std::fs::read_to_string(back.join("Part.kicad_mod")).unwrap();
    assert!(!text.contains("mirror") && !text.contains("B."), "{text}");
}

// req: REQ_LIB_078
#[test]
fn req_lib_078_selection_only_and_existing_library() {
    let tmp = Temp::new("sel");
    let s = board(&tmp.0, &[part("R1", "A:Part", false, 0.0, 0.9), part("R2", "A:Other", false, 0.0, 0.9)]);
    let lib = tmp.0.join("have.pretty");
    std::fs::create_dir_all(&lib).unwrap();
    let old = "(footprint \"Part\" (layer \"F.Cu\"))\n";
    let read = |name: &str| std::fs::read_to_string(lib.join(format!("{name}.kicad_mod"))).unwrap();
    std::fs::write(lib.join("Part.kicad_mod"), old).unwrap();
    std::fs::write(lib.join("Keep.kicad_mod"), old).unwrap();

    let r = export(&s, Some(&["R1"]), &lib, ClashPolicy::Skip);
    assert!(r.written.is_empty() && r.skipped == ["Part"], "{r:?}");
    assert_eq!((files(&lib), read("Part")), (vec!["Keep".to_owned(), "Part".to_owned()], old.to_owned()));

    let r = export(&s, Some(&["R1"]), &lib, ClashPolicy::Rename);
    assert_eq!(r.written, ["Part_2"], "{r:?}");
    assert_eq!((files(&lib), read("Part")), (vec!["Keep".to_owned(), "Part".to_owned(), "Part_2".to_owned()], old.to_owned()));
    let again = export(&s, Some(&["R1"]), &lib, ClashPolicy::Rename);
    assert!(again.written.is_empty() && again.unchanged == ["Part_2"], "a second export adds nothing: {again:?}");

    let r = export(&s, Some(&["R1"]), &lib, ClashPolicy::Overwrite);
    assert_eq!(r.written, ["Part"], "{r:?}");
    assert!(read("Part").contains("(pad "));
    assert_eq!(read("Keep"), old);
    assert!(!files(&lib).contains(&"Other".to_owned()), "an unselected footprint is not exported");
}

/// A back-side part's rule area (in board coordinates in the file) and padstack, whose own shape
/// is the board's front, come out as the library has them.
// req: REQ_LIB_078
#[test]
fn req_lib_078_back_side_zone_and_padstack_are_unflipped() {
    let tmp = Temp::new("zone");
    let placed = r#"  (footprint "A:Z" (layer "B.Cu") (uuid "Z1-fp") (at 50 40 90)
    (property "Reference" "Z1" (at 0 0 270) (layer "B.SilkS") (effects (justify mirror)))
    (pad "1" thru_hole circle (at 1 -2 90) (size 2 2) (drill 0.5) (layers "*.Cu") (padstack (mode front_inner_back) (layer "Inner" (shape circle) (size 1.5 1.5)) (layer "B.Cu" (shape rect) (size 1 1.2))) (uuid "z-1"))
    (zone (net 0) (net_name "") (layers "B.Cu") (uuid "z-z") (hatch edge 0.5) (connect_pads (clearance 0)) (min_thickness 0.25)
      (keepout (tracks not_allowed) (vias not_allowed) (pads allowed) (copperpour not_allowed) (footprints allowed))
      (fill (thermal_gap 0.5) (thermal_bridge_width 0.5))
      (polygon (pts (xy 49 40) (xy 49 39) (xy 48 39))))
  )
"#;
    let s = board(&tmp.0, &[placed.to_owned()]);
    let lib = tmp.0.join("out.pretty");
    let report = export(&s, None, &lib, ClashPolicy::Rename);
    assert!(report.failed.is_empty(), "{report:?}");
    let fp = PrettyLibrary::open(&lib).load("Z").unwrap();
    let mm = |x: i64, y: i64| Point::new(x * 1_000_000, y * 1_000_000);
    assert_eq!(fp.zones[0].outline, vec![vec![mm(0, 1), mm(1, 1), mm(1, 2)]]);
    assert!(fp.zones[0].layers.contains(LayerId::F_CU) && !fp.zones[0].layers.contains(LayerId::B_CU));
    let pad = &fp.pads[0];
    assert_eq!((pad.pos, pad.angle, pad.shape.clone(), pad.size), (mm(1, 2), 0.0, PadShape::Rect, (1_000_000, 1_200_000)));
    let back = pad.padstack.layers.iter().find(|(l, _)| *l == LayerId::B_CU).map(|(_, s)| (s.shape.clone(), s.size));
    assert_eq!(back, Some((PadShape::Circle, (2_000_000, 2_000_000))));
    let source = normalise(&s.board.footprints[0]);
    same(&source, &fp, "normalised against reloaded");
    assert_eq!(source.pads[0].padstack.layers, fp.pads[0].padstack.layers);
}

/// One drawing or pad as a tag and its points.
type Piece = (String, Vec<Point>);

fn corners(s: &Shape) -> (&'static str, Vec<Point>) {
    match *s {
        Shape::Segment { a, b } => ("line", vec![a, b]),
        Shape::Arc { start, mid, end } => ("arc", vec![start, mid, end]),
        Shape::Circle { center, radius } => ("circle", vec![center, Point::new(radius, 0)]),
        Shape::Rect { a, b } => ("outline", vec![a, Point::new(b.x, a.y), b, Point::new(a.x, b.y)]),
    }
}

fn drawing(g: &ticad_model::Graphic) -> Option<Piece> {
    let (kind, points) = match &g.geom {
        GraphicGeom::Simple(s) => corners(s),
        GraphicGeom::Poly(p) => ("outline", p.clone()),
        GraphicGeom::Text { .. } => return None,
    };
    Some((format!("{kind} {:?} {} {}", g.layer, g.width, g.filled), points))
}

fn pieces(f: &Footprint) -> Vec<Piece> {
    let mut out: Vec<Piece> = f.graphics.iter().filter_map(drawing).collect();
    for p in &f.pads {
        let shape = match &p.shape {
            PadShape::Custom { prims, .. } => {
                out.extend(prims.iter().filter_map(drawing));
                "custom".to_owned()
            }
            s => format!("{s:?}"),
        };
        let angle = (p.angle * 1000.0).round().rem_euclid(360_000.0);
        let drill = p.drill.as_ref().map(|d| (d.size, d.offset));
        // `*.Cu` stands for the board's copper layers in a placed pad and the library's in a file.
        let through = p.layers.contains(LayerId::F_CU) && p.layers.contains(LayerId::B_CU);
        let layers: Vec<LayerId> = p.layers.iter().filter(|l| !through || !l.is_copper()).collect();
        out.push((format!("pad {} {:?} {shape} {:?} {drill:?} {through} {layers:?} {angle}", p.number, p.kind, p.size), vec![p.pos]));
    }
    for z in &f.zones {
        out.extend(z.outline.iter().map(|r| (format!("zone {:?}", z.layers), r.clone())));
    }
    out
}

/// The two footprints have the same pads, drawings and zones, within the rounding of a rotation.
fn same(a: &Footprint, b: &Footprint, what: &str) {
    let (a, mut b) = (pieces(a), pieces(b));
    assert_eq!(a.len(), b.len(), "{what}: {a:?}\n{b:?}");
    let near = |p: &Point, q: &Point| (p.x - q.x).abs() <= 10 && (p.y - q.y).abs() <= 10;
    for (tag, points) in a {
        let found = b.iter().position(|(t, q)| {
            *t == tag && q.len() == points.len() && points.iter().all(|p| q.iter().any(|x| near(p, x))) && q.iter().all(|x| points.iter().any(|p| near(p, x)))
        });
        let Some(i) = found else { panic!("{what}: no match for {tag} {points:?} in {b:?}") };
        b.remove(i);
    }
}

// req: REQ_LIB_078
#[test]
fn req_lib_078_exported_footprint_reloads_equal_to_normalised_source() {
    let corpus = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/boards");
    // Boards with many back-side, rotated and custom-pad footprints.
    for (dir, file) in [("multichannel", "multichannel_mixer"), ("openair-max", "One-Air-Max"), ("stickhub", "StickHub"), ("tiny_tapeout", "tinytapeout-demo"), ("pic_programmer", "pic_programmer")] {
        let tmp = Temp::new(file);
        for ext in ["kicad_pcb", "kicad_pro"] {
            let name = format!("{file}.{ext}");
            if let Ok(bytes) = std::fs::read(corpus.join(dir).join(&name)) {
                std::fs::write(tmp.0.join(&name), bytes).unwrap();
            }
        }
        let s = Session::open(tmp.0.join(format!("{file}.kicad_pcb"))).unwrap();
        let lib = tmp.0.join("out.pretty");
        let report = export(&s, None, &lib, ClashPolicy::Rename);
        assert!(report.failed.is_empty(), "{file}: {:?}", report.failed);
        assert_eq!(report.placed.len(), s.board.footprints.len(), "{file}");
        assert_eq!(files(&lib).len(), report.written.len(), "{file}: one file per distinct footprint");
        assert!(report.written.len() < report.placed.len(), "{file}: repeated footprints are written once");
        let out = PrettyLibrary::open(&lib);
        let mut loaded = std::collections::HashMap::new();
        for (fp, placed) in s.board.footprints.iter().zip(&report.placed) {
            let back = loaded.entry(placed.name.clone()).or_insert_with(|| out.load(&placed.name).unwrap());
            let source = normalise(fp);
            same(&source, back, &format!("{file} {} as {}", fp.reference, placed.name));
            assert_eq!(back.attrs, source.attrs, "{file} {}", fp.reference);
            assert_eq!(back.reference, "REF**");
        }
    }
}
