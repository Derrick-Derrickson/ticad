//! Scope language: every property kind of REQ_RUL_005, and separate A and B scopes of a pair
//! (REQ_RUL_006), evaluated on a small fixture board.

use serde_json::json;
use ticad_geom::prim::P;
use ticad_geom::{ItemRef, Prim};
use ticad_model::*;
use ticad_model::read::apply_settings;
use ticad_project::settings_from_json;
use ticad_rules::{Ctx, Expr, Subject};

const MM: f64 = 1_000_000.0;

fn at(x: i64, y: i64) -> Point {
    Point { x: x * 1_000_000, y: y * 1_000_000 }
}

fn net(b: &mut Board, name: &str) -> NetId {
    if let Some(n) = b.net(name) {
        return n;
    }
    std::sync::Arc::make_mut(&mut b.nets).push(name.to_owned());
    let id = NetId((b.nets.len() - 1) as u32);
    std::sync::Arc::make_mut(&mut b.net_index).insert(name.to_owned(), id);
    id
}

fn pad(net: NetId) -> Pad {
    Pad {
        mask_paste: Default::default(),
        number: "1".into(),
        kind: PadKind::Smd,
        shape: PadShape::Rect,
        pos: at(0, 0),
        angle: 0.0,
        size: (800_000, 600_000),
        drill: None,
        layers: LayerSet::EMPTY,
        net,
        clearance: None,
        mask_margin: None,
        unused: UnusedLayers::default(),
        padstack: Default::default(),
        zone_connect: None,
        thermal_gap: None,
        thermal_bridge_width: None,
        thermal_bridge_angle: None,
        pin_function: None,
        pin_type: None,
        pad_to_die: None,
        pad_to_die_delay: None,
        fab_property: Default::default(),
        uuid: "p-1".into(),
    }
}

fn track(net: NetId, from: Point, to: Point, uuid: &str) -> Track {
    Track {
        geom: TrackGeom::Segment { a: from, b: to },
        width: 250_000,
        layer: LayerId::F_CU,
        net,
        locked: false,
        uuid: uuid.into(),
    }
}

fn via(net: NetId, pos: Point, layers: (LayerId, LayerId), uuid: &str) -> Via {
    Via {
        pos,
        size: 600_000,
        drill: 300_000,
        layers,
        net,
        locked: false,
        unused: Default::default(),
        padstack: Default::default(),
        uuid: uuid.into(),
        drill_info: Default::default(),
    }
}

/// Board: copper F.Cu, In1.Cu, In2.Cu, B.Cu; nets HV_NET (netclass HV), SIG, DIFF_P/DIFF_N;
/// a track on HV_NET, a through via on SIG, a blind via F.Cu to In1.Cu on HV_NET, a buried via
/// In1.Cu to In2.Cu on SIG, a track on SIG, a footprint R1 with one SMD pad on HV_NET and field
/// MPN, and a rule area `underDDR`.
struct Fixture {
    b: Board,
    hv_track: ItemRef,
    sig_track: ItemRef,
    through_via: ItemRef,
    micro_via: ItemRef,
    buried_via: ItemRef,
    pad: ItemRef,
    hv: NetId,
    sig: NetId,
    diff_p: NetId,
}

fn fixture() -> Fixture {
    let mut b = Board::new();
    for id in [LayerId::F_CU, LayerId::inner(1), LayerId::inner(2), LayerId::B_CU] {
        b.layers.push(LayerDef { id, kind: "signal".into(), user_name: None, function: None });
    }
    let hv = net(&mut b, "HV_NET");
    let sig = net(&mut b, "SIG");
    let diff_p = net(&mut b, "DIFF_P");
    net(&mut b, "DIFF_N");
    let pro = json!({"net_settings": {
        "classes": [
            {"name": "Default", "clearance": 0.2, "track_width": 0.25, "via_diameter": 0.6, "via_drill": 0.3, "priority": 2147483647},
            {"name": "HV", "clearance": 0.6, "priority": 0}
        ],
        "netclass_assignments": {"HV_NET": ["HV"]}
    }});
    apply_settings(&mut b, &settings_from_json(&pro));

    let hv_track = ItemRef::Track(b.tracks.push(track(hv, at(1, 1), at(5, 1), "t-hv")).0);
    let sig_track = ItemRef::Track(b.tracks.push(track(sig, at(1, 7), at(5, 7), "t-sig")).0);
    let through_via = ItemRef::Via(b.vias.push(via(sig, at(3, 3), (LayerId::F_CU, LayerId::B_CU), "v-thru")).0);
    let micro_via = ItemRef::Via(b.vias.push(via(hv, at(8, 8), (LayerId::F_CU, LayerId::inner(1)), "v-micro")).0);
    let buried_via = ItemRef::Via(b.vias.push(via(sig, at(6, 6), (LayerId::inner(1), LayerId::inner(2)), "v-buried")).0);

    b.footprints.push(Footprint {
        barcodes: Vec::new(),
        overrides: Default::default(),
        mask_paste: Default::default(),
        zones: Vec::new(),
        heights: Default::default(),
        embed_orientation: None,
        sheet_path: String::new(),
        symbol_path: String::new(),
        lib_id: "Resistor_SMD:R_0603".into(),
        reference: "R1".into(),
        value: "10k".into(),
        pos: at(10, 10),
        angle: 0.0,
        layer: LayerId::F_CU,
        locked: false,
        pads: vec![pad(hv)],
        graphics: vec![],
        private_layers: vec![],
        net_tie_groups: vec![],
        jumper_groups: vec![],
        attrs: Attrs { mount: MountType::Smd, ..Default::default() },
        description: String::new(),
        keywords: String::new(),
        datasheet: String::new(),
        component_class: vec![],
        fields: vec![Field {
            name: "MPN".into(),
            text: "RC0603".into(),
            layer: LayerId::F_FAB,
            position: at(0, 0),
            size: (1_000_000, 1_000_000),
            style: Default::default(),
            visible: false,
        }],
        uuid: "fp-r1".into(),
    });

    b.zones.push(Zone {
        net: NetId::NONE,
        layers: LayerSet::single(LayerId::F_CU),
        name: "underDDR".into(),
        priority: 0,
        outline: vec![vec![at(2, 2), at(4, 2), at(4, 4), at(2, 4)]],
        fills: Default::default(),
        clearance: 0,
        min_thickness: 0,
        thermal_gap: 0,
        thermal_bridge_width: 0,
        keepout: None,
        pad_connection: ZoneConnection::Thermal,
        island_removal: 0,
        min_island_area: 0.0,
        filled: false,
        teardrop: false,
        smoothing: None,
        uuid: "z-ddr".into(),
    });

    Fixture { b, hv_track, sig_track, through_via, micro_via, buried_via, pad: ItemRef::Pad { fp: 0, pad: 0 }, hv, sig, diff_p }
}

/// Does `expr` match item `item` (on net `net`, with `prims` as its geometry) in role A?
fn single(b: &Board, expr: &str, item: ItemRef, net: NetId, prims: &[Prim]) -> bool {
    let e = Expr::parse(expr).unwrap_or_else(|e| panic!("{expr}: {e}"));
    Ctx { b, a: Subject { item, net, prims }, bb: None, layer: Some(LayerId::F_CU), maybe: None, cache: None }.matches(&e)
}

/// Does `expr` match the pair (`a`, `c`) in either role order?
fn pair(b: &Board, expr: &str, a: (ItemRef, NetId), c: (ItemRef, NetId)) -> bool {
    let e = Expr::parse(expr).unwrap_or_else(|e| panic!("{expr}: {e}"));
    Ctx {
        b,
        a: Subject { item: a.0, net: a.1, prims: &[] },
        bb: Some(Subject { item: c.0, net: c.1, prims: &[] }),
        layer: Some(LayerId::F_CU),
        maybe: None,
        cache: None,
    }
    .matches(&e)
}

// req: REQ_RUL_005
#[test]
fn req_rul_005_scope_tests_every_listed_property() {
    let f = fixture();
    let b = &f.b;
    // A square around the through via at (3, 3) mm, as the via's geometry.
    let via_prim = [Prim::Cap { a: P::new(3.0 * MM, 3.0 * MM), b: P::new(3.0 * MM, 3.0 * MM), r: 0.3 * MM }];
    let check = |expr: &str, item: ItemRef, net: NetId, prims: &[Prim], want: bool| {
        assert_eq!(single(b, expr, item, net, prims), want, "{expr}");
    };
    // Object type and layer.
    check("A.Type == 'track'", f.hv_track, f.hv, &[], true);
    check("A.Type == 'via'", f.hv_track, f.hv, &[], false);
    check("A.Layer == 'F.Cu'", f.hv_track, f.hv, &[], true);
    // Net and net class.
    check("A.NetName == 'HV_NET'", f.hv_track, f.hv, &[], true);
    check("A.NetName == 'SIG'", f.hv_track, f.hv, &[], false);
    check("A.NetClass == 'HV'", f.hv_track, f.hv, &[], true);
    check("A.NetClass == 'Default'", f.hv_track, f.hv, &[], false);
    // Component, footprint and reference.
    check("A.Component == 'R1'", f.pad, f.hv, &[], true);
    check("A.Reference == 'R1'", f.pad, f.hv, &[], true);
    check("A.Footprint == 'Resistor_SMD:R_*'", f.pad, f.hv, &[], true);
    check("A.Pad_Type == 'SMD'", f.pad, f.hv, &[], true);
    check("A.memberOfFootprint('R1')", f.pad, f.hv, &[], true);
    // Rule area membership.
    check("A.insideArea('underDDR')", f.through_via, f.sig, &via_prim, true);
    check("A.insideArea('nowhere')", f.through_via, f.sig, &via_prim, false);
    // Differential pair membership (suffix inference: DIFF_P pairs with DIFF_N).
    check("A.inDiffPair('*')", f.hv_track, f.diff_p, &[], true);
    check("A.inDiffPair('*')", f.hv_track, f.hv, &[], false);
    // Via type from the copper span: through (both ends outer), blind (one end outer), buried
    // (neither end outer). KiCad's "Micro" is not inferred from layers (see `via_type`).
    check("A.Via_Type == 'Through'", f.through_via, f.sig, &[], true);
    check("A.Via_Type == 'Blind'", f.micro_via, f.hv, &[], true);
    check("A.Via_Type == 'Through'", f.micro_via, f.hv, &[], false);
    check("A.Via_Type == 'Micro'", f.micro_via, f.hv, &[], false);
    check("A.Via_Type == 'Buried'", f.buried_via, f.sig, &[], true);
    check("A.Via_Type == 'Blind'", f.buried_via, f.sig, &[], false);
    check("A.Via_Type == 'Buried'", f.through_via, f.sig, &[], false);
    check("A.Via_Type == 'Blind'", f.hv_track, f.hv, &[], false);
    // KiCad's via predicates on the same type.
    check("A.isBlindVia()", f.micro_via, f.hv, &[], true);
    check("A.isBlindVia()", f.buried_via, f.sig, &[], false);
    check("A.isBuriedVia()", f.buried_via, f.sig, &[], true);
    check("A.isBuriedVia()", f.micro_via, f.hv, &[], false);
    check("A.isBlindBuriedVia()", f.micro_via, f.hv, &[], true);
    check("A.isBlindBuriedVia()", f.buried_via, f.sig, &[], true);
    check("A.isBlindBuriedVia()", f.through_via, f.sig, &[], false);
    check("A.isBlindBuriedVia()", f.hv_track, f.hv, &[], false);
    // A pad reads its own properties; the footprint's Value is not inherited.
    check("A.Value == '10k'", f.pad, f.hv, &[], false);
    // Field values.
    check("A.getField('MPN') == 'RC0603'", f.pad, f.hv, &[], true);
    check("A.getField('Missing') == 'RC0603'", f.pad, f.hv, &[], false);
    // A combined expression over several kinds, with logical operators and parentheses.
    check(
        "(A.Type == 'Track' && A.NetClass == 'HV') || A.Component == 'R9'",
        f.hv_track,
        f.hv,
        &[],
        true,
    );
    check(
        "A.Type == 'Track' && A.Layer == 'F.Cu' && !A.insideArea('underDDR') && A.NetName == 'HV_NET'",
        f.hv_track,
        f.hv,
        &[],
        true,
    );
    check("A.Type == 'Track' && (A.NetName == 'SIG' || A.Via_Type == 'Blind')", f.hv_track, f.hv, &[], false);
    check("A.Type == 'Track'", f.sig_track, f.sig, &[], true);
}

// req: REQ_RUL_005
#[test]
fn req_rul_005_unknown_property_is_an_error_with_position() {
    // The property name starts at character 21.
    let err = Expr::parse("A.NetClass == 'x' && A.Colour == 'red'").unwrap_err();
    assert_eq!(err, "unknown property 'A.Colour' at position 21");
    // Names from the property tables are accepted even when this item kind does not have them.
    assert!(Expr::parse("A.Width > 0.2mm").is_ok());
    // Functions are not checked against the property table.
    assert!(Expr::parse("A.someFunction('x')").is_ok());
}

// req: REQ_RUL_006
#[test]
fn req_rul_006_separate_scopes_for_each_object_of_a_pair() {
    let f = fixture();
    let b = &f.b;
    let expr = "A.Type == 'via' && B.NetClass == 'HV'";
    let via_sig = (f.through_via, f.sig);
    let track_hv = (f.hv_track, f.hv);
    // The via in role A and the HV track in role B matches.
    assert!(pair(b, expr, via_sig, track_hv));
    // The same pair the other way round matches too (A and B are tried both ways).
    assert!(pair(b, expr, track_hv, via_sig));
    // Only the pair with a via on one side and an HV net on the other matches.
    assert!(!pair(b, expr, via_sig, (f.sig_track, f.sig)));
    assert!(!pair(b, expr, (f.sig_track, f.sig), track_hv));
    assert!(!pair(b, expr, track_hv, (f.hv_track, f.hv)));
}

// req: REQ_RUL_006
#[test]
fn req_rul_006_could_match_prefilter_follows_both_roles() {
    let f = fixture();
    let b = &f.b;
    let e = Expr::parse("A.Type == 'via' && B.NetClass == 'HV'").unwrap();
    let could = |item: ItemRef, net: NetId| {
        Ctx { b, a: Subject { item, net, prims: &[] }, bb: None, layer: Some(LayerId::F_CU), maybe: None, cache: None }.could_match(&e)
    };
    // A via could pair with an HV item; a plain SIG track could not.
    assert!(could(f.through_via, f.sig));
    assert!(!could(f.sig_track, f.sig));
}

// req: REQ_RUL_006
#[test]
fn req_rul_006_could_match_prefilter_follows_role_b_properties() {
    let f = fixture();
    let b = &f.b;
    // `B.Via_Type` is only readable on the B side: a blind via can be B of "a track and a blind
    // via", a through via cannot.
    let e = Expr::parse("B.Via_Type == 'Blind' && A.Type == 'track'").unwrap();
    let could = |item: ItemRef, net: NetId| {
        Ctx { b, a: Subject { item, net, prims: &[] }, bb: None, layer: Some(LayerId::F_CU), maybe: None, cache: None }.could_match(&e)
    };
    assert!(could(f.micro_via, f.hv));
    assert!(!could(f.through_via, f.sig));
}
