use ticad_geom::ItemRef;
use ticad_model::*;
use ticad_rules::scope::Subject;
use ticad_rules::{Resolver, RuleKind};

fn board(rules: &str) -> Board {
    let mut b = Board::new();
    for id in [LayerId::F_CU, LayerId::inner(1), LayerId::inner(2), LayerId::B_CU] {
        b.layers.push(LayerDef { id, kind: "signal".into(), user_name: None });
    }
    b.rules.track_width = 250_000;
    b.rules.min_track_width = 100_000;
    b.custom_rules = rules.to_owned();
    b
}

fn subject() -> Subject<'static> {
    Subject { item: ItemRef::Track(u32::MAX), net: NetId::NONE, prims: &[] }
}

const WIDTH: &str = "(rule w (constraint track_width (min 0.15mm) (opt 0.2mm) (max 0.3mm)))";

// req: REQ_RUL_008
#[test]
fn req_rul_008_router_uses_preferred_drc_checks_limits() {
    let b = board(WIDTH);
    let res = Resolver::new(&b);
    let v = res.value(&b, &RuleKind::TrackWidth, subject(), Some(LayerId::F_CU));
    // The router takes the preferred value.
    assert_eq!(v.opt, Some(200_000));
    // DRC takes the limits.
    let (min, max) = res.item_limits(&b, "track_width", subject(), Some(LayerId::F_CU), (Some(100_000), None));
    let bad = |w: Nm| min.is_some_and(|m| w < m) || max.is_some_and(|m| w > m);
    assert!(bad(140_000));
    assert!(bad(310_000));
    assert!(!bad(150_000));
    assert!(!bad(300_000));
    assert_eq!((v.min, v.max), (min, max));
}

// req: REQ_RUL_009
#[test]
fn req_rul_009_value_per_layer_and_layer_group() {
    let rules = "(rule a (constraint track_width (opt 0.2mm)))\n\
                 (rule o (layer outer) (constraint track_width (opt 0.1mm)))\n\
                 (rule i (layer inner) (constraint track_width (opt 0.3mm)))\n\
                 (rule n (layer \"In2.Cu\") (constraint track_width (opt 0.4mm)))";
    let b = board(rules);
    let res = Resolver::new(&b);
    let opt = |l| res.value(&b, &RuleKind::TrackWidth, subject(), Some(l)).opt;
    assert_eq!(opt(LayerId::F_CU), Some(100_000));
    assert_eq!(opt(LayerId::B_CU), Some(100_000));
    assert_eq!(opt(LayerId::inner(1)), Some(300_000));
    assert_eq!(opt(LayerId::inner(2)), Some(400_000));
}

#[test]
fn rule_kind_round_trips_its_string_form() {
    for k in ["clearance", "track_width", "via_diameter", "skew", "something_new"] {
        let kind: RuleKind = k.parse().unwrap();
        assert_eq!(kind.as_str(), k);
    }
    assert_eq!("track_width".parse::<RuleKind>().unwrap(), RuleKind::TrackWidth);
}
