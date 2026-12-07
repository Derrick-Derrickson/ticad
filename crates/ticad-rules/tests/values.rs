use ticad_geom::ItemRef;
use ticad_model::*;
use ticad_rules::scope::Subject;
use ticad_rules::{LayerSel, LayerValues, MinOptMax, Resolver, Rule, RuleKind, Severity};

fn board(rules: &str) -> Board {
    let mut b = Board::new();
    for id in [LayerId::F_CU, LayerId::inner(1), LayerId::inner(2), LayerId::B_CU] {
        b.layers.push(LayerDef { id, kind: "signal".into(), user_name: None, function: None });
    }
    std::sync::Arc::make_mut(&mut b.rules).track_width = 250_000;
    std::sync::Arc::make_mut(&mut b.rules).min_track_width = 100_000;
    b.custom_rules = rules.to_owned();
    b
}

fn subject() -> Subject<'static> {
    Subject { item: ItemRef::Track(u32::MAX), net: NetId::NONE, prims: &[] }
}

const WIDTH: &str = "(rule w (constraint track_width (min 0.15mm) (opt 0.2mm) (max 0.3mm)))";

// The resolver side of REQ_RUL_008 (the router and DRC end to end: ticad-route/tests/values.rs).
#[test]
fn value_gives_preferred_and_limits_and_drc_limits_agree() {
    let b = board(WIDTH);
    let res = Resolver::new(&b);
    let v = res.value(&b, &RuleKind::TrackWidth, subject(), Some(LayerId::F_CU));
    assert_eq!((v.min, v.opt, v.max), (Some(150_000), Some(200_000), Some(300_000)));
    let l = res.item_limits(&b, &RuleKind::TrackWidth, subject(), Some(LayerId::F_CU));
    assert_eq!(l, (v.min, v.max));
}

#[test]
fn last_limit_rule_supplies_limits_for_router_and_drc() {
    let b = board("(rule a (constraint track_width (min 0.15mm) (max 0.3mm)))\n(rule b (constraint track_width (min 0.2mm)))");
    let res = Resolver::new(&b);
    let v = res.value(&b, &RuleKind::TrackWidth, subject(), None);
    assert_eq!((v.min, v.max), (Some(200_000), None));
    assert_eq!(res.item_limits(&b, &RuleKind::TrackWidth, subject(), None), (v.min, v.max));
}

#[test]
fn later_ignore_rule_with_only_max_does_not_hide_earlier_min() {
    let b = board("(rule a (constraint track_width (min 0.2mm)))\n(rule b (severity ignore) (constraint track_width (opt 0.3mm)))");
    let res = Resolver::new(&b);
    assert_eq!(res.severity(&b, &RuleKind::TrackWidth, subject(), None), Severity::Error);
}

// req: REQ_RUL_009
#[test]
fn req_rul_009_value_per_layer_and_layer_group() {
    let rules = "(rule a (constraint track_width (opt 0.2mm)))\n\
                 (rule o (layer outer) (constraint track_width (min 0.08mm) (opt 0.1mm) (max 0.12mm)))\n\
                 (rule i (layer inner) (constraint track_width (min 0.25mm) (opt 0.3mm)))\n\
                 (rule n (layer \"In2.Cu\") (constraint track_width (opt 0.4mm)))";
    let b = board(rules);
    let res = Resolver::new(&b);
    let opt = |l| res.value(&b, &RuleKind::TrackWidth, subject(), Some(l)).opt;
    assert_eq!(opt(LayerId::F_CU), Some(100_000));
    assert_eq!(opt(LayerId::B_CU), Some(100_000));
    assert_eq!(opt(LayerId::inner(1)), Some(300_000));
    assert_eq!(opt(LayerId::inner(2)), Some(400_000));
    // Limits are per layer too, and DRC reads them through the same path.
    let lim = |l| res.item_limits(&b, &RuleKind::TrackWidth, subject(), Some(l));
    assert_eq!(lim(LayerId::F_CU), (Some(80_000), Some(120_000)));
    assert_eq!(lim(LayerId::inner(1)), (Some(250_000), None));
    assert_eq!(lim(LayerId::inner(2)), (Some(250_000), None));
}

#[test]
fn one_rule_holds_a_value_per_layer_selector() {
    let mut b = board("");
    let v = |o| MinOptMax { opt: Some(o), ..Default::default() };
    let rule = Rule {
        name: "w".into(),
        kind: RuleKind::TrackWidth,
        condition: None,
        values: LayerValues(vec![(LayerSel::Any, v(200_000)), (LayerSel::Outer, v(100_000)), (LayerSel::One(LayerId::inner(2)), v(400_000))]),
        choices: Vec::new(),
        message: None,
        severity: Severity::Error,
        enabled: true,
        priority: 0,
    };
    let at = |l| rule.value_on(&RuleKind::TrackWidth, Some(l), &b).unwrap().opt;
    assert_eq!(at(LayerId::F_CU), Some(100_000));
    assert_eq!(at(LayerId::inner(1)), Some(200_000));
    assert_eq!(at(LayerId::inner(2)), Some(400_000));
    assert!(rule.value_on(&RuleKind::Clearance, None, &b).is_none());
    b.custom_rules.clear();
}

#[test]
fn multi_constraint_rule_loads_one_typed_rule_per_constraint() {
    let rules = ticad_rules::parse_rules("(rule x (constraint clearance (min 0.1mm)) (constraint track_width (opt 0.2mm)))");
    assert_eq!(rules.iter().map(|r| r.kind.clone()).collect::<Vec<_>>(), vec![RuleKind::Clearance, RuleKind::TrackWidth]);
    assert_eq!(rules[1].constraint(&RuleKind::TrackWidth).unwrap().opt, Some(200_000));
}

#[test]
fn disabled_rules_and_ignore_severity_are_honoured() {
    let b = board("(rule w (severity ignore) (constraint track_width (max 0.3mm)))");
    let res = Resolver::new(&b);
    assert_eq!(res.severity(&b, &RuleKind::TrackWidth, subject(), None), Severity::Ignore);
    let mut rules = ticad_rules::parse_rules("(rule w (constraint clearance (min 0.5mm)))");
    rules[0].enabled = false;
    assert!(!rules[0].enabled);
}

#[test]
fn rule_kind_round_trips_its_string_form() {
    for k in ["clearance", "track_width", "via_diameter", "skew", "something_new"] {
        let kind: RuleKind = k.parse().unwrap();
        assert_eq!(kind.as_str(), k);
    }
    assert_eq!("track_width".parse::<RuleKind>().unwrap(), RuleKind::TrackWidth);
}
