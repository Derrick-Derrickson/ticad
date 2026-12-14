//! T3.011: conflicting rule detection (REQ_RUL_019, ARCH_RULE_004). The command and the DRC
//! warning are tested in `ticad-edit/tests/rule_conflicts.rs`.

use std::path::PathBuf;

use ticad_geom::ItemIndex;
use ticad_model::Board;
use ticad_rules::conflicts::{conflicts, ConflictKind};
use ticad_rules::RuleSet;

fn corpus(rel: &str) -> Option<PathBuf> {
    let mut dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    loop {
        if dir.join("corpus/boards").is_dir() {
            let p = dir.join("corpus/boards").join(rel);
            return p.exists().then_some(p);
        }
        if !dir.pop() {
            return None;
        }
    }
}

fn load(rel: &str) -> Option<(Board, ItemIndex)> {
    let Some(p) = corpus(rel) else {
        eprintln!("corpus board {rel} not available, skipping");
        return None;
    };
    let (b, _) = ticad_model::load(p).unwrap();
    let ix = ItemIndex::build(&b);
    Some((b, ix))
}

fn pic() -> Option<(Board, ItemIndex)> {
    load("pic_programmer/pic_programmer.kicad_pcb")
}

/// A net that has tracks on the pic_programmer board.
fn track_net(b: &Board) -> String {
    b.tracks.iter().map(|t| b.net_name(t.net).to_owned()).find(|n| !n.is_empty()).unwrap()
}

// req: REQ_RUL_019
#[test]
fn req_rul_019_disjoint_ranges_same_scope_reported() {
    let Some((b, ix)) = pic() else { return };
    let net = track_net(&b);
    let rules = RuleSet::parse(&format!(
        r#"(version 1)
(rule "wide" (constraint track_width (min 0.5mm)) (condition "A.Type == 'Track'"))
(rule "narrow" (constraint track_width (max 0.3mm) (opt 0.25mm)) (condition "A.NetName == '{net}'"))
"#
    ));
    let found = conflicts(&rules, &b, &ix);
    assert_eq!(found.len(), 1, "{found:?}");
    let c = &found[0];
    assert_eq!(c.kind, ConflictKind::Disjoint);
    assert_eq!((c.rule.as_str(), c.other.as_str()), ("wide", "narrow"));
    assert!(c.example.starts_with("track on ") || c.example.starts_with("via on ") || c.example.starts_with("pad "), "{}", c.example);
    let w = c.warning();
    assert!(w.contains("'wide' and 'narrow' both set track_width") && w.contains("do not overlap"), "{w}");
    assert!(w.contains(&c.example), "names the example object: {w}");

    // Overlapping limits for the same objects are not a conflict.
    let ok = RuleSet::parse(&format!(
        "(version 1)\n(rule \"wide\" (constraint track_width (min 0.2mm)) (condition \"A.Type == 'Track'\"))\n(rule \"narrow\" (constraint track_width (max 0.3mm)) (condition \"A.NetName == '{net}'\"))\n"
    ));
    assert!(conflicts(&ok, &b, &ix).is_empty());
}

// req: REQ_RUL_019
#[test]
fn req_rul_019_shadowed_rule_reported() {
    let Some((b, ix)) = pic() else { return };
    let net = track_net(&b);
    // `specific` covers a subset of what the later `general` covers, and `general` sets the same
    // value, so `specific` never takes effect.
    let rules = RuleSet::parse(&format!(
        r#"(version 1)
(rule "specific" (constraint clearance (min 0.3mm)) (condition "A.NetName == '{net}'"))
(rule "general" (constraint clearance (min 0.2mm)))
"#
    ));
    let found = conflicts(&rules, &b, &ix);
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].kind, ConflictKind::Shadowed);
    assert_eq!((found[0].rule.as_str(), found[0].other.as_str()), ("specific", "general"));
    let w = found[0].warning();
    assert!(w.contains("rule 'specific' never takes effect: 'general'") && w.contains("move it after 'general'"), "{w}");

    // In the usual order (general first, specific after) nothing is shadowed.
    let ok = RuleSet::parse(&format!(
        "(version 1)\n(rule \"general\" (constraint clearance (min 0.2mm)))\n(rule \"specific\" (constraint clearance (min 0.3mm)) (condition \"A.NetName == '{net}'\"))\n"
    ));
    assert!(conflicts(&ok, &b, &ix).is_empty(), "{:?}", conflicts(&ok, &b, &ix));

    // A later rule that sets only `opt` does not shadow one that sets a limit.
    let ok = RuleSet::parse(&format!(
        "(version 1)\n(rule \"specific\" (constraint track_width (min 0.3mm)) (condition \"A.NetName == '{net}'\"))\n(rule \"general\" (constraint track_width (opt 0.25mm)))\n"
    ));
    assert!(conflicts(&ok, &b, &ix).is_empty());

    // A later rule on other layers does not shadow it.
    let ok = RuleSet::parse(&format!(
        "(version 1)\n(rule \"specific\" (constraint clearance (min 0.3mm)) (condition \"A.NetName == '{net}'\"))\n(rule \"general\" (layer inner) (constraint clearance (min 0.2mm)))\n"
    ));
    assert!(conflicts(&ok, &b, &ix).is_empty());
}

#[test]
fn non_overlapping_scopes_are_not_conflicts() {
    let Some((b, ix)) = pic() else { return };
    let net = track_net(&b);
    let rules = RuleSet::parse(&format!(
        r#"(version 1)
(rule "this_net" (constraint track_width (min 0.5mm)) (condition "A.NetName == '{net}'"))
(rule "other_nets" (constraint track_width (max 0.3mm)) (condition "A.NetName != '{net}'"))
(rule "outer" (layer outer) (constraint clearance (min 0.5mm)))
(rule "inner" (layer inner) (constraint clearance (max 0.1mm)))
(rule "vias" (constraint hole_size (min 0.5mm)) (condition "A.Type == 'Via'"))
(rule "tracks" (constraint hole_size (max 0.2mm)) (condition "A.Type == 'Track'"))
"#
    ));
    assert!(conflicts(&rules, &b, &ix).is_empty(), "{:?}", conflicts(&rules, &b, &ix));

    // Rules of different kinds never conflict, and a disabled rule is not judged.
    let rules = RuleSet::parse(
        "(version 1)\n(rule \"a\" (constraint track_width (min 0.5mm)))\n(rule \"b\" (constraint clearance (max 0.1mm)))\n(rule \"c\" (enabled no) (constraint track_width (max 0.1mm)))\n",
    );
    assert!(conflicts(&rules, &b, &ix).is_empty());

    // Pair rules and fromTo are not judged: nothing is guessed.
    let rules = RuleSet::parse(
        "(version 1)\n(rule \"a\" (constraint length (min 40mm) (max 41mm)) (condition \"A.Type == 'Track' && A.fromTo('U1-*', 'U2-*')\"))\n(rule \"b\" (constraint length (min 10mm) (max 11mm)) (condition \"A.Type == 'Track' && A.fromTo('U2-*', 'U3-*')\"))\n(rule \"c\" (constraint clearance (min 1mm)) (condition \"A.Type == 'Track' && B.Type == 'Zone'\"))\n(rule \"d\" (constraint clearance (max 0.1mm)) (condition \"A.Type == 'Track'\"))\n",
    );
    assert!(conflicts(&rules, &b, &ix).is_empty(), "{:?}", conflicts(&rules, &b, &ix));
}

#[test]
fn corpus_rule_files_have_no_conflicts() {
    for name in ["vme-wren", "jetson-agx-thor-baseboard"] {
        let Some((b, ix)) = load(&format!("{name}/{name}.kicad_pcb")) else { continue };
        let rules = RuleSet::parse(&std::fs::read_to_string(corpus(&format!("{name}/{name}.kicad_dru")).unwrap()).unwrap());
        let t = std::time::Instant::now();
        let found = conflicts(&rules, &b, &ix);
        eprintln!("{name}: {} rules in {:?}", rules.len(), t.elapsed());
        assert!(found.is_empty(), "{name}: {:?}", found.iter().map(|c| c.warning()).collect::<Vec<_>>());
    }
}
