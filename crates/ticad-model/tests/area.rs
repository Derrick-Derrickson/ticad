//! Rule areas: forbidden object types (keep-outs) and keep-in areas.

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

/// Square from (x0, y0) to (x1, y1), in mm.
fn square(x0: i64, y0: i64, x1: i64, y1: i64) -> Vec<Point> {
    vec![pt(mm(x0), mm(y0)), pt(mm(x1), mm(y0)), pt(mm(x1), mm(y1)), pt(mm(x0), mm(y1))]
}

/// A zone that is a keep-out with the given flags on the given layers.
fn keepout_zone(layers: LayerSet, k: Keepout) -> Zone {
    Zone {
        net: NetId::NONE,
        layers,
        name: "ko".into(),
        priority: 0,
        outline: vec![square(0, 0, 10, 10)],
        fills: vec![],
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
    let mut k = Keepout::default();
    k.footprints = true;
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
        name: "keep".into(),
        outline: vec![square(0, 0, 20, 20)],
        layers: LayerSet::all_copper(),
        forbids: Forbids::default(),
        keep_in: Some(KeepIn::Placement),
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

// req: REQ_BRD_147
#[test]
fn req_brd_147_routing_keep_in() {
    let area = RuleArea {
        name: "route".into(),
        outline: vec![square(0, 0, 20, 20)],
        layers: LayerSet::single(LayerId::F_CU),
        forbids: Forbids::default(),
        keep_in: Some(KeepIn::Routing),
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
