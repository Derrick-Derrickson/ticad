//! Precedence of clearance and of object overrides (REQ_RUL_007, REQ_RUL_011): one resolver,
//! the same answer for routing and DRC, and the order `precedence::describe` shows.

use serde_json::json;
use ticad_geom::ItemRef;
use ticad_model::read::apply_settings;
use ticad_model::*;
use ticad_project::settings_from_json;
use ticad_rules::precedence::{self, Level, ORDER};
use ticad_rules::{Resolver, Subject};

const MM: f64 = 1_000_000.0;

fn mm(v: f64) -> Nm {
    (v * MM) as Nm
}

fn at(x: f64, y: f64) -> Point {
    Point { x: mm(x), y: mm(y) }
}

fn pad(net: NetId, clearance: Option<Nm>, mask_margin: Option<Nm>) -> Pad {
    Pad {
        mask_paste: Default::default(),
        number: "1".into(),
        kind: PadKind::Smd,
        shape: PadShape::Rect,
        pos: at(0.0, 0.0),
        angle: 0.0,
        size: (mm(0.8), mm(0.6)),
        drill: None,
        layers: LayerSet::EMPTY,
        net,
        clearance,
        mask_margin,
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

/// A footprint with one pad on `net` (the pad's own clearance and mask margin given).
fn footprint(b: &mut Board, p: Pad) {
    b.footprints.push(Footprint {
        barcodes: Vec::new(),
        overrides: Default::default(),
        mask_paste: Default::default(),
        zones: Vec::new(),
        heights: Default::default(),
        embed_orientation: None,
        sheet_path: String::new(),
        symbol_path: String::new(),
        lib_id: "Test:Pad".into(),
        reference: "U1".into(),
        value: "x".into(),
        pos: at(10.0, 10.0),
        angle: 0.0,
        layer: LayerId::F_CU,
        locked: false,
        pads: vec![p],
        graphics: vec![],
        private_layers: Vec::new(),
        net_tie_groups: vec![],
        jumper_groups: vec![],
        attrs: Attrs { mount: MountType::Smd, ..Default::default() },
        description: String::new(),
        keywords: String::new(),
        datasheet: String::new(),
        fields: vec![],
        uuid: "fp-u1".into(),
        component_class: vec![],
    });
}

fn zone(net: NetId, gap: Nm, bridge: Nm) -> Zone {
    Zone {
        net,
        layers: LayerSet::single(LayerId::F_CU),
        name: "GND".into(),
        priority: 0,
        outline: vec![vec![at(0.0, 0.0), at(5.0, 0.0), at(5.0, 5.0), at(0.0, 5.0)]],
        fills: vec![].into(),
        clearance: 0,
        min_thickness: mm(0.2),
        thermal_gap: gap,
        thermal_bridge_width: bridge,
        keepout: None,
        pad_connection: ZoneConnection::Thermal,
        island_removal: 1,
        min_island_area: 0.0,
        filled: false,
        teardrop: false,
        smoothing: None,
        uuid: "z-1".into(),
    }
}

/// Board with nets SIG, DIFF_P and DIFF_N (a coupled pair in a class with a 0.4 mm clearance and
/// a 0.25 mm diff pair gap), the board clearance 0.2 mm and the minimum clearance `min`.
fn board(custom: &str, min: f64) -> Board {
    let mut b = Board::new();
    for n in ["SIG", "DIFF_P", "DIFF_N"] {
        b.intern_net(n);
    }
    let pro = json!({"net_settings": {
        "classes": [{"name": "Pair", "clearance": 0.4, "track_width": 0.25, "diff_pair_gap": 0.25, "priority": 0}],
        "netclass_assignments": {"DIFF_P": ["Pair"], "DIFF_N": ["Pair"]}
    }});
    apply_settings(&mut b, &settings_from_json(&pro));
    std::sync::Arc::make_mut(&mut b.rules).clearance = mm(0.2);
    std::sync::Arc::make_mut(&mut b.rules).min_clearance = mm(min);
    std::sync::Arc::make_mut(&mut b.rules).pad_to_mask = mm(0.05);
    b.custom_rules = custom.to_owned();
    b
}

fn net(b: &Board, n: &str) -> NetId {
    b.net(n).unwrap()
}

fn track_on(n: NetId) -> Subject<'static> {
    Subject { item: ItemRef::Track(u32::MAX), net: n, prims: &[] }
}

fn pad_on(n: NetId) -> Subject<'static> {
    Subject { item: ItemRef::Pad { fp: 0, pad: 0 }, net: n, prims: &[] }
}

const CLR_30: &str = "(rule r (constraint clearance (min 0.3mm)))";

// req: REQ_RUL_007
#[test]
fn req_rul_007_overlapping_rules_resolve_in_documented_order() {
    // The described order, one line per level, highest first.
    let lines: Vec<String> = precedence::describe().lines().map(str::to_owned).collect();
    assert_eq!(lines.len(), ORDER.len());
    for (i, (line, level)) in lines.iter().zip(ORDER).enumerate() {
        assert_eq!(line, &format!("{}. {}", i + 1, level.name()));
    }
    assert_eq!(ORDER, [Level::PadOverride, Level::CustomRule, Level::PairGap, Level::NetClass, Level::ZoneClearance, Level::BoardMinimum]);

    // Adjacent pair 1: object override (0.25) beats a custom rule (0.3) on a pad.
    let mut b = board(CLR_30, 0.1);
    let n = net(&b, "SIG");
    footprint(&mut b, pad(n, Some(mm(0.25)), None));
    let res = Resolver::new(&b);
    assert_eq!(res.clearance_source(&b, pad_on(n), track_on(n), None), (mm(0.25), Level::PadOverride));

    // Adjacent pair 2: custom rule (0.3) beats the diff pair gap (0.25) of a coupled pair.
    let b = board(CLR_30, 0.1);
    let res = Resolver::new(&b);
    let (p, nn) = (net(&b, "DIFF_P"), net(&b, "DIFF_N"));
    assert_eq!(res.clearance_source(&b, track_on(p), track_on(nn), None), (mm(0.3), Level::CustomRule));

    // Adjacent pair 3: diff pair gap (0.25) beats the net class clearance (0.4) of the same pair.
    let b = board("", 0.1);
    let res = Resolver::new(&b);
    assert_eq!(res.clearance_source(&b, track_on(p), track_on(nn), None), (mm(0.25), Level::PairGap));

    // Adjacent pair 4: net class clearance (0.2 board clearance) beats the board minimum (0.1).
    let b = board("", 0.1);
    let res = Resolver::new(&b);
    let s = net(&b, "SIG");
    assert_eq!(res.clearance_source(&b, track_on(s), track_on(s), None), (mm(0.2), Level::NetClass));
    // ... and the minimum (0.15) beats the board clearance it would otherwise give (0.1).
    let mut b = board("", 0.15);
    std::sync::Arc::make_mut(&mut b.rules).clearance = mm(0.1);
    let res = Resolver::new(&b);
    assert_eq!(res.clearance_source(&b, track_on(s), track_on(s), None), (mm(0.15), Level::BoardMinimum));

    // Two custom rules on a tie: the later one in priority order wins.
    let two = "(rule a (constraint clearance (min 0.3mm)))\n(rule b (constraint clearance (min 0.35mm)))";
    let b = board(two, 0.1);
    let res = Resolver::new(&b);
    assert_eq!(res.clearance_source(&b, track_on(s), track_on(s), None), (mm(0.35), Level::CustomRule));
}

// req: REQ_RUL_011
#[test]
fn req_rul_011_object_overrides_replace_rule_values() {
    // A pad clearance (0.25) replaces the rule value (0.4) in the resolver; route-mode and DRC
    // both call `clearance`, and the GPU candidate bound covers the value.
    let mut b = board("(rule big (constraint clearance (min 0.4mm)))", 0.1);
    let n = net(&b, "SIG");
    footprint(&mut b, pad(n, Some(mm(0.25)), Some(mm(0.1))));
    let res = Resolver::new(&b);
    assert_eq!(res.clearance(&b, pad_on(n), track_on(n), None), mm(0.25));
    assert!(res.clearance_bound(&b, pad_on(n)) >= mm(0.25));
    // A pad override larger than the rule value wins too (the override is the value, not a floor).
    let mut b = board("(rule small (constraint clearance (min 0.1mm)))", 0.05);
    let n = net(&b, "SIG");
    footprint(&mut b, pad(n, Some(mm(0.3)), None));
    let res = Resolver::new(&b);
    assert_eq!(res.clearance(&b, pad_on(n), track_on(n), None), mm(0.3));

    // Mask expansion: the pad's own margin, else the board's `pad_to_mask`.
    let mut b = board("", 0.1);
    let n = net(&b, "SIG");
    footprint(&mut b, pad(n, None, Some(mm(0.1))));
    b.footprints.push(b.footprints[0].clone());
    b.footprints[1].pads[0].mask_margin = None;
    let res = Resolver::new(&b);
    assert_eq!(Resolver::mask_expansion(&b, 0, 0), mm(0.1));
    assert_eq!(Resolver::mask_expansion(&b, 1, 0), mm(0.05));
    assert_eq!(res.clearance(&b, track_on(n), track_on(n), None), mm(0.2));

    // Zone thermal settings: the pad's own values where set, the zone's otherwise.
    let mut b = board("", 0.1);
    let g = net(&b, "DIFF_P");
    let z = zone(g, mm(0.3), mm(0.5));
    footprint(&mut b, pad(n, None, None));
    b.footprints[0].pads[0].thermal_gap = Some(mm(0.2));
    let t = Resolver::thermal(&b, 0, 0, &z);
    assert_eq!((t.gap, t.bridge_width), (mm(0.2), mm(0.5)));
    // Without a pad value the zone's gap applies, and the spoke angle defaults by pad shape.
    b.footprints[0].pads[0].thermal_gap = None;
    let t = Resolver::thermal(&b, 0, 0, &z);
    assert_eq!((t.gap, t.bridge_width, t.bridge_angle), (mm(0.3), mm(0.5), 90.0));
    b.footprints[0].pads[0].shape = PadShape::Circle;
    b.footprints[0].pads[0].thermal_bridge_angle = Some(30.0);
    assert_eq!(Resolver::thermal(&b, 0, 0, &z).bridge_angle, 30.0);
    b.footprints[0].pads[0].thermal_bridge_angle = None;
    assert_eq!(Resolver::thermal(&b, 0, 0, &z).bridge_angle, 45.0);
}
