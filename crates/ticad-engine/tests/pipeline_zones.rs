//! The zone staleness stage: which zone fills are marked out of date after a commit, that a
//! refill clears the marks, and that the DRC reply warns about stale fills.
use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use ticad_core::ops::Op;
use ticad_engine::Engine;
use ticad_model::{Board, LayerId, NetId, Point, Rect, Track, TrackGeom, Zone};

/// Removes the temporary board directory when the test ends.
struct TempDir(PathBuf);
impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// An engine with a copy of the stickhub corpus board open (five zones, two of them on F.Cu and
/// B.Cu each), so nothing can write the corpus file.
fn open() -> (Engine, TempDir) {
    static N: AtomicUsize = AtomicUsize::new(0);
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/boards/stickhub");
    let dir = TempDir(std::env::temp_dir().join(format!(
        "ticad-zones-{}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::SeqCst)
    )));
    fs::create_dir_all(&dir.0).unwrap();
    for f in ["StickHub.kicad_pcb", "StickHub.kicad_pro"] {
        fs::copy(src.join(f), dir.0.join(f)).unwrap();
    }
    let mut e = Engine::new();
    e.open(&dir.0.join("StickHub.kicad_pcb")).unwrap();
    (e, dir)
}

/// A 0.25 mm track from `a` to `b` on `layer`, on no net (so no zone is joined to it).
fn add_track(e: &mut Engine, layer: LayerId, a: Point, b: Point) {
    let t = Track {
        geom: TrackGeom::Segment { a, b },
        width: 250_000,
        layer,
        net: NetId(0),
        locked: false,
        uuid: String::new(),
    };
    e.s_mut().unwrap().apply(vec![Op::AddTrack(t)]).unwrap();
}

/// The bounding box of a zone outline, as the test computes it.
fn outline_box(z: &Zone) -> Rect {
    let mut r = Rect::EMPTY;
    for p in z.outline.iter().flatten() {
        r.add_point(*p);
    }
    r
}

/// The zones a 0.25 mm track on `layer` from `a` to `c` must mark: those on that layer whose
/// outline, grown by the zone's clearance, meets the track's bounding box.
fn zones_meeting(b: &Board, layer: LayerId, a: Point, c: Point) -> BTreeSet<String> {
    let track = Rect::from_points(a, c).inflate(125_000);
    b.zones
        .iter()
        .filter(|z| z.keepout.is_none() && z.layers.contains(layer))
        .filter(|z| outline_box(z).inflate(z.clearance).intersects(&track))
        .map(|z| z.uuid.clone())
        .collect()
}

/// A 2 mm horizontal track across the centre of zone `z`, as its two ends.
fn across(z: &Zone) -> (Point, Point) {
    let c = outline_box(z).center();
    (Point { x: c.x - 1_000_000, y: c.y }, Point { x: c.x + 1_000_000, y: c.y })
}

#[test]
fn zones_marked_stale_only_where_dirty_rects_meet_them() {
    let (mut e, _dir) = open();
    assert!(e.stale_zones().unwrap().is_empty(), "a freshly opened board has no stale zone");
    let board = e.board().unwrap().clone();
    let zones: Vec<&Zone> = board.zones.iter().filter(|z| z.keepout.is_none()).collect();
    assert!(zones.len() >= 3, "the corpus board needs several zones for this test");

    // A track across the first (F.Cu) zone marks that zone, and only the zones it meets.
    let (a, c) = across(zones[0]);
    let mut want = zones_meeting(&board, LayerId::F_CU, a, c);
    assert!(want.contains(&zones[0].uuid));
    assert!(want.len() < zones.len(), "a track must leave some zone unmarked");
    add_track(&mut e, LayerId::F_CU, a, c);
    assert_eq!(e.stale_zones().unwrap(), want);

    // A track at a corner of the board, far from the zones it does not meet, adds only the zones
    // it meets.
    let bb = board.bbox();
    let corner = Point { x: bb.min.x + 1_000, y: bb.min.y + 1_000 };
    want.extend(zones_meeting(&board, LayerId::F_CU, corner, corner));
    add_track(&mut e, LayerId::F_CU, corner, corner);
    assert_eq!(e.stale_zones().unwrap(), want);
}

#[test]
fn fill_stale_equals_fill_all_result() {
    let (mut one, _d1) = open();
    let (mut all, _d2) = open();
    // Both start from fills that match the filler, so only the edit below makes anything stale.
    one.fill_zones().unwrap();
    all.fill_zones().unwrap();
    let board = one.board().unwrap().clone();
    let zone0 = board.zones.iter().find(|z| z.keepout.is_none()).unwrap();
    let (a, c) = across(zone0);
    add_track(&mut one, LayerId::F_CU, a, c);
    add_track(&mut all, LayerId::F_CU, a, c);
    assert!(!one.stale_zones().unwrap().is_empty(), "the edit must make a fill stale");

    one.fill_stale_zones().unwrap();
    all.fill_zones().unwrap();
    assert!(one.stale_zones().unwrap().is_empty(), "a refill clears the marks");
    assert!(all.stale_zones().unwrap().is_empty(), "a full refill clears the marks");
    let fills = |e: &Engine| -> Vec<(String, Vec<(LayerId, Vec<Point>)>)> {
        e.board().unwrap().zones.iter().map(|z| (z.uuid.clone(), z.fills.to_vec())).collect()
    };
    assert_eq!(fills(&one), fills(&all));
}

#[test]
fn drc_reply_warns_when_fills_are_stale() {
    let (mut e, _dir) = open();
    let before = e.drc(None, 30).unwrap();
    assert!(!before.starts_with("warning:"), "no warning on a fresh board");
    let board = e.board().unwrap().clone();
    let zone0 = board.zones.iter().find(|z| z.keepout.is_none()).unwrap();
    let (a, c) = across(zone0);
    add_track(&mut e, LayerId::F_CU, a, c);
    let warned = e.drc(None, 30).unwrap();
    assert!(warned.starts_with("warning: "), "the reply leads with a warning: {warned}");
    assert!(warned.contains("zone.fill_stale"));
    e.fill_stale_zones().unwrap();
    let after = e.drc(None, 30).unwrap();
    assert!(!after.starts_with("warning:"), "no warning once the fills are refilled");
}
