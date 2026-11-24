//! Rules file (`.kicad_dru`) reader and writer.
//!
//! A rule set read from a file keeps the text of each `(rule ...)` block and what lies between
//! the blocks (comments, blank lines, the version line). `write_rules` writes an unchanged rule
//! set back byte for byte; a rule that was edited or added is written in the canonical layout
//! while the rest of the file keeps its text. ticad's additions are constructs KiCad ignores:
//! `(ticad_enabled no)` marks a disabled rule.

use crate::model::{Chunk, LayerSel, Layout, MinOptMax, Rule, RuleKind, RuleSet, Severity};
use crate::scope::Expr;
use ticad_model::*;

pub(crate) fn parse_len(s: &str) -> Option<Nm> {
    if let Some(v) = s.strip_suffix("mm") {
        return parse_mm(v);
    }
    if let Some(v) = s.strip_suffix("mil") {
        return v.parse::<f64>().ok().map(|m| (m * 25_400.0).round() as Nm);
    }
    if let Some(v) = s.strip_suffix("in") {
        return v.parse::<f64>().ok().map(|m| (m * 25_400_000.0).round() as Nm);
    }
    if let Some(v) = s.strip_suffix("um") {
        return v.parse::<f64>().ok().map(|m| (m * 1000.0).round() as Nm);
    }
    parse_mm(s)
}

pub fn parse_rules(src: &str) -> Vec<Rule> {
    parse_file(src).0
}

/// The rules of a file, and one message per rule that was dropped (its name and the reason).
pub fn parse_rules_checked(src: &str) -> (Vec<Rule>, Vec<String>) {
    let (rules, _, errors) = parse_file(src);
    (rules, errors)
}

/// The rules of a file, the layout of its text (for `write_rules`), and one message per dropped
/// rule. The layout is empty when the blocks cannot be matched to the parsed rules.
pub(crate) fn parse_file(src: &str) -> (Vec<Rule>, Layout, Vec<String>) {
    let mut errors = Vec::new();
    let mut out = Vec::new();
    // A rules file is a sequence of top-level lists; wrap to parse as one expression. Comments
    // are blanked first (same length, so byte positions still match the source).
    let Ok(root) = ticad_sexpr::parse(&format!("(rules {})", blank_comments(src))) else {
        return (Vec::new(), Layout::default(), errors);
    };
    let mut per_block: Vec<Vec<Rule>> = Vec::new();
    for r in root.children("rule") {
        let before = out.len();
        'one: {
            let name = r.arg(0).and_then(|a| a.as_str()).unwrap_or("").to_owned();
            let layer = match r.child_str("layer") {
                None => LayerSel::Any,
                Some("outer") => LayerSel::Outer,
                Some("inner") => LayerSel::Inner,
                Some(l) => LayerId::from_name(l).map_or(LayerSel::Any, LayerSel::One),
            };
            // A condition that does not parse (for example an unknown property) drops the rule: it
            // must not turn into a rule that applies to every item. The reason is reported.
            let condition = match r.child_str("condition") {
                None => None,
                Some(c) => match Expr::parse(c) {
                    Ok(e) => Some(e),
                    Err(e) => {
                        errors.push(format!("rule \"{name}\" dropped: condition {c:?}: {e}"));
                        break 'one;
                    }
                },
            };
            let severity = match r.child_str("severity") {
                Some("ignore") => Severity::Ignore,
                Some("warning") => Severity::Warning,
                _ => Severity::Error,
            };
            let enabled = r.child_str("ticad_enabled") != Some("no");
            // The position of the rule in the file; its constraints share it.
            let priority = out.len();
            let mut kinds = Vec::new();
            for c in r.children("constraint") {
                let kind: RuleKind = c.arg(0).and_then(|a| a.as_str()).unwrap_or("").parse().unwrap();
                let mut v = MinOptMax::default();
                for x in c.args().iter().skip(1) {
                    let val = x.arg(0).and_then(|a| a.as_str()).and_then(parse_len);
                    match x.head() {
                        Some("min") => v.min = val,
                        Some("opt") => v.opt = val,
                        Some("max") => v.max = val,
                        _ => {}
                    }
                }
                kinds.push((kind, v));
            }
            for (kind, v) in kinds {
                out.push(Rule { name: name.clone(), kind, condition: condition.clone(), values: crate::model::LayerValues(vec![(layer.clone(), v)]), severity, enabled, priority });
            }
        }
        per_block.push(out[before..].to_vec());
    }
    let spans = rule_spans(src);
    if spans.len() != per_block.len() {
        return (out, Layout::default(), errors);
    }
    let mut layout = Layout {
        prefix: src[..spans.first().map_or(src.len(), |s| s.0)].to_owned(),
        chunks: Vec::new(),
    };
    for (k, &(start, end)) in spans.iter().enumerate() {
        let next = spans.get(k + 1).map_or(src.len(), |s| s.0);
        layout.chunks.push(Chunk { text: src[start..end].to_owned(), gap: src[end..next].to_owned(), rules: per_block[k].clone() });
    }
    (out, layout, errors)
}

/// `src` with every comment (from `#` to the end of its line, outside strings) replaced by
/// spaces, byte for byte.
fn blank_comments(src: &str) -> String {
    let mut b = src.as_bytes().to_vec();
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'"' => {
                i += 1;
                while i < b.len() && b[i] != b'"' {
                    if b[i] == b'\\' {
                        i += 1;
                    }
                    i += 1;
                }
            }
            b'#' => {
                while i < b.len() && b[i] != b'\n' {
                    b[i] = b' ';
                    i += 1;
                }
                continue;
            }
            _ => {}
        }
        i += 1;
    }
    String::from_utf8(b).unwrap_or_default()
}

/// Byte ranges of the top-level `(rule ...)` forms of `src`, in order.
fn rule_spans(src: &str) -> Vec<(usize, usize)> {
    let b = src.as_bytes();
    let (mut spans, mut depth, mut start, mut is_rule, mut i) = (Vec::new(), 0usize, 0usize, false, 0usize);
    while i < b.len() {
        match b[i] {
            b'"' => {
                i += 1;
                while i < b.len() && b[i] != b'"' {
                    if b[i] == b'\\' {
                        i += 1;
                    }
                    i += 1;
                }
            }
            b'#' => {
                while i < b.len() && b[i] != b'\n' {
                    i += 1;
                }
                continue;
            }
            b'(' => {
                if depth == 0 {
                    start = i;
                    let t = src[i + 1..].trim_start();
                    is_rule = t.strip_prefix("rule").is_some_and(|r| r.starts_with(char::is_whitespace));
                }
                depth += 1;
            }
            b')' => {
                depth = depth.saturating_sub(1);
                if depth == 0 && is_rule {
                    spans.push((start, i + 1));
                    is_rule = false;
                }
            }
            _ => {}
        }
        i += 1;
    }
    spans
}

// ------------------------------------------------------------------ writer

/// The text of a rules file for `rs`. Blocks that still hold the rules they were read with are
/// written back as they were (with their comments); the other rules are written in the canonical
/// layout. Deterministic: the same rule set always gives the same text.
///
/// A rule with several layer entries has no `.kicad_dru` form for them together, so each entry is
/// written as its own block; reading it back gives one rule per entry.
pub fn write_rules(rs: &RuleSet) -> String {
    let (rules, lay) = (&rs.0, &rs.1);
    let mut out = lay.prefix.clone();
    let (mut ptr, mut i) = (0, 0);
    while i < rules.len() {
        let hit = (ptr..lay.chunks.len()).find(|&k| {
            let c = &lay.chunks[k].rules;
            !c.is_empty() && i + c.len() <= rules.len() && c.iter().zip(&rules[i..]).all(|(a, b)| same_rule(a, b))
        });
        match hit {
            Some(k) => {
                for c in &lay.chunks[ptr..k] {
                    push_skipped(&mut out, c);
                }
                let c = &lay.chunks[k];
                out.push_str(&c.text);
                out.push_str(&c.gap);
                i += c.rules.len();
                ptr = k + 1;
            }
            None => {
                let n = group_len(&rules[i..]);
                out.push_str(&canonical(&rules[i..i + n]));
                i += n;
            }
        }
    }
    for c in &lay.chunks[ptr..] {
        push_skipped(&mut out, c);
    }
    out
}

/// A block that no longer matches the rules: its text is dropped, but its comments stay. A block
/// that gave no rules (its condition did not parse) is kept as it was.
fn push_skipped(out: &mut String, c: &Chunk) {
    if c.rules.is_empty() {
        out.push_str(&c.text);
    }
    out.push_str(&c.gap);
}

/// Equal in every field but the position in the file (which moves when rules are added above).
fn same_rule(a: &Rule, b: &Rule) -> bool {
    let mut a = a.clone();
    a.priority = b.priority;
    a == *b
}

/// How many rules from the start of `rules` share one block: the same name, condition, severity,
/// enabled flag and layer, each with one layer entry.
fn group_len(rules: &[Rule]) -> usize {
    let first = &rules[0];
    if first.values.0.len() != 1 {
        return 1;
    }
    1 + rules[1..]
        .iter()
        .take_while(|r| {
            r.values.0.len() == 1
                && r.name == first.name
                && r.condition == first.condition
                && r.severity == first.severity
                && r.enabled == first.enabled
                && r.values.0[0].0 == first.values.0[0].0
        })
        .count()
}

/// The canonical text of one group of rules (see `group_len`).
fn canonical(rules: &[Rule]) -> String {
    let first = &rules[0];
    if rules.len() == 1 && first.values.0.len() != 1 {
        let entries: Vec<(LayerSel, MinOptMax)> = if first.values.0.is_empty() {
            vec![(LayerSel::Any, MinOptMax::default())]
        } else {
            first.values.0.clone()
        };
        return entries.iter().map(|(sel, v)| block(first, sel, &[(&first.kind, v)])).collect();
    }
    let cons: Vec<(&RuleKind, &MinOptMax)> = rules.iter().map(|r| (&r.kind, &r.values.0[0].1)).collect();
    block(first, &first.values.0[0].0, &cons)
}

/// One `(rule ...)` block. Destructuring every field makes a new field fail to compile until the
/// writer covers it.
fn block(r: &Rule, sel: &LayerSel, cons: &[(&RuleKind, &MinOptMax)]) -> String {
    let Rule { name, kind: _, condition, values: _, severity, enabled, priority: _ } = r;
    let mut s = format!("(rule {}\n", quote(name));
    match sel {
        LayerSel::Any => {}
        LayerSel::Outer => s += "\t(layer outer)\n",
        LayerSel::Inner => s += "\t(layer inner)\n",
        LayerSel::One(id) => s += &format!("\t(layer {})\n", id.name()),
    }
    let sev = match severity {
        Severity::Ignore => "ignore",
        Severity::Warning => "warning",
        Severity::Error => "error",
    };
    s += &format!("\t(severity {sev})\n");
    if !enabled {
        s += "\t(ticad_enabled no)\n";
    }
    if let Some(c) = condition {
        s += &format!("\t(condition {})\n", quote(&expr_text(c)));
    }
    for (kind, v) in cons {
        s += &format!("\t(constraint {}", kind.as_str());
        for (head, val) in [("min", v.min), ("opt", v.opt), ("max", v.max)] {
            if let Some(n) = val {
                s += &format!(" ({head} {})", mm_text(n));
            }
        }
        s += ")\n";
    }
    s += ")\n";
    s
}

fn quote(s: &str) -> String {
    format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))
}

/// A length as `.kicad_dru` writes it: millimetres, exact to the nanometre.
fn mm_text(n: Nm) -> String {
    let sign = if n < 0 { "-" } else { "" };
    let a = n.unsigned_abs();
    let (ip, fp) = (a / 1_000_000, a % 1_000_000);
    if fp == 0 {
        format!("{sign}{ip}mm")
    } else {
        format!("{sign}{ip}.{}mm", format!("{fp:06}").trim_end_matches('0'))
    }
}

/// A condition expression as text that parses back to the same tree. Binary operations are
/// parenthesised; a number is a length (the reader stores lengths in nanometres).
fn expr_text(e: &Expr) -> String {
    match e {
        Expr::Str(s) => {
            if s.contains('\'') {
                format!("\"{s}\"")
            } else {
                format!("'{s}'")
            }
        }
        Expr::Num(v) => {
            if v.fract() == 0.0 && v.abs() < 9.0e15 {
                mm_text(*v as Nm)
            } else {
                format!("{v}")
            }
        }
        Expr::Prop(t, n) => format!("{}{n}", target_text(*t)),
        Expr::Call(t, n, args) => {
            let args: Vec<String> = args.iter().map(expr_text).collect();
            format!("{}{n}({})", target_text(*t), args.join(", "))
        }
        Expr::Not(x) => format!("!{}", expr_text(x)),
        Expr::Bin(a, op, b) => format!("({} {op} {})", expr_text(a), expr_text(b)),
    }
}

/// The prefix the reader strips to find the target (`AB.` is the reader's `X`).
fn target_text(t: char) -> &'static str {
    match t {
        'A' => "A.",
        'B' => "B.",
        'X' => "AB.",
        _ => "",
    }
}
