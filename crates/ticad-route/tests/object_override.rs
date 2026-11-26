//! Per-object overrides replace the rule value in DRC and in the finishing router (REQ_RUL_011).
use std::time::Duration;
use ticad_model::read::from_sexpr;
use ticad_model::{Board, LayerId, NetId, Point, Track, TrackGeom};
use ticad_route::finish::{finish, FinishOptions};
use ticad_sexpr::parse;

const MM: f64 = 1_000_000.0;

/// Net B has two pads at (-5, 0) and (5, 0) mm; net A has one pad at (0, 0.5) mm, 1 mm wide, so
/// its lower edge is 0.25 mm above the straight line between the B pads. `pad_clearance` is the
/// override on that A pad (in mm), if any.
fn pcb(pad_clearance: Option<f64>) -> String {
    let clr = pad_clearance.map(|c| format!(" (clearance {c})")).unwrap_or_default();
    format!(
        r#"(kicad_pcb (version 20240108) (generator "pcbnew")
  (layers (0 "F.Cu" signal) (31 "B.Cu" signal))
  (net 0 "") (net 1 "A") (net 2 "B")
  (footprint "L:b" (layer "F.Cu") (uuid "00000000-0000-0000-0000-000000000501") (at 0 0)
    (pad "1" smd rect (at -5 0 0) (size 0.5 0.5) (layers "F.Cu") (net 2 "B") (uuid "00000000-0000-0000-0000-000000000502"))
    (pad "2" smd rect (at 5 0 0) (size 0.5 0.5) (layers "F.Cu") (net 2 "B") (uuid "00000000-0000-0000-0000-000000000503")))
  (footprint "L:a" (layer "F.Cu") (uuid "00000000-0000-0000-0000-000000000504") (at 0 0.5)
    (pad "1" smd rect (at 0 0 0) (size 1 0.5) (layers "F.Cu") (net 1 "A"){clr} (uuid "00000000-0000-0000-0000-000000000505")))
)"#
    )
}

/// The board with the rule `clearance 0.25 mm` and the optional pad override.
fn board(pad_clearance: Option<f64>) -> Board {
    let mut b = from_sexpr(&parse(&pcb(pad_clearance)).unwrap()).unwrap();
    b.custom_rules = "(rule \"clearance 0.25\" (constraint clearance (min 0.25mm)))".to_owned();
    b
}

/// A straight 0.2 mm track on F.Cu for net B between the two B pads.
fn straight_track() -> Track {
    let p = |x: f64| Point { x: (x * MM) as i64, y: 0 };
    Track {
        geom: TrackGeom::Segment { a: p(-5.0), b: p(5.0) },
        width: (0.2 * MM) as i64,
        layer: LayerId::F_CU,
        net: NetId(2),
        locked: false,
        uuid: "00000000-0000-0000-0000-000000000510".into(),
    }
}

// req: REQ_RUL_011
#[test]
fn req_rul_011_pad_override_changes_drc_result() {
    // The rule value (0.25 mm) flags the 0.15 mm gap between the track and the A pad.
    let mut rule_only = board(None);
    rule_only.tracks.push(straight_track());
    let idx = ticad_geom::index::CopperIndex::build(&rule_only);
    let hit = ticad_drc::run(&rule_only, &idx, &ticad_drc::DrcOptions::default());
    assert!(
        hit.iter().any(|v| v.kind.contains("clearance")),
        "the rule value must flag the gap: {:?}",
        hit.iter().map(|v| v.kind).collect::<Vec<_>>()
    );

    // With a 0.1 mm override on the A pad the override replaces the rule value, so the same gap
    // is clean.
    let mut overridden = board(Some(0.1));
    overridden.tracks.push(straight_track());
    let idx = ticad_geom::index::CopperIndex::build(&overridden);
    let clean = ticad_drc::run(&overridden, &idx, &ticad_drc::DrcOptions::default());
    assert!(
        clean.iter().all(|v| !v.kind.contains("clearance")),
        "{:?}",
        clean.iter().map(|v| v.kind).collect::<Vec<_>>()
    );
}

// req: REQ_RUL_011
#[test]
fn req_rul_011_pad_override_changes_router_path() {
    let opts = FinishOptions { budget: Duration::from_secs(20), rip: false, ..Default::default() };
    let straight = |t: &Track| {
        let (a, e) = t.endpoints();
        a.y == 0 && e.y == 0
    };
    // With the rule value the router keeps 0.25 mm from the A pad, so B cannot run straight
    // between its pads and goes around.
    let f = finish(&board(None), &opts);
    assert_eq!(f.routed, 1, "{:?}", f.log);
    assert!(!f.added_tracks.iter().all(straight), "rule value: {:?}", f.added_tracks);

    // With the 0.1 mm override the straight connection is legal and the router takes it.
    let g = finish(&board(Some(0.1)), &opts);
    assert_eq!(g.routed, 1, "{:?}", g.log);
    assert!(g.added_tracks.iter().all(straight), "{:?}", g.added_tracks);
}
