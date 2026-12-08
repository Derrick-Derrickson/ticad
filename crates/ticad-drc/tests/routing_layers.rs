//! T2.510: Allowed routing layers (REQ_RUL_070) and vias under SMD pads (REQ_RUL_071).

use std::collections::BTreeSet;

use ticad_drc::{DrcOptions, Violation};
use ticad_geom::CopperIndex;
use ticad_model::board::NetClass;
use ticad_model::read::board_from_tree;
use ticad_model::stack::LayerStack;
use ticad_model::{
    Board, LayerDef, LayerId, NetId, Nm, Point, Track, TrackGeom, Via,
};
use ticad_sexpr::parse;

const MM: Nm = 1_000_000;

fn four_layer_board() -> Board {
    let mut b = Board::new();
    for id in [LayerId::F_CU, LayerId::inner(1), LayerId::inner(2), LayerId::B_CU] {
        b.layers.push(LayerDef {
            id,
            kind: "signal".into(),
            user_name: None,
            function: None,
        });
    }
    b.stack = LayerStack::default_for(
        &[
            "F.Cu".to_owned(),
            "In1.Cu".to_owned(),
            "In2.Cu".to_owned(),
            "B.Cu".to_owned(),
        ],
        1_600_000,
    );
    b
}

fn make_track(a: Point, c: Point, layer: LayerId, net: NetId, uuid: &str) -> Track {
    Track {
        geom: TrackGeom::Segment { a, b: c },
        width: 200_000,
        layer,
        net,
        locked: false,
        uuid: uuid.to_owned(),
    }
}

fn make_via(pos: Point, layers: (LayerId, LayerId), net: NetId, uuid: &str) -> Via {
    Via {
        pos,
        size: 400_000,
        drill: 200_000,
        layers,
        net,
        locked: false,
        unused: Default::default(),
        padstack: Default::default(),
        uuid: uuid.to_owned(),
        drill_info: Default::default(),
    }
}

fn board_from_sexpr(src: &str) -> Board {
    board_from_tree(&parse(src).unwrap(), None).unwrap()
}

fn add_netclass(b: &mut Board, name: &str, nets: &[&str]) {
    let r = std::sync::Arc::make_mut(&mut b.rules);
    let idx = r.netclasses().len();
    r.netclasses_mut().push(NetClass {
        name: name.to_owned(),
        clearance: None,
        track_width: None,
        via_diameter: None,
        via_drill: None,
        diff_pair_gap: None,
        microvia_diameter: None,
        microvia_drill: None,
        diff_pair_width: None,
        diff_pair_via_gap: None,
        priority: None,
        patterns: Vec::new(),
    });
    for &n in nets {
        r.net_to_class_mut().entry(n.to_owned()).or_default().push(idx);
    }
}

fn run_drc(b: &Board) -> Vec<Violation> {
    let idx = CopperIndex::build(b);
    ticad_drc::run(b, &idx, &DrcOptions::default())
}

// req: REQ_RUL_070
#[test]
fn req_rul_070_track_on_unpermitted_layer_flagged() {
    let mut b = four_layer_board();
    let rf = b.intern_net("RF_IN");
    let clk = b.intern_net("CLK");
    let sig = b.intern_net("SIG");
    let rf_exempt = b.intern_net("RF_EXEMPT");
    add_netclass(&mut b, "RF", &["RF_IN", "RF_EXEMPT"]);

    b.custom_rules = concat!(
        "(version 1)\n",
        "(rule \"rf_outer_only\" (condition \"A.NetClass == 'RF'\") (constraint routing_layers (allowed F.Cu B.Cu)))\n",
        "(rule \"rf_exempt_all\" (condition \"A.NetName == 'RF_EXEMPT'\") (constraint routing_layers (allowed F.Cu B.Cu)) (severity ignore))\n",
        "(rule \"clk_no_inner\" (layer inner) (condition \"A.NetName == 'CLK'\") (constraint disallow track))\n",
    )
    .to_owned();

    // Permitted: RF_IN on F.Cu and B.Cu.
    b.tracks.push(make_track(Point::new(0, 0), Point::new(5 * MM, 0), LayerId::F_CU, rf, "rf_f_ok"));
    b.tracks.push(make_track(Point::new(0, 2 * MM), Point::new(5 * MM, 2 * MM), LayerId::B_CU, rf, "rf_b_ok"));
    // Unpermitted: RF_IN on In1.Cu.
    b.tracks.push(make_track(Point::new(0, 4 * MM), Point::new(5 * MM, 4 * MM), LayerId::inner(1), rf, "rf_in1_bad"));

    // Exempt by higher-priority ignore rule: RF_EXEMPT on In1.Cu.
    b.tracks.push(make_track(Point::new(0, 6 * MM), Point::new(5 * MM, 6 * MM), LayerId::inner(1), rf_exempt, "rf_exempt_ok"));

    // Permitted: CLK on F.Cu; unpermitted: CLK on In2.Cu (disallow track on inner).
    b.tracks.push(make_track(Point::new(0, 8 * MM), Point::new(5 * MM, 8 * MM), LayerId::F_CU, clk, "clk_f_ok"));
    b.tracks.push(make_track(Point::new(0, 10 * MM), Point::new(5 * MM, 10 * MM), LayerId::inner(2), clk, "clk_in2_bad"));

    // Unrestricted net: SIG on In1.Cu.
    b.tracks.push(make_track(Point::new(0, 12 * MM), Point::new(5 * MM, 12 * MM), LayerId::inner(1), sig, "sig_in1_ok"));

    let flagged: BTreeSet<String> = run_drc(&b)
        .into_iter()
        .filter(|v| v.kind == "routing_layers")
        .flat_map(|v| v.item_uuids)
        .collect();

    let expected: BTreeSet<String> = ["rf_in1_bad".to_owned(), "clk_in2_bad".to_owned()]
        .into_iter()
        .collect();
    assert_eq!(flagged, expected);
}

// req: REQ_RUL_071
#[test]
fn req_rul_071_via_in_smd_pad_flagged_only_where_forbidden() {
    let src = r#"(kicad_pcb (version 20241229) (generator "pcbnew")
  (general (thickness 1.6))
  (layers
    (0 "F.Cu" signal)
    (1 "In1.Cu" signal)
    (2 "In2.Cu" signal)
    (31 "B.Cu" signal)
    (44 "Edge.Cuts" user)
  )
  (setup (pad_to_mask_clearance 0))
  (net 0 "")
  (net 1 "SIG_NO_VIP")
  (net 2 "ALLOW_VIP")
  (net 3 "FREE_VIP")
  (footprint "Test:U1"
    (layer "F.Cu")
    (at 0 0)
    (property "Reference" "U1" (at 0 -2) (layer "F.SilkS"))
    (pad "1" smd rect (at 0 0) (size 1 1) (layers "F.Cu") (net 1 "SIG_NO_VIP"))
    (pad "2" smd rect (at 5 0) (size 1 1) (layers "F.Cu") (net 2 "ALLOW_VIP"))
    (pad "3" smd rect (at 10 0) (size 1 1) (layers "F.Cu") (net 1 "SIG_NO_VIP"))
    (pad "4" smd rect (at 15 0) (size 1 1) (layers "F.Cu") (net 3 "FREE_VIP"))
    (pad "5" thru_hole circle (at 25 0) (size 1.5 1.5) (drill 0.8) (layers "*.Cu" "*.Mask") (net 1 "SIG_NO_VIP"))
  )
  (footprint "Test:U2"
    (layer "F.Cu")
    (at 20 0)
    (property "Reference" "U2" (at 0 -2) (layer "F.SilkS"))
    (pad "1" smd rect (at 0 0) (size 1 1) (layers "F.Cu") (net 3 "FREE_VIP"))
  )
)"#;
    let mut b = board_from_sexpr(src);
    let sig_no_vip = b.net("SIG_NO_VIP").unwrap();
    let sig_allow_vip = b.net("ALLOW_VIP").unwrap();
    let sig_free = b.net("FREE_VIP").unwrap();
    add_netclass(&mut b, "RESTRICTED", &["SIG_NO_VIP", "ALLOW_VIP"]);

    b.custom_rules = concat!(
        "(version 1)\n",
        "(rule \"no_vip_restricted\" (condition \"A.NetClass == 'RESTRICTED'\") (constraint via_in_pad (allowed no)))\n",
        "(rule \"allow_vip_net\" (condition \"A.NetName == 'ALLOW_VIP'\") (constraint via_in_pad (allowed yes)))\n",
        "(rule \"no_vip_u2\" (condition \"A.Reference == 'U2'\") (constraint disallow via_in_pad))\n",
    )
    .to_owned();

    // 1. Inside U1.1 (RESTRICTED, forbidden) -> flagged.
    b.vias.push(make_via(Point::new(0, 0), (LayerId::F_CU, LayerId::B_CU), sig_no_vip, "via_u1_1_bad"));
    // 2. Inside U1.2 (ALLOW_VIP overrides RESTRICTED) -> allowed.
    b.vias.push(make_via(Point::new(5 * MM, 0), (LayerId::F_CU, LayerId::B_CU), sig_allow_vip, "via_u1_2_ok"));
    // 3. Outside U1.1 (2mm away from pad centre, pad half-width 0.5mm) -> allowed.
    b.vias.push(make_via(Point::new(2 * MM, 0), (LayerId::F_CU, LayerId::B_CU), sig_no_vip, "via_outside_ok"));
    // 4. Inside U1.3 XY, but buried In1.Cu..In2.Cu so it does not reach F.Cu -> allowed.
    b.vias.push(make_via(Point::new(10 * MM, 0), (LayerId::inner(1), LayerId::inner(2)), sig_no_vip, "via_buried_ok"));
    // 5. Inside U1.4 (FREE_VIP, no rule forbids it) -> allowed.
    b.vias.push(make_via(Point::new(15 * MM, 0), (LayerId::F_CU, LayerId::B_CU), sig_free, "via_free_ok"));
    // 6. Inside U2.1 (U2 forbidden by `disallow via_in_pad` on A.Reference == 'U2') -> flagged.
    b.vias.push(make_via(Point::new(20 * MM, 0), (LayerId::F_CU, LayerId::B_CU), sig_free, "via_u2_1_bad"));
    // 7. Inside U1.5 (through-hole pad on SIG_NO_VIP) -> allowed (check applies only to SMD pads).
    b.vias.push(make_via(Point::new(25 * MM, 0), (LayerId::F_CU, LayerId::B_CU), sig_no_vip, "via_tht_ok"));

    let flagged: BTreeSet<String> = run_drc(&b)
        .into_iter()
        .filter(|v| v.kind == "vias_under_smd")
        .filter_map(|v| v.item_uuids.first().cloned())
        .collect();

    let expected: BTreeSet<String> = ["via_u1_1_bad".to_owned(), "via_u2_1_bad".to_owned()]
        .into_iter()
        .collect();
    assert_eq!(flagged, expected);
}
