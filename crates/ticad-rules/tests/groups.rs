use ticad_model::board::{Attrs, Board, Footprint, Pad, PadKind, PadShape};
use ticad_model::UnusedLayers;
use ticad_model::integrity::{check_integrity, Kind};
use ticad_model::layer::{LayerId, LayerSet};
use ticad_model::netgroup::{self, GroupRule, GroupRuleKind, Member, MatchedGroup, Measure, NetGroup, Reference};
use ticad_model::read::from_sexpr;
use ticad_model::{NetId, Point};
use ticad_rules::groups::within_tolerance;
use ticad_rules::Resolver;
use ticad_sexpr::{parse, to_compact, Sexpr};

fn at(x: i64, y: i64) -> Point {
    Point { x: x * 1_000_000, y: y * 1_000_000 }
}

fn net(b: &mut Board, name: &str) -> NetId {
    b.intern_net(name)
}

fn pad(number: &str, net: NetId) -> Pad {
    Pad {
        number: number.into(),
        kind: PadKind::Smd,
        shape: PadShape::Rect,
        pos: at(0, 0),
        angle: 0.0,
        size: (800_000, 600_000),
        drill: None,
        layers: LayerSet::single(LayerId::F_CU),
        net,
        clearance: None,
        mask_margin: None,
        unused: UnusedLayers::default(),
        padstack: Default::default(),
        zone_connect: None,
        thermal_gap: None,
        thermal_bridge_width: None,
        thermal_bridge_angle: None,
        uuid: format!("p-{number}"),
    }
}

/// A footprint `reference` with pads numbered 1 and 2, on `a` and `b`.
fn footprint(reference: &str, a: NetId, b: NetId) -> Footprint {
    Footprint {
        lib_id: "Resistor_SMD:R_0603".into(),
        reference: reference.into(),
        value: "10k".into(),
        pos: at(10, 10),
        angle: 0.0,
        layer: LayerId::F_CU,
        locked: false,
        pads: vec![pad("1", a), pad("2", b)],
        graphics: vec![],
        net_tie_groups: vec![],
        attrs: Attrs::default(),
        description: String::new(),
        keywords: String::new(),
        datasheet: String::new(),
        fields: vec![],
        uuid: format!("fp-{reference}"),
    }
}

fn board() -> Board {
    let mut b = Board::new();
    net(&mut b, "A");
    net(&mut b, "USB_D_P");
    net(&mut b, "USB_D_N");
    b
}

fn save_and_reload(b: &Board) -> Board {
    let mut root = Sexpr::list(vec![Sexpr::atom("kicad_pcb")]);
    for (i, n) in b.nets.iter().enumerate().skip(1) {
        root.as_list_mut().unwrap().push(Sexpr::list(vec![Sexpr::atom("net"), Sexpr::atom(i.to_string()), Sexpr::string(n.clone())]));
    }
    netgroup::write(b, &mut root).unwrap();
    from_sexpr(&parse(&to_compact(&root)).unwrap()).unwrap()
}

// req: REQ_RUL_038
#[test]
fn req_rul_038_groups_of_nets_or_pin_pairs_targeted_by_rules() {
    let mut b = board();
    let a = net(&mut b, "A");
    let fp = footprint("R1", a, a);
    b.footprints.push(fp);
    // One group holding a net, a differential pair and a pin pair.
    b.net_groups.groups.push(NetGroup {
        name: "BUS".into(),
        members: vec![
            Member::Net("A".into()),
            Member::DiffPair("USB_D_P".into()),
            Member::PinPair { net: "A".into(), from: "R1.1".into(), to: "R1.2".into() },
        ],
    });
    // Length, delay and skew rules that target the group, the length rule being the later one.
    b.net_groups.rules.push(GroupRule { name: "len-a".into(), kind: GroupRuleKind::Length, group: "BUS".into(), value: 20_000_000 });
    b.net_groups.rules.push(GroupRule { name: "len-b".into(), kind: GroupRuleKind::Length, group: "BUS".into(), value: 25_000_000 });
    b.net_groups.rules.push(GroupRule { name: "skew".into(), kind: GroupRuleKind::Skew, group: "BUS".into(), value: 15 });
    let r = Resolver::new(&b);
    let lim = r.group_limits(&b, "BUS").unwrap();
    assert_eq!(lim.members.len(), 3);
    assert_eq!(lim.length, Some(25_000_000));
    assert_eq!(lim.skew, Some(15));
    assert_eq!(lim.delay, None);
    assert!(lim.matched.is_none());
    assert!(r.group_limits(&b, "NOPE").is_none());
    // The definition, rules and all, survives save and reload.
    let reloaded = save_and_reload(&b);
    assert_eq!(reloaded.net_groups, b.net_groups);
    assert_eq!(Resolver::new(&reloaded).group_limits(&reloaded, "BUS").unwrap(), lim);
}

// req: REQ_RUL_038
#[test]
fn req_rul_038_group_member_that_is_gone_reported_by_integrity() {
    let mut b = board();
    let a = net(&mut b, "A");
    b.footprints.push(footprint("R1", a, a));
    b.net_groups.groups.push(NetGroup {
        name: "BUS".into(),
        members: vec![
            Member::Net("A".into()),
            Member::Net("GONE".into()),
            Member::DiffPair("NO_PAIR".into()),
            Member::PinPair { net: "A".into(), from: "R9.1".into(), to: "R1.2".into() },
        ],
    });
    // Nothing is dropped from the definition: the three missing members are reported.
    let r = Resolver::new(&b);
    assert_eq!(r.group_limits(&b, "BUS").unwrap().members.len(), 4);
    let missing: Vec<_> = check_integrity(&b).into_iter().filter(|f| f.kind == Kind::GroupMemberMissing).collect();
    assert_eq!(missing.len(), 3, "{missing:?}");
    assert!(missing.iter().all(|f| f.object == "BUS"));
}

// req: REQ_RTE_069
#[test]
fn req_rte_069_matched_group_tolerance_to_longest_or_target() {
    let mut b = board();
    let a = net(&mut b, "A");
    let c = net(&mut b, "USB_D_N");
    b.footprints.push(footprint("R1", a, c));
    b.net_groups.groups.push(NetGroup { name: "LEN".into(), members: vec![Member::Net("A".into()), Member::Net("USB_D_N".into())] });
    b.net_groups.groups.push(NetGroup { name: "DLY".into(), members: vec![Member::Net("A".into())] });
    // Length held within 0.1 mm of the longest member; delay held within 5 ps of 1000 ps.
    b.net_groups.matched.push(MatchedGroup { group: "LEN".into(), measure: Measure::Length, reference: Reference::Longest, tolerance: 100_000 });
    b.net_groups.matched.push(MatchedGroup { group: "DLY".into(), measure: Measure::Delay, reference: Reference::Target(1000), tolerance: 5 });
    let r = Resolver::new(&b);
    let len = r.group_limits(&b, "LEN").unwrap();
    assert_eq!(len.matched, Some(b.net_groups.matched[0].clone()));
    let dly = r.group_limits(&b, "DLY").unwrap();
    assert_eq!(dly.matched.as_ref().map(|m| m.reference), Some(Reference::Target(1000)));
    // Both forms survive save and reload unchanged.
    let reloaded = save_and_reload(&b);
    assert_eq!(reloaded.net_groups.matched, b.net_groups.matched);
    assert_eq!(Resolver::new(&reloaded).group_limits(&reloaded, "DLY").unwrap(), dly);
    // Longest: 10.00, 10.05 and 10.10 mm are within 0.1 mm of the longest (10.10 is at the limit);
    // 9.89 mm is 0.21 mm short.
    let lengths = [10_000_000, 10_050_000, 10_100_000, 9_890_000];
    assert_eq!(within_tolerance(&b.net_groups.matched[0], &lengths), vec![true, true, true, false]);
    // Target: 1000 ps +- 5 ps, inclusive at both ends.
    let delays = [995, 1000, 1005, 1006, 994];
    assert_eq!(within_tolerance(&b.net_groups.matched[1], &delays), vec![true, true, true, false, false]);
    assert!(within_tolerance(&b.net_groups.matched[0], &[]).is_empty());
}
