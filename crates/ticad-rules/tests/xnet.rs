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
        mask_paste: Default::default(),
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
        pin_function: None,
        pin_type: None,
        pad_to_die: None,
        pad_to_die_delay: None,
        fab_property: Default::default(),
        uuid: format!("p-{i}"),
    }
}

fn footprint(reference: &str, pads: &[NetId]) -> Footprint {
    Footprint {
        barcodes: Vec::new(),
        overrides: Default::default(),
        mask_paste: Default::default(),
        zones: Vec::new(),
        heights: Default::default(),
        embed_orientation: None,
        sheet_path: String::new(),
        symbol_path: String::new(),
        lib_id: "test:part".into(),
        reference: reference.into(),
        value: String::new(),
        pos: at(0),
        angle: 0.0,
        layer: LayerId::F_CU,
        locked: false,
        pads: pads.iter().enumerate().map(|(i, &n)| pad(i, n)).collect(),
        graphics: vec![],
        private_layers: Vec::new(),
        net_tie_groups: vec![],
        jumper_groups: vec![],
        attrs: Attrs { mount: MountType::Smd, ..Default::default() },
        component_class: Vec::new(),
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

/// Every order of `v`.
fn permutations(v: Vec<&'static str>) -> Vec<Vec<&'static str>> {
    if v.len() <= 1 {
        return vec![v];
    }
    let mut out = Vec::new();
    for i in 0..v.len() {
        let mut rest = v.clone();
        let x = rest.remove(i);
        for mut p in permutations(rest) {
            p.insert(0, x);
            out.push(p);
        }
    }
    out
}

/// A board whose nets are interned in `order` (so their ids follow it) with footprints given
/// by reference and net names. Footprint order is fixed by `fps`.
fn build(order: &[&str], fps: &[(&str, &[&str])], rules: &str) -> Board {
    let mut b = board(order, rules);
    for (reference, nets) in fps {
        let ids: Vec<NetId> = nets.iter().map(|n| b.net(n).unwrap()).collect();
        b.footprints.push(footprint(reference, &ids));
    }
    b
}

/// The derivation as net names, so that two boards with different net ids compare equal.
fn named(b: &Board, xn: &XNets) -> Vec<(String, Vec<String>, Vec<usize>)> {
    let mut out: Vec<_> = xn
        .nets
        .iter()
        .map(|x| {
            let mut names: Vec<String> = x.nets.iter().map(|&id| b.net_name(id).to_owned()).collect();
            names.sort();
            (x.name.clone(), names, x.series.clone())
        })
        .collect();
    out.sort();
    out
}

type NamedXNets = Vec<(String, Vec<String>, Vec<usize>)>;

/// Derives over every net order of `nets` and checks that the named result is the same each
/// time. Returns that result.
fn derive_under_every_order(nets: &[&'static str], fps: &[(&str, &[&str])], rules: &str) -> NamedXNets {
    let mut first: Option<NamedXNets> = None;
    for order in permutations(nets.to_vec()) {
        let b = build(&order, fps, rules);
        let xn = XNets::derive(&b, Some(&r_rule()), &[]).unwrap();
        let got = named(&b, &xn);
        match &first {
            None => first = Some(got),
            Some(expected) => assert_eq!(&got, expected, "net order {order:?} changes the grouping"),
        }
    }
    first.unwrap()
}

#[test]
fn chain_grouping_is_the_same_under_every_net_order() {
    let fps: &[(&str, &[&str])] = &[("U1", &["DRV"]), ("R1", &["DRV", "MID"]), ("R2", &["MID", "RCV"]), ("U2", &["RCV"])];
    let got = derive_under_every_order(&["DRV", "MID", "RCV"], fps, "");
    assert_eq!(got, vec![("DRV".to_owned(), vec!["DRV".into(), "MID".into(), "RCV".into()], vec![1, 2])]);
}

#[test]
fn fan_out_is_the_same_under_every_net_order_and_shared_net_ends_each_path() {
    // CLK drives RX1, RX2 and RX3 through R1, R2 and R3. CLK is shared by three paths, so no
    // path through it is an extended net, whichever net has the lowest id.
    let fps: &[(&str, &[&str])] = &[
        ("U1", &["CLK"]),
        ("R1", &["CLK", "RX1"]),
        ("R2", &["CLK", "RX2"]),
        ("R3", &["CLK", "RX3"]),
        ("U2", &["RX1"]),
        ("U3", &["RX2"]),
        ("U4", &["RX3"]),
    ];
    let nets = ["CLK", "RX1", "RX2", "RX3"];
    let got = derive_under_every_order(&nets, fps, "");
    assert!(got.is_empty(), "shared CLK must end every path: {got:?}");
}

#[test]
fn fan_out_with_shared_net_cuts_only_the_shared_paths() {
    // A chain DRV-R1-MID-R2-RCV plus a separate pair DRV2-R3-RX that shares no net with it.
    // The chain stays one extended net under every order; the second pair is its own.
    let fps: &[(&str, &[&str])] = &[
        ("U1", &["DRV"]),
        ("R1", &["DRV", "MID"]),
        ("R2", &["MID", "RCV"]),
        ("U2", &["RCV"]),
        ("U3", &["DRV2"]),
        ("R3", &["DRV2", "RX"]),
        ("U4", &["RX"]),
    ];
    let got = derive_under_every_order(&["DRV", "MID", "RCV", "DRV2", "RX"], fps, "");
    assert_eq!(
        got,
        vec![
            ("DRV".to_owned(), vec!["DRV".into(), "MID".into(), "RCV".into()], vec![1, 2]),
            ("DRV2".to_owned(), vec!["DRV2".into(), "RX".into()], vec![5]),
        ]
    );
}

#[test]
fn pull_ups_to_power_net_do_not_merge_signals_under_any_net_order() {
    // R1 pulls SDA up to +3V3 and R2 pulls SCL up to +3V3. +3V3 also feeds U3, so it is not
    // interior; SDA and SCL must not join each other through it, whichever net is first.
    let fps: &[(&str, &[&str])] = &[
        ("U1", &["SDA"]),
        ("U2", &["SCL"]),
        ("U3", &["+3V3"]),
        ("R1", &["SDA", "+3V3"]),
        ("R2", &["SCL", "+3V3"]),
    ];
    let got = derive_under_every_order(&["SDA", "SCL", "+3V3"], fps, "");
    assert!(got.is_empty(), "pull-ups must not form extended nets: {got:?}");

    // A length rule on SDA must not reach SCL or the power net, under any order.
    let rules = "(rule len (constraint length (max 50mm)) (condition \"A.NetName == 'SDA'\"))";
    for order in permutations(vec!["SDA", "SCL", "+3V3"]) {
        let b = build(&order, fps, rules);
        let xn = XNets::derive(&b, Some(&r_rule()), &[]).unwrap();
        let mut res = Resolver::new(&b);
        res.set_extended_nets(xn);
        let limit = |name: &str| {
            let net = b.net(name).unwrap();
            res.value_extended(&b, &RuleKind::Length, subj(net), None).max
        };
        assert_eq!(limit("SDA"), Some(50 * MM), "order {order:?}");
        assert_eq!(limit("SCL"), None, "order {order:?}");
        assert_eq!(limit("+3V3"), None, "order {order:?}");
    }
}

#[test]
fn explicit_definition_is_not_changed_by_net_order() {
    // The explicit pair DRV-RCV is kept whatever the net order, and the derivation does not
    // add a path through it.
    let fps: &[(&str, &[&str])] = &[("U1", &["DRV", "OTHER"]), ("R1", &["DRV", "RCV"]), ("U2", &["RCV"])];
    for order in permutations(vec!["DRV", "RCV", "OTHER"]) {
        let b = build(&order, fps, "");
        let explicit = [ExplicitXNet { name: "bus".into(), nets: vec!["DRV".into(), "OTHER".into()] }];
        let xn = XNets::derive(&b, Some(&r_rule()), &explicit).unwrap();
        assert_eq!(xn.nets.len(), 1, "order {order:?}");
        assert_eq!(xn.nets[0].name, "bus");
        assert!(xn.nets[0].explicit);
        assert!(xn.of_net(b.net("RCV").unwrap()).is_none());
    }
}
