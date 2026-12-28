//! Stencil paste data and step-stencil zones (REQ_OUT_089, REQ_OUT_090, ARCH_OUT_011).

use std::path::PathBuf;
use std::sync::Arc;

use ticad_edit::commands::registry;
use ticad_engine::command::Params;
use ticad_engine::Engine;
use ticad_fab::framework::{Registry, Settings, Snapshot, OutputSink};
use ticad_fab::gerber_read::rasterise;
use ticad_fab::stencil::{stencil, Rings};
use ticad_model::read::from_sexpr;
use ticad_model::{mm_f64, Board, Point};
use ticad_rules::Side;
use ticad_sexpr::parse;

/// Generate the stencil outputs through the generator registry, as `(file name, text)`.
fn generate(b: Board) -> Vec<(String, String)> {
    let registry = Registry::with_defaults();
    let generator = registry.get("stencil").expect("stencil generator registered");
    let snap = Snapshot::new(Arc::new(b), "board".to_string());
    let mut sink = OutputSink::new();
    generator.generate(&snap, &Settings::new(), &mut sink).unwrap();
    sink.into_files().into_iter().map(|f| (f.name, String::from_utf8(f.bytes).unwrap())).collect()
}

fn file<'a>(files: &'a [(String, String)], suffix: &str) -> &'a str {
    &files.iter().find(|(n, _)| n.ends_with(suffix)).unwrap_or_else(|| panic!("no *{suffix} in {files:?}")).1
}

/// The expected opening of one pad, in board mm (y down): a box of half size `(hw, hh)` with
/// corner radius `r`, centred at `(cx, cy)`, turned by `rot` degrees.
struct Expected {
    pad: &'static str,
    cx: f64,
    cy: f64,
    hw: f64,
    hh: f64,
    r: f64,
    rot: f64,
}

impl Expected {
    /// Signed distance in mm to the opening's boundary, negative inside.
    fn distance(&self, x: f64, y: f64) -> f64 {
        let (s, c) = self.rot.to_radians().sin_cos();
        // Undo the pad's rotation (counter-clockwise on screen, so clockwise in y-down numbers).
        let (dx, dy) = (x - self.cx, y - self.cy);
        let (lx, ly) = (dx * c - dy * s, dx * s + dy * c);
        let (qx, qy) = (lx.abs() - (self.hw - self.r), ly.abs() - (self.hh - self.r));
        (qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0)) - self.r
    }
}

const SPAN: f64 = 4.0;
const PX: u32 = 400;

/// Compare a coverage test against the expected shape on a grid around its centre, ignoring
/// pixels within 0.004 mm of the boundary.
fn assert_covers(e: &Expected, what: &str, covered: impl Fn(u32, u32, f64, f64) -> bool) {
    let step = SPAN / PX as f64;
    let mut wrong = 0;
    let mut inside = 0;
    for j in 0..PX {
        for i in 0..PX {
            let x = e.cx - SPAN / 2.0 + (i as f64 + 0.5) * step;
            let y = e.cy - SPAN / 2.0 + (j as f64 + 0.5) * step;
            let d = e.distance(x, y);
            if d.abs() < 0.004 {
                continue;
            }
            inside += (d < 0.0) as u32;
            wrong += (covered(i, j, x, y) != (d < 0.0)) as u32;
        }
    }
    assert!(inside > 100, "pad {}: expected shape is empty", e.pad);
    assert_eq!(wrong, 0, "pad {} {what}: {wrong} pixels differ from the offset pad shape", e.pad);
}

fn in_rings(rings: &Rings, x: f64, y: f64) -> bool {
    let mut inside = false;
    for r in rings {
        for k in 0..r.len() {
            let (a, b) = (r[k], r[(k + 1) % r.len()]);
            let (ax, ay, bx, by) = (a.x as f64 / 1e6, a.y as f64 / 1e6, b.x as f64 / 1e6, b.y as f64 / 1e6);
            if (ay > y) != (by > y) && x < ax + (y - ay) / (by - ay) * (bx - ax) {
                inside = !inside;
            }
        }
    }
    inside
}

const PCB: &str = r#"(kicad_pcb (version 20240108) (generator "pcbnew")
  (setup (pad_to_paste_clearance -0.02))
  (layers (0 "F.Cu" signal) (31 "B.Cu" signal) (37 "F.Mask" user) (39 "F.Paste" user) (38 "B.Paste" user))
  (net 0 "")
  (footprint "lib:A" (layer "F.Cu") (at 0 0) (uuid "fp-1")
    (property "Reference" "U1")
    (pad "board" smd rect (at 0 0) (size 1 2) (layers "F.Cu" "F.Paste"))
    (pad "margin" smd rect (at 5 0) (size 1 2) (layers "F.Cu" "F.Paste") (solder_paste_margin 0.15))
    (pad "ratio" smd circle (at 10 0) (size 1.5 1.5) (layers "F.Cu" "F.Paste") (solder_paste_margin -0.05) (solder_paste_margin_ratio -0.1))
    (pad "oval" smd oval (at 15 0 30) (size 2 1) (layers "F.Cu" "F.Paste") (solder_paste_margin -0.1))
    (pad "round" smd roundrect (at 20 0) (size 2 1) (roundrect_rratio 0.25) (layers "F.Cu" "F.Paste") (solder_paste_margin 0.1))
    (pad "gone" smd rect (at 25 0) (size 1 2) (layers "F.Cu" "F.Paste") (solder_paste_margin -0.5))
    (pad "negative" smd rect (at 30 0) (size 1 2) (layers "F.Cu" "F.Paste") (solder_paste_margin -0.8))
    (pad "bare" smd rect (at 35 0) (size 1 2) (layers "F.Cu"))
  )
  (footprint "lib:B" (layer "F.Cu") (at 0 10) (uuid "fp-2")
    (property "Reference" "U2")
    (solder_paste_margin -0.04)
    (solder_paste_ratio -0.05)
    (pad "footprint" smd rect (at 0 0) (size 1 2) (layers "F.Cu" "F.Paste"))
  )
  (footprint "lib:C" (layer "F.Cu") (at 5 10) (uuid "fp-3")
    (property "Reference" "U3")
    (pad "rule" smd rect (at 0 0) (size 1 2) (layers "F.Cu" "F.Paste"))
  )
)"#;

fn expected(pad: &'static str, cx: f64, cy: f64, hw: f64, hh: f64) -> Expected {
    Expected { pad, cx, cy, hw, hh, r: 0.0, rot: 0.0 }
}

// req: REQ_OUT_089
#[test]
fn req_out_089_stencil_apertures_have_per_pad_expansion_applied() {
    let mut b = from_sexpr(&parse(PCB).unwrap()).unwrap();
    b.custom_rules = r#"
(rule u3_paste
  (condition "A.Component == 'U3'")
  (constraint solder_paste_abs_margin (opt -0.05mm))
  (constraint solder_paste_rel_margin (opt -10%)))
"#
    .to_owned();
    let want = [
        // Board default -0.02.
        expected("board", 0.0, 0.0, 0.48, 0.98),
        expected("margin", 5.0, 0.0, 0.65, 1.15),
        // -0.05 and -10% of 1.5: -0.2 on the radius.
        Expected { r: 0.55, ..expected("ratio", 10.0, 0.0, 0.55, 0.55) },
        Expected { r: 0.4, rot: 30.0, ..expected("oval", 15.0, 0.0, 0.9, 0.4) },
        // Corner radius 0.25 grows with the margin.
        Expected { r: 0.35, ..expected("round", 20.0, 0.0, 1.1, 0.6) },
        // Footprint override: -0.04 and -5% of 1.
        expected("footprint", 0.0, 10.0, 0.41, 0.91),
        // Rule: -0.05 and -10% of 1.
        expected("rule", 5.0, 10.0, 0.35, 0.85),
    ];

    let s = stencil(&b, Side::Top);
    let files = generate(b);
    let gerber = file(&files, "F_Paste.gbr");
    assert_eq!(s.apertures.len(), want.len(), "{:?}", s.apertures);
    for e in &want {
        let a = s.apertures.iter().find(|a| a.number == e.pad).unwrap_or_else(|| panic!("no aperture for {}", e.pad));
        assert_covers(e, "polygons", |_, _, x, y| in_rings(&a.rings, x, y));
        // The rasteriser's window is in Gerber coordinates, which have y up.
        let image = rasterise(gerber, e.cx - SPAN / 2.0, -e.cy - SPAN / 2.0, SPAN, PX, PX);
        assert_covers(e, "Gerber", |i, j, _, _| image[(j * PX + i) as usize] > 127);
    }

    // Zero-area and negative openings are reported, and nothing is drawn for them.
    let empty: Vec<(&str, i64)> = s.empty.iter().map(|e| (e.number.as_str(), e.expansion)).collect();
    assert_eq!(empty, [("gone", mm_f64(-0.5)), ("negative", mm_f64(-0.8))]);
    let report = file(&files, "stencil-report.txt");
    assert!(report.contains("WARNING U1 pad gone: paste expansion -0.5 mm"), "{report}");
    assert!(report.contains("WARNING U1 pad negative: paste expansion -0.8 mm"), "{report}");
    assert!(!report.contains("pad bare"), "a pad with no paste layer is not a fault:\n{report}");
    for x in [25.0, 30.0] {
        let image = rasterise(gerber, x - SPAN / 2.0, -SPAN / 2.0, SPAN, PX, PX);
        assert!(image.iter().all(|&v| v == 0), "pad at {x} must have no opening");
    }
}

#[test]
fn custom_pads_and_paste_graphics_are_exported_as_polygons() {
    let pcb = r#"(kicad_pcb (version 20240108) (generator "pcbnew")
  (layers (0 "F.Cu" signal) (39 "F.Paste" user))
  (net 0 "")
  (footprint "lib:Custom" (layer "F.Cu") (at 0 0) (uuid "fp-c1")
    (property "Reference" "J1")
    (pad "1" smd custom (at 0 0) (size 1 1) (layers "F.Cu" "F.Paste")
      (options (clearance outline) (anchor rect))
      (primitives
        (gr_poly (pts (xy 0 -0.25) (xy 2 -0.25) (xy 2 0.25) (xy 0 0.25)) (width 0) (fill yes))
        (gr_poly (pts (xy 0 0.25) (xy -2 0.25) (xy -2 -0.25) (xy 0 -0.25)) (width 0) (fill yes))
      )
    )
    (pad "2" smd custom (at 0 3) (size 1 1) (layers "F.Cu" "F.Paste")
      (options (clearance outline) (anchor rect))
      (primitives
        (gr_poly (pts (xy 0 -0.25) (xy 0 0.25) (xy 2 0.25) (xy 2 -0.25)) (width 0) (fill yes))
      )
    )
  )
  (gr_rect (start 4 -1) (end 6 1) (stroke (width 0) (type solid)) (fill solid) (layer "F.Paste") (uuid "g-1"))
)"#;
    // The margin is zero, so the primitives reach the polygons as the file winds them.
    let b = from_sexpr(&parse(pcb).unwrap()).unwrap();
    let s = stencil(&b, Side::Top);
    let rings = &s.apertures[0].rings;
    for (x, inside) in [(-1.5, true), (-0.25, true), (0.25, true), (1.5, true), (2.5, false)] {
        assert_eq!(in_rings(rings, x, 0.01), inside, "x = {x}: {rings:?}");
    }
    // A primitive wound against the anchor adds to it: no hole where the two overlap.
    let rings = &s.apertures[1].rings;
    for x in [-0.25, 0.25, 1.5] {
        assert!(in_rings(rings, x, 3.01), "x = {x}: {rings:?}");
    }
    let files = generate(b);
    let (cx, cy, step) = (0.75, 3.0, SPAN / PX as f64);
    let image = rasterise(file(&files, "F_Paste.gbr"), cx - SPAN / 2.0, -cy - SPAN / 2.0, SPAN, PX, PX);
    let wrong = (0..PX * PX)
        .filter(|k| {
            let x = cx - SPAN / 2.0 + ((k % PX) as f64 + 0.5) * step;
            let y = cy - SPAN / 2.0 + ((k / PX) as f64 + 0.5) * step;
            in_rings(rings, x, y) != (image[*k as usize] > 127)
        })
        .count();
    assert_eq!(wrong, 0, "polygons and paste Gerber differ: {rings:?}");
    assert!(in_rings(&s.drawn, 5.0, 0.01), "{:?}", s.drawn);
    assert!(!in_rings(&s.drawn, 7.0, 0.01));
}

struct Scratch(PathBuf);

impl Scratch {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("ticad_stencil_{}_{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Scratch(dir)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn add_area(e: &mut Engine, kind: &str, layers: &str, settings: &str) -> ticad_engine::Reply {
    let p = Params::new().text("kind", kind).text("layers", layers).text("settings", settings);
    registry().invoke(e, "area.add", p)
}

// req: REQ_OUT_090
#[test]
fn req_out_090_step_stencil_zone_defined_saved_and_output() {
    let dir = Scratch::new("step");
    let path = dir.0.join("step.kicad_pcb");
    std::fs::write(&path, PCB).unwrap();
    let mut e = Engine::new();
    e.open(&path).unwrap();

    for bad in ["1,1 5,5", "1,1 5,5 thickness=0", "1,1 5,5 thickness=x", "1,1 5,5 thickness=0.1 keep=routing"] {
        assert!(add_area(&mut e, "stencil", "F.Paste", bad).is_error, "{bad} must be refused");
    }
    assert!(add_area(&mut e, "stencil", "F.SilkS", "1,1 5,5 thickness=0.1").is_error);

    let r = add_area(&mut e, "stencil", "F.Paste", "1,1 9,6 name=Fine_pitch thickness=0.08");
    assert!(!r.is_error, "{}", r.text);
    let zones = e.board().unwrap().step_stencil_zones();
    assert_eq!(zones.len(), 1);
    assert_eq!(zones[0].1, mm_f64(0.08));
    let uuid = zones[0].0.uuid.clone();

    // Saved: the zone stays a rule area (never copper to KiCad) with its thickness.
    e.save(None).unwrap();
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(text.contains("stencil_step") && text.contains("(keepout"), "{text}");
    let b = ticad_model::load(&path).unwrap().0;
    let zones = b.step_stencil_zones();
    assert_eq!(zones.len(), 1);
    assert_eq!((zones[0].0.uuid.as_str(), zones[0].0.name.as_str(), zones[0].1), (uuid.as_str(), "Fine_pitch", mm_f64(0.08)));

    // Output: the step layer and the report.
    let files = generate(b);
    let gerber = file(&files, "F_Stencil_Step.gbr");
    assert!(gerber.contains("%TF.FileFunction,Other,StencilStep,Top*%"), "{gerber}");
    let image = rasterise(gerber, 0.0, -10.0, 10.0, 100, 100);
    let at = |p: Point| image[(p.y * 100 + p.x) as usize] > 127;
    // Pixels are 0.1 mm, row 0 at board y = 0.
    assert!(at(Point::new(50, 35)), "inside the zone");
    assert!(!at(Point::new(95, 35)) && !at(Point::new(50, 80)), "outside the zone");
    assert!(!files.iter().any(|(n, _)| n.ends_with("B_Stencil_Step.gbr")));
    let report = file(&files, "stencil-report.txt");
    assert!(report.contains("Fine_pitch: thickness 0.08 mm, 8 x 5 mm"), "{report}");

    // A duplicate on the other side keeps the thickness and goes to the bottom step layer.
    e.duplicate_zone(std::slice::from_ref(&uuid), &["B.Paste".to_string()], None).unwrap();
    let files = generate(e.board().unwrap().clone());
    assert!(file(&files, "B_Stencil_Step.gbr").contains("StencilStep,Bot"));
    assert_eq!(stencil(e.board().unwrap(), Side::Bottom).steps[0].thickness, mm_f64(0.08));
    e.undo().unwrap();

    // One undo step removes the zone and its thickness; redo brings both back.
    e.undo().unwrap();
    assert!(e.board().unwrap().step_stencil_zones().is_empty());
    e.redo().unwrap();
    assert_eq!(e.board().unwrap().step_stencil_zones().len(), 1);
}

// req: REQ_OUT_090
#[test]
fn step_stencil_thickness_follows_every_copy_of_a_zone() {
    let mut e = Engine::new();
    let dir = Scratch::new("copies");
    let path = dir.0.join("copies.kicad_pcb");
    std::fs::write(&path, PCB).unwrap();
    e.open(&path).unwrap();
    let r = add_area(&mut e, "stencil", "F.Paste", "1,1 3,3 thickness=0.08");
    assert!(!r.is_error, "{}", r.text);
    let uuid = e.board().unwrap().step_stencil_zones()[0].0.uuid.clone();
    let thicknesses = |e: &Engine| -> Vec<i64> {
        e.board().unwrap().step_stencil_zones().iter().map(|z| z.1).collect()
    };

    let run = |e: &mut Engine, name: &str, p: Params| {
        let r = registry().invoke(e, name, p);
        assert!(!r.is_error, "{name}: {}", r.text);
    };
    run(&mut e, "edit.duplicate", Params::new().text("items", &uuid));
    assert_eq!(thicknesses(&e), [mm_f64(0.08); 2]);
    e.undo().unwrap();

    let snap = e.snapshot().unwrap();
    let array = ticad_engine::duplicate::duplicate(&snap, std::slice::from_ref(&uuid), Point::new(mm_f64(5.0), 0)).unwrap();
    e.apply(array).unwrap();
    assert_eq!(thicknesses(&e), [mm_f64(0.08); 2]);
    e.undo().unwrap();

    let text = ticad_engine::clipboard::copy(&e.snapshot().unwrap(), std::slice::from_ref(&uuid));
    run(&mut e, "edit.paste", Params::new().text("text", &text));
    assert_eq!(thicknesses(&e), [mm_f64(0.08); 2]);
}

// req: REQ_OUT_090
#[test]
fn a_hole_in_one_step_zone_does_not_erase_another() {
    let square = |x0: f64, y0: f64, x1: f64, y1: f64| {
        format!("(polygon (pts (xy {x0} {y0}) (xy {x1} {y0}) (xy {x1} {y1}) (xy {x0} {y1})))")
    };
    let zone = |uuid: &str, rings: String| {
        format!(
            r#"(zone (net 0) (net_name "") (layer "F.Paste") (uuid "{uuid}") (hatch edge 0.5)
                 (keepout (tracks allowed) (vias allowed) (pads allowed) (copperpour allowed) (footprints allowed)) {rings})"#
        )
    };
    // The smaller zone's hole lies over the larger zone.
    let pcb = format!(
        r#"(kicad_pcb (version 20240108) (generator "pcbnew") (layers (0 "F.Cu" signal) (39 "F.Paste" user)) (net 0 "")
             {} {})"#,
        zone("big", square(0.0, 0.0, 6.0, 6.0)),
        zone("ring", square(4.0, 1.0, 9.0, 5.0) + &square(5.0, 2.0, 7.0, 4.0)),
    );
    let mut b = from_sexpr(&parse(&pcb).unwrap()).unwrap();
    for z in b.zones.iter_mut() {
        z.keepout.as_mut().unwrap().stencil = Some(mm_f64(0.1));
    }
    assert_eq!(b.step_stencil_zones()[1].0.outline.len(), 2, "the ring zone has a hole");
    let files = generate(b);
    let image = rasterise(file(&files, "F_Stencil_Step.gbr"), 0.0, -10.0, 10.0, 100, 100);
    // 0.1 mm pixels, row 0 at board y = 0.
    let at = |x: usize, y: usize| image[y * 100 + x] > 127;
    assert!(at(55, 30), "covered by the big zone although inside the ring zone's hole");
    assert!(!at(65, 30), "inside the hole, outside the big zone");
    assert!(at(80, 30) && at(20, 30));
    let report = file(&files, "stencil-report.txt");
    assert!(report.contains("WARNING zones big and ring overlap"), "{report}");
}

#[test]
fn stroked_paste_graphics_merge_whatever_their_winding() {
    let pcb = r#"(kicad_pcb (version 20240108) (generator "pcbnew") (layers (0 "F.Cu" signal) (39 "F.Paste" user)) (net 0 "")
  (gr_poly (pts (xy 0 0) (xy 2 0) (xy 2 2) (xy 0 2)) (stroke (width 0.2) (type solid)) (fill solid) (layer "F.Paste") (uuid "cw"))
  (gr_poly (pts (xy 5 0) (xy 5 2) (xy 7 2) (xy 7 0)) (stroke (width 0.2) (type solid)) (fill solid) (layer "F.Paste") (uuid "ccw"))
  (gr_circle (center 12 1) (end 13 1) (stroke (width 0.2) (type solid)) (fill none) (layer "F.Paste") (uuid "ring"))
)"#;
    let s = stencil(&from_sexpr(&parse(pcb).unwrap()).unwrap(), Side::Top);
    // Centre, on the outline and just outside it, for each polygon.
    for x in [0.0, 5.0] {
        for (dx, inside) in [(1.0, true), (0.01, true), (-0.05, true), (-0.15, false)] {
            assert_eq!(in_rings(&s.drawn, x + dx, 1.01), inside, "x = {}: {:?}", x + dx, s.drawn);
        }
    }
    assert!(in_rings(&s.drawn, 13.0, 1.01), "the circle's stroke");
    assert!(!in_rings(&s.drawn, 12.0, 1.01), "the circle is not filled");
}
