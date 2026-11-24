use ticad_model::layer::{LayerId, LayerSet};
use ticad_model::pad::Pad;
use ticad_model::padstack::Padstack;
use ticad_model::board::{NetId, PadKind, PadShape, UnusedLayers};
use ticad_model::footprint::{Attrs, Footprint};
use ticad_model::units::Point;
use ticad_model::Board;
use ticad_rules::pinpair::{define, limit, pads, pairs_on_net, PinPairError};
use ticad_model::pinpair::PinLimit;
use ticad_sexpr::{parse, to_compact, Sexpr};

fn pad(number: &str, uuid: &str, net: NetId) -> Pad {
    Pad {
        number: number.into(),
        kind: PadKind::Smd,
        shape: PadShape::Rect,
        pos: Point { x: 0, y: 0 },
        angle: 0.0,
        size: (800_000, 600_000),
        drill: None,
        layers: LayerSet::EMPTY,
        net,
        clearance: None,
        mask_margin: None,
        unused: UnusedLayers::default(),
        padstack: Padstack::default(),
        zone_connect: None,
        thermal_gap: None,
        thermal_bridge_width: None,
        thermal_bridge_angle: None,
        uuid: uuid.into(),
    }
}

fn footprint(reference: &str, uuid: &str, pads: Vec<Pad>) -> Footprint {
    Footprint {
        lib_id: "X:Y".into(),
        reference: reference.into(),
        value: String::new(),
        pos: Point { x: 0, y: 0 },
        angle: 0.0,
        layer: LayerId::F_CU,
        locked: false,
        pads,
        graphics: vec![],
        net_tie_groups: vec![],
        attrs: Attrs::default(),
        description: String::new(),
        keywords: String::new(),
        datasheet: String::new(),
        fields: vec![],
        uuid: uuid.into(),
    }
}

/// U1 (pads 1, 2) and R1, R2 (pad 1) on net SIG; R3 pad 1 on net OTHER.
fn board() -> Board {
    let mut b = Board::new();
    let sig = b.intern_net("SIG");
    let other = b.intern_net("OTHER");
    b.footprints.push(footprint("U1", "fu", vec![pad("1", "u1-1", sig), pad("2", "u1-2", other)]));
    b.footprints.push(footprint("R1", "fr1", vec![pad("1", "r1-1", sig)]));
    b.footprints.push(footprint("R2", "fr2", vec![pad("1", "r2-1", sig)]));
    b.footprints.push(footprint("R3", "fr3", vec![pad("1", "r3-1", other)]));
    b
}

fn len(kind: &str, max: i64) -> PinLimit {
    PinLimit { kind: kind.into(), min: None, opt: None, max: Some(max) }
}

// req: REQ_RUL_039
#[test]
fn req_rul_039_rule_targets_pin_pair_within_net() {
    let mut b = board();
    define(&mut b, "u1_r1", "SIG", ("U1", "1"), ("R1", "1"), vec![len("length", 20_000_000)]).unwrap();
    // The pair resolves to the two pads it names, not to the whole net.
    let (from, to) = pads(&b, &b.pin_pairs[0]).expect("pads resolve");
    assert_eq!(b.footprints[from.0].reference, "U1");
    assert_eq!(b.footprints[from.0].pads[from.1].uuid, "u1-1");
    assert_eq!(b.footprints[to.0].reference, "R1");
    assert_eq!(b.footprints[to.0].pads[to.1].uuid, "r1-1");
    // R2 is on the same net but is not in the pair, so it has no limit of this pair.
    assert_eq!(pairs_on_net(&b, "SIG").len(), 1);
    assert!(pairs_on_net(&b, "OTHER").is_empty());
    // A pad that is not on the named net is an error at definition, and nothing is stored.
    assert_eq!(
        define(&mut b, "bad", "SIG", ("U1", "2"), ("R1", "1"), vec![]),
        Err(PinPairError::PadNotOnNet { reference: "U1".into(), number: "2".into(), net: "SIG".into() })
    );
    assert_eq!(define(&mut b, "bad", "SIG", ("R9", "1"), ("R1", "1"), vec![]), Err(PinPairError::NoPad { reference: "R9".into(), number: "1".into() }));
    assert_eq!(define(&mut b, "bad", "SIG", ("R1", "1"), ("R1", "1"), vec![]), Err(PinPairError::SamePad));
    assert_eq!(define(&mut b, "u1_r1", "SIG", ("R1", "1"), ("R2", "1"), vec![]), Err(PinPairError::NameTaken("u1_r1".into())));
    assert_eq!(define(&mut b, "x", "NOPE", ("R1", "1"), ("R2", "1"), vec![]), Err(PinPairError::UnknownNet("NOPE".into())));
    assert_eq!(b.pin_pairs.len(), 1);
}

// req: REQ_RUL_039
#[test]
fn req_rul_039_pin_pair_follows_reannotation_by_uuid() {
    let mut b = board();
    define(&mut b, "u1_r1", "SIG", ("U1", "1"), ("R1", "1"), vec![len("length", 20_000_000)]).unwrap();
    // The user renames R1 to R7 and the footprint keeps its UUID: the pair still finds the pad.
    b.footprints[1].reference = "R7".into();
    let (_, to) = pads(&b, &b.pin_pairs[0]).expect("pair still resolves");
    assert_eq!(b.footprints[to.0].reference, "R7");
    assert_eq!(b.footprints[to.0].pads[to.1].uuid, "r1-1");
    // A pad whose UUID is gone no longer resolves, rather than matching a different pad.
    b.footprints[1].pads[0].uuid = "gone".into();
    assert!(pads(&b, &b.pin_pairs[0]).is_none());
}

// req: REQ_RTE_075
#[test]
fn req_rte_075_length_and_delay_rules_between_pin_pair() {
    let mut b = board();
    // Two pin pairs of the same net, with different limits.
    define(
        &mut b,
        "near",
        "SIG",
        ("U1", "1"),
        ("R1", "1"),
        vec![len("length", 20_000_000), PinLimit { kind: "delay".into(), min: None, opt: Some(1_000_000), max: None }],
    )
    .unwrap();
    define(&mut b, "far", "SIG", ("U1", "1"), ("R2", "1"), vec![len("length", 50_000_000)]).unwrap();
    assert_eq!(limit(&b, "near", "length").unwrap().max, Some(20_000_000));
    assert_eq!(limit(&b, "far", "length").unwrap().max, Some(50_000_000));
    assert_eq!(limit(&b, "near", "delay").unwrap().opt, Some(1_000_000));
    assert_eq!(limit(&b, "far", "delay"), None);
    assert_eq!(limit(&b, "missing", "length"), None);

    // Saved and reloaded: the pairs, their pads and their limits come back as they were.
    let mut root = Sexpr::list(vec![Sexpr::atom("kicad_pcb")]);
    ticad_model::pinpair::write(&b, &mut root).unwrap();
    let text = to_compact(&root);
    let mut reloaded = board();
    let reparsed = parse(&text).unwrap();
    ticad_model::pinpair::read(&mut reloaded, &reparsed);
    assert_eq!(reloaded.pin_pairs, b.pin_pairs);
    assert_eq!(limit(&reloaded, "near", "length").unwrap().max, Some(20_000_000));
    assert_eq!(limit(&reloaded, "far", "length").unwrap().max, Some(50_000_000));
    assert_eq!(limit(&reloaded, "near", "delay").unwrap().opt, Some(1_000_000));
    let (_, to) = pads(&reloaded, &reloaded.pin_pairs[1]).unwrap();
    assert_eq!(reloaded.footprints[to.0].reference, "R2");
    // Writing the reloaded pairs again gives the same text.
    let mut root2 = Sexpr::list(vec![Sexpr::atom("kicad_pcb")]);
    ticad_model::pinpair::write(&reloaded, &mut root2).unwrap();
    assert_eq!(to_compact(&root2), text);
}
