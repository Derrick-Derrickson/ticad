//! The rules file writer: parse and write back, field by field and byte by byte.

use std::path::{Path, PathBuf};
use ticad_rules::model::{Layout, LayerSel, LayerValues, MinOptMax, Rule, RuleKind, Severity};
use ticad_rules::{write_rules, Expr, RuleSet};

/// One rule of every construct the reader understands: each kind, each layer scope, a disabled
/// rule (a `# ticad: disabled` comment), every severity, conditions with each operator, a call with a string argument, a
/// length in a condition, a name with parentheses, a rule with several constraints, and comments.
const EVERY_CONSTRUCT: &str = r#"(version 1)

# Comments and layout are the user's: they must come back unchanged.
#---------------------- 85 Ohm ----------------------
(rule "(85_ohm_inner"
	(layer inner)
	(condition "(A.NetClass == '85Ohm-diff*')")
	(constraint track_width (opt 0.15mm))
	(constraint diff_pair_gap  (opt 0.125mm))
)

(rule "clearance_under_fpga"
	(constraint clearance (min 0.1mm) )
	(constraint hole_size (min 0.2mm) )
	(constraint via_diameter (min 0.4mm) )
	(condition "A.intersectsArea('underFPGA') || A.intersectsArea('underDDR')" )
)

(rule "outer_limits"
	(layer outer)
	(severity warning)
	(constraint track_width (min 0.1mm) (max 1mm) (opt 0.2mm) )
	(constraint hole_clearance (min 0.25mm))
	(constraint annular_width (min 0.075mm) (max 0.3mm))
)

(rule "front_copper"
	(layer F.Cu)
	(severity ignore)
	(constraint clearance (min 0.15mm))
	(condition "!(B.Type == 'Zone') && A.NetClass == \"gnd\"")
)

(rule "disabled_for_now"
	# ticad: disabled
	(constraint hole_size (min 0.3mm) (max 6.5mm))
	(constraint length (min 42.5mm) (max 43.5mm) (opt 43mm))
	(condition "A.fromTo('IC14-*','IC13-*' ) && B.Layer == 2 && A.Width > 0.1mm")
)

(rule "custom_kind"
	(layer In1.Cu)
	(constraint skew (max 0.02mm))
	(constraint diff_pair_uncoupled (max 5mm) )
	(condition "AB.inDiffPair('*') || (A.NetClass != 'x')")
)
"#;

/// Rules built in code, with shapes a parsed file never gives: several layer entries, no entries,
/// a priority that is not the position, a word list, a delay, and a disabled rule with several
/// entries.
fn built_rules() -> Vec<Rule> {
    let rule = |name: &str, kind: RuleKind, values: Vec<(LayerSel, MinOptMax)>, choices: Vec<&str>, enabled: bool, priority: usize| Rule {
        name: name.to_owned(),
        kind,
        condition: Some(Expr::parse("A.NetClass == 'gnd'").expect("condition")),
        values: LayerValues(values),
        choices: choices.into_iter().map(str::to_owned).collect(),
        message: None,
        severity: Severity::Error,
        enabled,
        priority,
    };
    let mm = |v: i64| MinOptMax { min: Some(v * 1_000_000), ..Default::default() };
    vec![
        rule("built_several_layers", RuleKind::Clearance, vec![(LayerSel::Any, mm(1)), (LayerSel::Outer, mm(2)), (LayerSel::Inner, mm(3))], vec![], true, 0),
        rule("built_no_layers", RuleKind::HoleSize, vec![], vec![], true, 0),
        rule("built_priority_42", RuleKind::ViaDiameter, vec![(LayerSel::Any, mm(4))], vec![], true, 42),
        rule("built_sides", RuleKind::AllowedSide, vec![(LayerSel::Any, MinOptMax::default())], vec!["top", "bottom"], true, 0),
        rule("built_delay", RuleKind::Delay, vec![(LayerSel::Any, MinOptMax { min: Some(100), ..Default::default() })], vec![], true, 0),
        rule("built_paste_rel", RuleKind::SolderPasteRelMargin, vec![(LayerSel::Any, MinOptMax { opt: Some(-100_000), ..Default::default() })], vec![], true, 0),
        rule("built_disabled_layers", RuleKind::Length, vec![(LayerSel::Outer, mm(5)), (LayerSel::Inner, mm(6))], vec![], false, 0),
    ]
}

fn without_priority(rules: &[Rule]) -> Vec<Rule> {
    rules.iter().map(|r| Rule { priority: 0, ..r.clone() }).collect()
}

fn corpus_boards() -> PathBuf {
    // The corpus lives beside the repository; a worktree sits under the same checkout.
    let mut dir = Path::new(env!("CARGO_MANIFEST_DIR")).to_path_buf();
    loop {
        if dir.join("corpus/boards").is_dir() {
            return dir.join("corpus/boards");
        }
        assert!(dir.pop(), "no corpus/boards directory above the crate");
    }
}

fn dru_files(dir: &Path, out: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(dir).expect("read corpus directory") {
        let p = e.expect("directory entry").path();
        if p.is_dir() {
            dru_files(&p, out);
        } else if p.extension().is_some_and(|x| x == "kicad_dru") {
            out.push(p);
        }
    }
}

#[test]
fn rules_as_text_round_trip_everything() {
    let parsed = RuleSet::parse(EVERY_CONSTRUCT);
    assert_eq!(parsed.len(), 13, "every constraint of the sample loads as one rule");

    // Write, parse, compare equal: the canonical layout (no source text kept), with the rules
    // built in code added. Priority is the position, so it is compared away here (the test below
    // checks it).
    let mut all = parsed.0.clone();
    all.extend(built_rules());
    let canonical = RuleSet(all.clone(), Layout::default());
    let text = write_rules(&canonical);
    assert!(text.starts_with("(version 1)\n"), "a file without source text starts with the version line");
    let back = RuleSet::parse(&text);
    assert_eq!(without_priority(&back), without_priority(&all), "canonical text:\n{text}");
    assert!(text.contains("# ticad: disabled"));

    // Parse, write, compare bytes: the file comes back exactly as the user wrote it.
    assert_eq!(write_rules(&parsed), EVERY_CONSTRUCT);
    assert_eq!(write_rules(&back), text, "canonical output is stable");
}

#[test]
fn built_rules_read_back_with_their_entries_and_positions() {
    let built = built_rules();
    let text = write_rules(&RuleSet(built.clone(), Layout::default()));
    let back = RuleSet::parse(&text);
    // Each built rule is its own block, so it reads back with the position of its block: the
    // stored priority 42 is not kept.
    let expected: Vec<Rule> = built.iter().enumerate().map(|(i, r)| Rule { priority: i, ..r.clone() }).collect();
    assert_eq!(back.0, expected, "text:\n{text}");
    // Several entries are several blocks, read back as one rule; no entries stays no entries.
    assert_eq!(back.iter().filter(|r| r.name == "built_several_layers").count(), 1);
    assert_eq!(back.iter().find(|r| r.name == "built_no_layers").map(|r| r.values.0.len()), Some(0));
    assert_eq!(back.iter().find(|r| r.name == "built_disabled_layers").map(|r| r.enabled), Some(false));
    assert!(text.contains("\t# ticad: disabled more\n"), "later entries carry the more flag:\n{text}");
    assert!(text.contains("(constraint allowed_side (allowed top bottom))"));
    assert!(text.contains("(min 100ps)"));
    assert!(text.contains("(constraint solder_paste_rel_margin (opt -10%))"));
    assert_eq!(write_rules(&back), text, "canonical output is stable");
}

#[test]
fn edited_rule_is_rewritten_and_the_rest_of_the_file_keeps_its_text() {
    let mut rs = RuleSet::parse(EVERY_CONSTRUCT);
    let idx = rs.iter().position(|r| r.name == "outer_limits").expect("rule present");
    rs.0[idx].enabled = false;
    let text = write_rules(&rs);
    assert!(text.starts_with("(version 1)\n\n# Comments and layout are the user's"));
    assert!(text.contains("#---------------------- 85 Ohm ----------------------\n(rule \"(85_ohm_inner\""));
    assert!(text.contains("(rule \"outer_limits\"\n\t# ticad: disabled\n\t(layer outer)\n\t(severity warning)\n"));
    // The edited rule reads back with its new flag (priorities follow the blocks, so they are not
    // compared), and the text it gives is stable.
    let back = RuleSet::parse(&text);
    let flags = |s: &RuleSet| s.iter().map(|r| (r.name.clone(), r.kind.clone(), r.enabled)).collect::<Vec<_>>();
    assert_eq!(flags(&back), flags(&rs));
    assert_eq!(write_rules(&back), text);
}

#[test]
fn corpus_dru_files_round_trip_byte_identical() {
    let mut files = Vec::new();
    dru_files(&corpus_boards(), &mut files);
    files.sort();
    assert!(!files.is_empty(), "the corpus has rules files");
    for f in files {
        let src = std::fs::read_to_string(&f).expect("read rules file");
        let rs = RuleSet::parse(&src);
        assert!(!rs.is_empty(), "{} has rules", f.display());
        assert_eq!(write_rules(&rs), src, "{} is written back byte for byte", f.display());
    }
}

#[test]
fn disallow_and_via_in_pad_bare_choices_round_trip_and_reject_unknowns() {
    let src = "\
(version 1)

(rule \"no_track_via\"
\t(constraint disallow track via)
)

(rule \"no_vip\"
\t(constraint via_in_pad no)
)
";
    let rs = RuleSet::parse(src);
    assert_eq!(rs.len(), 2);
    assert_eq!(rs.0[0].choices, vec!["track", "via"]);
    assert_eq!(rs.0[1].choices, vec!["no"]);
    assert_eq!(write_rules(&rs), src, "parsed rules write back unchanged");

    // Canonical write (without preserved layout) keeps `disallow` choices bare and preserves choices.
    let canonical = write_rules(&RuleSet(rs.0.clone(), Layout::default()));
    assert!(canonical.contains("(constraint disallow track via)"), "canonical:\n{canonical}");
    let reparsed = RuleSet::parse(&canonical);
    assert_eq!(reparsed.0[0].choices, vec!["track", "via"]);
    assert_eq!(reparsed.0[1].choices, vec!["no"]);

    // Unknown words in `via_in_pad` and `routing_layers` are rejected by `bad_choice`.
    let bad_src = "\
(version 1)
(rule \"bad_vip\" (constraint via_in_pad (allowed maybe)))
(rule \"bad_layer\" (constraint routing_layers (allowed maybe)))
";
    let (rules, errors) = ticad_rules::file::parse_rules_checked(bad_src);
    assert!(rules.is_empty(), "invalid constraints should be dropped: {rules:?}");
    assert_eq!(errors.len(), 2, "expected two errors, got: {errors:?}");
}
