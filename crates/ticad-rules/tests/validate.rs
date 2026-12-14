//! T3.009: rule syntax, property and unit diagnostics (REQ_RUL_017, ARCH_RULE_004).

use std::time::Instant;

use ticad_rules::validate::{validate, Diagnostic, Level};

/// The source text each diagnostic underlines.
fn underlined<'a>(src: &'a str, d: &[Diagnostic]) -> Vec<&'a str> {
    d.iter().map(|x| &src[x.span.clone()]).collect()
}

const GOOD: &str = r#"(version 1)
# a comment with an unbalanced ( paren and a "quote
(rule "power"
	(constraint clearance (min 0.3mm))
	(constraint track_width (min 0.2mm) (opt 0.5mm) (max 2mm))
	(condition "A.NetClass == 'Power'"))
"#;

// req: REQ_RUL_017
#[test]
fn req_rul_017_syntax_error_has_span() {
    assert!(validate(GOOD).is_empty(), "{:?}", validate(GOOD));

    // A list left open: the diagnostic is at its '('.
    let open = "(version 1)\n(rule \"a\"\n  (constraint clearance (min 0.2mm)\n";
    let d = validate(open);
    assert_eq!(d.len(), 1, "{d:?}");
    assert_eq!(d[0].level, Level::Error);
    let at = open.find("(constraint").unwrap();
    assert_eq!(d[0].span, at..at + 1, "byte-exact: the innermost unclosed list");
    assert!(d[0].message.contains("add a ')'"), "{}", d[0].message);
    assert_eq!(d[0].line_col(open), (3, 3));

    // A stray ')'.
    let stray = "(version 1))\n";
    let d = validate(stray);
    assert_eq!(d.len(), 1);
    assert_eq!(d[0].span, 11..12);
    assert!(d[0].message.contains("remove it"));

    // A string not closed: at its opening quote.
    let quote = "(rule \"a\n  (constraint clearance (min 0.2mm)))\n";
    let d = validate(quote);
    assert_eq!(d.len(), 1);
    assert_eq!(d[0].span, 6..7);
    assert!(d[0].message.contains("not closed"));

    // A syntax error inside a condition is placed in the file, past the escapes before it.
    let cond = "(rule \"a\" (constraint clearance (min 0.2mm)) (condition \"A.NetName == \\\"x\\\" && && A.Type == 'Via'\"))";
    let d = validate(cond);
    assert_eq!(d.len(), 1, "{d:?}");
    let second_and = cond.rfind("&&").unwrap();
    assert_eq!(d[0].span.start, second_and, "{d:?}");
}

// req: REQ_RUL_017
#[test]
fn req_rul_017_unknown_property_named() {
    let src = "(rule \"x\"\n  (constraint clearance (min 0.2mm))\n  (condition \"A.Type == 'Via' && A.NetClas == 'HS'\"))\n";
    let d = validate(src);
    assert_eq!(d.len(), 1, "{d:?}");
    assert_eq!(underlined(src, &d), ["A.NetClas"]);
    assert!(d[0].message.contains("unknown property 'A.NetClas'"), "{}", d[0].message);
    assert!(d[0].message.contains("A.NetClass"), "names the fix: {}", d[0].message);

    // An unknown function, an unknown constraint kind and an unknown clause, each named, with
    // the closest known name offered.
    let src = "(rule \"y\"\n  (constraint clearence (min 0.2mm))\n  (constraint track_width (min 0.1mm))\n  (condtion \"A.Type == 'Via'\")\n  (condition \"A.inDifPair('*')\"))\n";
    let d = validate(src);
    assert_eq!(underlined(src, &d), ["clearence", "condtion", "inDifPair"], "{d:?}");
    assert!(d[0].message.contains("did you mean 'clearance'"), "{}", d[0].message);
    assert!(d[1].message.contains("did you mean 'condition'"), "{}", d[1].message);
    assert!(d[2].message.contains("unknown function 'inDifPair'") && d[2].message.contains("did you mean 'inDiffPair'"), "{}", d[2].message);

    // Unknown layer and severity words.
    let src = "(rule \"z\" (layer F.Cuu) (severity fatal) (constraint clearance (min 0.2mm)))";
    assert_eq!(underlined(src, &validate(src)), ["F.Cuu", "fatal"]);
}

// req: REQ_RUL_017
#[test]
fn req_rul_017_unit_error_on_length_without_unit() {
    let src = "(rule \"w\"\n  (constraint track_width (min 0.2) (max 1mm)))\n";
    let d = validate(src);
    assert_eq!(d.len(), 1, "{d:?}");
    assert_eq!(underlined(src, &d), ["0.2"]);
    assert!(d[0].message.contains("no unit") && d[0].message.contains("0.2mm"), "{}", d[0].message);

    // Not a length at all, and the wrong kind of unit.
    let src = "(rule \"w\" (constraint clearance (min abc)) (constraint hole_size (min 0.3ps)))";
    assert_eq!(underlined(src, &validate(src)), ["abc", "0.3ps"]);

    // Units that fit the kind are fine: delay in ps, spoke count bare, angle in deg, ratio in %.
    let src = "(rule \"v\" (constraint delay (max 120ps)) (constraint thermal_spoke_count (min 2)) (constraint track_angle (min 45deg)) (constraint solder_paste_rel_margin (opt -5%)))";
    assert!(validate(src).is_empty(), "{:?}", validate(src));

    // Minimum greater than maximum, across units.
    let src = "(rule \"m\" (constraint track_width (min 20mil) (max 0.3mm)))";
    let d = validate(src);
    assert_eq!(d.len(), 1, "{d:?}");
    assert_eq!(underlined(src, &d), ["(constraint track_width (min 20mil) (max 0.3mm))"]);
    assert!(d[0].message.contains("min 20mil is greater than max 0.3mm"), "{}", d[0].message);
}

#[test]
fn valid_corpus_rule_files_have_no_diagnostics() {
    let root = format!("{}/../..", env!("CARGO_MANIFEST_DIR"));
    let mut files = Vec::new();
    for dir in ["corpus/boards", "crates/ticad-testkit/fixtures/drc"] {
        let Ok(rd) = std::fs::read_dir(format!("{root}/{dir}")) else { continue };
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                files.extend(std::fs::read_dir(&p).into_iter().flatten().flatten().map(|f| f.path()));
            } else {
                files.push(p);
            }
        }
    }
    files.retain(|p| p.extension().is_some_and(|x| x == "kicad_dru"));
    files.sort();
    assert!(files.len() >= 4, "rule files found: {files:?}");
    for f in &files {
        let text = std::fs::read_to_string(f).unwrap();
        let d = validate(&text);
        assert!(d.is_empty(), "{}: {:?}", f.display(), d.iter().map(|x| (x.line_col(&text), &x.message)).collect::<Vec<_>>());
    }

    // Fast enough to run as the user types: best of 20 on the largest file, under 1 ms.
    let biggest = files.iter().max_by_key(|f| std::fs::metadata(f).map_or(0, |m| m.len())).unwrap();
    let text = std::fs::read_to_string(biggest).unwrap();
    let best = (0..20)
        .map(|_| {
            let t = Instant::now();
            std::hint::black_box(validate(&text));
            t.elapsed().as_secs_f64()
        })
        .fold(f64::INFINITY, f64::min);
    assert!(best < 1e-3, "{}: {:.3} ms", biggest.display(), best * 1e3);
}
