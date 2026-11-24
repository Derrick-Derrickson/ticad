//! The rules file writer: parse and write back, field by field and byte by byte.

use std::path::{Path, PathBuf};
use ticad_rules::model::Layout;
use ticad_rules::{write_rules, RuleSet};

/// One rule of every construct the reader understands: each kind, each layer scope, a disabled
/// rule, every severity, conditions with each operator, a call with a string argument, a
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
	(ticad_enabled no)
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

    // Write, parse, compare equal: the canonical layout (no source text kept).
    let canonical = RuleSet(parsed.0.clone(), Layout::default());
    let text = write_rules(&canonical);
    let back = RuleSet::parse(&text);
    assert_eq!(back, canonical, "canonical text:\n{text}");
    assert!(text.contains("(ticad_enabled no)"));

    // Parse, write, compare bytes: the file comes back exactly as the user wrote it.
    assert_eq!(write_rules(&parsed), EVERY_CONSTRUCT);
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
    assert!(text.contains("(rule \"outer_limits\"\n\t(layer outer)\n\t(severity warning)\n\t(ticad_enabled no)"));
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
