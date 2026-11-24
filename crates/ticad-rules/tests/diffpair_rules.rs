//! Differential pairs as rule scope objects, and pair width and gap per layer (REQ_RUL_036,
//! REQ_RUL_123).

use serde_json::json;
use ticad_geom::ItemRef;
use ticad_model::read::apply_settings;
use ticad_model::*;
use ticad_project::{settings_from_json, Project};
use ticad_rules::diffpair::{define_pair, pair_class_of};
use ticad_rules::scope::{Ctx, Expr, Subject};
use ticad_rules::{Resolver, RuleKind};

const PAIR_RULES: &str = "\
(rule pair-gap-outer (layer outer) (condition \"A.DiffPair == 'bus1'\")
  (constraint diff_pair_gap (min 0.1mm) (opt 0.15mm) (max 0.3mm)))
(rule pair-gap-inner (layer inner) (condition \"A.DiffPair == 'bus1'\")
  (constraint diff_pair_gap (min 0.2mm) (opt 0.25mm) (max 0.4mm)))
(rule pair-width (condition \"A.DiffPairClass == 'Pair'\")
  (constraint diff_pair_width (min 0.1mm) (opt 0.2mm) (max 0.25mm)))
";

/// A board with four copper layers, the nets, the net classes of `pro` and the explicit pair
/// `bus1` between SIG_A (positive) and SIG_B (negative). `rules` is the rule file text.
fn board_with(pro: serde_json::Value, rules: &str) -> Board {
    let mut b = Board::new();
    for id in [LayerId::F_CU, LayerId::inner(1), LayerId::inner(2), LayerId::B_CU] {
        b.layers.push(LayerDef { id, kind: "signal".into(), user_name: None, function: None });
    }
    for n in ["USB_D_P", "USB_D_N", "SIG_A", "SIG_B", "OTHER"] {
        b.intern_net(n);
    }
    apply_settings(&mut b, &settings_from_json(&pro));
    define_pair(&mut b, "bus1", "SIG_A", "SIG_B").unwrap();
    b.custom_rules = rules.to_owned();
    b
}

/// Both nets of `bus1` in the class `Pair`.
fn board(rules: &str) -> Board {
    board_with(
        json!({"net_settings": {
            "classes": [
                {"name": "Default", "clearance": 0.2, "track_width": 0.25, "priority": 2147483647},
                {"name": "Pair", "clearance": 0.2, "diff_pair_width": 0.2, "diff_pair_gap": 0.25, "priority": 0}
            ],
            "netclass_patterns": [{"netclass": "Pair", "pattern": "SIG_*"}]
        }}),
        rules,
    )
}

/// The two nets of `bus1` in different classes: the positive net in `Pair`, the negative net in
/// `Wide` (wider pair width and gap, so a value taken from the wrong net shows).
fn split_board(rules: &str) -> Board {
    board_with(
        json!({"net_settings": {
            "classes": [
                {"name": "Default", "clearance": 0.2, "track_width": 0.25, "priority": 2147483647},
                {"name": "Pair", "clearance": 0.2, "diff_pair_width": 0.2, "diff_pair_gap": 0.25, "priority": 0},
                {"name": "Wide", "clearance": 0.2, "diff_pair_width": 0.3, "diff_pair_gap": 0.4, "priority": 1}
            ],
            "netclass_patterns": [
                {"netclass": "Pair", "pattern": "SIG_A"},
                {"netclass": "Wide", "pattern": "SIG_B"}
            ]
        }}),
        rules,
    )
}

fn net(b: &Board, n: &str) -> NetId {
    b.net(n).unwrap()
}

fn subject(net: NetId) -> Subject<'static> {
    Subject { item: ItemRef::Track(u32::MAX), net, prims: &[] }
}

/// Does the scope expression `e` match with side A on net `a` and side B on net `bn`? (Pass
/// `NetId::NONE` for `bn` to test a one-sided expression: KiCad also tries the swapped pair, so
/// with a real B side the check would pass when only the other net has the value.)
fn matches(b: &Board, e: &str, a: NetId, bn: NetId) -> bool {
    let ctx = Ctx { b, a: subject(a), bb: Some(subject(bn)), layer: None, maybe: None, cache: None };
    ctx.matches(&Expr::parse(e).unwrap())
}

// req: REQ_RUL_036
#[test]
fn req_rul_036_scopes_select_pairs_and_pair_classes() {
    let b = board(PAIR_RULES);
    let (sa, sb, usb_p, usb_n, other) = (net(&b, "SIG_A"), net(&b, "SIG_B"), net(&b, "USB_D_P"), net(&b, "USB_D_N"), net(&b, "OTHER"));
    let none = NetId::NONE;
    // A.DiffPair names the explicit pair, on each of its nets, and nothing on a net in no pair.
    assert!(matches(&b, "A.DiffPair == 'bus1'", sa, none));
    assert!(matches(&b, "A.DiffPair == 'bus1'", sb, none));
    assert!(!matches(&b, "A.DiffPair == 'bus1'", other, none));
    // Inferred pairs are named by their positive net, whichever member is asked for.
    assert!(matches(&b, "A.DiffPair == 'USB_D_P'", usb_n, none));
    assert!(matches(&b, "A.DiffPair == 'USB_D_P'", usb_p, none));
    // A.DiffPairClass is the class of the pair, the same on both of its nets; a net in no pair has
    // no class.
    assert!(matches(&b, "A.DiffPairClass == 'Pair'", sa, none));
    assert!(matches(&b, "A.DiffPairClass == 'Pair'", sb, none));
    assert!(matches(&b, "A.DiffPairClass == 'Default'", usb_p, none));
    assert!(matches(&b, "A.DiffPairClass == 'Default'", usb_n, none));
    assert!(!matches(&b, "A.DiffPairClass == 'Default'", other, none));
    // KiCad's inDiffPair is kept: it selects suffix-inferred pairs only, so the explicit pair is
    // not selected by it.
    assert!(matches(&b, "A.inDiffPair('*')", usb_p, none));
    assert!(matches(&b, "A.inDiffPair('*')", usb_n, none));
    assert!(!matches(&b, "A.inDiffPair('*')", sa, none));
}

// req: REQ_RUL_036
#[test]
fn req_rul_036_pair_class_is_the_same_on_both_nets_when_their_classes_differ() {
    let b = split_board(PAIR_RULES);
    let (sa, sb) = (net(&b, "SIG_A"), net(&b, "SIG_B"));
    let none = NetId::NONE;
    // The nets really are in different classes, so the check below means something.
    assert_eq!(b.netclass_for(sa).unwrap().name, "Pair");
    assert_eq!(b.netclass_for(sb).unwrap().name, "Wide");
    // The pair's class is the positive net's class, whichever net is asked for.
    assert_eq!(pair_class_of(&b, sa).as_deref(), Some("Pair"));
    assert_eq!(pair_class_of(&b, sb).as_deref(), Some("Pair"));
    assert!(matches(&b, "A.DiffPairClass == 'Pair'", sa, none));
    assert!(matches(&b, "A.DiffPairClass == 'Pair'", sb, none));
    assert!(!matches(&b, "A.DiffPairClass == 'Wide'", sa, none));
    assert!(!matches(&b, "A.DiffPairClass == 'Wide'", sb, none));
}

// req: REQ_RUL_123
#[test]
fn req_rul_123_pair_width_and_gap_min_pref_max_per_layer() {
    let b = board(PAIR_RULES);
    let res = Resolver::new(&b);
    let (sa, sb) = (subject(net(&b, "SIG_A")), subject(net(&b, "SIG_B")));
    // The gap of the pair differs between the outer and the inner layers, and each resolves
    // for the pair as a whole.
    let outer = res.pair_value(&b, &RuleKind::DiffPairGap, sa, sb, Some(LayerId::F_CU)).unwrap();
    assert_eq!((outer.min, outer.opt, outer.max), (Some(100_000), Some(150_000), Some(300_000)));
    let inner = res.pair_value(&b, &RuleKind::DiffPairGap, sa, sb, Some(LayerId::inner(1))).unwrap();
    assert_eq!((inner.min, inner.opt, inner.max), (Some(200_000), Some(250_000), Some(400_000)));
    // Width has no per-layer rule here: it comes from the pair class, with the rule's limits.
    let width = res.pair_value(&b, &RuleKind::DiffPairWidth, sa, sb, Some(LayerId::F_CU)).unwrap();
    assert_eq!((width.min, width.opt, width.max), (Some(100_000), Some(200_000), Some(250_000)));
    // The same pair seen from its other net gives the same values.
    let swapped = res.pair_value(&b, &RuleKind::DiffPairGap, sb, sa, Some(LayerId::F_CU)).unwrap();
    assert_eq!(swapped, outer);

    // The rule file round trip: the rules text saved with the project and read back resolves
    // to the same values.
    let dir = std::env::temp_dir().join(format!("ticad-rules-pair-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let board_path = dir.join("pair.kicad_pcb");
    let mut p = Project::open_lenient(&board_path).unwrap();
    p.set_rules_text(PAIR_RULES.to_owned());
    p.write().unwrap();
    let reread = Project::open(&board_path).unwrap();
    assert_eq!(reread.rules_text(), Some(PAIR_RULES));
    let mut b2 = board("");
    b2.custom_rules = reread.rules_text().unwrap().to_owned();
    let res2 = Resolver::new(&b2);
    let (sa2, sb2) = (subject(net(&b2, "SIG_A")), subject(net(&b2, "SIG_B")));
    assert_eq!(res2.pair_value(&b2, &RuleKind::DiffPairGap, sa2, sb2, Some(LayerId::F_CU)), Some(outer));
    assert_eq!(res2.pair_value(&b2, &RuleKind::DiffPairGap, sa2, sb2, Some(LayerId::inner(1))), Some(inner));
    let _ = std::fs::remove_dir_all(&dir);
}

// req: REQ_RUL_123
#[test]
fn req_rul_123_pair_values_do_not_depend_on_net_order_when_classes_differ() {
    let b = split_board("");
    let res = Resolver::new(&b);
    let (sa, sb) = (subject(net(&b, "SIG_A")), subject(net(&b, "SIG_B")));
    // The defaults come from the positive net's class ("Pair": gap 0.25, width 0.2), not from
    // the negative net's class ("Wide": gap 0.4, width 0.3), whichever order the nets are given in.
    for layer in [LayerId::F_CU, LayerId::inner(1)] {
        for kind in [RuleKind::DiffPairGap, RuleKind::DiffPairWidth] {
            let fwd = res.pair_value(&b, &kind, sa, sb, Some(layer)).unwrap();
            let rev = res.pair_value(&b, &kind, sb, sa, Some(layer)).unwrap();
            assert_eq!(fwd, rev);
        }
    }
    let gap = res.pair_value(&b, &RuleKind::DiffPairGap, sb, sa, Some(LayerId::F_CU)).unwrap();
    assert_eq!(gap.opt, Some(250_000));
    let width = res.pair_value(&b, &RuleKind::DiffPairWidth, sb, sa, Some(LayerId::F_CU)).unwrap();
    assert_eq!(width.opt, Some(200_000));
    // Nets that are not the two nets of one pair have no pair value.
    let other = subject(net(&b, "OTHER"));
    let usb_p = subject(net(&b, "USB_D_P"));
    let usb_n = subject(net(&b, "USB_D_N"));
    assert!(res.pair_value(&b, &RuleKind::DiffPairGap, sa, other, Some(LayerId::F_CU)).is_none());
    assert!(res.pair_value(&b, &RuleKind::DiffPairGap, sa, usb_p, Some(LayerId::F_CU)).is_none());
    assert!(res.pair_value(&b, &RuleKind::DiffPairGap, sa, sa, Some(LayerId::F_CU)).is_none());
    // An inferred pair is a pair too: its positive net is the one whose class counts.
    assert!(res.pair_value(&b, &RuleKind::DiffPairGap, usb_n, usb_p, Some(LayerId::F_CU)).is_some());
}
