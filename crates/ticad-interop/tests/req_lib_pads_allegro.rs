//! PADS ASCII decal and Allegro ASCII symbol library readers (T3.103, REQ_LIB_082). The fixtures
//! are written for these tests.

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

const PADS: &str = "*PADS-LIBRARY-PCB-DECALS-V9*

RES0603 M 0 0 0 2 1 1 2 1
TIMESTAMP 2024.01.01.00.00.00
\"Ref.Des.\" 0 1.5 0 26 1 0.1 0 1 0
\"Part Type\" 0 -1.5 0 28 0.8 0.08 0 1 0
OPEN 2 0.127 26
-1.5 1
1.5 1
OPEN 2 0.2 26
1 0
0 1 0 90 -1 -1 1 1
CIRCLE 2 0.1 28
-0.3 0
0.3 0
0 -1.2 0 26 0.8 0.1 0 0 0
HELLO
T-0.8 0.5 -0.8 0.5 1
T0.8 0.5 0.8 0.5 2
PAD 0 1 0 P 0 0
1 0.9 S
PAD 2 1 0 P 0 0
1 0.8 OF 90 1.2 0

DIP4 I 0 0 0 2 1 0 4 3
TIMESTAMP 2024.01.01.00.00.00
CLOSED 4 10 26
-50 -50
350 -50
350 150
-50 150
T0 0 0 0 1
T100 0 100 0 2
T200 0 200 0 3
T300 0 300 0 4
PAD 0 3 32 P 0 0
1 60 R
-2 60 R
-1 60 R
PAD 1 3 32 P 0 0
1 60 S
-2 60 S
-1 60 S
PAD 2 1 32 P 0 0
1 60 OF 90 100 50
PAD 3 1 32 P 0 0
1 60 RF 0 45 120 0
PAD 4 1 40 N 0 0
1 80 R

ORG I 50 50 0 0 0 0 2 1
T50 50 50 50 1
T150 50 150 50 2
PAD 0 1 0 P 0 0
1 40 S

LOSSY M 0 0 0 1 1 0 1 1
\"Mfr\" 0 0 0 26 1 0.1 0 0 0
KPTCLS 3 0.1 26
0 0
1 0
1 1
OPEN 2 0.1 77
0 0
1 1
T0 0 0 0 1
T1 0 1 0 2
PAD 0 1 0 P 0 0
1 1 RA 0.5
this line is not a decal record
*END*
";

fn write_pads(dir: &Path) -> PathBuf {
    let p = dir.join("test.d");
    std::fs::write(&p, PADS).unwrap();
    p
}

// req: REQ_LIB_082
#[test]
fn req_lib_082_pads_decal_library_listed_and_loaded() {
    let tmp = tmp_dir("pads-listed");
    let path = write_pads(&tmp.0);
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
    assert_eq!(lib.list().unwrap(), vec!["DIP4", "LOSSY", "ORG", "RES0603"]);
    let fp = lib.load("RES0603").unwrap();
    assert_eq!(fp.lib_id, "RES0603");
    assert_eq!(fp.pads.len(), 2);
    assert_eq!(fp.reference, "REF**");
    assert_eq!(fp.value, "RES0603");
    assert!(matches!(lib.load("nope"), Err(LibError::NotFound(_))));

    // Read-only: save and delete refuse and the file is untouched.
    assert!(matches!(lib.save("RES0603", &fp), Err(LibError::ReadOnly(_))));
    assert!(matches!(lib.delete("RES0603"), Err(LibError::ReadOnly(_))));
    assert_eq!(std::fs::read(&path).unwrap(), before);

    // In place: an edit of the file shows on the next call, with no conversion step.
    std::fs::write(&path, PADS.replace("DIP4 I", "DIP4B I")).unwrap();
    assert_eq!(lib.list().unwrap(), vec!["DIP4B", "LOSSY", "ORG", "RES0603"]);
    assert_eq!(std::fs::read_dir(&tmp.0).unwrap().count(), 1);
}

#[test]
fn pads_units_and_rotations_match_fixture() {
    let tmp = tmp_dir("pads-geometry");
    let lib = PadsLibrary::open(write_pads(&tmp.0));

    // Metric decal: millimetres, Y up in the file and down in the model.
    let r = lib.load("RES0603").unwrap();
    let p1 = &r.pads[0];
    assert_eq!(p1.number, "1");
    assert_eq!(p1.kind, PadKind::Smd);
    assert_eq!(p1.shape, PadShape::Rect);
    assert!(close(p1.pos, -0.8, -0.5), "{:?}", p1.pos);
    assert_eq!(p1.size, (nm(0.9), nm(0.9)));
    assert!(p1.layers.contains(LayerId::F_CU) && p1.layers.contains(LayerId::F_MASK) && p1.layers.contains(LayerId::F_PASTE));
    let p2 = &r.pads[1];
    assert_eq!(p2.shape, PadShape::Oval);
    assert_eq!(p2.size, (nm(1.2), nm(0.8)));
    assert!((p2.angle - 90.0).abs() < 1e-9);
    let seg = r
        .graphics
        .iter()
        .find_map(|g| match &g.geom {
            GraphicGeom::Simple(Shape::Segment { a, b }) => Some((g.layer, g.width, *a, *b)),
            _ => None,
        })
        .expect("segment");
    assert_eq!(seg.0, LayerId::F_SILKS);
    assert_eq!(seg.1, nm(0.127));
    assert!(close(seg.2, -1.5, -1.0) && close(seg.3, 1.5, -1.0));
    // The arc from (1,0) to (0,1) about the origin, counter-clockwise, passes (r, r) / sqrt 2.
    let (s, m, e) = r
        .graphics
        .iter()
        .find_map(|g| match &g.geom {
            GraphicGeom::Simple(Shape::Arc { start, mid, end }) => Some((*start, *mid, *end)),
            _ => None,
        })
        .expect("arc");
    let h = std::f64::consts::FRAC_1_SQRT_2;
    assert!(close(s, 1.0, 0.0) && close(e, 0.0, -1.0) && close(m, h, -h), "{s:?} {m:?} {e:?}");
    let circle = r.graphics.iter().find(|g| matches!(g.geom, GraphicGeom::Simple(Shape::Circle { .. }))).expect("circle");
    assert_eq!(circle.layer, LayerId::F_FAB);
    if let GraphicGeom::Simple(Shape::Circle { radius, .. }) = circle.geom {
        assert_eq!(radius, nm(0.3));
    }
    assert!(r.graphics.iter().any(|g| matches!(&g.geom, GraphicGeom::Text { .. })), "the text record is read");

    // Imperial decal: mils to millimetres.
    let d = lib.load("DIP4").unwrap();
    assert_eq!(d.pads.len(), 4);
    let a = &d.pads[0];
    assert_eq!(a.kind, PadKind::ThruHole);
    assert_eq!(a.shape, PadShape::Rect, "pin 1 has its own stack");
    assert_eq!(a.size, (nm(1.524), nm(1.524)));
    assert_eq!(a.drill.as_ref().unwrap().size, (nm(0.8128), nm(0.8128)));
    assert!(close(a.pos, 0.0, 0.0));
    // Oval finger turned 90 degrees, shifted 50 mil along its axis (up in the file).
    let b = &d.pads[1];
    assert_eq!(b.shape, PadShape::Oval);
    assert_eq!(b.size, (nm(2.54), nm(1.524)));
    assert!((b.angle - 90.0).abs() < 1e-9);
    assert!(close(b.pos, 2.54, -1.27), "{:?}", b.pos);
    // Rectangular finger turned 45 degrees (the corner parameter is skipped).
    let c = &d.pads[2];
    assert_eq!(c.shape, PadShape::Rect);
    assert_eq!(c.size, (nm(3.048), nm(1.524)));
    assert!((c.angle - 45.0).abs() < 1e-9);
    // Default stack: round. Pin 4: unplated hole.
    let e = &d.pads[3];
    assert_eq!(e.kind, PadKind::NpThruHole);
    assert_eq!(e.shape, PadShape::Circle);
    assert_eq!(e.drill.as_ref().unwrap().size, (nm(1.016), nm(1.016)));
    // The closed outline is a rectangle of four segments: 400 x 200 mil.
    let segs: Vec<_> = d.graphics.iter().filter(|g| matches!(g.geom, GraphicGeom::Simple(Shape::Segment { .. }))).collect();
    assert_eq!(segs.len(), 4);
    assert!(segs.iter().all(|g| g.width == nm(0.254)));

    // The decal origin is subtracted: pin 1 of ORG sits at (50, 50) mil in the file.
    let o = lib.load("ORG").unwrap();
    assert!(close(o.pads[0].pos, 0.0, 0.0), "{:?}", o.pads[0].pos);
    assert!(close(o.pads[1].pos, 2.54, 0.0), "{:?}", o.pads[1].pos);
    assert_eq!(o.pads[0].size, (nm(1.016), nm(1.016)));
}

#[test]
fn pads_unsupported_items_recorded_in_loss_log() {
    let tmp = tmp_dir("pads-loss");
    let lib = PadsLibrary::open(write_pads(&tmp.0));

    let (fp, log) = lib.load_with_loss("LOSSY").unwrap();
    assert_eq!(fp.pads.len(), 2);
    let dropped: Vec<&str> = log.entries().iter().filter(|e| e.kind == LossKind::DroppedObject).map(|e| e.item.as_str()).collect();
    assert_eq!(dropped, vec!["record", "KPTCLS", "OPEN", "label"]);
    let layer = log.entries().iter().find(|e| e.item == "OPEN").unwrap();
    assert!(layer.reason.contains("layer 77"));
    assert_eq!(layer.location.file.as_deref(), Some("test.d"));
    assert!(layer.location.line.is_some());
    assert_eq!(layer.location.path.as_deref(), Some("LOSSY/OPEN"));
    let approx: Vec<&str> = log.entries().iter().filter(|e| e.kind == LossKind::ApproximatedObject).map(|e| e.reason.as_str()).collect();
    assert_eq!(approx.len(), 2, "{approx:?}");
    assert!(approx.iter().all(|r| r.contains("RA")));
    // The log is per footprint.
    assert!(lib.loss_log("RES0603").unwrap().is_empty());
}

#[test]
fn pads_malformed_input_is_an_error_not_a_panic() {
    assert!(parse_decals("").is_err());
    assert!(parse_decals("hello\nworld\n").is_err());
    assert!(parse_decals("*PADS-LIBRARY-LINE-ITEMS-V9*\n").is_err());
    assert!(parse_decals("*PADS-LIBRARY-PCB-DECALS-V9*\n").is_err());
    assert!(parse_decals("*PADS-LIBRARY-PCB-DECALS-V9*\nOPEN 2 1 26\n").is_err());
    let head = "*PADS-LIBRARY-PCB-DECALS-V9*\nX I 0 0 0 0 0 0 0 0\n";
    assert!(parse_decals(&format!("{head}OPEN 2 1 26\n0 0\n")).is_err(), "truncated piece");
    assert!(parse_decals(&format!("{head}OPEN 99999999999 1 26\n0 0\n")).is_err(), "huge count");
    assert!(parse_decals(&format!("{head}OPEN 2 1 26\n0 nan\n1 1\n")).is_err());
    assert!(parse_decals(&format!("{head}OPEN 2 1 26\n0 1e300\n1 1\n")).is_err());
    assert!(parse_decals(&format!("{head}PAD 0 5 0 P\n1 60 R\n")).is_err(), "truncated stack");
    assert!(parse_decals(&format!("{head}0 0 0 26 1 1 0 0\n")).is_err(), "text without its line");
    assert!(parse_decals(&format!("{head}\"Ref.Des. 0 0\n")).is_err());
    assert!(parse_decals(&format!("{head}OPEN 2 1 26\n0 0\n1 1\nT0 0 0 0 1\nPAD 0 1 0 P\n1 1 R\n")).is_ok());
    assert!(parse_decals("*PADS-LIBRARY-PCB-DECALS-V9*\n\0\0\0").unwrap_err().to_string().contains("binary"));

    // Every prefix of the fixture parses or errors, and a decal that parses builds a footprint.
    for i in 0..PADS.len() {
        if !PADS.is_char_boundary(i) {
            continue;
        }
        if let Ok(decals) = parse_decals(&PADS[..i]) {
            for d in &decals {
                let (text, _) = decal_to_kicad_mod(d, "x.d");
                assert!(ticad_model::read::read_footprint_file(&text).is_ok(), "{text}");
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
