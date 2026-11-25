//! Footprint zones and rule areas: a footprint's keep-out is stored in the footprint's own frame,
//! moves with the footprint, and acts on the board (the zone filler sees it).

use std::path::PathBuf;
use ticad_core::ops::Op;
use ticad_core::session::Session;
use ticad_model::layer::LayerId;
use ticad_model::units::Point;

const MM: i64 = 1_000_000;

/// A copper pour 40 x 40 mm, and footprint K1 at (5, 5) whose zone is a 4 x 4 mm keep-out that
/// forbids copper pours. As KiCad writes it, the keep-out's points are in board coordinates
/// (5, 5)..(9, 9), not relative to the footprint.
const BOARD: &str = r#"(kicad_pcb (version 20240108) (generator "pcbnew")
	(general (thickness 1.6))
	(layers (0 "F.Cu" signal) (31 "B.Cu" signal))
	(setup (pad_to_mask_clearance 0))
	(net 0 "")
	(zone (net 0) (net_name "") (layer "F.Cu") (uuid "22222222-aaaa-4bbb-8ccc-000000000001") (name "pour") (hatch edge 0.5) (connect_pads (clearance 0)) (min_thickness 0.25)
		(polygon (pts (xy 0 0) (xy 40 0) (xy 40 40) (xy 0 40)))
	)
	(footprint "test:keepout" (layer "F.Cu") (uuid "22222222-aaaa-4bbb-8ccc-000000000002") (at 5 5)
		(property "Reference" "K1" (at 0 0 0) (layer "F.SilkS"))
		(property "Value" "KO" (at 0 0 0) (layer "F.Fab"))
		(attr smd)
		(zone (net 0) (net_name "") (layer "F.Cu") (uuid "22222222-aaaa-4bbb-8ccc-000000000003") (name "ko") (hatch edge 0.5) (connect_pads (clearance 0)) (min_thickness 0.25)
			(keepout (tracks allowed) (vias allowed) (pads allowed) (copperpour not_allowed) (footprints allowed))
			(polygon (pts (xy 5 5) (xy 9 5) (xy 9 9) (xy 5 9)))
		)
	)
)
"#;

const KEEPOUT: &str = "22222222-aaaa-4bbb-8ccc-000000000003";

/// A temporary directory, removed when the guard goes out of scope.
struct TmpDir(PathBuf);

impl TmpDir {
    fn new(name: &str) -> TmpDir {
        let d = std::env::temp_dir().join(format!("ticad-fpzones-{}-{name}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        TmpDir(d)
    }
    fn file(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for TmpDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn mm_pt(x: i64, y: i64) -> Point {
    Point { x: x * MM, y: y * MM }
}

/// Whether (x, y) in mm lies inside any filled polygon of the fill (even-odd per ring).
fn filled_at(fills: &[(LayerId, Vec<Point>)], x: f64, y: f64) -> bool {
    fills.iter().any(|(_, ring)| {
        let n = ring.len();
        let mut inside = false;
        for i in 0..n {
            let a = ring[i];
            let b = ring[(i + n - 1) % n];
            let (ax, ay) = (a.x as f64 / MM as f64, a.y as f64 / MM as f64);
            let (bx, by) = (b.x as f64 / MM as f64, b.y as f64 / MM as f64);
            if (ay > y) != (by > y) && x < (bx - ax) * (y - ay) / (by - ay) + ax {
                inside = !inside;
            }
        }
        inside
    })
}

/// The fills of the board's copper pour (zone 0) with the board's current zones and footprints.
fn pour_fills(b: &ticad_model::board::Board) -> Vec<(LayerId, Vec<Point>)> {
    ticad_zone::fill_all(b).0.swap_remove(0)
}

// req: REQ_LIB_045
#[test]
fn req_lib_045_footprint_keepout_moves_with_footprint_and_acts_on_board() {
    let dir = TmpDir::new("keepout");
    let p = dir.file("b.kicad_pcb");
    std::fs::write(&p, BOARD).unwrap();
    let mut s = Session::open(&p).unwrap();

    // The keep-out sits at (5, 5)..(9, 9) on the board: the pour avoids it and fills elsewhere.
    let fills = pour_fills(&s.board);
    assert!(!filled_at(&fills, 7.0, 7.0), "pour must avoid the footprint keep-out");
    assert!(filled_at(&fills, 20.0, 20.0));
    // It is a board rule area in board coordinates, not in footprint coordinates.
    let areas = s.board.areas();
    let ko = areas.iter().find(|a| a.uuid == KEEPOUT).expect("footprint keep-out is a board area");
    assert_eq!(ko.outline, vec![vec![mm_pt(5, 5), mm_pt(9, 5), mm_pt(9, 9), mm_pt(5, 9)]]);

    // Moving the footprint moves the keep-out with it: the pour now avoids (32, 7), not (7, 7).
    s.apply(vec![Op::PlaceFootprint { reference: "K1".into(), pos: mm_pt(30, 5), angle: 0.0 }]).unwrap();
    let fills = pour_fills(&s.board);
    assert!(!filled_at(&fills, 32.0, 7.0), "pour must avoid the moved keep-out");
    assert!(filled_at(&fills, 7.0, 7.0), "the old place is free again");
    let moved = s.board.areas();
    let ko = moved.iter().find(|a| a.uuid == KEEPOUT).unwrap();
    assert_eq!(ko.outline, vec![vec![mm_pt(30, 5), mm_pt(34, 5), mm_pt(34, 9), mm_pt(30, 9)]]);

    // Round trip: the zone node stays in the footprint with its uuid, the footprint's position
    // is saved, the zone's polygon is saved in board coordinates at the new place, and the
    // reloaded board has the keep-out there.
    s.save(Some(p.as_path())).unwrap();
    let text = std::fs::read_to_string(&p).unwrap();
    assert!(text.contains(&format!(r#"(uuid "{KEEPOUT}")"#)), "footprint zone keeps its uuid");
    assert!(text.contains("(at 30 5)"), "footprint position saved");
    // The writer's spacing is not part of the contract: compare the tokens with no space before ')'.
    let squeezed: String = text.split_whitespace().collect::<Vec<_>>().join(" ").replace(" )", ")");
    assert!(squeezed.contains("(polygon (pts (xy 30 5) (xy 34 5) (xy 34 9) (xy 30 9)))"), "saved keep-out polygon at (30,5)..(34,9)");
    assert!(!squeezed.contains("(xy 5 5) (xy 9 5)"), "the old polygon is gone");
    let back = Session::open(&p).unwrap().board;
    let fp = back.footprints.iter().next().unwrap();
    assert_eq!(fp.zones.len(), 1);
    assert_eq!(fp.zones[0].uuid, KEEPOUT);
    // Stored in the footprint's frame: the board corner (30, 5) is the footprint's origin.
    assert_eq!(fp.zones[0].outline, vec![vec![mm_pt(0, 0), mm_pt(4, 0), mm_pt(4, 4), mm_pt(0, 4)]]);
    let areas = back.areas();
    let ko = areas.iter().find(|a| a.uuid == KEEPOUT).expect("reloaded keep-out");
    assert_eq!(ko.outline, vec![vec![mm_pt(30, 5), mm_pt(34, 5), mm_pt(34, 9), mm_pt(30, 9)]]);
    assert!(!filled_at(&pour_fills(&back), 32.0, 7.0));
}
