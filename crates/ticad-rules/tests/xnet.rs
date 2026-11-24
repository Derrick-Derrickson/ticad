//! Extended nets through series components (T1.075): derivation by a reference rule, explicit
//! definitions, and a length rule on an extended net that resolves for every member net.
//! Infrastructure for REQ_RTE_074 (stage 3), so no requirement tag here.

use ticad_geom::ItemRef;
use ticad_model::*;
use ticad_rules::xnet::{ExplicitXNet, SeriesRule, XNets};
use ticad_rules::{Resolver, RuleKind, Subject};

const MM: i64 = 1_000_000;

fn at(x: i64) -> Point {
    Point { x: x * MM, y: 0 }
}

fn board(nets: &[&str], rules: &str) -> Board {
    let mut b = Board::new();
    for n in nets {
        b.intern_net(n);
    }
    b.custom_rules = rules.to_owned();
    b
}

fn pad(i: usize, net: NetId) -> Pad {
    Pad {
        number: (i + 1).to_string(),
        kind: PadKind::Smd,
        shape: PadShape::Rect,
        pos: at(0),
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
        uuid: format!("p-{i}"),
    }
}

fn footprint(reference: &str, pads: &[NetId]) -> Footprint {
    Footprint {
        lib_id: "test:part".into(),
        reference: reference.into(),
        value: String::new(),
        pos: at(0),
        angle: 0.0,
        layer: LayerId::F_CU,
        locked: false,
        pads: pads.iter().enumerate().map(|(i, &n)| pad(i, n)).collect(),
        graphics: vec![],
        net_tie_groups: vec![],
        attrs: Attrs { mount: MountType::Smd, ..Default::default() },
        description: String::new(),
        keywords: String::new(),
        datasheet: String::new(),
        fields: vec![],
        uuid: format!("fp-{reference}"),
    }
}

fn subj(net: NetId) -> Subject<'static> {
    Subject { item: ItemRef::Track(u32::MAX), net, prims: &[] }
}

fn r_rule() -> SeriesRule {
    SeriesRule::new("R*")
}

#[test]
fn length_rule_applies_through_series_passive() {
    // Driver U1 on DRV, series R1 between DRV and RCV, receiver U2 on RCV. The length rule
    // names the driver net only; the extended net carries it to the receiver net too.
    let mut b = board(&["DRV", "RCV"], "(rule len (constraint length (max 50mm)) (condition \"A.NetName == 'DRV'\"))");
    let drv = b.net("DRV").unwrap();
    let rcv = b.net("RCV").unwrap();
    b.footprints.push(footprint("U1", &[drv]));
    b.footprints.push(footprint("R1", &[drv, rcv]));
    b.footprints.push(footprint("U2", &[rcv]));

    let xn = XNets::derive(&b, Some(&r_rule()), &[]).unwrap();
    assert_eq!(xn.nets.len(), 1);
    assert_eq!(xn.nets[0].nets, vec![drv, rcv]);
    assert_eq!(xn.nets[0].series, vec![1]);
    assert!(!xn.nets[0].explicit);

    let mut res = Resolver::new(&b);
    res.set_extended_nets(xn);
    assert_eq!(res.extended_net(rcv).map(|x| x.nets.clone()), Some(vec![drv, rcv]));
    // Without the extended net the receiver net has no length limit of its own.
    assert_eq!(res.value(&b, &RuleKind::Length, subj(rcv), None).max, None);
    for net in [drv, rcv] {
        assert_eq!(res.value_extended(&b, &RuleKind::Length, subj(net), None).max, Some(50 * MM));
    }
}

#[test]
fn explicit_definition_overrides_derivation() {
    let mut b = board(&["DRV", "RCV", "OTHER"], "");
    let drv = b.net("DRV").unwrap();
    let rcv = b.net("RCV").unwrap();
    let other = b.net("OTHER").unwrap();
    b.footprints.push(footprint("U1", &[drv, rcv, other]));
    b.footprints.push(footprint("R1", &[drv, rcv]));

    // Derivation alone would join DRV and RCV through R1.
    let derived = XNets::derive(&b, Some(&r_rule()), &[]).unwrap();
    assert_eq!(derived.nets[0].nets, vec![drv, rcv]);

    // The user names DRV and OTHER instead: that definition wins, RCV is left out, and
    // R1 is not a series element of it because its far end is not a member.
    let explicit = [ExplicitXNet { name: "bus".into(), nets: vec!["DRV".into(), "OTHER".into()] }];
    let xn = XNets::derive(&b, Some(&r_rule()), &explicit).unwrap();
    let mut res = Resolver::new(&b);
    res.set_extended_nets(xn);
    let x = res.extended_net(drv).expect("explicit extended net");
    assert_eq!((x.name.as_str(), x.explicit), ("bus", true));
    assert_eq!(x.nets, vec![drv, other]);
    assert!(x.series.is_empty());
    assert!(res.extended_net(rcv).is_none());

    // An explicit definition over a series pair keeps the series component.
    let explicit = [ExplicitXNet { name: "pair".into(), nets: vec!["DRV".into(), "RCV".into()] }];
    let xn = XNets::derive(&b, Some(&r_rule()), &explicit).unwrap();
    assert_eq!(xn.nets[0].name, "pair");
    assert_eq!(xn.nets[0].series, vec![1]);
}

#[test]
fn component_with_more_than_two_pins_is_never_series() {
    // R1 has three pins (one of them on GND), R2 has both pins on DRV: neither joins nets.
    let mut b = board(&["DRV", "RCV", "GND"], "");
    let drv = b.net("DRV").unwrap();
    let rcv = b.net("RCV").unwrap();
    let gnd = b.net("GND").unwrap();
    b.footprints.push(footprint("U1", &[drv]));
    b.footprints.push(footprint("R1", &[drv, rcv, gnd]));
    b.footprints.push(footprint("U2", &[rcv]));
    b.footprints.push(footprint("R2", &[drv, drv]));
    let xn = XNets::derive(&b, Some(&r_rule()), &[]).unwrap();
    assert!(xn.nets.is_empty());
}

#[test]
fn chain_through_two_pin_net_and_derivation_is_deterministic() {
    // DRV -R1- MID -R2- RCV; MID has exactly the two pins of the series passives, so the
    // path runs through it and all three nets form one extended net.
    let mut b = board(&["DRV", "MID", "RCV"], "");
    let drv = b.net("DRV").unwrap();
    let mid = b.net("MID").unwrap();
    let rcv = b.net("RCV").unwrap();
    b.footprints.push(footprint("U1", &[drv]));
    b.footprints.push(footprint("R1", &[drv, mid]));
    b.footprints.push(footprint("R2", &[mid, rcv]));
    b.footprints.push(footprint("U2", &[rcv]));
    // A capacitor between DRV and RCV is not selected by the R* rule.
    b.footprints.push(footprint("C1", &[drv, rcv]));

    let first = XNets::derive(&b, Some(&r_rule()), &[]).unwrap();
    let second = XNets::derive(&b, Some(&r_rule()), &[]).unwrap();
    assert_eq!(first, second);
    assert_eq!(first.nets.len(), 1);
    assert_eq!(first.nets[0].nets, vec![drv, mid, rcv]);
    assert_eq!(first.nets[0].series, vec![1, 2]);
    assert!(XNets::derive(&b, None, &[]).unwrap().nets.is_empty());
}
