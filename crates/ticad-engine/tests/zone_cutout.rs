//! T2.462: Zone cut-outs (`zone.cutout`) and copper-excluding rule areas (`zone.keepout`).
//! Each test writes only into a fresh directory under the system temp dir and removes it on drop.

use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use ticad_core::Op;
use ticad_engine::flip::{flip_items, FlipAxis};
use ticad_engine::structure::{AreaMark, ZoneSettings};
use ticad_engine::transform::{move_items, rotate_items, MoveTarget, RotatePivot};
use ticad_engine::{Engine, Outline};
use ticad_geom::poly::{contains, Polys};
use ticad_geom::prim::P;
use ticad_geom::CopperIndex;
use ticad_model::area::ObjectKind;
use ticad_model::board::{DrillInfo, UnusedLayers, Via};
use ticad_model::layer::LayerId;
use ticad_model::padstack::Padstack;
use ticad_model::units::{mm_f64, Point};
use ticad_model::{Board, NetId};
use ticad_route::{Outcome, Route, Start};

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> TempDir {
        static N: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "ticad_zone_cutout_{}_{}_{}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed),
            tag
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        TempDir(dir)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn add_via_on_net(e: &mut Engine, x: f64, y: f64, net: &str) {
    let uuid = ticad_core::new_uuid();
    let via = Via {
        pos: Point::mm(x, y),
        size: mm_f64(0.8),
        drill: mm_f64(0.4),
        layers: (LayerId::F_CU, LayerId::B_CU),
        net: NetId::NONE,
        locked: false,
        unused: UnusedLayers::default(),
        padstack: Padstack::default(),
        uuid: uuid.clone(),
        drill_info: DrillInfo::default(),
    };
    e.apply(vec![
        Op::AddVia(via),
        Op::SetNet { uuid, net: net.into() },
    ])
    .unwrap();
}

fn new_board(tag: &str, w: f64, h: f64) -> (TempDir, PathBuf, Engine) {
    let dir = TempDir::new(tag);
    let path = dir.0.join("board.kicad_pcb");
    let mut e = Engine::new();
    e.new_board(
        &path,
        4,
        &[],
        Some(Outline::Rect { x0: 0.0, y0: 0.0, x1: w, y1: h, r: 0.0 }),
    )
    .unwrap();
    add_via_on_net(&mut e, 5.0, 5.0, "GND");
    (dir, path, e)
}

fn fill_covers(b: &Board, zone_name: &str, layer: LayerId, x: f64, y: f64) -> bool {
    let pt = P::from(Point::mm(x, y));
    let z = b.zones.iter().find(|z| z.name == zone_name).expect("zone exists");
    let rings: Vec<Vec<P>> = z
        .fills
        .iter()
        .filter(|(l, _)| *l == layer)
        .map(|(_, pts)| pts.iter().map(|p| P::from(*p)).collect())
        .collect();
    if rings.is_empty() {
        return false;
    }
    contains(&Polys::from(rings), pt)
}

// req: REQ_RTE_124
#[test]
fn req_rte_124_cutout_removes_fill_on_its_layer_only() {
    let (_dir, _path, mut e) = new_board("req_124", 40.0, 40.0);
    let zs = ZoneSettings::parse(&["name=gnd_zone", "islands=keep"]).unwrap();
    e.add_zone(
        Some("GND"),
        &["F.Cu".into(), "B.Cu".into()],
        Some(Outline::Rect { x0: 2.0, y0: 2.0, x1: 38.0, y1: 38.0, r: 0.0 }),
        &zs,
    )
    .unwrap();

    let b = e.board().unwrap();
    assert!(fill_covers(b, "gnd_zone", LayerId::F_CU, 15.0, 15.0), "F.Cu filled before cutout");
    assert!(fill_covers(b, "gnd_zone", LayerId::B_CU, 15.0, 15.0), "B.Cu filled before cutout");

    e.add_zone_cutout(
        "gnd_zone",
        "F.Cu",
        &[(12.0, 12.0), (18.0, 12.0), (18.0, 18.0), (12.0, 18.0)],
    )
    .unwrap();

    let b = e.board().unwrap();
    assert!(!fill_covers(b, "gnd_zone", LayerId::F_CU, 15.0, 15.0), "F.Cu cutout removes fill inside hole");
    assert!(fill_covers(b, "gnd_zone", LayerId::F_CU, 8.0, 8.0), "F.Cu still filled outside cutout");
    assert!(fill_covers(b, "gnd_zone", LayerId::B_CU, 15.0, 15.0), "B.Cu fill unaffected by F.Cu cutout");

    // One undo restores the fill.
    e.undo().unwrap();
    let b = e.board().unwrap();
    assert!(fill_covers(b, "gnd_zone", LayerId::F_CU, 15.0, 15.0), "undo restores F.Cu fill");

    e.redo().unwrap();
    let b = e.board().unwrap();
    assert!(!fill_covers(b, "gnd_zone", LayerId::F_CU, 15.0, 15.0), "redo reapplies cutout");
}

// req: REQ_RTE_125
#[test]
fn req_rte_125_rule_area_excludes_fill_tracks_vias_or_pads_per_flag_and_layer() {
    let (_dir, _path, mut e) = new_board("req_125", 40.0, 40.0);
    let zs = ZoneSettings::parse(&["name=gnd_zone", "islands=keep"]).unwrap();
    e.add_zone(
        Some("GND"),
        &["F.Cu".into(), "B.Cu".into()],
        Some(Outline::Rect { x0: 2.0, y0: 2.0, x1: 38.0, y1: 38.0, r: 0.0 }),
        &zs,
    )
    .unwrap();

    // Rule area on F.Cu only: forbids fill and tracks, allows vias and pads.
    let ks_ft = ZoneSettings::parse(&[
        "name=ko_fill_track",
        "fill=no",
        "tracks=no",
        "vias=yes",
        "pads=yes",
    ])
    .unwrap();
    e.add_area(
        &["F.Cu".into()],
        Some(Outline::Rect { x0: 10.0, y0: 10.0, x1: 16.0, y1: 16.0, r: 0.0 }),
        &ks_ft,
        &AreaMark::default(),
    )
    .unwrap();

    // Rule area on B.Cu only: forbids vias and pads, allows fill and tracks.
    let ks_vp = ZoneSettings::parse(&[
        "name=ko_via_pad",
        "fill=yes",
        "tracks=yes",
        "vias=no",
        "pads=no",
    ])
    .unwrap();
    e.add_area(
        &["B.Cu".into()],
        Some(Outline::Rect { x0: 22.0, y0: 10.0, x1: 28.0, y1: 16.0, r: 0.0 }),
        &ks_vp,
        &AreaMark::default(),
    )
    .unwrap();

    e.fill_zones().unwrap();
    let b = e.board().unwrap();

    // Fill exclusion per flag and layer:
    assert!(!fill_covers(b, "gnd_zone", LayerId::F_CU, 13.0, 13.0), "fill=no excludes F.Cu fill");
    assert!(fill_covers(b, "gnd_zone", LayerId::B_CU, 13.0, 13.0), "B.Cu fill unaffected by F.Cu rule area");
    assert!(fill_covers(b, "gnd_zone", LayerId::B_CU, 25.0, 13.0), "fill=yes keeps B.Cu fill");

    // Pad exclusion per flag and layer via RuleArea::permits:
    let areas = b.areas();
    let ko_ft = areas.iter().find(|a| a.name == "ko_fill_track").unwrap();
    let ko_vp = areas.iter().find(|a| a.name == "ko_via_pad").unwrap();
    assert!(ko_ft.permits(ObjectKind::Pad, &[Point::mm(13.0, 13.0)], LayerId::F_CU), "pads=yes allows pad on F.Cu");
    assert!(!ko_vp.permits(ObjectKind::Pad, &[Point::mm(25.0, 13.0)], LayerId::B_CU), "pads=no forbids pad on B.Cu");
    assert!(ko_vp.permits(ObjectKind::Pad, &[Point::mm(25.0, 13.0)], LayerId::F_CU), "pads=no on B.Cu allows pad on F.Cu");

    // Route session step check: track into no-tracks area on F.Cu is rejected, B.Cu is accepted.
    let idx = CopperIndex::build(b);
    let mut r_f = Route::begin(
        b,
        &idx,
        Start::Point { at: Point::mm(5.0, 13.0), layer: LayerId::F_CU, net: Some("GND") },
        None,
        None,
    )
    .unwrap();
    assert!(
        matches!(r_f.to(b, &idx, Point::mm(13.0, 13.0)), Outcome::Rejected { .. }),
        "route step into tracks=no rule area on F.Cu must be rejected"
    );

    let mut r_b = Route::begin(
        b,
        &idx,
        Start::Point { at: Point::mm(5.0, 13.0), layer: LayerId::B_CU, net: Some("GND") },
        None,
        None,
    )
    .unwrap();
    assert!(
        matches!(r_b.to(b, &idx, Point::mm(13.0, 13.0)), Outcome::Accepted { .. }),
        "route step on B.Cu (outside F.Cu rule area) must be accepted"
    );

    // Via into vias=no area on B.Cu is rejected; into vias=yes area on F.Cu is accepted.
    let mut r_via_bad = Route::begin(
        b,
        &idx,
        Start::Point { at: Point::mm(25.0, 13.0), layer: LayerId::F_CU, net: Some("GND") },
        None,
        None,
    )
    .unwrap();
    assert!(
        matches!(r_via_bad.via(b, &idx, LayerId::B_CU), Outcome::Rejected { .. }),
        "via into vias=no rule area on B.Cu must be rejected"
    );

    let mut r_via_ok = Route::begin(
        b,
        &idx,
        Start::Point { at: Point::mm(13.0, 13.0), layer: LayerId::B_CU, net: Some("GND") },
        None,
        None,
    )
    .unwrap();
    assert!(
        matches!(r_via_ok.via(b, &idx, LayerId::F_CU), Outcome::Accepted { .. }),
        "via into vias=yes rule area on F.Cu must be accepted"
    );
}

#[test]
fn cutout_moves_with_its_zone() {
    let (_dir, _path, mut e) = new_board("move", 60.0, 60.0);
    let zs = ZoneSettings::parse(&["name=gnd_zone", "islands=keep"]).unwrap();
    e.add_zone(
        Some("GND"),
        &["F.Cu".into(), "B.Cu".into()],
        Some(Outline::Rect { x0: 2.0, y0: 2.0, x1: 22.0, y1: 22.0, r: 0.0 }),
        &zs,
    )
    .unwrap();
    e.add_zone_cutout(
        "gnd_zone",
        "F.Cu",
        &[(8.0, 8.0), (14.0, 8.0), (14.0, 14.0), (8.0, 14.0)],
    )
    .unwrap();

    let zone_uuid = e.board().unwrap().zones.iter().find(|z| z.name == "gnd_zone").unwrap().uuid.clone();
    let snap = e.snapshot().unwrap();
    let ops = move_items(&snap, &[zone_uuid], MoveTarget::Relative(Point::mm(20.0, 10.0))).unwrap();
    e.apply(ops).unwrap();
    e.fill_zones().unwrap();

    let b = e.board().unwrap();
    assert!(!fill_covers(b, "gnd_zone", LayerId::F_CU, 31.0, 21.0), "cutout moved with zone to (31, 21)");
    assert!(fill_covers(b, "gnd_zone", LayerId::F_CU, 25.0, 15.0), "zone copper moved to (25, 15)");
    assert!(fill_covers(b, "gnd_zone", LayerId::B_CU, 31.0, 21.0), "B.Cu fill moved without cutout");
}

#[test]
fn cutout_flips_with_its_zone() {
    let (_dir, _path, mut e) = new_board("flip", 40.0, 40.0);
    let zs = ZoneSettings::parse(&["name=gnd_zone", "islands=keep"]).unwrap();
    e.add_zone(
        Some("GND"),
        &["F.Cu".into()],
        Some(Outline::Rect { x0: 2.0, y0: 2.0, x1: 22.0, y1: 22.0, r: 0.0 }),
        &zs,
    )
    .unwrap();
    e.add_zone_cutout(
        "gnd_zone",
        "F.Cu",
        &[(4.0, 4.0), (8.0, 4.0), (8.0, 8.0), (4.0, 8.0)],
    )
    .unwrap();

    let zone_uuid = e.board().unwrap().zones.iter().find(|z| z.name == "gnd_zone").unwrap().uuid.clone();
    let snap = e.snapshot().unwrap();
    let ops = flip_items(&snap, &[zone_uuid], FlipAxis::TopBottom).unwrap();
    e.apply(ops).unwrap();
    e.fill_zones().unwrap();

    let b = e.board().unwrap();
    assert!(!fill_covers(b, "gnd_zone", LayerId::B_CU, 6.0, 18.0), "cutout flipped to B.Cu at (6, 18)");
    assert!(fill_covers(b, "gnd_zone", LayerId::B_CU, 6.0, 6.0), "old cutout spot on B.Cu is now filled");
    assert!(!fill_covers(b, "gnd_zone", LayerId::F_CU, 6.0, 18.0), "zone itself flipped off F.Cu");
}

#[test]
fn cutout_rotates_with_its_zone() {
    let (_dir, _path, mut e) = new_board("rotate", 40.0, 40.0);
    let zs = ZoneSettings::parse(&["name=gnd_zone", "islands=keep"]).unwrap();
    e.add_zone(
        Some("GND"),
        &["F.Cu".into(), "B.Cu".into()],
        Some(Outline::Rect { x0: 2.0, y0: 2.0, x1: 22.0, y1: 22.0, r: 0.0 }),
        &zs,
    )
    .unwrap();
    e.add_zone_cutout(
        "gnd_zone",
        "F.Cu",
        &[(4.0, 4.0), (8.0, 4.0), (8.0, 8.0), (4.0, 8.0)],
    )
    .unwrap();

    let zone_uuid = e.board().unwrap().zones.iter().find(|z| z.name == "gnd_zone").unwrap().uuid.clone();
    let snap = e.snapshot().unwrap();
    let ops = rotate_items(&snap, &[zone_uuid], 90.0, RotatePivot::Centre).unwrap();
    e.apply(ops).unwrap();
    e.fill_zones().unwrap();

    let b = e.board().unwrap();
    assert!(!fill_covers(b, "gnd_zone", LayerId::F_CU, 6.0, 18.0), "cutout rotated 90 deg CCW to (6, 18)");
    assert!(fill_covers(b, "gnd_zone", LayerId::F_CU, 6.0, 6.0), "old cutout spot (6, 6) is now filled");
    assert!(fill_covers(b, "gnd_zone", LayerId::B_CU, 6.0, 18.0), "B.Cu fill unaffected by F.Cu cutout");
}

#[test]
fn cutout_persists_across_save_and_reload() {
    let (_dir, path, mut e) = new_board("save", 40.0, 40.0);
    let zs = ZoneSettings::parse(&["name=gnd_zone", "islands=keep"]).unwrap();
    e.add_zone(
        Some("GND"),
        &["F.Cu".into(), "B.Cu".into()],
        Some(Outline::Rect { x0: 2.0, y0: 2.0, x1: 38.0, y1: 38.0, r: 0.0 }),
        &zs,
    )
    .unwrap();
    e.add_zone_cutout(
        "gnd_zone",
        "F.Cu",
        &[(12.0, 12.0), (18.0, 12.0), (18.0, 18.0), (12.0, 18.0)],
    )
    .unwrap();
    e.save(None).unwrap();

    let mut e2 = Engine::new();
    e2.open(&path).unwrap();
    e2.fill_zones().unwrap();
    let b2 = e2.board().unwrap();
    assert!(!fill_covers(b2, "gnd_zone", LayerId::F_CU, 15.0, 15.0), "reloaded F.Cu cutout still removes fill");
    assert!(fill_covers(b2, "gnd_zone", LayerId::B_CU, 15.0, 15.0), "reloaded B.Cu still filled");
}
