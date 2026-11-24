use ticad_geom::ItemRef;
use ticad_model::*;
use ticad_rules::profile::{apply_profile, source_of, Profile};
use ticad_rules::scope::Subject;
use ticad_rules::{Resolver, Rule, RuleKind, RuleSet};

const EXAMPLE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples/profiles/generic-class2.toml");

const CUSTOM: &str = r#"
name = "custom-shop"
description = "test profile"

[limits]
min_track = "0.2mm"
min_space = "0.25mm"
min_drill = "0.3mm"
min_annular_ring = "0.15mm"
min_mask_web = "0.1mm"
max_aspect_ratio = 6.0
"#;

fn example() -> Profile {
    Profile::parse(&std::fs::read_to_string(EXAMPLE).unwrap()).unwrap()
}

fn board(rules: &str) -> Board {
    let mut b = Board::new();
    for id in [LayerId::F_CU, LayerId::inner(1), LayerId::inner(2), LayerId::B_CU] {
        b.layers.push(LayerDef { id, kind: "signal".into(), user_name: None, function: None });
    }
    b.custom_rules = rules.to_owned();
    b
}

fn subject() -> Subject<'static> {
    Subject { item: ItemRef::Track(u32::MAX), net: NetId::NONE, prims: &[] }
}

/// The rule file text of a rule list (test-side writer: one constraint per rule, no scope).
fn rules_text(rules: &[Rule]) -> String {
    let mm = |n: Nm| format!("{}mm", n as f64 / 1e6);
    let mut out = String::new();
    for r in rules {
        let v = &r.values.0[0].1;
        out.push_str(&format!("(rule \"{}\" (constraint {}", r.name, r.kind.as_str()));
        if let Some(n) = v.min {
            out.push_str(&format!(" (min {})", mm(n)));
        }
        if let Some(n) = v.max {
            out.push_str(&format!(" (max {})", mm(n)));
        }
        out.push_str("))\n");
    }
    out
}

// req: REQ_RUL_023
#[test]
fn req_rul_023_named_profile_applies_limits_as_rules() {
    let p = example();
    let rules = p.to_rules();
    assert_eq!(rules.len(), 6, "one rule per limit in the example");
    assert!(rules.iter().all(|r| source_of(r) == Some("generic-class2")));

    // The limits reach DRC through the resolver, which reads the rule text of the board.
    let b = board(&rules_text(&rules));
    let res = Resolver::new(&b);
    let min = |k: &RuleKind| res.value(&b, k, subject(), None).min;
    assert_eq!(min(&RuleKind::TrackWidth), Some(127_000));
    assert_eq!(min(&RuleKind::Clearance), Some(127_000));
    assert_eq!(min(&RuleKind::HoleSize), Some(200_000));
    assert_eq!(min(&RuleKind::AnnularWidth), Some(100_000));
    assert_eq!(min(&RuleKind::Other("mask_web".into())), Some(100_000));
    assert_eq!(res.value(&b, &RuleKind::Other("aspect_ratio".into()), subject(), None).max, Some(8_000));
}

// req: REQ_RUL_023
#[test]
fn profile_loaded_twice_does_not_duplicate_rules() {
    let p = example();
    let mut set = RuleSet::default();
    apply_profile(&mut set, &p);
    let once = set.0.len();
    let text_once = rules_text(&set.0);
    apply_profile(&mut set, &p);
    assert_eq!(set.0.len(), once);
    assert_eq!(rules_text(&set.0), text_once);

    // A second profile sits beside the first; reloading the first still leaves one copy.
    let other = Profile::parse(CUSTOM).unwrap();
    apply_profile(&mut set, &other);
    apply_profile(&mut set, &p);
    assert_eq!(set.0.len(), once + 6);
}

// req: REQ_OUT_186
#[test]
fn req_out_186_capability_rule_set_import() {
    let p = Profile::parse(CUSTOM).unwrap();
    let mut set = RuleSet::default();
    apply_profile(&mut set, &p);
    let b = board(&rules_text(&set.0));
    let res = Resolver::new(&b);
    let v = |k: &RuleKind| res.value(&b, k, subject(), None);
    assert_eq!(v(&RuleKind::TrackWidth).min, Some(200_000));
    assert_eq!(v(&RuleKind::Clearance).min, Some(250_000));
    assert_eq!(v(&RuleKind::HoleSize).min, Some(300_000));
    assert_eq!(v(&RuleKind::AnnularWidth).min, Some(150_000));
    // The imported set is also what the rule file round trip sees: parsing the text gives the
    // same limits again.
    let again = RuleSet::parse(&rules_text(&set.0));
    assert_eq!(again.0.len(), set.0.len());
    assert!(again.0.iter().all(|r| source_of(r) == Some("custom-shop")));
}

#[test]
fn profile_rejects_unknown_keys_and_bad_lengths() {
    assert!(Profile::parse("name = \"x\"\n[limits]\nmin_trak = \"0.1mm\"\n").is_err());
    assert!(Profile::parse("name = \"x\"\n[limits]\nmin_track = \"wide\"\n").is_err());
    assert!(Profile::parse("name = \"a:b\"\n[limits]\nmin_track = \"0.1mm\"\n").is_err());
}
