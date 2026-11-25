//! Height-restricted areas: minimum and maximum component height per board side inside an
//! outline (REQ_BRD_148).

use std::path::{Path, PathBuf};
use ticad_core::session::Session;
use ticad_model::area::{BoardSide, HeightLimit, HeightRange};
use ticad_model::units::Point;

fn pt(x: i64, y: i64) -> Point {
    Point { x, y }
}

fn mm(v: i64) -> i64 {
    v * 1_000_000
}

/// Square from (x0, y0) to (x1, y1), in mm.
fn square(x0: i64, y0: i64, x1: i64, y1: i64) -> Vec<Vec<Point>> {
    vec![vec![pt(mm(x0), mm(y0)), pt(mm(x1), mm(y0)), pt(mm(x1), mm(y1)), pt(mm(x0), mm(y1))]]
}

fn range(min: Option<i64>, max: Option<i64>) -> HeightRange {
    HeightRange { min: min.map(mm), max: max.map(mm) }
}

/// Deletes its directory when dropped, so a failing test leaves nothing in /tmp.
struct TmpDir(PathBuf);

impl TmpDir {
    fn new(name: &str) -> TmpDir {
        let d = std::env::temp_dir().join(format!("ticad-height-{}-{name}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        TmpDir(d)
    }

    fn board(&self) -> PathBuf {
        self.0.join("b.kicad_pcb")
    }
}

impl Drop for TmpDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A board with no zones; the height areas are added in memory or read back from the file.
const BOARD: &str = r#"(kicad_pcb (version 20240108) (generator "pcbnew")
	(general (thickness 1.6))
	(layers (0 "F.Cu" signal) (31 "B.Cu" signal))
	(setup (pad_to_mask_clearance 0))
	(net 0 "")
)
"#;

// req: REQ_BRD_148
#[test]
fn req_brd_148_height_limits_per_side_in_area() {
    // Two overlapping areas on the top side: the tighter limit applies where both cover.
    // Area A covers 0..20 mm, max 5 mm, min none. Area B covers 10..30 mm, min 1 mm, max 3 mm.
    let mut b = ticad_model::board::Board::new();
    b.height_limits.push(HeightLimit {
        uuid: "a".into(),
        name: "a".into(),
        outline: square(0, 0, 20, 20),
        top: range(None, Some(5)),
        bottom: HeightRange::default(),
    });
    b.height_limits.push(HeightLimit {
        uuid: "b".into(),
        name: "b".into(),
        outline: square(10, 10, 30, 30),
        top: range(Some(1), Some(3)),
        bottom: HeightRange::default(),
    });
    // Only A: its max alone.
    assert_eq!(b.height_limits_at(pt(mm(5), mm(5)), BoardSide::Top), range(None, Some(5)));
    // Both: the larger minimum and the smaller maximum.
    assert_eq!(b.height_limits_at(pt(mm(15), mm(15)), BoardSide::Top), range(Some(1), Some(3)));
    // Only B.
    assert_eq!(b.height_limits_at(pt(mm(25), mm(25)), BoardSide::Top), range(Some(1), Some(3)));
    // Outside both: no limit.
    assert_eq!(b.height_limits_at(pt(mm(50), mm(50)), BoardSide::Top), HeightRange::default());

    // Top and bottom differ: an area limits one side only, and each side reads its own limit.
    b.height_limits.push(HeightLimit {
        uuid: "c".into(),
        name: "c".into(),
        outline: square(0, 0, 20, 20),
        top: HeightRange::default(),
        bottom: range(Some(2), Some(8)),
    });
    assert_eq!(b.height_limits_at(pt(mm(5), mm(5)), BoardSide::Bottom), range(Some(2), Some(8)));
    assert_eq!(b.height_limits_at(pt(mm(5), mm(5)), BoardSide::Top), range(None, Some(5)));
    assert_eq!(b.height_limits_at(pt(mm(25), mm(5)), BoardSide::Bottom), HeightRange::default());

    // Round trip through the KiCad file: both sides, both areas, the outline and the names.
    let dir = TmpDir::new("round-trip");
    let p = dir.board();
    std::fs::write(&p, BOARD).unwrap();
    let mut s = Session::open(&p).unwrap();
    s.board.height_limits = b.height_limits.clone();
    s.save(Some(p.as_path())).unwrap();
    let back = Session::open(Path::new(&p)).unwrap().board;
    assert_eq!(back.height_limits, b.height_limits);
    assert_eq!(back.height_limits_at(pt(mm(15), mm(15)), BoardSide::Top), range(Some(1), Some(3)));
    assert_eq!(back.height_limits_at(pt(mm(5), mm(5)), BoardSide::Bottom), range(Some(2), Some(8)));

    // Removing every area removes the property from the file.
    let mut s = Session::open(&p).unwrap();
    s.board.height_limits.clear();
    s.save(Some(p.as_path())).unwrap();
    let text = std::fs::read_to_string(&p).unwrap();
    assert!(!text.contains("ticad:height_limit"));
}
