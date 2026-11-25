//! T1.088: footprint courtyard outlines per side, and component heights.
//!
//! The height round trip goes through a real save and a fresh load (`Session::save`), so the
//! file path is covered, not only the in-memory model.

use std::path::PathBuf;
use ticad_core::session::Session;
use ticad_core::Op;
use ticad_model::footprint::{self, Height, Heights};
use ticad_model::read::board_from_tree;
use ticad_model::*;

/// A board with one footprint `H1` at (1, 2) holding the given footprint-frame graphics.
fn board(fp_body: &str) -> Board {
    let src = format!(
        "(kicad_pcb (version 20260206) (generator \"pcbnew\") (layers (0 \"F.Cu\" signal) (2 \"B.Cu\" signal) (31 \"F.CrtYd\" user) (33 \"B.CrtYd\" user)) (net 0 \"\")\n(footprint \"Lib:X\" (layer \"F.Cu\") (at 1 2) (uuid \"u1\")\n{fp_body}\n(property \"Reference\" \"H1\") (property \"Value\" \"v\")))"
    );
    board_from_tree(&ticad_sexpr::parse(&src).unwrap(), None).unwrap()
}

fn uuid(a: (f64, f64), b: (f64, f64)) -> String {
    format!("{:.0}-{:.0}-{:.0}-{:.0}", a.0, a.1, b.0, b.1)
}

/// A footprint with no graphics.
fn blank() -> Footprint {
    board("").footprints[0].clone()
}

fn line(a: (f64, f64), b: (f64, f64), layer: &str) -> String {
    format!("(fp_line (start {} {}) (end {} {}) (stroke (width 0) (type solid)) (layer \"{layer}\") (uuid \"{}\"))", a.0, a.1, b.0, b.1, uuid(a, b))
}

/// Remove the temporary directory on drop, also when an assertion fails.
struct TmpDir(PathBuf);

impl Drop for TmpDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

// req: REQ_LIB_041
#[test]
fn req_lib_041_courtyard_outline_per_side() {
    // An L-shaped courtyard on F.CrtYd, drawn as six segments in order.
    let l = [(0.0, 0.0), (4.0, 0.0), (4.0, 1.0), (1.0, 1.0), (1.0, 3.0), (0.0, 3.0)];
    let mut body: Vec<String> = (0..l.len()).map(|i| line(l[i], l[(i + 1) % l.len()], "F.CrtYd")).collect();
    // A rectangle on B.CrtYd, as a flipped footprint has.
    body.push("(fp_rect (start 0 0) (end 2 1) (stroke (width 0) (type solid)) (fill none) (layer \"B.CrtYd\") (uuid \"r1\"))".into());
    let b = board(&body.join("\n"));
    let f = &b.footprints[0];

    let front = f.courtyard(LayerId::F_CRTYD).expect("closed L outline");
    assert_eq!(front.rings.len(), 1);
    let ring = &front.rings[0];
    assert_eq!(ring.len(), 6, "the L keeps its six corners, not its bounding rectangle");
    for (x, y) in [(1.0, 2.0), (5.0, 2.0), (5.0, 3.0), (2.0, 3.0), (2.0, 5.0), (1.0, 5.0)] {
        assert!(ring.contains(&Point::mm(x, y)), "corner ({x}, {y}) missing from {ring:?}");
    }
    assert!(!ring.contains(&Point::mm(4.0, 4.0)));

    // The back side has its own outline; the rectangle is four corners.
    let back = f.courtyard(LayerId::B_CRTYD).expect("closed rectangle");
    assert_eq!(back.rings[0].len(), 4);
    assert!(!f.courtyard_open(LayerId::F_CRTYD) && !f.courtyard_open(LayerId::B_CRTYD));

    // Arcs are kept: a D shape from an arc and a closing segment becomes one outline with the
    // arc's sampled vertices, not a chord.
    let d = board(
        "(fp_arc (start 0 0) (mid 1 1) (end 2 0) (stroke (width 0) (type solid)) (layer \"F.CrtYd\") (uuid \"a1\"))\n\
         (fp_line (start 2 0) (end 0 0) (stroke (width 0) (type solid)) (layer \"F.CrtYd\") (uuid \"a2\"))",
    );
    let arc_ring = &d.footprints[0].courtyard(LayerId::F_CRTYD).expect("closed D").rings[0];
    assert!(arc_ring.len() > 3, "arc was flattened to a chord: {arc_ring:?}");
    // The arc's mid point (1, 1) in the footprint frame is (2, 3) on the board.
    assert!(arc_ring.iter().any(|p| (p.y - Point::mm(0.0, 3.0).y).abs() < 1_000), "arc top missing");

    // An open outline is reported, never closed silently; a missing side is simply absent.
    let mut open = body.clone();
    open.remove(5);
    let o = board(&open.join("\n"));
    assert!(o.footprints[0].courtyard(LayerId::F_CRTYD).is_none());
    assert!(o.footprints[0].courtyard_open(LayerId::F_CRTYD));
    assert!(!o.footprints[0].courtyard_open(LayerId::B_CRTYD));
    assert!(board("").footprints[0].courtyard(LayerId::F_CRTYD).is_none());
    assert!(!board("").footprints[0].courtyard_open(LayerId::F_CRTYD));
}

// req: REQ_LIB_043
#[test]
fn req_lib_043_heights_for_footprint_and_regions() {
    let heights = Heights {
        footprint: Some(Height { min: 0, max: 1_500_000 }),
        regions: [("body".to_owned(), Height { min: 100_000, max: 1_200_000 })].into_iter().collect(),
    };
    // The file node: written as extension properties, read back equal, removed when empty.
    let mut node = ticad_sexpr::parse("(footprint \"Lib:X\")").unwrap();
    let mut f = blank();
    f.heights = heights.clone();
    footprint::write_heights(&mut node, &f).unwrap();
    let mut g = blank();
    footprint::read_heights(&node, &mut g);
    assert_eq!(g.heights, heights);
    f.heights = Heights::default();
    footprint::write_heights(&mut node, &f).unwrap();
    footprint::read_heights(&node, &mut g);
    assert_eq!(g.heights, Heights::default());

    // Through a save and a fresh load of the board file.
    let dir = TmpDir(std::env::temp_dir().join(format!("ticad-courtyard-{}", std::process::id())));
    std::fs::create_dir_all(&dir.0).unwrap();
    let path = dir.0.join("b.kicad_pcb");
    std::fs::write(
        &path,
        "(kicad_pcb (version 20260206) (generator \"pcbnew\") (layers (0 \"F.Cu\" signal) (2 \"B.Cu\" signal)) (net 0 \"\")\n\
         (footprint \"Lib:X\" (layer \"F.Cu\") (at 1 2) (uuid \"u1\") (property \"Reference\" \"H1\") (property \"Value\" \"v\"))\n)\n",
    )
    .unwrap();
    let mut s = Session::open(&path).unwrap();
    let mut fp = s.board.footprints[0].clone();
    fp.heights = heights.clone();
    s.apply(vec![Op::Replace(Item::Footprint(fp))]).unwrap();
    s.save(Some(&path)).unwrap();
    let again = Session::open(&path).unwrap();
    assert_eq!(again.board.footprints[0].heights, heights);
}

// req: REQ_LIB_041
#[test]
fn req_lib_041_rect_courtyard_keeps_centre_line_with_width() {
    // A rectangular courtyard drawn with a real 0.05 mm line. The outline stays on the centre line
    // (the line width is applied when the overlap is tested, not here), so its corners are the
    // drawn rectangle's corners, and the footprint's own origin still offsets them.
    let body = "(fp_rect (start 0 0) (end 2 1) (stroke (width 0.05) (type solid)) (fill none) (layer \"F.CrtYd\") (uuid \"rw\"))";
    let b = board(body);
    let f = &b.footprints[0];
    let outline = f.courtyard(LayerId::F_CRTYD).expect("closed rectangle outline");
    assert_eq!(outline.rings.len(), 1);
    let ring = &outline.rings[0];
    assert_eq!(ring.len(), 4);
    for (x, y) in [(1.0, 2.0), (3.0, 2.0), (3.0, 3.0), (1.0, 3.0)] {
        assert!(ring.contains(&Point::mm(x, y)), "corner ({x}, {y}) missing from {ring:?}");
    }
    assert!(!f.courtyard_open(LayerId::F_CRTYD));
}
