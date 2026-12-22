//! PADS ASCII decal and Allegro ASCII symbol library readers (T3.103, REQ_LIB_082). The PADS fixtures
//! are real-format decal libraries (see the PADS section); the Allegro fixtures are written for these tests.

use std::path::{Path, PathBuf};

use ticad_interop::lib_allegro::{AllegroLibrary, EntryStatus, parse_export};
use ticad_interop::lib_pads::{PadsLibrary, decal_to_kicad_mod, parse_decals};
use ticad_interop::loss::LossKind;
use ticad_lib::{LibError, Library};
use ticad_model::{GraphicGeom, LayerId, PadKind, PadShape, Point, Shape};

/// A temporary directory removed when dropped.
struct TmpDir(PathBuf);

impl Drop for TmpDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn tmp_dir(tag: &str) -> TmpDir {
    let d = std::env::temp_dir().join(format!("ticad-padsallegro-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    TmpDir(d)
}

fn nm(mm: f64) -> i64 {
    (mm * 1e6).round() as i64
}

fn close(a: Point, x_mm: f64, y_mm: f64) -> bool {
    (a.x - nm(x_mm)).abs() <= 2 && (a.y - nm(y_mm)).abs() <= 2
}


// ---------------------------------------------------------------------------------------------
// PADS
// ---------------------------------------------------------------------------------------------
//
// Fixture provenance: `fixtures/pads/lcore2_decals_v9.d` holds the 0402, 0603, SOLDERPAD and HOLE2
// decals copied verbatim from `LCORE_2.asc` in KiCad's PADS importer test data (CERN-OHL-W-2.0),
// under a library header; they are real PADS output, with pad stacks on levels -2, -1 and 0, the
// font line of version 9 and lengths in basic units. `fixtures/pads/v9_through_hole_mils.d` is
// written in the same record layout for what that design lacks: through-hole stacks with drills,
// fingers, a slot, arcs and free text.

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/pads").join(name)
}

/// A copy of a fixture in `dir` (the corpus and fixtures are never written to).
fn copy_fixture(dir: &Path, name: &str) -> PathBuf {
    let p = dir.join(name);
    std::fs::copy(fixture(name), &p).unwrap();
    p
}

/// Millimetres in `v` PADS basic units.
fn bu(v: f64) -> f64 {
    v * 0.0254 / 38100.0
}

fn field<'a>(fp: &'a ticad_model::Footprint, name: &str) -> &'a ticad_model::Field {
    fp.fields.iter().find(|f| f.name == name).unwrap_or_else(|| panic!("no field {name}: {:?}", fp.fields))
}

fn segments(fp: &ticad_model::Footprint) -> Vec<(LayerId, i64, Point, Point)> {
    fp.graphics
        .iter()
        .filter_map(|g| match &g.geom {
            GraphicGeom::Simple(Shape::Segment { a, b }) => Some((g.layer, g.width, *a, *b)),
            _ => None,
        })
        .collect()
}

fn arcs(fp: &ticad_model::Footprint) -> Vec<(Point, Point, Point)> {
    fp.graphics
        .iter()
        .filter_map(|g| match &g.geom {
            GraphicGeom::Simple(Shape::Arc { start, mid, end }) => Some((*start, *mid, *end)),
            _ => None,
        })
        .collect()
}

// req: REQ_LIB_082
#[test]
fn req_lib_082_pads_decal_library_listed_and_loaded() {
    let tmp = tmp_dir("pads-listed");
    let path = copy_fixture(&tmp.0, "lcore2_decals_v9.d");
    let before = std::fs::read(&path).unwrap();

    // A library table entry of type pads, as KiCad's fp-lib-table writes it.
    let table = ticad_sexpr::parse(&format!(
        "(fp_lib_table (lib (name \"pads_test\") (type \"PADS\") (uri \"{}\") (options \"\") (descr \"\")))",
        path.display()
    ))
    .unwrap();
    let entry = table.children("lib").next().unwrap();
    let lib = PadsLibrary::from_table_entry(entry.child_str("type").unwrap(), entry.child_str("uri").unwrap()).unwrap();
    assert!(PadsLibrary::from_table_entry("kicad", "x").is_err());

    assert!(lib.is_read_only());
    assert_eq!(lib.list().unwrap(), vec!["0402", "0603", "HOLE2", "SOLDERPAD"]);
    let fp = lib.load("0603").unwrap();
    assert_eq!(fp.lib_id, "0603");
    assert_eq!(fp.pads.len(), 2);
    assert_eq!(fp.reference, "REF**");
    assert_eq!(fp.value, "0603");
    assert!(matches!(lib.load("nope"), Err(LibError::NotFound(_))));

    // Read-only: save and delete refuse and the file is untouched.
    assert!(matches!(lib.save("0603", &fp), Err(LibError::ReadOnly(_))));
    assert!(matches!(lib.delete("0603"), Err(LibError::ReadOnly(_))));
    assert_eq!(std::fs::read(&path).unwrap(), before);

    // In place: an edit of the file shows on the next call, with no conversion step.
    let text = String::from_utf8(before).unwrap();
    std::fs::write(&path, text.replace("SOLDERPAD        I", "SOLDERPAD2       I")).unwrap();
    assert_eq!(lib.list().unwrap(), vec!["0402", "0603", "HOLE2", "SOLDERPAD2"]);
    assert_eq!(std::fs::read_dir(&tmp.0).unwrap().count(), 1);

    // The real decals read as real decals: nothing of them is unknown or dropped but the labels
    // of no counterpart and the hole with no copper size.
    for name in ["0402", "0603", "SOLDERPAD2"] {
        let (_, log) = lib.load_with_loss(name).unwrap();
        assert!(log.is_empty(), "{name}: {}", log.to_text());
    }
}

#[test]
fn pads_units_and_rotations_match_fixture() {
    let tmp = tmp_dir("pads-geometry");
    let lib = PadsLibrary::open(copy_fixture(&tmp.0, "lcore2_decals_v9.d"));

    // 0402 (written with unit M, in basic units): -2 is the top copper, so the pads are SMD on
    // F.Cu; the -1 and 0 lines of size 0 add no copper. Terminals are without a pin name: 1 and 2.
    let r = lib.load("0402").unwrap();
    assert_eq!(r.pads.len(), 2);
    let (p1, p2) = (&r.pads[0], &r.pads[1]);
    assert_eq!((p1.number.as_str(), p2.number.as_str()), ("1", "2"));
    assert_eq!(p1.kind, PadKind::Smd);
    assert_eq!(p1.shape, PadShape::Rect);
    assert!(close(p1.pos, -bu(675000.0), 0.0) && close(p2.pos, bu(675000.0), 0.0), "{:?} {:?}", p1.pos, p2.pos);
    assert_eq!(p1.size, (nm(0.55), nm(0.55)));
    assert!(p1.angle.abs() < 1e-9 && p1.drill.is_none());
    assert!(p1.layers.contains(LayerId::F_CU) && p1.layers.contains(LayerId::F_MASK) && p1.layers.contains(LayerId::F_PASTE));
    assert!(!p1.layers.contains(LayerId::B_CU));
    // Two open lines of 0.1016 mm on the silkscreen (level 0), Y up in the file and down here.
    let segs = segments(&r);
    assert_eq!(segs.len(), 2);
    assert!(segs.iter().all(|s| s.0 == LayerId::F_SILKS && s.1 == nm(0.1016)));
    assert!(close(segs[0].2, bu(-211500.0), -bu(375000.0)) && close(segs[0].3, bu(216000.0), -bu(375000.0)), "{segs:?}");
    // The labels of the decal: Ref.Des. and Part Type, with the font line of version 9 between
    // the attribute line and the name.
    let rf = field(&r, "Reference");
    assert!(close(rf.position, bu(-1605000.0), bu(375000.0)), "{:?}", rf.position);
    assert_eq!(rf.size, (nm(1.2), nm(1.2)));
    assert_eq!(rf.style.thickness, nm(0.1));
    let vf = field(&r, "Value");
    assert!(close(vf.position, bu(-1545000.0), bu(240000.0)), "{:?}", vf.position);
    assert_eq!(vf.layer, LayerId::F_FAB);

    // 0603 (unit I): a rectangular finger 0.609 mm high and 0.889 mm long, no rotation; the
    // outline is five points with the first repeated, so four sides.
    let d = lib.load("0603").unwrap();
    let (a, b) = (&d.pads[0], &d.pads[1]);
    // The terminals are `T0 -914400 0 -914400` and `T0 914400 0 914400`: x 0, y -0.6096 mm (below, Y up) and +0.6096.
    assert!(close(a.pos, 0.0, 0.6096) && close(b.pos, 0.0, -0.6096), "{:?} {:?}", a.pos, b.pos);
    assert_eq!(a.size, (nm(0.889), nm(0.6096)));
    assert_eq!(a.shape, PadShape::Rect);
    assert_eq!(segments(&d).len(), 4);
    assert!(close(field(&d, "Reference").position, 0.7366, -0.4572));
    assert!(close(field(&d, "Value").position, 0.7366, 1.0668));

    // SOLDERPAD: the finger orientation is 90 (the first value of `RF 90.000 2286000 0`), the
    // length 2286000 and the offset 0; the pad is 1.524 long and 0.762 high, turned 90 degrees.
    let s = lib.load("SOLDERPAD").unwrap();
    assert_eq!(s.pads.len(), 1);
    assert_eq!(s.pads[0].size, (nm(1.524), nm(0.762)));
    assert!((s.pads[0].angle - 90.0).abs() < 1e-9, "{}", s.pads[0].angle);
    assert!(close(s.pads[0].pos, 0.0, 0.0));
    let sides = segments(&s);
    assert_eq!(sides.len(), 4, "a closed piece of five points, the first repeated");
    assert!(sides.iter().all(|g| g.1 == nm(0.127)));
    // The labels are centred: no justification beyond the centre.
    assert!(close(field(&s, "Value").position, bu(4050000.0), bu(1275000.0)));

    // HOLE2: a stack of one hole (`-2 0 R 3000000 N`): size 0 with a drill of 2 mm that is not
    // plated is an unplated hole.
    let (h, log) = lib.load_with_loss("HOLE2").unwrap();
    assert_eq!(h.pads.len(), 1);
    assert_eq!(h.pads[0].kind, PadKind::NpThruHole);
    assert_eq!(h.pads[0].shape, PadShape::Circle);
    assert_eq!(h.pads[0].drill.as_ref().unwrap().size, (nm(2.0), nm(2.0)));
    assert_eq!(h.pads[0].size, (nm(2.0), nm(2.0)));
    assert_eq!(log.len(), 1, "{}", log.to_text());
    assert!(log.entries()[0].reason.contains("no copper size"));
}

#[test]
fn pads_through_hole_decals_drill_plating_and_fingers() {
    let tmp = tmp_dir("pads-thru");
    let lib = PadsLibrary::open(copy_fixture(&tmp.0, "v9_through_hole_mils.d"));
    assert_eq!(lib.list().unwrap(), vec!["BOTTOM", "HDR2", "JACK", "LOSSY"]);

    // HDR2 (mils): pin 1 has its own stack (`-2 60 S 0 32 P`: corner 0, drill 32, plated), pin
    // 2 falls back to the default stack (`-2 60 R 32 P`).
    let h = lib.load("HDR2").unwrap();
    assert_eq!(h.pads.len(), 2);
    let (a, b) = (&h.pads[0], &h.pads[1]);
    assert_eq!(a.kind, PadKind::ThruHole);
    assert_eq!(a.shape, PadShape::Rect);
    assert_eq!(a.size, (nm(1.524), nm(1.524)));
    assert_eq!(a.drill.as_ref().unwrap().size, (nm(0.8128), nm(0.8128)));
    assert!(a.layers.contains(LayerId::F_CU) && a.layers.contains(LayerId::B_CU));
    assert!(close(a.pos, 0.0, 0.0));
    assert_eq!(b.kind, PadKind::ThruHole);
    assert_eq!(b.shape, PadShape::Circle);
    assert_eq!(b.size, (nm(1.524), nm(1.524)));
    assert_eq!(b.drill.as_ref().unwrap().size, (nm(0.8128), nm(0.8128)));
    assert!(close(b.pos, 2.54, 0.0));
    // The labels: Ref.Des. at (0, -80) mil, Part Type at (0, 200) mil; Y flips.
    let rf = field(&h, "Reference");
    assert!(close(rf.position, 0.0, 2.032), "{:?}", rf.position);
    assert_eq!(rf.size, (nm(1.27), nm(1.27)));
    assert!(close(field(&h, "Value").position, 0.0, -5.08));
    // The free text PIN1 at (0, -150) mil turned 90 degrees, on level 26 (silkscreen).
    let (t, tl) = h
        .graphics
        .iter()
        .find_map(|g| match &g.geom {
            GraphicGeom::Text { item, .. } if item.text == "PIN1" => Some((item, g.layer)),
            _ => None,
        })
        .expect("free text");
    assert_eq!((t.text.as_str(), tl), ("PIN1", LayerId::F_SILKS));
    assert!(close(t.at, 0.0, 3.81), "{:?}", t.at);
    assert!((t.angle - 90.0).abs() < 1e-9);
    assert_eq!(t.size.0, nm(1.016));

    // Pieces: `CLOSED 5 10 1 26` has the line style before the level (silkscreen 26), `OPEN 2 8 21`
    // is on the assembly layer 21 (F.Fab).
    let segs = segments(&h);
    let silk: Vec<_> = segs.iter().filter(|s| s.0 == LayerId::F_SILKS && s.1 == nm(0.254)).collect();
    assert_eq!(silk.len(), 5, "four sides of the closed piece and the line before the arc: {segs:?}");
    let fab: Vec<_> = segs.iter().filter(|s| s.0 == LayerId::F_FAB).collect();
    assert_eq!(fab.len(), 1);
    assert!(close(fab[0].2, -1.27, -0.762) && close(fab[0].3, 3.81, -0.762));
    assert_eq!(fab[0].1, nm(0.2032));
    // The open line of the arc piece: from (-60, 40) to the arc start (-60, 100) mil, then the
    // arc (centre (0, 100), radius 60 mil; begin angle 180.0, sweep -90.0 degrees) to (0, 160)
    // mil through 135 degrees.
    let line = segs.iter().find(|s| s.1 == nm(0.254) && close(s.2, -1.524, -1.016)).expect("line before the arc");
    assert!(close(line.3, -1.524, -2.54), "{line:?}");
    let arc = arcs(&h);
    assert_eq!(arc.len(), 1);
    let m = 60.0 * 0.0254 * std::f64::consts::FRAC_1_SQRT_2;
    assert!(close(arc[0].0, -1.524, -2.54), "{:?}", arc[0]);
    assert!(close(arc[0].1, -m, -(100.0 * 0.0254 + m)), "{:?}", arc[0]);
    assert!(close(arc[0].2, 0.0, -4.064), "{:?}", arc[0]);
    // The circle on level 26 is given by the ends of its diameter: (100, -100) and (140, -100) mil.
    let circle = h.graphics.iter().find_map(|g| match &g.geom {
        GraphicGeom::Simple(Shape::Circle { center, radius, .. }) => Some((g.layer, g.width, *center, *radius)),
        _ => None,
    });
    let (cl, cw, cc, cr) = circle.expect("circle");
    assert_eq!((cl, cw, cr), (LayerId::F_SILKS, nm(0.2032), nm(0.508)));
    assert!(close(cc, 3.048, 2.54), "{cc:?}");

    // JACK: pin 1 is an oval finger turned 90 degrees (`OF 90.000 120 20`, drill 40 plated):
    // 120 by 60 mil, its copper shifted 20 mil along the finger from the hole.
    let j = lib.load("JACK").unwrap();
    assert_eq!(j.pads.len(), 3);
    let o = &j.pads[0];
    assert_eq!(o.kind, PadKind::ThruHole);
    assert_eq!(o.shape, PadShape::Oval);
    assert_eq!(o.size, (nm(3.048), nm(1.524)));
    assert!((o.angle - 90.0).abs() < 1e-9);
    assert_eq!(o.drill.as_ref().unwrap().size, (nm(1.016), nm(1.016)));
    assert!(close(o.pos, 0.0, -0.508), "{:?}", o.pos);
    // Pin 2: a rectangular finger with corner 10 mil, drill 40, not plated.
    let r = &j.pads[1];
    assert_eq!(r.kind, PadKind::NpThruHole);
    assert!(matches!(r.shape, PadShape::RoundRect { rratio } if (rratio - 0.2).abs() < 1e-6), "{:?}", r.shape);
    assert_eq!(r.size, (nm(2.54), nm(1.27)));
    assert_eq!(r.drill.as_ref().unwrap().size, (nm(1.016), nm(1.016)));
    assert!(close(r.pos, 5.08, 0.0));
    // Pin 3: the drill and the slot are on the `PAD` line: `PAD 3 1 40 0 80 0` is a 40 mil hole
    // slotted 80 mil long along the X axis.
    let sl = &j.pads[2];
    assert_eq!(sl.kind, PadKind::ThruHole);
    assert_eq!(sl.shape, PadShape::Circle);
    assert_eq!(sl.drill.as_ref().unwrap().size, (nm(2.032), nm(1.016)));

    // A pad that has copper on the bottom only is a bottom SMD pad.
    let bt = lib.load("BOTTOM").unwrap();
    assert_eq!(bt.pads[0].kind, PadKind::Smd);
    assert!(bt.pads[0].layers.contains(LayerId::B_CU) && bt.pads[0].layers.contains(LayerId::B_PASTE));
    assert!(!bt.pads[0].layers.contains(LayerId::F_CU));
    assert_eq!(bt.pads[0].size, (nm(1.2), nm(1.2)));
}

#[test]
fn pads_arcs_start_at_the_first_point_and_sweep_in_tenths_of_a_degree() {
    // `x1 y1 ab aa llx lly urx ury`: (x1, y1) is the start, ab the begin angle and aa the sweep,
    // both in tenths of a degree; the box bounds the circle.
    let src = "*PADS-LIBRARY-PCB-DECALS-V9*\n\
        A M 0 0 3 0 0 0 0\n\
        OPEN 2 0.1 1 26\n\
        10 0 0 900 -10 -10 10 10\n\
        0 10\n\
        OPEN 2 0.1 26\n\
        0 10 900 -900 -10 -10 10 10\n\
        10 0\n\
        OPEN 2 0.1 26\n\
        0 -10 2700 3600 -10 -10 10 10\n\
        0 -10\n";
    let decals = parse_decals(src).unwrap();
    assert_eq!(decals[0].pieces[0].coords[0].arc.map(|a| (a.start_angle, a.sweep)), Some((0.0, 90.0)));
    let (text, log) = decal_to_kicad_mod(&decals[0], "x.d");
    assert!(log.is_empty(), "{}", log.to_text());
    let (fp, _) = ticad_model::read::read_footprint_file(&text).unwrap();
    let h = std::f64::consts::FRAC_1_SQRT_2 * 10.0;
    let arc = arcs(&fp);
    assert_eq!(arc.len(), 2, "{text}");
    // 0 degrees, sweep +90 (counter-clockwise): (10, 0) through 45 degrees to (0, 10); Y flips.
    assert!(close(arc[0].0, 10.0, 0.0) && close(arc[0].1, h, -h) && close(arc[0].2, 0.0, -10.0), "{:?}", arc[0]);
    // 90 degrees, sweep -90 (clockwise): (0, 10) through 45 degrees to (10, 0).
    assert!(close(arc[1].0, 0.0, -10.0) && close(arc[1].1, h, -h) && close(arc[1].2, 10.0, 0.0), "{:?}", arc[1]);
    // A sweep of 360 degrees is a circle.
    let circles = fp.graphics.iter().filter(|g| matches!(g.geom, GraphicGeom::Simple(Shape::Circle { .. }))).count();
    assert_eq!(circles, 1, "{text}");
}

#[test]
fn pads_versions_before_9_have_no_font_line() {
    let src = "*PADS-LIBRARY-PCB-DECALS-V5*\n\
        R5 I 0 0 0 1 1 1 1\n\
        0 0 0.000 26 50 5 N LEFT DOWN\n\
        NOTE\n\
        VALUE 0 100 0.000 1 50 5 N LEFT DOWN\n\
        Ref.Des.\n\
        T0 0 0 0\n\
        PAD 0 1\n\
        -2 60 R\n";
    let decals = parse_decals(src).unwrap();
    assert_eq!(decals[0].texts[0].text, "NOTE");
    assert_eq!(decals[0].labels[0].name, "Ref.Des.");
    assert_eq!(decals[0].terminals[0].pin, "1");
    assert!(decals[0].unknown.is_empty());
}

#[test]
fn pads_unsupported_items_recorded_in_loss_log() {
    let tmp = tmp_dir("pads-loss");
    let lib = PadsLibrary::open(copy_fixture(&tmp.0, "v9_through_hole_mils.d"));

    let (fp, log) = lib.load_with_loss("LOSSY").unwrap();
    assert_eq!(fp.pads.len(), 2);
    let dropped: Vec<&str> = log.entries().iter().filter(|e| e.kind == LossKind::DroppedObject).map(|e| e.item.as_str()).collect();
    assert_eq!(dropped, vec!["record", "KPTCLS", "OPEN", "label"]);
    let layer = log.entries().iter().find(|e| e.item == "OPEN").unwrap();
    assert!(layer.reason.contains("layer 77"));
    assert_eq!(layer.location.file.as_deref(), Some("v9_through_hole_mils.d"));
    assert!(layer.location.line.is_some());
    assert_eq!(layer.location.path.as_deref(), Some("LOSSY/OPEN"));
    let approx: Vec<&str> = log.entries().iter().filter(|e| e.kind == LossKind::ApproximatedObject).map(|e| e.reason.as_str()).collect();
    assert_eq!(approx.len(), 2, "{approx:?}");
    assert!(approx[0].contains("XYZ"), "{approx:?}");
    assert!(approx[1].contains("chamfer"), "{approx:?}");
    // The log is per footprint.
    assert!(lib.loss_log("HDR2").unwrap().is_empty());
}

#[test]
fn pads_malformed_input_is_an_error_not_a_panic() {
    assert!(parse_decals("").is_err());
    assert!(parse_decals("hello\nworld\n").is_err());
    assert!(parse_decals("*PADS-LIBRARY-LINE-ITEMS-V9*\n").is_err());
    assert!(parse_decals("*PADS-LIBRARY-PCB-DECALS-V9*\n").is_err());
    assert!(parse_decals("*PADS-LIBRARY-PCB-DECALS-V9*\nOPEN 2 1 26\n").is_err());
    let head = "*PADS-LIBRARY-PCB-DECALS-V9*\n";
    let dec = |counts: &str| format!("{head}X I 0 0 {counts}\n");
    assert!(parse_decals(&format!("{}OPEN 2 1 26\n0 0\n", dec("1 0 0 0 0"))).is_err(), "truncated piece");
    assert!(parse_decals(&format!("{}OPEN 99999999999 1 26\n0 0\n", dec("1 0 0 0 0"))).is_err(), "huge count");
    assert!(parse_decals(&dec("99999999999 0 0 0 0")).is_err(), "huge decal count");
    assert!(parse_decals(&format!("{}OPEN 2 1 26\n0 nan\n1 1\n", dec("1 0 0 0 0"))).is_err());
    assert!(parse_decals(&format!("{}OPEN 2 1 26\n0 1e300\n1 1\n", dec("1 0 0 0 0"))).is_err());
    assert!(parse_decals(&format!("{}PAD 0 5\n1 60 R\n", dec("0 0 1 0 0"))).is_err(), "truncated stack");
    assert!(parse_decals(&format!("{}PAD 0 1 x\n1 60 R\n", dec("0 0 1 0 0"))).is_ok(), "an unknown header token is ignored");
    assert!(parse_decals(&format!("{}PAD 0 1\n-2 6\n", dec("0 0 1 0 0"))).is_err(), "stack line without a shape");
    assert!(parse_decals(&format!("{}PAD 0 1\n-2 6 R 1e300\n", dec("0 0 1 0 0"))).is_err());
    assert!(parse_decals(&format!("{}0 0 0 26 1 1 N LEFT UP\n", dec("0 0 0 1 0"))).is_err(), "text without its font and text lines");
    assert!(parse_decals(&format!("{}VALUE 0 0 0\nfont\nRef.Des.\n", dec("0 0 0 0 1"))).is_err(), "short label line");
    assert!(parse_decals(&format!("{}T0 0 0\n", dec("0 1 0 0 0"))).is_err(), "short terminal");
    assert!(parse_decals(&format!("{}Q0 0 0 0\n", dec("0 1 0 0 0"))).is_err(), "not a terminal");
    assert!(parse_decals(&format!("{}OPEN 2 1 26\n0 0\n1 1\nT0 0 0 0 1\nPAD 0 1\n1 1 R\n", dec("1 1 1 0 0"))).is_ok());
    assert!(parse_decals("*PADS-LIBRARY-PCB-DECALS-V9*\n\0\0\0").unwrap_err().to_string().contains("binary"));

    // Every prefix of the fixtures parses or errors, and a decal that parses builds a footprint.
    for name in ["lcore2_decals_v9.d", "v9_through_hole_mils.d"] {
        let full = std::fs::read_to_string(fixture(name)).unwrap();
        for i in 0..full.len() {
            if !full.is_char_boundary(i) {
                continue;
            }
            if let Ok(decals) = parse_decals(&full[..i]) {
                for d in &decals {
                    let (text, _) = decal_to_kicad_mod(d, "x.d");
                    assert!(ticad_model::read::read_footprint_file(&text).is_ok(), "{text}");
                }
            }
        }
    }

    let tmp = tmp_dir("pads-bad");
    assert!(matches!(PadsLibrary::open(tmp.0.join("missing.d")).list(), Err(LibError::Io(_))));
    let p = tmp.0.join("bin.d");
    std::fs::write(&p, b"\x00\x01\x02\x03binary").unwrap();
    assert!(matches!(PadsLibrary::open(&p).list(), Err(LibError::Parse(_))));
}

// ---------------------------------------------------------------------------------------------
// Allegro
// ---------------------------------------------------------------------------------------------

const PIN_HEAD: &str = "A!SYM_NAME!DRAWING_UNITS!PIN_NUMBER!PIN_X!PIN_Y!PAD_SHAPE_NAME!PAD_WIDTH!PAD_HEIGHT!PAD_ROTATION!DRILL_SIZE!DRILL_PLATING!PAD_LAYER!";
const GFX_HEAD: &str = "A!SYM_NAME!DRAWING_UNITS!CLASS!SUBCLASS!GRAPHIC_DATA_NAME!GRAPHIC_DATA_1!GRAPHIC_DATA_2!GRAPHIC_DATA_3!GRAPHIC_DATA_4!GRAPHIC_DATA_5!GRAPHIC_DATA_6!GRAPHIC_DATA_7!GRAPHIC_DATA_8!GRAPHIC_DATA_9!GRAPHIC_DATA_10!";

fn allegro_fixture() -> String {
    [
        "# Allegro extract written for the tests",
        PIN_HEAD,
        "S!SOIC4!MILS!1!-50!50!RECTANGLE!60!24!0!!!TOP!",
        "S!SOIC4!MILS!2!50!50!RECTANGLE!60!24!0!!!TOP!",
        "S!SOIC4!MILS!3!50!-50!OBLONG!60!24!90!!!BOTTOM!",
        "S!HDR2!MM!1!0!0!SQUARE!1.7!1.7!0!1.0!PLATED!TOP!",
        "S!HDR2!MM!2!2.54!0!OBLONG!2.4!1.7!90!1.1!PLATED!TOP!",
        "S!HDR2!MM!3!5.08!0!CIRCLE!2!2!0!2!NON_PLATED!TOP!",
        "S!HDR2!MM!4!7.62!0!OCTAGON!1.7!1.7!0!1.0!PLATED!TOP!",
        "S!HDR2!MM!5!10.16!0!ROUNDED!1.7!1.2!0!!!TOP!",
        GFX_HEAD,
        "S!SOIC4!MILS!PACKAGE GEOMETRY!SILKSCREEN_TOP!LINE!-100!80!100!80!8!!!!!!!",
        "S!SOIC4!MILS!PACKAGE GEOMETRY!ASSEMBLY_TOP!RECTANGLE!-90!-70!90!70!4!!!!!!",
        "S!SOIC4!MILS!PACKAGE GEOMETRY!PLACE_BOUND_TOP!RECTANGLE!-120!-90!120!90!0!!!!!!",
        "S!SOIC4!MILS!REF DES!SILKSCREEN_TOP!TEXT!0!100!0!25!REF!!!!!!",
        "S!SOIC4!MILS!COMPONENT VALUE!ASSEMBLY_TOP!TEXT!0!-100!0!25!VAL!!!!!!",
        "S!HDR2!MM!PACKAGE GEOMETRY!SILKSCREEN_TOP!ARC!1!0!0!1!0!0!1!CCW!0.2!",
        "S!HDR2!MM!PACKAGE GEOMETRY!SILKSCREEN_TOP!CIRCLE!5.08!0!0.5!0.1!!!!!!",
        "S!HDR2!MM!PACKAGE GEOMETRY!SILKSCREEN_TOP!TEXT!0!2!90!1!HDR!!!!!",
        "S!HDR2!MM!PACKAGE GEOMETRY!SILKSCREEN_TOP!SHAPE!0!0!1!0!1!1!!!!",
        "S!HDR2!MM!PACKAGE GEOMETRY!MYSTERY_LAYER!LINE!0!0!1!1!0.1!!!!!",
        "",
    ]
    .join("\n")
}

fn write_allegro(dir: &Path) -> PathBuf {
    let p = dir.join("symbols.txt");
    std::fs::write(&p, allegro_fixture()).unwrap();
    p
}

// req: REQ_LIB_082
#[test]
fn req_lib_082_allegro_ascii_symbols_listed_and_loaded() {
    let tmp = tmp_dir("allegro-listed");
    let path = write_allegro(&tmp.0);
    let before = std::fs::read(&path).unwrap();

    let table = ticad_sexpr::parse(&format!(
        "(fp_lib_table (lib (name \"allegro_test\") (type \"Allegro\") (uri \"{}\") (options \"\") (descr \"\")))",
        path.display()
    ))
    .unwrap();
    let entry = table.children("lib").next().unwrap();
    let lib = AllegroLibrary::from_table_entry(entry.child_str("type").unwrap(), entry.child_str("uri").unwrap()).unwrap();
    assert!(AllegroLibrary::from_table_entry("kicad", "x").is_err());

    assert!(lib.is_read_only());
    assert_eq!(lib.list().unwrap(), vec!["HDR2", "SOIC4"]);
    assert!(lib.entries().unwrap().iter().all(|e| e.status == EntryStatus::Readable));

    let s = lib.load("SOIC4").unwrap();
    assert_eq!(s.lib_id, "SOIC4");
    assert_eq!(s.pads.len(), 3);
    assert_eq!(s.reference, "REF**");
    assert_eq!(s.value, "SOIC4");
    let p1 = &s.pads[0];
    assert_eq!(p1.number, "1");
    assert_eq!(p1.kind, PadKind::Smd);
    assert_eq!(p1.shape, PadShape::Rect);
    assert!(close(p1.pos, -1.27, -1.27), "{:?}", p1.pos);
    assert_eq!(p1.size, (nm(1.524), nm(0.6096)));
    assert!(p1.layers.contains(LayerId::F_CU) && p1.layers.contains(LayerId::F_PASTE));
    let p3 = &s.pads[2];
    assert_eq!(p3.shape, PadShape::Oval);
    assert!((p3.angle - 90.0).abs() < 1e-9);
    assert!(p3.layers.contains(LayerId::B_CU) && !p3.layers.contains(LayerId::F_CU));
    let silk = s.graphics.iter().find(|g| g.layer == LayerId::F_SILKS && matches!(g.geom, GraphicGeom::Simple(Shape::Segment { .. }))).unwrap();
    assert_eq!(silk.width, nm(0.2032));
    assert!(s.graphics.iter().any(|g| g.layer == LayerId::F_FAB && matches!(g.geom, GraphicGeom::Simple(Shape::Rect { .. }))));
    assert!(s.graphics.iter().any(|g| g.layer == LayerId::F_CRTYD && matches!(g.geom, GraphicGeom::Simple(Shape::Rect { .. }))));

    let h = lib.load("HDR2").unwrap();
    assert_eq!(h.pads.len(), 5);
    assert_eq!(h.pads[0].kind, PadKind::ThruHole);
    assert_eq!(h.pads[0].shape, PadShape::Rect);
    assert_eq!(h.pads[0].drill.as_ref().unwrap().size, (nm(1.0), nm(1.0)));
    assert_eq!(h.pads[1].shape, PadShape::Oval);
    assert_eq!(h.pads[1].size, (nm(2.4), nm(1.7)));
    assert!((h.pads[1].angle - 90.0).abs() < 1e-9);
    assert_eq!(h.pads[2].kind, PadKind::NpThruHole);
    assert!(matches!(h.pads[3].shape, PadShape::ChamferedRect { .. }));
    assert!(close(h.pads[4].pos, 10.16, 0.0));
    // The arc from (1,0) to (0,1) counter-clockwise about the origin.
    let (st, m, e) = h
        .graphics
        .iter()
        .find_map(|g| match &g.geom {
            GraphicGeom::Simple(Shape::Arc { start, mid, end }) => Some((*start, *mid, *end)),
            _ => None,
        })
        .expect("arc");
    let r = std::f64::consts::FRAC_1_SQRT_2;
    assert!(close(st, 1.0, 0.0) && close(e, 0.0, -1.0) && close(m, r, -r), "{st:?} {m:?} {e:?}");
    assert!(h.graphics.iter().any(|g| matches!(g.geom, GraphicGeom::Simple(Shape::Circle { .. }))));
    assert!(h.graphics.iter().any(|g| matches!(&g.geom, GraphicGeom::Text { .. })));
    assert!(matches!(lib.load("nope"), Err(LibError::NotFound(_))));

    // Read-only: save and delete refuse and the file is untouched.
    assert!(matches!(lib.save("SOIC4", &s), Err(LibError::ReadOnly(_))));
    assert!(matches!(lib.delete("SOIC4"), Err(LibError::ReadOnly(_))));
    assert_eq!(std::fs::read(&path).unwrap(), before);

    // In place: an edit of the file shows on the next call.
    std::fs::write(&path, allegro_fixture().replace("HDR2", "HDR9")).unwrap();
    assert_eq!(lib.list().unwrap(), vec!["HDR9", "SOIC4"]);
    assert_eq!(std::fs::read_dir(&tmp.0).unwrap().count(), 1);
}

#[test]
fn allegro_binary_file_gives_actionable_message() {
    let tmp = tmp_dir("allegro-binary");
    std::fs::write(tmp.0.join("symbols.txt"), allegro_fixture()).unwrap();
    std::fs::write(tmp.0.join("QFP44.psm"), b"\x00\x0e\x01\x02 allegro binary \x00\xff\xfe").unwrap();
    std::fs::write(tmp.0.join("logo.dra"), vec![0u8; 64]).unwrap();
    std::fs::write(tmp.0.join("photo.png"), b"\x89PNG\r\n\x1a\n\x00\x00").unwrap();
    // Padstacks and boards are binary Allegro files too, but they are not symbols: they are not
    // listed as footprints that need an export.
    std::fs::write(tmp.0.join("via10.pad"), b"\x00\x01 padstack \x00").unwrap();
    std::fs::write(tmp.0.join("main.brd"), vec![0u8; 64]).unwrap();
    let lib = AllegroLibrary::open(&tmp.0);

    // Binary files are listed, with a status that names the export needed.
    assert_eq!(lib.list().unwrap(), vec!["HDR2", "QFP44", "SOIC4", "logo"]);
    let entries = lib.entries().unwrap();
    let qfp = entries.iter().find(|e| e.name == "QFP44").unwrap();
    match &qfp.status {
        EntryStatus::NeedsExport(msg) => {
            assert!(msg.contains("QFP44.psm"), "{msg}");
            assert!(msg.contains("extracta"), "{msg}");
            assert!(msg.contains("ASCII"), "{msg}");
        }
        other => panic!("{other:?}"),
    }
    assert_eq!(entries.iter().find(|e| e.name == "SOIC4").unwrap().status, EntryStatus::Readable);

    // Loading one gives the same message, as an error and not a panic.
    match lib.load("QFP44") {
        Err(LibError::Parse(msg)) => assert!(msg.contains("extracta") && msg.contains("QFP44.psm"), "{msg}"),
        other => panic!("{:?}", other.map(|f| f.lib_id)),
    }
    assert!(lib.load("SOIC4").is_ok());

    // A single binary file is listed on its own and gives the message when loaded.
    let single = AllegroLibrary::open(tmp.0.join("QFP44.psm"));
    assert_eq!(single.list().unwrap(), vec!["QFP44"]);
    assert!(matches!(single.load("QFP44"), Err(LibError::Parse(m)) if m.contains("extracta")));
}

#[test]
fn allegro_unsupported_items_recorded_in_loss_log() {
    let tmp = tmp_dir("allegro-loss");
    let lib = AllegroLibrary::open(write_allegro(&tmp.0));
    let (fp, log) = lib.load_with_loss("HDR2").unwrap();
    assert_eq!(fp.pads.len(), 5);
    let dropped: Vec<(&str, &str)> =
        log.entries().iter().filter(|e| e.kind == LossKind::DroppedObject).map(|e| (e.item.as_str(), e.reason.as_str())).collect();
    assert_eq!(dropped.len(), 2, "{dropped:?}");
    assert!(dropped.iter().any(|(i, r)| *i == "shape" && r.contains("no counterpart")));
    assert!(dropped.iter().any(|(i, r)| *i == "line" && r.contains("MYSTERY_LAYER")));
    let approx: Vec<_> = log.entries().iter().filter(|e| e.kind == LossKind::ApproximatedObject).collect();
    assert_eq!(approx.len(), 1);
    assert!(approx[0].reason.contains("ROUNDED"));
    assert_eq!(approx[0].location.file.as_deref(), Some("symbols.txt"));
    assert!(lib.loss_log("SOIC4").unwrap().is_empty());
}

#[test]
fn allegro_malformed_input_is_an_error_not_a_panic() {
    assert!(parse_export("").is_err());
    assert!(parse_export("hello world\n").is_err());
    assert!(parse_export("S!A!B!\n").is_err(), "row before a header");
    assert!(parse_export(&format!("{PIN_HEAD}\n")).is_err(), "no symbol");
    assert!(parse_export(&format!("{PIN_HEAD}\nS!X!MILS!1!zero!0!!1!1!0!!!!\n")).is_err(), "bad number");
    assert!(parse_export(&format!("{PIN_HEAD}\nS!X!FURLONGS!1!0!0!!1!1!0!!!!\n")).is_err(), "unknown units");
    assert!(parse_export(&format!("{PIN_HEAD}\nS!X!MILS!1!0!0!!1!1!0!!!!!extra!more!\n")).is_err(), "too many fields");
    assert!(parse_export(&format!("{PIN_HEAD}\nS!!MILS!1!0!0!!1!1!0!!!!\n")).is_err(), "no name");
    assert!(parse_export(&format!("{PIN_HEAD}\nS!X!MILS!1!nan!0!!1!1!0!!!!\n")).is_err());
    assert!(parse_export(&format!("{PIN_HEAD}\nS!X!MILS!1!1e300!0!!1!1!0!!!!\n")).is_err());
    assert!(parse_export("A!SYM_NAME\0!\n").is_err());
    assert!(parse_export(&format!("{PIN_HEAD}\nS!X!MILS!1!0!0!!1!1!0!!!!\n")).is_ok());

    // Every prefix of the fixture parses or errors, and a symbol that parses builds a footprint.
    let fixture = allegro_fixture();
    for i in 0..fixture.len() {
        if !fixture.is_char_boundary(i) {
            continue;
        }
        if let Ok(symbols) = parse_export(&fixture[..i]) {
            for s in symbols.values() {
                let (text, _) = ticad_interop::lib_allegro::symbol_to_kicad_mod(s, "x.txt");
                assert!(ticad_model::read::read_footprint_file(&text).is_ok(), "{text}");
            }
        }
    }
    // Graphics with unreadable numbers are dropped and logged, not fatal.
    let bad = format!("{GFX_HEAD}\nS!X!MILS!PACKAGE GEOMETRY!SILKSCREEN_TOP!LINE!a!b!c!d!1!!!!!!\n");
    let syms = parse_export(&bad).unwrap();
    let (text, log) = ticad_interop::lib_allegro::symbol_to_kicad_mod(&syms["X"], "x.txt");
    assert!(ticad_model::read::read_footprint_file(&text).is_ok());
    assert_eq!(log.len(), 1);

    let tmp = tmp_dir("allegro-bad");
    assert!(matches!(AllegroLibrary::open(tmp.0.join("missing.txt")).list(), Err(LibError::Io(_))));
    let p = tmp.0.join("junk.txt");
    std::fs::write(&p, "not an export\n").unwrap();
    assert!(matches!(AllegroLibrary::open(&p).list(), Err(LibError::Parse(_))));
}
