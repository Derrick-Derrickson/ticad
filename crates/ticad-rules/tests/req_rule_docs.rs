//! In-context rule documentation (T3.041, REQ_RUL_024, ARCH_RULE_002).

use ticad_rules::docs::{board_properties, entries, function_names, help_at, help_text, kind_names, lookup, token_at, Topic};
use ticad_rules::file::{value_unit, ValueUnit};
use ticad_rules::scope::Expr;
use ticad_rules::{parse_rules, RuleKind};

/// The variant names of `RuleKind`, read from its declaration.
fn declared_kinds() -> Vec<String> {
    let src = include_str!("../src/model.rs");
    let body = src.split("pub enum RuleKind {").nth(1).expect("RuleKind declaration").split("\n}").next().unwrap();
    body.lines()
        .map(str::trim)
        .filter(|l| !l.starts_with("///") && !l.is_empty())
        .map(|l| l.trim_end_matches(',').to_owned())
        .filter(|l| !l.starts_with("Other("))
        .collect()
}

/// The function names the evaluator matches on, read from `Ctx::call`.
fn evaluated_functions() -> Vec<String> {
    let src = include_str!("../src/scope.rs");
    let body = src.split("fn call(&self, t: char, name: &str, args: &[Val]) -> Val {").nth(1).expect("Ctx::call").split("\n    }\n").next().unwrap();
    let mut out = Vec::new();
    for line in body.lines().map(str::trim) {
        // Match arms: `"a" | "b" => ...`, and the `AB.` early return names its one function.
        let arm = line.split("=>").next().unwrap_or("");
        if line.contains("=>") && arm.starts_with('"') {
            for name in arm.split('|') {
                let name = name.trim().trim_matches('"');
                if !name.is_empty() {
                    out.push(name.to_owned());
                }
            }
        }
        if let Some(rest) = line.split("name == \"").nth(1) {
            out.push(rest.split('"').next().unwrap().to_owned());
        }
    }
    // Arms inside a function body (`getField`'s keys) are not functions.
    out.retain(|n| n.chars().next().is_some_and(char::is_lowercase) && !matches!(n.as_str(), "reference" | "value"));
    out.sort();
    out.dedup();
    out
}

// req: REQ_RUL_024
#[test]
fn req_rul_024_every_rule_kind_property_and_function_documented() {
    // Every variant of RuleKind is in RuleKind::ALL, which the documentation is generated from.
    let all: Vec<String> = RuleKind::ALL.iter().map(|k| format!("{k:?}")).collect();
    for v in declared_kinds() {
        assert!(all.contains(&v), "RuleKind::{v} is missing from RuleKind::ALL, so it has no documentation");
    }
    let docs = entries();
    let named = |topic: Topic, name: &str| docs.iter().any(|e| e.topic == topic && e.name == name);

    // Every rule kind, board-aware property and evaluated function has an entry.
    for k in kind_names() {
        assert!(named(Topic::RuleKind, &k), "rule kind {k} has no documentation entry");
    }
    for p in board_properties() {
        assert!(named(Topic::Property, p), "property {p} has no documentation entry");
    }
    let evaluated = evaluated_functions();
    assert!(evaluated.len() >= 15, "read the evaluator's functions: {evaluated:?}");
    for f in &evaluated {
        assert!(named(Topic::Function, f), "function {f} has no documentation entry");
    }
    for f in function_names() {
        assert!(evaluated.iter().any(|e| e == f), "{f} is documented but the evaluator has no such function");
    }
    // The item tables' properties are generated, so Track's Width is there without a hand entry.
    assert!(named(Topic::Property, "Width"));

    // Every example is valid: a kind's example is a rule that reads back with that kind and a
    // value or a word; a property's or a function's example is a condition that parses.
    for e in &docs {
        assert!(!e.summary.is_empty() && e.summary.ends_with('.'), "{}: summary is a sentence", e.name);
        assert!(!e.units.is_empty() && !e.signature.is_empty(), "{}", e.name);
        match e.topic {
            Topic::RuleKind => {
                let rules = parse_rules(&format!("(version 1)\n{}\n", e.example));
                assert_eq!(rules.len(), 1, "{}: example does not parse:\n{}", e.name, e.example);
                let r = &rules[0];
                assert_eq!(r.kind.as_str(), e.name, "{}", e.example);
                let has_value = r.values.0.iter().any(|(_, v)| v.min.is_some() || v.opt.is_some() || v.max.is_some());
                assert!(has_value || !r.choices.is_empty(), "{}: example sets nothing:\n{}", e.name, e.example);
                assert!(r.condition.is_some(), "{}", e.example);
                if value_unit(&r.kind) == ValueUnit::Words {
                    assert!(!r.choices.is_empty(), "{}: a word kind's example gives words", e.name);
                }
            }
            Topic::Property | Topic::Function => {
                let parsed = if e.name == "Resolved_Clearance" { Expr::parse_query_located(&e.example).map_err(|x| x.message) } else { Expr::parse(&e.example) };
                assert!(parsed.is_ok(), "{}: example {} does not parse: {:?}", e.name, e.example, parsed.err());
            }
        }
    }
}

// req: REQ_RUL_024
#[test]
fn req_rul_024_help_for_token_under_cursor() {
    let text = "(rule \"w\" (constraint track_width (min 0.2mm)) (condition \"A.NetClass == 'Power' && A.isPlated() && A.Length > 5mm\"))";
    let at = |needle: &str, offset: usize| text.find(needle).unwrap() + offset;

    let e = help_at(text, at("track_width", 3)).expect("the cursor is in a rule kind");
    assert_eq!((e.topic, e.name.as_str()), (Topic::RuleKind, "track_width"));
    assert!(e.units.starts_with("length"), "{}", e.units);
    // At either end of the word too.
    assert_eq!(help_at(text, at("track_width", 0)).unwrap().name, "track_width");
    assert_eq!(help_at(text, at("track_width", 11)).unwrap().name, "track_width");

    let e = help_at(text, at("NetClass", 4)).expect("a property");
    assert_eq!((e.topic, e.name.as_str()), (Topic::Property, "NetClass"));
    let e = help_at(text, at("isPlated", 2)).expect("a function");
    assert_eq!((e.topic, e.name.as_str()), (Topic::Function, "isPlated"));
    assert_eq!(e.signature, "A.isPlated()");
    // `Length` after `A.` is the property, not the rule kind `length`.
    let e = help_at(text, at("Length", 1)).expect("a property");
    assert_eq!((e.topic, e.name.as_str()), (Topic::Property, "Length"));
    assert_eq!(help_at("(constraint length (max 50mm))", 14).unwrap().topic, Topic::RuleKind);

    // Off a word, or on a word that is not documented, there is no entry.
    assert_eq!(token_at(text, at("\" (constraint", 1)), None);
    assert_eq!(help_at(text, at("rule", 1)), None);
    assert_eq!(token_at("A.Width", 99), Some(("Width".to_owned(), true)));
}

// req: REQ_RUL_024
#[test]
fn req_rul_024_rule_help_command_text() {
    let t = help_text("track_width").expect("documented");
    assert!(t.starts_with("track_width (rule kind)\nThe width of a track"), "{t}");
    assert!(t.contains("\nSyntax: (constraint track_width (min VALUE) (opt VALUE) (max VALUE))"), "{t}");
    assert!(t.contains("\nUnits: length: mm"), "{t}");
    assert!(t.contains("\nExample: (rule \"example\"\n  (constraint track_width"), "{t}");

    // The topic may be written as in a condition.
    assert_eq!(help_text("A.NetClass").unwrap(), help_text("netclass").unwrap());
    assert!(help_text("isPlated()").unwrap().starts_with("isPlated (function)"));
    assert!(help_text("delay").unwrap().contains("Units: picoseconds (ps)"));
    assert!(help_text("allowed_side").unwrap().contains("Units: top or bottom"));
    // A name that is both a rule kind and a property gives both entries.
    let both = help_text("length").unwrap();
    assert!(both.contains("length (rule kind)") && both.contains("Length (property)"), "{both}");
    assert_eq!(lookup("length").len(), 2);

    // With no topic, the list of topics; an unknown topic is an error that names it.
    let index = help_text("").unwrap();
    assert!(index.contains("\nRule kinds (") && index.contains("\nProperties (") && index.contains("\nFunctions ("), "{index}");
    assert!(index.contains("track_width") && index.contains("inNetGroup"));
    assert_eq!(help_text("frobnicate").unwrap_err(), "rule.help: no rule kind, property or function named frobnicate");
}
