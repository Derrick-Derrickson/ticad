//! Resolution trace: the steps, the winning source and the rejected rules behind a resolved value
//! (REQ_UI_142, REQ_UI_143, REQ_RUL_173, REQ_RUL_174, ARCH_RULE_002).

use std::path::{Path, PathBuf};

use serde_json::json;
use ticad_geom::{CopperIndex, CopperItem, ItemRef};
use ticad_model::read::apply_settings;
use ticad_model::*;
use ticad_project::settings_from_json;
use ticad_rules::model::RuleKind;
use ticad_rules::precedence::{Level, ORDER};
use ticad_rules::resolver::copper_subject;
use ticad_rules::trace::{Reject, Verdict};
use ticad_rules::{Resolver, Subject};

const MM: f64 = 1_000_000.0;

fn mm(v: f64) -> Nm {
    (v * MM) as Nm
}

fn at(x: f64, y: f64) -> Point {
    Point { x: mm(x), y: mm(y) }
}

fn pad(net: NetId, clearance: Option<Nm>, uuid: &str) -> Pad {
    Pad {
        number: "1".into(),
        kind: PadKind::Smd,
        shape: PadShape::Rect,
        pos: at(0.0, 0.0),
        angle: 0.0,
        size: (mm(0.8), mm(0.6)),
        drill: None,
        layers: LayerSet::single(LayerId::F_CU),
        net,
        clearance,
        mask_margin: None,
        mask_paste: Default::default(),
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
        uuid: uuid.into(),
    }
}

fn footprint(b: &mut Board, reference: &str, pos: Point, p: Pad) {
    b.footprints.push(Footprint {
        barcodes: Vec::new(),
        overrides: Default::default(),
        mask_paste: Default::default(),
        jumper_groups: vec![],
        zones: Vec::new(),
        heights: Default::default(),
        embed_orientation: None,
        sheet_path: String::new(),
        symbol_path: String::new(),
        lib_id: "Test:Pad".into(),
        reference: reference.into(),
        value: "x".into(),
        pos,
        angle: 0.0,
        layer: LayerId::F_CU,
        locked: false,
        pads: vec![p],
        graphics: vec![],
        private_layers: Vec::new(),
        net_tie_groups: vec![],
        attrs: Attrs { mount: MountType::Smd, ..Default::default() },
        description: String::new(),
        keywords: String::new(),
        datasheet: String::new(),
        fields: vec![],
        uuid: format!("fp-{reference}"),
        component_class: vec![],
    });
}

/// Rules of the fixture. On SIG: `wide_sig` (0.3) is overridden by the later `wide_sig_2` (0.35).
/// `inner_only` is for the inner layers only (rejected on F.Cu), `other_net` has a scope that
/// matches no pad (rejected), `off` is disabled (rejected), `len` is a length limit on SIG.
const RULES: &str = "(rule \"wide_sig\" (condition \"A.NetName == 'SIG'\") (constraint clearance (min 0.3mm)))\n\
(rule \"inner_only\" (layer inner) (constraint clearance (min 0.5mm)))\n\
(rule \"other_net\" (condition \"A.NetName == 'NOPE'\") (constraint clearance (min 0.6mm)))\n\
(rule \"off\" (enabled no) (constraint clearance (min 0.7mm)))\n\
(rule \"wide_sig_2\" (condition \"A.NetName == 'SIG'\") (constraint clearance (min 0.35mm)))\n\
(rule \"len\" (condition \"A.NetName == 'SIG'\") (constraint length (max 50mm)))";

/// Nets SIG and the coupled pair DIFF_P/DIFF_N (class `Pair`: clearance 0.4, gap 0.25), board
/// clearance 0.2, minimum 0.1. Pads U1 and U2 on SIG (U1 overridden to 0.25 when asked), U3 on
/// DIFF_P and U4 on DIFF_N, all on F.Cu.
fn fixture(custom: &str, pad_override: bool) -> Board {
    let mut b = Board::new();
    for n in ["SIG", "DIFF_P", "DIFF_N"] {
        b.intern_net(n);
    }
    let pro = json!({"net_settings": {
        "classes": [{"name": "Pair", "clearance": 0.4, "track_width": 0.25, "diff_pair_gap": 0.25, "priority": 0}],
        "netclass_assignments": {"DIFF_P": ["Pair"], "DIFF_N": ["Pair"]}
    }});
    apply_settings(&mut b, &settings_from_json(&pro));
    {
        let r = std::sync::Arc::make_mut(&mut b.rules);
        r.clearance = mm(0.2);
        r.min_clearance = mm(0.1);
        r.pad_to_mask = mm(0.05);
    }
    b.custom_rules = custom.to_owned();
    for id in [LayerId::F_CU, LayerId::B_CU] {
        b.layers.push(LayerDef { id, kind: "signal".into(), user_name: None, function: None });
    }
    let (sig, p, n) = (b.net("SIG").unwrap(), b.net("DIFF_P").unwrap(), b.net("DIFF_N").unwrap());
    let ov = pad_override.then(|| mm(0.25));
    footprint(&mut b, "U1", at(10.0, 10.0), pad(sig, ov, "p-1"));
    footprint(&mut b, "U2", at(20.0, 10.0), pad(sig, None, "p-2"));
    footprint(&mut b, "U3", at(30.0, 10.0), pad(p, None, "p-3"));
    footprint(&mut b, "U4", at(40.0, 10.0), pad(n, None, "p-4"));
    b
}

fn copper(idx: &CopperIndex, fp: u32) -> &CopperItem {
    idx.items.iter().find(|c| matches!(c.item, ItemRef::Pad { fp: f, pad: 0 } if f == fp)).expect("pad item")
}

fn pad_subject(b: &Board, fp: u32) -> Subject<'static> {
    let net = b.footprints[fp as usize].pads[0].net;
    Subject { item: ItemRef::Pad { fp, pad: 0 }, net, prims: &[] }
}

// req: REQ_UI_142
#[test]
fn req_ui_142_effective_rule_identified_for_two_items() {
    // With U1's pad override, the pair U1/U2 on F.Cu resolves to the object override, named by pad.
    let b = fixture(RULES, true);
    let idx = CopperIndex::build(&b);
    let res = Resolver::new(&b);
    let t = res.explain_clearance(&b, copper(&idx, 0), copper(&idx, 1));
    assert_eq!(t.layers.len(), 1, "both pads share F.Cu only");
    let l = &t.layers[0];
    assert_eq!(l.layer, LayerId::F_CU);
    assert_eq!((l.value, l.level), (mm(0.25), Level::PadOverride));
    assert_eq!(l.source, "U1.1");

    // Without the override the custom rule that wins is named by its rule name.
    let b = fixture(RULES, false);
    let idx = CopperIndex::build(&b);
    let res = Resolver::new(&b);
    let t = res.explain_clearance(&b, copper(&idx, 0), copper(&idx, 1));
    assert_eq!((t.layers[0].value, t.layers[0].level), (mm(0.35), Level::CustomRule));
    assert_eq!(t.layers[0].source, "wide_sig_2");

    // Both pads override: the larger override decides, so U2's 0.3 is named, whichever side it is on.
    let mut b = fixture(RULES, true);
    b.footprints[1].pads[0].clearance = Some(mm(0.3));
    let idx = CopperIndex::build(&b);
    let res = Resolver::new(&b);
    for (x, y) in [(0, 1), (1, 0)] {
        let t = res.explain_clearance(&b, copper(&idx, x), copper(&idx, y));
        assert_eq!((t.layers[0].value, t.layers[0].level), (mm(0.3), Level::PadOverride));
        assert_eq!(t.layers[0].source, "U2.1");
    }

    // A pad override below the board minimum (0.1) is raised to it, and the minimum is the source.
    let mut b = fixture(RULES, true);
    b.footprints[0].pads[0].clearance = Some(mm(0.05));
    let idx = CopperIndex::build(&b);
    let res = Resolver::new(&b);
    let t = res.explain_clearance(&b, copper(&idx, 0), copper(&idx, 1));
    assert_eq!((t.layers[0].value, t.layers[0].level), (mm(0.1), Level::PadOverride));
    assert_eq!(t.layers[0].source, "board minimum clearance");
}

// req: REQ_UI_143
#[test]
fn req_ui_143_resolution_steps_listed_in_order() {
    // Coupled pair U3/U4 (no override, no custom rule on DIFF nets): every level is consulted in
    // precedence order, and only the diff pair gap applies.
    let b = fixture(RULES, false);
    let idx = CopperIndex::build(&b);
    let res = Resolver::new(&b);
    let t = res.explain_clearance(&b, copper(&idx, 2), copper(&idx, 3));
    let steps = &t.layers[0].steps;
    let levels: Vec<Level> = steps.iter().map(|s| s.level).collect();
    assert_eq!(levels, ORDER.to_vec());
    let applied: Vec<bool> = steps.iter().map(|s| s.applied).collect();
    assert_eq!(applied, [false, false, true, false, false, false]);
    assert_eq!(steps[2].value, Some(mm(0.25)));
    assert_eq!(t.layers[0].level, Level::PairGap);

    // SIG pads: no override, so the custom rule is the applied step and the levels below it are
    // listed as not applied, still in precedence order.
    let t = res.explain_clearance(&b, copper(&idx, 0), copper(&idx, 1));
    let steps = &t.layers[0].steps;
    assert_eq!(steps.iter().map(|s| s.level).collect::<Vec<_>>(), ORDER.to_vec());
    assert_eq!(steps.iter().map(|s| s.applied).collect::<Vec<_>>(), [false, true, false, false, false, false]);
}

// req: REQ_RUL_173
#[test]
fn req_rul_173_clearance_per_layer_with_source_and_rejected_rules() {
    // Two SIG pads, no override: the value per shared layer, its source, and every rule of kind
    // clearance in priority order with the reason each one did not apply.
    let b = fixture(RULES, false);
    let idx = CopperIndex::build(&b);
    let res = Resolver::new(&b);
    let t = res.explain_clearance(&b, copper(&idx, 0), copper(&idx, 1));
    let l = &t.layers[0];
    assert_eq!((l.value, l.level), (mm(0.35), Level::CustomRule));
    assert_eq!(l.source, "wide_sig_2");
    let considered: Vec<(String, Verdict)> = l.considered.iter().map(|c| (c.rule.clone(), c.verdict.clone())).collect();
    let want = vec![
        ("wide_sig".to_owned(), Verdict::Rejected(Reject::LowerPriority)),
        ("inner_only".to_owned(), Verdict::Rejected(Reject::Layer)),
        ("other_net".to_owned(), Verdict::Rejected(Reject::Scope)),
        ("off".to_owned(), Verdict::Rejected(Reject::Disabled)),
        ("wide_sig_2".to_owned(), Verdict::Applied),
    ];
    assert_eq!(considered, want);
}

/// A zone named GND on F.Cu with the given clearance (the item's own, not a rule).
fn zone(net: NetId, clearance: Nm) -> Zone {
    Zone {
        net,
        layers: LayerSet::single(LayerId::F_CU),
        name: "GND".into(),
        priority: 0,
        outline: vec![vec![at(0.0, 0.0), at(5.0, 0.0), at(5.0, 5.0), at(0.0, 5.0)]],
        fills: vec![].into(),
        clearance,
        min_thickness: mm(0.2),
        thermal_gap: 0,
        thermal_bridge_width: 0,
        keepout: None,
        pad_connection: ZoneConnection::Thermal,
        island_removal: 1,
        min_island_area: 0.0,
        filled: false,
        teardrop: false,
        smoothing: None,
        uuid: "z-trace".into(),
    }
}

// req: REQ_RUL_173
#[test]
fn req_rul_173_source_names_the_net_class_that_supplied_the_value() {
    // (1) SIG is on the Default class (0.2), DIFF_P on the wider class Pair (0.4). No custom rule,
    // no pair: the value is 0.4 and the source is the class of the net that has it, whichever
    // item is A.
    let b = fixture("", false);
    let idx = CopperIndex::build(&b);
    let res = Resolver::new(&b);
    let t = res.explain_clearance(&b, copper(&idx, 0), copper(&idx, 2));
    assert_eq!((t.layers[0].value, t.layers[0].level), (mm(0.4), Level::NetClass));
    assert_eq!(t.layers[0].source, "net class Pair");
    let t = res.explain_clearance(&b, copper(&idx, 2), copper(&idx, 0));
    assert_eq!((t.layers[0].value, t.layers[0].level), (mm(0.4), Level::NetClass));
    assert_eq!(t.layers[0].source, "net class Pair");

    // Both on the Default class: the board clearance is named.
    let t = res.explain_clearance(&b, copper(&idx, 0), copper(&idx, 1));
    assert_eq!((t.layers[0].value, t.layers[0].level), (mm(0.2), Level::NetClass));
    assert_eq!(t.layers[0].source, "board default");

    // (3) The board minimum (0.5) is above the net class value (0.2): it clamps the value and is the source.
    let mut b = fixture("", false);
    std::sync::Arc::make_mut(&mut b.rules).min_clearance = mm(0.5);
    let idx = CopperIndex::build(&b);
    let res = Resolver::new(&b);
    let t = res.explain_clearance(&b, copper(&idx, 0), copper(&idx, 1));
    assert_eq!((t.layers[0].value, t.layers[0].level), (mm(0.5), Level::BoardMinimum));
    assert_eq!(t.layers[0].source, "board minimum clearance");

    // A zone fill whose own clearance (0.5) is larger than the net class value (0.2) raises it:
    // the zone is the level and the source, and the net class step keeps its own 0.2 unapplied.
    let mut b = fixture("", false);
    let sig = b.net("SIG").unwrap();
    b.zones.push(zone(sig, mm(0.5)));
    let idx = CopperIndex::build(&b);
    let res = Resolver::new(&b);
    let mut fill = copper(&idx, 0).clone();
    fill.item = ItemRef::ZoneFill { zone: 0, fill: 0 };
    let t = res.explain_clearance(&b, &fill, copper(&idx, 1));
    let l = &t.layers[0];
    assert_eq!((l.value, l.level), (mm(0.5), Level::ZoneClearance));
    assert_eq!(l.source, "zone GND clearance");
    let steps: Vec<(Level, Option<Nm>, bool)> = l.steps.iter().map(|s| (s.level, s.value, s.applied)).collect();
    assert_eq!(
        steps,
        vec![
            (Level::PadOverride, None, false),
            (Level::CustomRule, None, false),
            (Level::PairGap, None, false),
            (Level::NetClass, Some(mm(0.2)), false),
            (Level::ZoneClearance, Some(mm(0.5)), true),
            (Level::BoardMinimum, None, false),
        ]
    );
}

// req: REQ_RUL_174
#[test]
fn req_rul_174_every_applicable_rule_for_an_object() {
    // U2's pad on SIG: the rule kinds that apply, each with its resolved value and winning source.
    let b = fixture(RULES, false);
    let res = Resolver::new(&b);
    let item = pad_subject(&b, 1);
    let rows = res.explain_item(&b, item, Some(LayerId::F_CU));
    let find = |k: RuleKind| rows.iter().find(|r| r.kind == k);

    // The length rule is listed with its source, the default track width with the net class.
    let len = find(RuleKind::Length).expect("the length rule applies to SIG");
    assert_eq!(len.value.max, Some(mm(50.0)));
    assert_eq!(len.limit_source, "len");
    let width = find(RuleKind::TrackWidth).expect("track width always has a default");
    assert_eq!(width.limit_source, "board default");

    // Clearance: the last matching custom rule supplies the minimum, the net class the preferred value.
    let clr = find(RuleKind::Clearance).expect("clearance applies");
    assert_eq!(clr.value.min, Some(mm(0.35)));
    assert_eq!(clr.limit_source, "wide_sig_2");
    assert_eq!(clr.opt_source, "board default");

    // A kind with no default and no matching rule on this pad is not listed.
    assert!(find(RuleKind::DiffPairGap).is_none());

    // The same object with an override: clearance is the object override, named by its pad.
    let b = fixture(RULES, true);
    let res = Resolver::new(&b);
    let rows = res.explain_item(&b, pad_subject(&b, 0), Some(LayerId::F_CU));
    let clr = rows.iter().find(|r| r.kind == RuleKind::Clearance).expect("clearance applies");
    assert_eq!(clr.value.min, Some(mm(0.25)));
    assert_eq!(clr.limit_source, "U1.1");
    assert_eq!(clr.opt_source, "U1.1");
}

fn corpus_board(rel: &str) -> PathBuf {
    // The corpus lives beside the repository; a worktree sits under the same checkout.
    let mut dir = Path::new(env!("CARGO_MANIFEST_DIR")).to_path_buf();
    loop {
        if dir.join("corpus/boards").is_dir() {
            return dir.join("corpus/boards").join(rel);
        }
        assert!(dir.pop(), "no corpus/boards directory above the crate");
    }
}

// req: REQ_RUL_173
#[test]
fn trace_value_always_equals_resolver_value_on_corpus() {
    // The trace records the same code path, so on real boards its value and level equal the
    // resolver's for every pair of the first copper items that share a layer.
    for rel in ["stickhub/StickHub.kicad_pcb", "tiny_tapeout/tinytapeout-demo.kicad_pcb"] {
        let (b, _) = ticad_model::load(corpus_board(rel)).unwrap();
        let idx = CopperIndex::build(&b);
        let res = Resolver::new(&b);
        let n = idx.items.len().min(80);
        let mut checked = 0usize;
        for i in 0..n {
            for j in 0..n {
                let (a, c) = (&idx.items[i], &idx.items[j]);
                let t = res.explain_clearance(&b, a, c);
                for l in &t.layers {
                    let want = res.clearance_source(&b, copper_subject(a), copper_subject(c), Some(l.layer));
                    assert_eq!((l.value, l.level), want, "{rel}: items {i} and {j} on {:?}", l.layer);
                    checked += 1;
                }
            }
        }
        assert!(checked > 0, "{rel}: no shared layer among the first items");
    }
}
