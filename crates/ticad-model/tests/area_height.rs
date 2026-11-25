//! Height-restricted areas: minimum and maximum component height per board side inside an
//! outline (REQ_BRD_148). A height area is a keep-out zone carrying height data, so its outline
//! is the zone's and only the height data is stored on the board.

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

/// Two keep-out zones (zone nodes, as KiCad writes them) with no height data in the file: a
/// 20 x 20 mm square and a 20 x 20 mm square offset by 10 mm, overlapping in 10 x 10 mm.
const BOARD: &str = r#"(kicad_pcb (version 20240108) (generator "pcbnew")
	(general (thickness 1.6))
	(layers (0 "F.Cu" signal) (31 "B.Cu" signal))
	(setup (pad_to_mask_clearance 0))
	(net 0 "")
	(zone (net 0) (net_name "") (layer "F.Cu") (uuid "22222222-aaaa-4bbb-8ccc-000000000001") (name "tall") (hatch edge 0.5) (connect_pads (clearance 0)) (min_thickness 0.25)
		(keepout (tracks allowed) (vias allowed) (pads allowed) (copperpour allowed) (footprints allowed))
		(polygon (pts (xy 0 0) (xy 20 0) (xy 20 20) (xy 0 20)))
	)
	(zone (net 0) (net_name "") (layer "F.Cu") (uuid "22222222-aaaa-4bbb-8ccc-000000000002") (name "low") (hatch edge 0.5) (connect_pads (clearance 0)) (min_thickness 0.25)
		(keepout (tracks allowed) (vias allowed) (pads allowed) (copperpour allowed) (footprints allowed))
		(polygon (pts (xy 10 10) (xy 30 10) (xy 30 30) (xy 10 30)))
	)
)
"#;

const TALL: &str = "22222222-aaaa-4bbb-8ccc-000000000001";
const LOW: &str = "22222222-aaaa-4bbb-8ccc-000000000002";

fn set_height(s: &mut Session, uuid: &str, h: Option<HeightLimit>) {
    let z = s.board.zones.iter_mut().find(|z| z.uuid == uuid).expect("zone");
    z.keepout.get_or_insert_with(Default::default).height = h;
}

fn height_of(s: &Session, uuid: &str) -> Option<HeightLimit> {
    s.board.zones.iter().find(|z| z.uuid == uuid).and_then(|z| z.keepout.as_ref()?.height)
}

// req: REQ_BRD_148
#[test]
fn req_brd_148_height_limits_per_side_in_area() {
    let dir = TmpDir::new("round-trip");
    let p = dir.board();
    std::fs::write(&p, BOARD).unwrap();
    let mut s = Session::open(&p).unwrap();
    assert_eq!(s.board.height_limits_at(pt(mm(5), mm(5)), BoardSide::Top), HeightRange::default());

    // Two overlapping height zones. Tall covers 0..20 mm, max 5 mm on top, nothing on bottom.
    // Low covers 10..30 mm, min 1 mm and max 3 mm on top, min 2 mm and max 8 mm on bottom.
    set_height(&mut s, TALL, Some(HeightLimit { top: range(None, Some(5)), bottom: HeightRange::default() }));
    set_height(&mut s, LOW, Some(HeightLimit { top: range(Some(1), Some(3)), bottom: range(Some(2), Some(8)) }));

    // Only tall: its max alone.
    assert_eq!(s.board.height_limits_at(pt(mm(5), mm(5)), BoardSide::Top), range(None, Some(5)));
    // Both: the larger minimum and the smaller maximum.
    assert_eq!(s.board.height_limits_at(pt(mm(15), mm(15)), BoardSide::Top), range(Some(1), Some(3)));
    // Only low.
    assert_eq!(s.board.height_limits_at(pt(mm(25), mm(25)), BoardSide::Top), range(Some(1), Some(3)));
    // Outside both: no limit.
    assert_eq!(s.board.height_limits_at(pt(mm(50), mm(50)), BoardSide::Top), HeightRange::default());

    // Top and bottom differ: tall limits the top only, low limits both, each side reads its own.
    assert_eq!(s.board.height_limits_at(pt(mm(15), mm(15)), BoardSide::Bottom), range(Some(2), Some(8)));
    assert_eq!(s.board.height_limits_at(pt(mm(5), mm(5)), BoardSide::Bottom), HeightRange::default());
    assert_eq!(s.board.height_limits_at(pt(mm(25), mm(5)), BoardSide::Bottom), HeightRange::default());

    // Round trip: the height data reattaches to its zone, the outline stays the zone's.
    s.save(Some(p.as_path())).unwrap();
    let text = std::fs::read_to_string(&p).unwrap();
    assert!(text.contains(r#"(property "ticad:height_limit""#), "board-level property missing");
    assert!(text.contains(TALL) && text.contains(LOW));
    let back = Session::open(Path::new(&p)).unwrap().board;
    assert_eq!(back.zones.len(), 2);
    let tall = back.zones.iter().find(|z| z.uuid == TALL).unwrap();
    assert_eq!(tall.outline, vec![vec![pt(0, 0), pt(mm(20), 0), pt(mm(20), mm(20)), pt(0, mm(20))]]);
    assert_eq!(tall.name, "tall");
    assert_eq!(
        height_of(&Session::open(&p).unwrap(), TALL),
        Some(HeightLimit { top: range(None, Some(5)), bottom: HeightRange::default() })
    );
    assert_eq!(back.height_limits_at(pt(mm(15), mm(15)), BoardSide::Top), range(Some(1), Some(3)));
    assert_eq!(back.height_limits_at(pt(mm(15), mm(15)), BoardSide::Bottom), range(Some(2), Some(8)));
    assert_eq!(back.height_limits_at(pt(mm(5), mm(5)), BoardSide::Top), range(None, Some(5)));

    // Clearing the height of one zone keeps the other; clearing both removes the property.
    let mut s = Session::open(&p).unwrap();
    set_height(&mut s, LOW, None);
    s.save(Some(p.as_path())).unwrap();
    let back = Session::open(&p).unwrap();
    assert_eq!(height_of(&back, LOW), None);
    assert!(height_of(&back, TALL).is_some());
    let mut s = back;
    set_height(&mut s, TALL, None);
    s.save(Some(p.as_path())).unwrap();
    let text = std::fs::read_to_string(&p).unwrap();
    assert!(!text.contains("ticad:height_limit"));
}

// req: REQ_BRD_148
#[test]
fn height_data_is_dropped_with_its_zone() {
    let dir = TmpDir::new("delete-zone");
    let p = dir.board();
    std::fs::write(&p, BOARD).unwrap();
    let mut s = Session::open(&p).unwrap();
    set_height(&mut s, TALL, Some(HeightLimit { top: range(None, Some(5)), bottom: HeightRange::default() }));
    set_height(&mut s, LOW, Some(HeightLimit { top: range(Some(1), Some(3)), bottom: range(Some(2), Some(8)) }));
    s.save(Some(p.as_path())).unwrap();

    // Delete the low zone: its height data leaves the file, the tall zone keeps its own.
    let mut s = Session::open(&p).unwrap();
    s.board.zones.retain(|z| z.uuid != LOW);
    s.save(Some(p.as_path())).unwrap();
    let text = std::fs::read_to_string(&p).unwrap();
    assert!(!text.contains(LOW), "deleted zone still in the file");
    assert!(text.contains(TALL));
    let back = Session::open(&p).unwrap().board;
    assert_eq!(back.height_limits_at(pt(mm(25), mm(25)), BoardSide::Top), HeightRange::default());
    assert_eq!(back.height_limits_at(pt(mm(5), mm(5)), BoardSide::Top), range(None, Some(5)));

    // Delete the tall zone too: no height data is left, so the property is removed.
    let mut s = Session::open(&p).unwrap();
    s.board.zones.retain(|z| z.uuid != TALL);
    s.save(Some(p.as_path())).unwrap();
    let text = std::fs::read_to_string(&p).unwrap();
    assert!(!text.contains("ticad:height_limit"));
}
