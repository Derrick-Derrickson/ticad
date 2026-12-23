use ticad_model::board::{Attrs, Board, Footprint, Pad, PadKind, PadShape};
use ticad_model::UnusedLayers;
use ticad_model::integrity::{check_integrity, Kind};
use ticad_model::layer::{LayerId, LayerSet};
use ticad_geom::ItemRef;
use ticad_model::netgroup::{self, Member, MatchedGroup, Measure, NetGroup, Reference};
use ticad_model::pinpair::PadKey;
use ticad_model::read::from_sexpr;
use ticad_model::{NetId, Point};
use ticad_rules::groups::{dangling_group_rules, within_tolerance};
use ticad_rules::model::MinOptMax;
use ticad_rules::scope::Subject;
use ticad_rules::{Resolver, RuleKind, Severity};
use ticad_sexpr::{parse, to_compact, Sexpr};

fn at(x: i64, y: i64) -> Point {
    Point { x: x * 1_000_000, y: y * 1_000_000 }
}

fn net(b: &mut Board, name: &str) -> NetId {
    b.intern_net(name)
}

fn pad(number: &str, net: NetId) -> Pad {
    Pad {
        mask_paste: Default::default(),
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
        pin_function: None,
        pin_type: None,
        pad_to_die: None,
        pad_to_die_delay: None,
        fab_property: Default::default(),
        uuid: format!("p-{number}"),
    }
}

/// A footprint `reference` with pads numbered 1 and 2, on `a` and `b`.
fn footprint(reference: &str, a: NetId, b: NetId) -> Footprint {
    Footprint {
        barcodes: Vec::new(),
        overrides: Default::default(),
        mask_paste: Default::default(),
        zones: Vec::new(),
        heights: Default::default(),
        embed_orientation: None,
        sheet_path: String::new(),
        symbol_path: String::new(),
        lib_id: "Resistor_SMD:R_0603".into(),
        reference: reference.into(),
        value: "10k".into(),
        pos: at(10, 10),
        angle: 0.0,
        layer: LayerId::F_CU,
        locked: false,
        pads: vec![pad("1", a), pad("2", b)],
        graphics: vec![],
        private_layers: Vec::new(),
        net_tie_groups: vec![],
        jumper_groups: vec![],
        attrs: Attrs::default(),
        description: String::new(),
        keywords: String::new(),
        datasheet: String::new(),
        fields: vec![],
        uuid: format!("fp-{reference}"),
        component_class: vec![],
    }
}

fn board() -> Board {
    let mut b = Board::new();
    net(&mut b, "A");
    net(&mut b, "USB_D_P");
    net(&mut b, "USB_D_N");
    b
}

/// Save and reload the board. The group definitions go through the board file; the rules text
/// lives in the project's rules file, which the board carries across unchanged.
fn save_and_reload(b: &Board) -> Board {
    let mut root = Sexpr::list(vec![Sexpr::atom("kicad_pcb")]);
    for (i, n) in b.nets.iter().enumerate().skip(1) {
        root.as_list_mut().unwrap().push(Sexpr::list(vec![Sexpr::atom("net"), Sexpr::atom(i.to_string()), Sexpr::string(n.clone())]));
    }
    netgroup::write(b, &mut root).unwrap();
    let mut out = from_sexpr(&parse(&to_compact(&root)).unwrap()).unwrap();
    out.custom_rules = b.custom_rules.clone();
    out
}

/// Length, delay and skew rules that target group BUS, in priority order. The last length rule
/// wins; the disabled one comes last and must not.
const BUS_RULES: &str = "\
(rule \"len-a\" (constraint length (max 20mm)) (condition \"A.inNetGroup('BUS')\"))
(rule \"len-b\" (constraint length (min 10mm) (max 25mm)) (condition \"A.inNetGroup('BUS')\"))
(rule \"dly\" (constraint delay (min 100ps) (max 150ps)) (condition \"A.inNetGroup('BUS')\"))
(rule \"skew\" (constraint skew (max 0.5mm)) (condition \"A.NetGroup == 'BUS'\") (severity warning))
(rule \"len-off\" (constraint length (max 99mm)) (condition \"A.inNetGroup('BUS')\") (enabled no))
(rule \"unrelated\" (constraint length (max 1mm)) (condition \"A.NetName == 'A'\"))";

/// A pin-pair end: the reference and number as written, and the pad UUID.
fn pin_key(reference: &str, number: &str, uuid: &str) -> PadKey {
    PadKey { reference: reference.into(), number: number.into(), uuid: uuid.into() }
}

/// A subject that is the net `n` (a stand-in item with no geometry).
fn subject(n: NetId) -> Subject<'static> {
    Subject { item: ItemRef::Track(u32::MAX), net: n, prims: &[] }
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
            Member::PinPair { net: "A".into(), from: pin_key("R1", "1", "p-1"), to: pin_key("R1", "2", "p-2") },
        ],
    });
    // Length, delay and skew rules target the group from the rules file.
    b.custom_rules = BUS_RULES.to_owned();
    let r = Resolver::new(&b);
    let lim = r.group_limits(&b, "BUS").unwrap();
    assert_eq!(lim.members.len(), 3);
    // The last enabled length rule wins: 10 mm to 25 mm, with its severity.
    let len = lim.length.clone().unwrap();
    assert_eq!(len.rule, "len-b");
    assert_eq!(len.values, MinOptMax { min: Some(10_000_000), opt: None, max: Some(25_000_000) });
    assert_eq!(len.severity, Severity::Error);
    // Delay in picoseconds: a minimum and a maximum.
    let dly = lim.delay.clone().unwrap();
    assert_eq!(dly.values, MinOptMax { min: Some(100), opt: None, max: Some(150) });
    // Skew targets the group by its NetGroup property and is a warning.
    let skew = lim.skew.clone().unwrap();
    assert_eq!(skew.values.max, Some(500_000));
    assert_eq!(skew.severity, Severity::Warning);
    assert!(lim.matched.is_none());
    assert!(r.group_limits(&b, "NOPE").is_none());
    // The definition survives save and reload, and so do the rules and what they resolve to.
    let reloaded = save_and_reload(&b);
    assert_eq!(reloaded.net_groups, b.net_groups);
    assert_eq!(Resolver::new(&reloaded).group_limits(&reloaded, "BUS").unwrap(), lim);
}

// req: REQ_RUL_038
#[test]
fn req_rul_038_group_rules_are_scope_expressions_on_nets() {
    let mut b = board();
    let a = net(&mut b, "A");
    let other = net(&mut b, "OTHER");
    b.net_groups.groups.push(NetGroup { name: "BUS".into(), members: vec![Member::Net("A".into()), Member::DiffPair("USB_D_P".into())] });
    // A clearance rule scoped by the group: it applies to the member net and the pair, not to others.
    b.custom_rules = "(rule \"bus-clr\" (constraint clearance (min 0.3mm)) (condition \"A.inNetGroup('BUS')\"))".to_owned();
    let r = Resolver::new(&b);
    let v = |n| r.value(&b, &RuleKind::Clearance, subject(n), None).min;
    assert_eq!(v(a), Some(300_000));
    assert_ne!(v(other), Some(300_000));
    let usb_p = b.net("USB_D_P").unwrap();
    assert_eq!(v(usb_p), Some(300_000));
}

// req: REQ_RUL_038
#[test]
fn req_rul_038_group_member_that_is_gone_reported_by_integrity() {
    let mut b = board();
    let a = net(&mut b, "A");
    let c = net(&mut b, "USB_D_N");
    // R1.2 is on USB_D_N, so a pin pair of net A through R1.2 is wrong too.
    b.footprints.push(footprint("R1", a, c));
    b.net_groups.groups.push(NetGroup {
        name: "BUS".into(),
        members: vec![
            Member::Net("A".into()),
            Member::Net("GONE".into()),
            Member::DiffPair("NO_PAIR".into()),
            Member::PinPair { net: "A".into(), from: pin_key("R9", "1", "nope"), to: pin_key("R1", "1", "p-1") },
            Member::PinPair { net: "A".into(), from: pin_key("R1", "1", "p-1"), to: pin_key("R1", "2", "p-2") },
        ],
    });
    // Nothing is dropped from the definition: every member is kept and the bad ones are reported.
    let r = Resolver::new(&b);
    assert_eq!(r.group_limits(&b, "BUS").unwrap().members.len(), 5);
    let missing: Vec<_> = check_integrity(&b).into_iter().filter(|f| f.kind == Kind::GroupMemberMissing).collect();
    assert_eq!(missing.len(), 4, "{missing:?}");
    assert!(missing.iter().all(|f| f.object == "BUS"));
}

// req: REQ_RUL_038
#[test]
fn req_rul_038_definitions_that_go_dead_are_reported_by_integrity() {
    let mut b = board();
    let a = net(&mut b, "A");
    b.footprints.push(footprint("R1", a, a));
    b.net_groups.groups.push(NetGroup { name: "BUS".into(), members: vec![Member::Net("A".into())] });
    b.net_groups.groups.push(NetGroup { name: "BUS".into(), members: vec![Member::Net("USB_D_N".into())] });
    b.net_groups.matched.push(MatchedGroup { group: "NOPE".into(), measure: Measure::Length, reference: Reference::Longest, tolerance: 1 });
    b.net_groups.matched.push(MatchedGroup { group: "BUS".into(), measure: Measure::Length, reference: Reference::Longest, tolerance: 1 });
    b.net_groups.matched.push(MatchedGroup { group: "BUS".into(), measure: Measure::Length, reference: Reference::Longest, tolerance: 2 });
    b.net_groups.matched.push(MatchedGroup { group: "BUS".into(), measure: Measure::Delay, reference: Reference::Target(5), tolerance: -3 });
    let defects: Vec<_> = check_integrity(&b).into_iter().filter(|f| f.kind == Kind::GroupDefinition).collect();
    assert_eq!(defects.len(), 5, "{defects:?}");
    // A rule that names a group the board does not define is reported too.
    b.custom_rules = "(rule \"stray\" (constraint length (max 5mm)) (condition \"A.inNetGroup('GHOST')\"))".to_owned();
    assert_eq!(dangling_group_rules(&b), vec![("stray".to_owned(), "GHOST".to_owned())]);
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
    // A matched group of differential pairs: the pair is a member by its name.
    b.net_groups.groups.push(NetGroup { name: "PAIRS".into(), members: vec![Member::DiffPair("USB_D_P".into())] });
    // Length held within 0.1 mm of the longest member; delay held within 5 ps of 1000 ps.
    b.net_groups.matched.push(MatchedGroup { group: "LEN".into(), measure: Measure::Length, reference: Reference::Longest, tolerance: 100_000 });
    b.net_groups.matched.push(MatchedGroup { group: "DLY".into(), measure: Measure::Delay, reference: Reference::Target(1000), tolerance: 5 });
    b.net_groups.matched.push(MatchedGroup { group: "PAIRS".into(), measure: Measure::Length, reference: Reference::Longest, tolerance: 50_000 });
    let r = Resolver::new(&b);
    let len = r.group_limits(&b, "LEN").unwrap();
    assert_eq!(len.matched, Some(b.net_groups.matched[0].clone()));
    let dly = r.group_limits(&b, "DLY").unwrap();
    assert_eq!(dly.matched.as_ref().map(|m| m.reference), Some(Reference::Target(1000)));
    let pairs = r.group_limits(&b, "PAIRS").unwrap();
    assert_eq!(pairs.members, vec![Member::DiffPair("USB_D_P".into())]);
    assert_eq!(pairs.matched, Some(b.net_groups.matched[2].clone()));
    // The pair's members are on the board, so the integrity check has nothing to say about them.
    assert!(check_integrity(&b).iter().all(|f| f.kind != Kind::GroupMemberMissing));
    // Both forms, and the pair form, survive save and reload unchanged.
    let reloaded = save_and_reload(&b);
    assert_eq!(reloaded.net_groups.matched, b.net_groups.matched);
    assert_eq!(Resolver::new(&reloaded).group_limits(&reloaded, "DLY").unwrap(), dly);
    assert_eq!(Resolver::new(&reloaded).group_limits(&reloaded, "PAIRS").unwrap(), pairs);
    // Longest: 10.00, 10.05 and 10.10 mm are within 0.1 mm of the longest (10.10 is at the limit);
    // 9.89 mm is 0.21 mm short.
    let lengths = [10_000_000, 10_050_000, 10_100_000, 9_890_000];
    assert_eq!(within_tolerance(&b.net_groups.matched[0], &lengths), vec![true, true, true, false]);
    // Target: 1000 ps +- 5 ps, inclusive at both ends.
    let delays = [995, 1000, 1005, 1006, 994];
    assert_eq!(within_tolerance(&b.net_groups.matched[1], &delays), vec![true, true, true, false, false]);
    assert!(within_tolerance(&b.net_groups.matched[0], &[]).is_empty());
}
