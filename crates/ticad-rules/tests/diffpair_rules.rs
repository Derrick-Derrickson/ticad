//! Differential pairs as rule scope objects, and pair width and gap per layer (REQ_RUL_036,
//! REQ_RUL_123).

use serde_json::json;
use ticad_geom::ItemRef;
use ticad_model::read::apply_settings;
use ticad_model::*;
use ticad_project::{settings_from_json, Project};
use ticad_rules::diffpair::define_pair;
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

/// A board with four copper layers, the nets, a pair class `Pair` holding `SIG_*` and the
/// explicit pair `bus1` between SIG_A and SIG_B. `rules` is the rule file text.
fn board(rules: &str) -> Board {
    let mut b = Board::new();
    for id in [LayerId::F_CU, LayerId::inner(1), LayerId::inner(2), LayerId::B_CU] {
        b.layers.push(LayerDef { id, kind: "signal".into(), user_name: None, function: None });
    }
    for n in ["USB_D_P", "USB_D_N", "SIG_A", "SIG_B", "OTHER"] {
        b.intern_net(n);
    }
    let pro = json!({"net_settings": {
        "classes": [
            {"name": "Default", "clearance": 0.2, "track_width": 0.25, "priority": 2147483647},
            {"name": "Pair", "clearance": 0.2, "diff_pair_width": 0.2, "diff_pair_gap": 0.25, "priority": 0}
        ],
        "netclass_patterns": [{"netclass": "Pair", "pattern": "SIG_*"}]
    }});
    apply_settings(&mut b, &settings_from_json(&pro));
    define_pair(&mut b, "bus1", "SIG_A", "SIG_B").unwrap();
    b.custom_rules = rules.to_owned();
    b
}

fn net(b: &Board, n: &str) -> NetId {
    b.net(n).unwrap()
}

fn subject(net: NetId) -> Subject<'static> {
    Subject { item: ItemRef::Track(u32::MAX), net, prims: &[] }
}

/// Does the scope expression `e` match with side A on net `a` and side B on net `bn`? (Pass
/// `NetId::NONE` for `bn` to test a one-sided expression: KiCad also tries the swapped pair.)
fn matches(b: &Board, e: &str, a: NetId, bn: NetId) -> bool {
    let ctx = Ctx { b, a: subject(a), bb: Some(subject(bn)), layer: None, maybe: None, cache: None };
    ctx.matches(&Expr::parse(e).unwrap())
}

// req: REQ_RUL_036
#[test]
fn req_rul_036_scopes_select_pairs_and_pair_classes() {
    let b = board(PAIR_RULES);
    let (sa, sb, usb_p, usb_n, other) = (net(&b, "SIG_A"), net(&b, "SIG_B"), net(&b, "USB_D_P"), net(&b, "USB_D_N"), net(&b, "OTHER"));
    // A.DiffPair names the explicit pair, on both of its nets, and nothing on a net in no pair.
    assert!(matches(&b, "A.DiffPair == 'bus1'", sa, sb));
    assert!(matches(&b, "A.DiffPair == 'bus1'", sb, sa));
    assert!(!matches(&b, "A.DiffPair == 'bus1'", other, NetId::NONE));
    // Inferred pairs are named by their positive net, whichever member is asked for.
    assert!(matches(&b, "A.DiffPair == 'USB_D_P'", usb_n, usb_p));
    assert!(matches(&b, "A.DiffPair == 'USB_D_P'", usb_p, usb_n));
    // A.DiffPairClass is the net class of the pair's nets; a net in no pair has no class.
    assert!(matches(&b, "A.DiffPairClass == 'Pair'", sa, sb));
    assert!(matches(&b, "A.DiffPairClass == 'Default'", usb_p, usb_n));
    assert!(!matches(&b, "A.DiffPairClass == 'Default'", other, NetId::NONE));
    // KiCad's inDiffPair is kept: it selects suffix-inferred pairs only, so the explicit pair is
    // not selected by it.
    assert!(matches(&b, "A.inDiffPair('*')", usb_p, usb_n));
    assert!(!matches(&b, "A.inDiffPair('*')", sa, NetId::NONE));
}

// req: REQ_RUL_123
#[test]
fn req_rul_123_pair_width_and_gap_min_pref_max_per_layer() {
    let b = board(PAIR_RULES);
    let res = Resolver::new(&b);
    let (sa, sb) = (subject(net(&b, "SIG_A")), subject(net(&b, "SIG_B")));
    // The gap of the pair differs between the outer and the inner layers, and each resolves
    // for the pair as a whole.
    let outer = res.pair_value(&b, &RuleKind::DiffPairGap, sa, sb, Some(LayerId::F_CU));
    assert_eq!((outer.min, outer.opt, outer.max), (Some(100_000), Some(150_000), Some(300_000)));
    let inner = res.pair_value(&b, &RuleKind::DiffPairGap, sa, sb, Some(LayerId::inner(1)));
    assert_eq!((inner.min, inner.opt, inner.max), (Some(200_000), Some(250_000), Some(400_000)));
    // Width has no per-layer rule here: it comes from the pair class, with the rule's limits.
    let width = res.pair_value(&b, &RuleKind::DiffPairWidth, sa, sb, Some(LayerId::F_CU));
    assert_eq!((width.min, width.opt, width.max), (Some(100_000), Some(200_000), Some(250_000)));
    // The same pair seen from its other net gives the same values.
    let swapped = res.pair_value(&b, &RuleKind::DiffPairGap, sb, sa, Some(LayerId::F_CU));
    assert_eq!(swapped.opt, outer.opt);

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
    assert_eq!(res2.pair_value(&b2, &RuleKind::DiffPairGap, sa2, sb2, Some(LayerId::F_CU)), outer);
    assert_eq!(res2.pair_value(&b2, &RuleKind::DiffPairGap, sa2, sb2, Some(LayerId::inner(1))), inner);
    let _ = std::fs::remove_dir_all(&dir);
}
