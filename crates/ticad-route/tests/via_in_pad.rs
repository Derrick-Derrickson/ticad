//! Acceptance tests for T2.488: via-in-pad placement and fill/cap flagging.

use std::sync::Arc;
use ticad_core::save::update_tree;
use ticad_core::{snapshot::Part, Snapshot};
use ticad_geom::CopperIndex;
use ticad_model::padstack::IpcType;
use ticad_model::read::board_from_tree;
use ticad_model::stack::LayerStack;
use ticad_model::*;
use ticad_route::via_in_pad::{list_filled_or_capped_vias, ViaInPadFill};
use ticad_route::{Outcome, Route, RouteSettings, Start};
use ticad_sexpr::{parse, to_kicad_string, FormatMode};

const MM: Nm = 1_000_000;

fn smd_board() -> (Board, String) {
    let src = r#"(kicad_pcb (version 20240108) (generator "test")
  (general (thickness 1.6))
  (layers (0 "F.Cu" signal) (2 "B.Cu" signal) (44 "Edge.Cuts" user))
  (net 0 "")
  (net 1 "SIG_ALLOW")
  (net 2 "SIG_FORBID")
  (net 3 "SIG_DISALLOW")
  (net 4 "SIG_OTHER")
  (net 5 "SIG_CAP")
  (gr_rect (start -20 -20) (end 50 20) (layer "Edge.Cuts") (width 0.1) (uuid "edge1"))
  (footprint "Test:Pad" (layer "F.Cu") (at 0 0) (uuid "fp1")
    (property "Reference" "U1" (at 0 -2) (layer "F.SilkS"))
    (pad "1" smd rect (at 0 0) (size 1.6 1.6) (layers "F.Cu") (net 1 "SIG_ALLOW") (uuid "p1"))
    (pad "2" smd rect (at 5 0) (size 1.6 1.6) (layers "F.Cu") (net 2 "SIG_FORBID") (uuid "p2"))
    (pad "3" smd rect (at 10 0) (size 1.6 1.6) (layers "F.Cu") (net 4 "SIG_OTHER") (uuid "p3"))
    (pad "4" smd rect (at 15 0) (size 1.6 1.6) (layers "F.Cu") (net 5 "SIG_CAP") (uuid "p4"))
  )
  (footprint "Test:Pad" (layer "F.Cu") (at 20 0) (uuid "fp2")
    (property "Reference" "U2" (at 0 -2) (layer "F.SilkS"))
    (pad "1" smd rect (at 0 0) (size 1.6 1.6) (layers "F.Cu") (net 3 "SIG_DISALLOW") (uuid "p5"))
  )
)
"#
    .to_owned();
    let mut b = board_from_tree(&parse(&src).unwrap(), None).unwrap();
    b.stack = LayerStack::default_for(&["F.Cu".to_owned(), "B.Cu".to_owned()], 1_600_000);
    (b, src)
}

fn snap_of(b: Board) -> Arc<Snapshot> {
    let idx = Arc::new(CopperIndex::build(&b));
    Arc::new(Snapshot::new(1, Arc::new(b)).with_part(1, Part::Index(idx)))
}

// req: REQ_RTE_112
#[test]
fn req_rte_112_via_in_smd_pad_accepted_when_rules_allow_and_refused_otherwise() {
    let (mut b, _) = smd_board();

    // Without any via_in_pad rule, placing a via inside a same-net SMD pad is accepted.
    let snap_no_rule = snap_of(b.clone());
    let mut r_free = Route::begin_on(
        snap_no_rule,
        Start::Pad("U1.1"),
        None,
        None,
        RouteSettings::default(),
    )
    .unwrap();
    assert!(
        matches!(r_free.via_on_snapshot(LayerId::B_CU), Outcome::Accepted { .. }),
        "via inside same-net SMD pad should be accepted when no rule forbids it"
    );

    // With explicit allow/forbid/disallow rules:
    b.custom_rules = concat!(
        "(version 1)\n",
        "(rule \"allow_vip\" (condition \"A.NetName == 'SIG_ALLOW'\") (constraint via_in_pad (allowed yes)))\n",
        "(rule \"forbid_vip\" (condition \"A.NetName == 'SIG_FORBID'\") (constraint via_in_pad (allowed no)))\n",
        "(rule \"disallow_u2\" (condition \"A.Reference == 'U2'\") (constraint disallow via_in_pad))\n",
    )
    .to_owned();
    let snap = snap_of(b);

    // 1. Allowed by rule: accepted.
    let mut r_allow = Route::begin_on(
        snap.clone(),
        Start::Pad("U1.1"),
        None,
        None,
        RouteSettings::default(),
    )
    .unwrap();
    assert!(
        matches!(r_allow.via_on_snapshot(LayerId::B_CU), Outcome::Accepted { .. }),
        "via inside SMD pad of same net should be accepted when rule allows it"
    );
    assert_eq!(r_allow.vias.len(), 1);

    // 2. Forbidden by `via_in_pad (allowed no)`: refused, and `furthest` lies outside U1.2.
    let mut r_forbid = Route::begin_on(
        snap.clone(),
        Start::Pad("U1.2"),
        None,
        None,
        RouteSettings::default(),
    )
    .unwrap();
    let furthest = match r_forbid.via_on_snapshot(LayerId::B_CU) {
        Outcome::Rejected { blocker, furthest } => {
            assert!(
                blocker.what.contains("SMD pad") || blocker.what.contains("forbid"),
                "expected SMD pad rule blocker, got: {}",
                blocker.what
            );
            assert!(
                (furthest.x - 5 * MM).abs() > 800_000 || furthest.y.abs() > 800_000,
                "expected furthest {furthest:?} to lie outside U1.2 (1.6x1.6 mm at (5mm, 0))"
            );
            furthest
        }
        other => panic!("expected rejection for forbidden via-in-pad, got: {other:?}"),
    };
    assert!(r_forbid.vias.is_empty());
    assert!(
        matches!(r_forbid.step_to(&snap.board, snap.index().unwrap(), furthest), Outcome::Accepted { .. }),
        "stepping to furthest {furthest:?} should be accepted"
    );
    assert!(
        matches!(r_forbid.via_on_snapshot(LayerId::B_CU), Outcome::Accepted { .. }),
        "via placed at furthest {furthest:?} should be accepted"
    );

    // 3. Forbidden by `disallow via_in_pad` on U2: refused.
    let mut r_disallow = Route::begin_on(
        snap.clone(),
        Start::Pad("U2.1"),
        None,
        None,
        RouteSettings::default(),
    )
    .unwrap();
    assert!(
        matches!(r_disallow.via_on_snapshot(LayerId::B_CU), Outcome::Rejected { .. }),
        "via inside U2.1 should be refused by disallow via_in_pad"
    );

    // 4. Inside SMD pad of a DIFFERENT net (U1.3 is SIG_OTHER, route is SIG_ALLOW): refused.
    let mut r_diff_net = Route::begin_on(
        snap,
        Start::Point { at: Point::new(10 * MM, 0), layer: LayerId::F_CU, net: Some("SIG_ALLOW") },
        None,
        None,
        RouteSettings::default(),
    )
    .unwrap();
    assert!(
        matches!(r_diff_net.via_on_snapshot(LayerId::B_CU), Outcome::Rejected { .. }),
        "via inside foreign-net SMD pad must be refused"
    );
}

// req: REQ_RTE_113
#[test]
fn req_rte_113_via_in_pad_flagged_for_fill_or_cap() {
    let (mut b, src) = smd_board();
    b.custom_rules = concat!(
        "(version 1)\n",
        "(rule \"allow_vip\" (condition \"A.NetName == 'SIG_ALLOW'\") (constraint via_in_pad (allowed yes)))\n",
        "(rule \"cap_vip\" (condition \"A.NetName == 'SIG_CAP'\") (constraint via_in_pad (allowed yes) (value capped)))\n",
    )
    .to_owned();
    let snap = snap_of(b.clone());

    // 1. Default (no fill/cap rule on SIG_ALLOW) -> Filled (IPC-4761 Type V).
    let mut r_fill = Route::begin_on(
        snap.clone(),
        Start::Pad("U1.1"),
        None,
        None,
        RouteSettings::default(),
    )
    .unwrap();
    assert!(matches!(r_fill.via_on_snapshot(LayerId::B_CU), Outcome::Accepted { .. }));
    let via_filled = &r_fill.vias[0];
    assert_eq!(via_filled.padstack.protection, IpcType::V.protection());
    assert!(via_filled.padstack.protection.top.unwrap().filled);
    assert!(!via_filled.padstack.protection.top.unwrap().capped);

    // 2. Rule specifies `capped` on SIG_CAP -> Capped (IPC-4761 Type VII).
    let mut r_cap = Route::begin_on(
        snap.clone(),
        Start::Pad("U1.4"),
        None,
        None,
        RouteSettings::default(),
    )
    .unwrap();
    assert!(matches!(r_cap.via_on_snapshot(LayerId::B_CU), Outcome::Accepted { .. }));
    let via_capped = &r_cap.vias[0];
    assert_eq!(via_capped.padstack.protection, IpcType::VII.protection());
    assert!(via_capped.padstack.protection.top.unwrap().filled);
    assert!(via_capped.padstack.protection.top.unwrap().capped);

    // 3. Board/session default Capped applies when no rule overrides.
    let mut r_default_cap = Route::begin_on(
        snap.clone(),
        Start::Pad("U1.1"),
        None,
        None,
        RouteSettings { via_in_pad_fill: ViaInPadFill::Capped, ..Default::default() },
    )
    .unwrap();
    assert!(matches!(r_default_cap.via_on_snapshot(LayerId::B_CU), Outcome::Accepted { .. }));
    assert_eq!(r_default_cap.vias[0].padstack.protection, IpcType::VII.protection());

    // 4. Via placed OUTSIDE any pad is NOT flagged for fill or cap.
    let mut r_outside = Route::begin_on(
        snap,
        Start::Point { at: Point::new(0, 5 * MM), layer: LayerId::F_CU, net: Some("SIG_ALLOW") },
        None,
        None,
        RouteSettings::default(),
    )
    .unwrap();
    assert!(matches!(r_outside.via_on_snapshot(LayerId::B_CU), Outcome::Accepted { .. }));
    assert_eq!(r_outside.vias[0].padstack.protection, Default::default());

    // 5. KiCad board-file round-trip and report listing.
    let orig = b.clone();
    b.vias.push(via_filled.clone());
    b.vias.push(via_capped.clone());
    b.vias.push(r_outside.vias[0].clone());

    let text = to_kicad_string(&update_tree(&parse(&src).unwrap(), &orig, &b), FormatMode::Normal);
    assert!(text.contains("(filling yes)"), "KiCad board file should record (filling yes)");
    assert!(text.contains("(capping yes)"), "KiCad board file should record (capping yes)");
    assert!(!text.contains("via_padstack_protection"), "must use native KiCad nodes, not extension");

    let reloaded = board_from_tree(&parse(&text).unwrap(), None).unwrap();
    let re_filled = reloaded.vias.iter().find(|v| v.uuid == via_filled.uuid).unwrap();
    let re_capped = reloaded.vias.iter().find(|v| v.uuid == via_capped.uuid).unwrap();
    let re_outside = reloaded.vias.iter().find(|v| v.uuid == r_outside.vias[0].uuid).unwrap();
    assert_eq!(re_filled.padstack.protection, IpcType::V.protection());
    assert_eq!(re_capped.padstack.protection, IpcType::VII.protection());
    assert_eq!(re_outside.padstack.protection, Default::default());

    let report = list_filled_or_capped_vias(&reloaded);
    assert_eq!(report.len(), 2, "report should list only the two filled/capped vias");
    let rep_filled = report.iter().find(|e| e.uuid == via_filled.uuid).unwrap();
    let rep_capped = report.iter().find(|e| e.uuid == via_capped.uuid).unwrap();
    assert_eq!(rep_filled.fill, ViaInPadFill::Filled);
    assert_eq!(rep_capped.fill, ViaInPadFill::Capped);
}
