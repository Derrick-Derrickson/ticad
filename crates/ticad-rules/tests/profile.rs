//! Capability profiles (REQ_RUL_023, REQ_OUT_186): the limits become ordinary rules in the
//! board's rule text, written by the product's writer, and the resolver reads them back.

use ticad_geom::ItemRef;
use ticad_model::*;
use ticad_rules::file::{mm_text, write_rules};
use ticad_rules::profile::{merge_profile, source_of, Profile};
use ticad_rules::scope::Subject;
use ticad_rules::{MinOptMax, Resolver, Rule, RuleKind, RuleSet, Severity};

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

fn count(text: &str, needle: &str) -> usize {
    text.matches(needle).count()
}

/// The (name, kind, values, severity, enabled) of every rule of `set` from `source`.
fn from_source(set: &[Rule], source: &str) -> Vec<(String, RuleKind, Vec<(ticad_rules::LayerSel, MinOptMax)>, Severity, bool)> {
    set.iter()
        .filter(|r| source_of(r) == Some(source))
        .map(|r| (r.name.clone(), r.kind.clone(), r.values.0.clone(), r.severity, r.enabled))
        .collect()
}

// req: REQ_RUL_023
#[test]
fn req_rul_023_named_profile_applies_limits_as_rules() {
    let p = example();
    let rules = p.to_rules();
    assert_eq!(rules.len(), 6, "one rule per limit in the example");
    assert!(rules.iter().all(|r| source_of(r) == Some("generic-class2")));

    // The limits reach the resolver through the board's rule text, which the product wrote.
    let text = merge_profile("", &p).unwrap();
    let b = board(&text);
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
    let once = merge_profile("", &p).unwrap();
    assert_eq!(count(&once, "\"profile:generic-class2:"), 6);
    let twice = merge_profile(&once, &p).unwrap();
    assert_eq!(twice, once, "a second load of the same profile leaves the text unchanged");

    // The user's own rules come first and survive every load, byte for byte.
    let user = "(rule \"my-clearance\" (constraint clearance (min 0.3mm)))\n";
    let with_user = merge_profile(user, &p).unwrap();
    assert!(with_user.starts_with(user));
    assert_eq!(merge_profile(&with_user, &p).unwrap(), with_user);
    assert_eq!(count(&with_user, "\"profile:generic-class2:"), 6);
    let set = RuleSet::parse(&with_user);
    assert_eq!(set.0.iter().filter(|r| r.name == "my-clearance").count(), 1);

    // A second profile sits beside the first; reloading the first still leaves one copy of each.
    let other = Profile::parse(CUSTOM).unwrap();
    let both = merge_profile(&with_user, &other).unwrap();
    let again = merge_profile(&both, &p).unwrap();
    assert_eq!(count(&again, "\"profile:generic-class2:"), 6);
    assert_eq!(count(&again, "\"profile:custom-shop:"), 6);
    assert!(again.starts_with(user), "the user's rule stays first");
}

// req: REQ_OUT_186
#[test]
fn req_out_186_capability_rule_set_import() {
    let p = Profile::parse(CUSTOM).unwrap();
    let text = merge_profile("", &p).unwrap();
    let b = board(&text);
    let res = Resolver::new(&b);
    let v = |k: &RuleKind| res.value(&b, k, subject(), None);
    assert_eq!(v(&RuleKind::TrackWidth).min, Some(200_000));
    assert_eq!(v(&RuleKind::Clearance).min, Some(250_000));
    assert_eq!(v(&RuleKind::HoleSize).min, Some(300_000));
    assert_eq!(v(&RuleKind::AnnularWidth).min, Some(150_000));

    // The rule text parses back to the same rules: kind, layer and min/opt/max values, with the
    // same name, severity and enabled flag.
    let original = RuleSet(p.to_rules());
    let parsed = RuleSet::parse(&text);
    assert_eq!(from_source(&parsed.0, "custom-shop"), from_source(&original.0, "custom-shop"));
    assert_eq!(parsed.0.len(), original.0.len());
}

// req: REQ_OUT_186
#[test]
fn rule_text_writer_round_trips_and_encodes_lengths_in_mm() {
    assert_eq!(mm_text(127_000), "0.127mm");
    assert_eq!(mm_text(8_000), "0.008mm", "aspect ratio 8.0 is stored as 8000 and written in mm");
    assert_eq!(mm_text(2_000_000), "2mm");
    let text = write_rules(&RuleSet(example().to_rules())).unwrap();
    assert!(text.contains("(max 0.008mm)"), "{text}");
    let back = RuleSet::parse(&text);
    assert_eq!(from_source(&back.0, "generic-class2"), from_source(&example().to_rules(), "generic-class2"));
}

#[test]
fn rule_text_writer_refuses_what_it_cannot_write() {
    let mut r = example().to_rules().remove(0);
    r.name = "bad\"name".into();
    assert!(write_rules(&RuleSet(vec![r])).is_err());
}

#[test]
fn profile_rejects_unknown_keys_and_bad_lengths() {
    assert!(Profile::parse("name = \"x\"\n[limits]\nmin_trak = \"0.1mm\"\n").is_err());
    assert!(Profile::parse("name = \"x\"\n[limits]\nmin_track = \"wide\"\n").is_err());
    assert!(Profile::parse("name = \"a:b\"\n[limits]\nmin_track = \"0.1mm\"\n").is_err());
}
