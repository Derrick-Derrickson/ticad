//! Rule areas: forbidden object types (keep-outs) and keep-in areas.
//!
//! Keep-out behaviour in the zone filler and router is tested in those crates
//! (`ticad-zone/tests/keepout_parity.rs`, `ticad-route/tests/keepout_parity.rs`).

use std::path::PathBuf;
use ticad_core::session::Session;
use ticad_model::area::{Forbids, KeepIn, ObjectKind, RuleArea};
use ticad_model::board::{Board, Keepout, NetId, Zone, ZoneConnection};
use ticad_model::layer::{LayerId, LayerSet};
use ticad_model::units::Point;

fn pt(x: i64, y: i64) -> Point {
    Point { x, y }
}

fn mm(v: i64) -> i64 {
    v * 1_000_000
}

fn pm(x: i64, y: i64) -> Point {
    pt(mm(x), mm(y))
}

/// Ring of the given points, in mm.
fn ring(points: &[(i64, i64)]) -> Vec<Point> {
    points.iter().map(|&(x, y)| pm(x, y)).collect()
}

/// A keep-in area on F.Cu with the given outline rings and mark.
fn keep_in_area(outline: Vec<Vec<Point>>, keep_in: KeepIn) -> RuleArea {
    RuleArea {
        uuid: "keep".into(),
        name: "keep".into(),
        outline,
        layers: LayerSet::single(LayerId::F_CU),
        forbids: Forbids::default(),
        keep_in: Some(keep_in),
        height: None,
        room: None,
    }
}

/// L-shaped outline: a 20 x 20 mm square with the top-right 10 x 10 mm corner cut out.
fn l_shape() -> Vec<Vec<Point>> {
    vec![ring(&[(0, 0), (20, 0), (20, 10), (10, 10), (10, 20), (0, 20)])]
}

/// Square from (x0, y0) to (x1, y1), in mm.
fn square(x0: i64, y0: i64, x1: i64, y1: i64) -> Vec<Point> {
    vec![pt(mm(x0), mm(y0)), pt(mm(x1), mm(y0)), pt(mm(x1), mm(y1)), pt(mm(x0), mm(y1))]
}

/// A zone that is a keep-out with the given flags on the given layers.
fn keepout_zone(layers: LayerSet, k: Keepout) -> Zone {
    keepout_zone_with(layers, k, vec![square(0, 0, 10, 10)])
}

fn keepout_zone_with(layers: LayerSet, k: Keepout, outline: Vec<Vec<Point>>) -> Zone {
    Zone {
        net: NetId::NONE,
        layers,
        name: "ko".into(),
        priority: 0,
        outline,
        fills: Default::default(),
        clearance: 0,
        min_thickness: 0,
        thermal_gap: 0,
        thermal_bridge_width: 0,
        keepout: Some(k),
        pad_connection: ZoneConnection::Full,
        island_removal: 0,
        min_island_area: 0.0,
        filled: false,
        teardrop: false,
        smoothing: None,
        uuid: "ko-1".into(),
    }
}

/// A directory for one test's board, removed when the guard drops (also on panic).
struct Tmp(PathBuf);

impl Tmp {
    fn new(name: &str) -> Tmp {
        let d = std::env::temp_dir().join(format!("ticad-area-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        Tmp(d)
    }
    fn board(&self) -> PathBuf {
        self.0.join("b.kicad_pcb")
    }
}

impl Drop for Tmp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

const ALL_KINDS: [ObjectKind; 5] =
    [ObjectKind::Track, ObjectKind::Via, ObjectKind::Pad, ObjectKind::Zone, ObjectKind::Footprint];

// req: REQ_BRD_145
#[test]
fn req_brd_145_rule_area_forbids_chosen_object_types() {
    // Each type flag on the chosen layer only: the keep-out forbids exactly that type there.
    for forbidden in ALL_KINDS {
        let mut k = Keepout::default();
        match forbidden {
            ObjectKind::Track => k.tracks = true,
            ObjectKind::Via => k.vias = true,
            ObjectKind::Pad => k.pads = true,
            ObjectKind::Zone => k.copperpour = true,
            ObjectKind::Footprint => k.footprints = true,
        }
        let mut b = Board::new();
        b.zones.push(keepout_zone(LayerSet::single(LayerId::F_CU), k));
        let areas = b.rule_areas();
        assert_eq!(areas.len(), 1);
        let inside = [pt(mm(5), mm(5))];
        let outside = [pt(mm(50), mm(50))];
        for kind in ALL_KINDS {
            let forbidden_here = kind == forbidden;
            assert_eq!(
                areas[0].permits(kind, &inside, LayerId::F_CU),
                !forbidden_here,
                "{kind:?} inside on F.Cu with {forbidden:?} forbidden"
            );
            // Other layers are not covered by the area.
            assert!(areas[0].permits(kind, &inside, LayerId::B_CU));
            // Outside the outline nothing is forbidden.
            assert!(areas[0].permits(kind, &outside, LayerId::F_CU));
        }
    }
    // A shape that only partly overlaps the keep-out still counts as overlapping it.
    let k = Keepout { footprints: true, ..Default::default() };
    let mut b = Board::new();
    b.zones.push(keepout_zone(LayerSet::single(LayerId::F_CU), k));
    let area = &b.rule_areas()[0];
    assert!(!area.permits(ObjectKind::Footprint, &square(8, 8, 14, 14), LayerId::F_CU));
    assert!(area.permits(ObjectKind::Footprint, &square(12, 12, 14, 14), LayerId::F_CU));
    // The old accessor still reports the flags.
    let k = Keepout { tracks: true, footprints: true, ..Default::default() };
    let z = keepout_zone(LayerSet::single(LayerId::F_CU), k.clone());
    assert_eq!(z.keepout(), Some(&k));
    assert_eq!(
        RuleArea::from_zone(&z).unwrap().forbids,
        Forbids { track: true, via: false, pad: false, zone: false, footprint: true }
    );
}

// req: REQ_BRD_146
#[test]
fn req_brd_146_placement_keep_in() {
    let area = RuleArea {
        uuid: "keep".into(),
        name: "keep".into(),
        outline: vec![square(0, 0, 20, 20)],
        layers: LayerSet::all_copper(),
        forbids: Forbids::default(),
        keep_in: Some(KeepIn::Placement),
        height: None,
        room: None,
    };
    // A footprint fully inside is permitted; one outside, or straddling the edge, is not.
    let inside = square(2, 2, 6, 6);
    let outside = square(30, 30, 34, 34);
    let straddling = square(18, 5, 24, 9);
    assert!(area.permits(ObjectKind::Footprint, &inside, LayerId::F_CU));
    assert!(!area.permits(ObjectKind::Footprint, &outside, LayerId::F_CU));
    assert!(!area.permits(ObjectKind::Footprint, &straddling, LayerId::F_CU));
    // Placement keep-in does not restrict routing.
    assert!(area.permits(ObjectKind::Track, &outside, LayerId::F_CU));
}

#[test]
fn placement_keep_in_on_concave_outline() {
    let area = keep_in_area(l_shape(), KeepIn::Placement);
    // Footprints in the two arms are inside; one in the notch is not.
    assert!(area.permits(ObjectKind::Footprint, &square(2, 2, 6, 6), LayerId::F_CU));
    assert!(area.permits(ObjectKind::Footprint, &ring(&[(2, 12), (6, 12), (6, 18), (2, 18)]), LayerId::F_CU));
    assert!(!area.permits(ObjectKind::Footprint, &ring(&[(12, 12), (18, 12), (18, 18), (12, 18)]), LayerId::F_CU));
    // A footprint straddling the notch corner, with its vertices in the arms, is not inside.
    assert!(!area.permits(ObjectKind::Footprint, &ring(&[(8, 8), (12, 8), (12, 12), (8, 12)]), LayerId::F_CU));
}

#[test]
fn placement_keep_in_hole_and_enclosing_shape() {
    // A 30 x 30 mm area with a 10 x 10 mm hole in its middle.
    let area = keep_in_area(vec![square(0, 0, 30, 30), square(10, 10, 20, 20)], KeepIn::Placement);
    // Inside the area, away from the hole: permitted.
    assert!(area.permits(ObjectKind::Footprint, &square(2, 2, 8, 8), LayerId::F_CU));
    // Hole vertices inside a shape that wraps around the hole: the shape covers part of the
    // hole, so it is not inside the area, although every vertex of it is.
    assert!(!area.permits(ObjectKind::Footprint, &square(5, 5, 25, 25), LayerId::F_CU));
    // A shape exactly the size of the hole covers the hole's interior.
    assert!(!area.permits(ObjectKind::Footprint, &square(10, 10, 20, 20), LayerId::F_CU));
    // A shape in the hole is outside the area.
    assert!(!area.permits(ObjectKind::Footprint, &square(12, 12, 14, 14), LayerId::F_CU));
}

// req: REQ_BRD_147
#[test]
fn req_brd_147_routing_keep_in() {
    let area = RuleArea {
        uuid: "route".into(),
        name: "route".into(),
        outline: vec![square(0, 0, 20, 20)],
        layers: LayerSet::single(LayerId::F_CU),
        forbids: Forbids::default(),
        keep_in: Some(KeepIn::Routing),
        height: None,
        room: None,
    };
    let inside = [pt(mm(10), mm(10))];
    let outside = [pt(mm(30), mm(10))];
    assert!(area.permits(ObjectKind::Track, &inside, LayerId::F_CU));
    assert!(area.permits(ObjectKind::Via, &inside, LayerId::F_CU));
    assert!(!area.permits(ObjectKind::Track, &outside, LayerId::F_CU));
    assert!(!area.permits(ObjectKind::Via, &outside, LayerId::F_CU));
    // Routing keep-in restricts tracks and vias only, and only on its layers.
    assert!(area.permits(ObjectKind::Footprint, &outside, LayerId::F_CU));
    assert!(area.permits(ObjectKind::Track, &outside, LayerId::B_CU));
}

#[test]
fn routing_keep_in_two_point_track() {
    let area = keep_in_area(vec![square(0, 0, 20, 20)], KeepIn::Routing);
    // A track wholly inside, and one from inside to outside.
    assert!(area.permits(ObjectKind::Track, &ring(&[(2, 2), (18, 18)]), LayerId::F_CU));
    assert!(!area.permits(ObjectKind::Track, &ring(&[(18, 5), (24, 5)]), LayerId::F_CU));
    // Both ends on the outline, the track running along the inside: inside.
    assert!(area.permits(ObjectKind::Track, &ring(&[(0, 5), (20, 5)]), LayerId::F_CU));
    // Wholly outside.
    assert!(!area.permits(ObjectKind::Track, &ring(&[(25, 5), (25, 15)]), LayerId::F_CU));
}

#[test]
fn routing_keep_in_concave_outline() {
    let area = keep_in_area(l_shape(), KeepIn::Routing);
    // Through both arms, bending at the reflex corner (10, 10): inside.
    assert!(area.permits(ObjectKind::Track, &ring(&[(15, 5), (5, 15)]), LayerId::F_CU));
    // Along the bottom arm, and inside the left arm: inside.
    assert!(area.permits(ObjectKind::Track, &ring(&[(2, 5), (18, 5)]), LayerId::F_CU));
    assert!(area.permits(ObjectKind::Track, &ring(&[(5, 15), (5, 2)]), LayerId::F_CU));
    // Both ends on the boundary, the track crossing the notch: not inside, although it meets
    // the outline only at its ends.
    assert!(!area.permits(ObjectKind::Track, &ring(&[(20, 10), (10, 20)]), LayerId::F_CU));
    // Ends on the outline and touching the notch's edge in the middle: still through the notch.
    assert!(!area.permits(ObjectKind::Track, &ring(&[(15, 5), (15, 15)]), LayerId::F_CU));
    // Vias and tracks through the notch are both refused.
    assert!(!area.permits(ObjectKind::Via, &[pm(15, 15)], LayerId::F_CU));
}

#[test]
fn routing_keep_in_hole() {
    let area = keep_in_area(vec![square(0, 0, 30, 30), square(10, 10, 20, 20)], KeepIn::Routing);
    // Tracks that run around the hole in the area are fine; one through the hole is not.
    assert!(area.permits(ObjectKind::Track, &ring(&[(2, 2), (28, 2)]), LayerId::F_CU));
    assert!(!area.permits(ObjectKind::Track, &ring(&[(5, 15), (25, 15)]), LayerId::F_CU));
    // A track whose ends lie on the hole's boundary and that runs through the hole.
    assert!(!area.permits(ObjectKind::Track, &ring(&[(10, 10), (20, 20)]), LayerId::F_CU));
}

#[test]
fn keep_in_mark_leaves_keepout_flags_unchanged() {
    // A keep-in is a keep-out zone with a mark: its forbidden types read the same.
    let k = Keepout { tracks: true, ..Default::default() };
    let mut b = Board::new();
    b.zones.push(keepout_zone(LayerSet::single(LayerId::F_CU), Keepout { keep_in: Some(KeepIn::Routing), ..k.clone() }));
    let a = &b.rule_areas()[0];
    assert_eq!(a.forbids, Forbids { track: true, via: false, pad: false, zone: false, footprint: false });
    assert_eq!(a.keep_in, Some(KeepIn::Routing));
    // The same zone without the mark is an ordinary keep-out.
    b.zones[0].keepout = Some(k);
    assert_eq!(b.rule_areas()[0].keep_in, None);
}

/// A board with two keep-out zones (zone nodes, as KiCad writes them): a 30 x 30 mm area with a
/// 10 x 10 mm hole, and an L-shaped one. Their keep-in marks are not in the file.
const BOARD: &str = r#"(kicad_pcb (version 20240108) (generator "pcbnew")
	(general (thickness 1.6))
	(layers (0 "F.Cu" signal) (31 "B.Cu" signal))
	(setup (pad_to_mask_clearance 0))
	(net 0 "")
	(zone (net 0) (net_name "") (layer "F.Cu") (uuid "11111111-aaaa-4bbb-8ccc-000000000001") (name "place") (hatch edge 0.5) (connect_pads (clearance 0)) (min_thickness 0.25)
		(keepout (tracks allowed) (vias allowed) (pads allowed) (copperpour allowed) (footprints allowed))
		(polygon (pts (xy 0 0) (xy 30 0) (xy 30 30) (xy 0 30)))
		(polygon (pts (xy 10 10) (xy 20 10) (xy 20 20) (xy 10 20)))
	)
	(zone (net 0) (net_name "") (layer "F.Cu") (uuid "11111111-aaaa-4bbb-8ccc-000000000002") (name "route") (hatch edge 0.5) (connect_pads (clearance 0)) (min_thickness 0.25)
		(keepout (tracks allowed) (vias allowed) (pads allowed) (copperpour allowed) (footprints allowed))
		(polygon (pts (xy 0 0) (xy 20 0) (xy 20 10) (xy 10 10) (xy 10 20) (xy 0 20)))
	)
)
"#;

const PLACE: &str = "11111111-aaaa-4bbb-8ccc-000000000001";
const ROUTE: &str = "11111111-aaaa-4bbb-8ccc-000000000002";

fn set_mark(s: &mut Session, uuid: &str, k: Option<KeepIn>) {
    let z = s.board.zones.iter_mut().find(|z| z.uuid == uuid).expect("zone");
    z.keepout.as_mut().expect("keep-out zone").keep_in = k;
}

// req: REQ_BRD_146, REQ_BRD_147
#[test]
fn keep_ins_round_trip_through_kicad_file() {
    let dir = Tmp::new("keep-in");
    let p = dir.board();
    std::fs::write(&p, BOARD).unwrap();
    let mut s = Session::open(&p).unwrap();
    assert_eq!(s.board.rule_areas().len(), 2);
    assert!(s.board.rule_areas().iter().all(|a| a.keep_in.is_none()));
    // Mark the first zone as a placement keep-in and the second as a routing keep-in.
    set_mark(&mut s, PLACE, Some(KeepIn::Placement));
    set_mark(&mut s, ROUTE, Some(KeepIn::Routing));
    s.save(Some(p.as_path())).unwrap();

    // The marks are one board-level property keyed by zone uuid; zone nodes are unchanged.
    let text = std::fs::read_to_string(&p).unwrap();
    assert!(text.contains(r#"(property "ticad:keep_in""#), "board-level property missing");
    assert!(text.contains(PLACE) && text.contains(ROUTE));
    let back = Session::open(&p).unwrap().board;
    let areas = back.rule_areas();
    assert_eq!(areas.len(), 2);
    let got_place = areas.iter().find(|a| a.uuid == PLACE).expect("placement keep-in survives");
    let got_route = areas.iter().find(|a| a.uuid == ROUTE).expect("routing keep-in survives");
    assert_eq!(got_place.keep_in, Some(KeepIn::Placement));
    assert_eq!(got_place.name, "place");
    assert_eq!(got_place.outline, vec![square(0, 0, 30, 30), square(10, 10, 20, 20)]);
    assert_eq!(got_route.keep_in, Some(KeepIn::Routing));
    assert_eq!(got_route.outline, vec![l_shape()[0].clone()]);
    assert_eq!(got_route.layers, LayerSet::single(LayerId::F_CU));
    // The reloaded areas still permit and refuse as the in-memory ones do.
    assert!(!got_place.permits(ObjectKind::Footprint, &square(5, 5, 25, 25), LayerId::F_CU));
    assert!(got_place.permits(ObjectKind::Footprint, &square(2, 2, 8, 8), LayerId::F_CU));
    assert!(!got_route.permits(ObjectKind::Track, &ring(&[(20, 10), (10, 20)]), LayerId::F_CU));
    assert!(got_route.permits(ObjectKind::Track, &ring(&[(15, 5), (5, 15)]), LayerId::F_CU));

    // Clearing one mark keeps the other; clearing both removes the property from the file.
    let mut s = Session::open(&p).unwrap();
    set_mark(&mut s, ROUTE, None);
    s.save(Some(p.as_path())).unwrap();
    let back = Session::open(&p).unwrap().board;
    let get = |u: &str| back.rule_areas().into_iter().find(|a| a.uuid == u).unwrap().keep_in;
    assert_eq!(get(PLACE), Some(KeepIn::Placement));
    assert_eq!(get(ROUTE), None);
    let mut s = Session::open(&p).unwrap();
    set_mark(&mut s, PLACE, None);
    s.save(Some(p.as_path())).unwrap();
    let text = std::fs::read_to_string(&p).unwrap();
    assert!(!text.contains("ticad:keep_in"));
}
