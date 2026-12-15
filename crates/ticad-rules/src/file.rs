//! Rules file (`.kicad_dru`) reader and writer.
//!
//! A rule set read from a file keeps the text of each `(rule ...)` block and what lies between
//! the blocks (comments, blank lines, the version line). `write_rules` writes an unchanged rule
//! set back byte for byte; a rule that was edited or added is written in the canonical layout
//! while the rest of the file keeps its text.
//!
//! ## ticad's additions
//!
//! KiCad ignores `#` comments, so everything ticad adds lives in comment lines, written right
//! after the `(rule ...` line of a block:
//!
//! * `# ticad: disabled`: the rule stays in the file but is out of resolution. `(enabled no)`
//!   (the form some files use) also disables a rule when read.
//! * `# ticad: more`: the block's constraint is one more layer entry of the rule that the block
//!   before it gives. A rule with several layer entries is written as one block per entry, so
//!   it reads back as one rule.
//! * `# ticad: empty`: the block's constraint is a rule with no layer entries.
//!
//! Priority is not written. A rule's priority is its position: the number of rules before its
//! block, which is what the reader assigns. `write_rules` writes the rules in order, so a stored
//! priority that differs from the position is normalised away when the text is read back.
//!
//! Known limit: a bare number in a condition is a length on reading, so a unitless comparison
//! such as `B.Layer == 2` is written in canonical form as `2mm`. Blocks that were not changed keep
//! their text.

use crate::model::{Chunk, LayerSel, LayerValues, Layout, MinOptMax, Rule, RuleKind, RuleSet, Severity};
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

/// A delay in picoseconds: a bare integer or one with a `ps` suffix.
pub(crate) fn parse_ps(s: &str) -> Option<Nm> {
    s.strip_suffix("ps").unwrap_or(s).parse::<i64>().ok()
}

/// A relative margin (ratio or percentage) stored in parts per million (`1%` = `10_000`, `1.0` = `1_000_000`).
pub(crate) fn parse_ratio(s: &str) -> Option<Nm> {
    if let Some(p) = s.strip_suffix('%') {
        return p.parse::<f64>().ok().map(|v| (v * 10_000.0).round() as Nm);
    }
    s.parse::<f64>().ok().map(|v| (v * 1_000_000.0).round() as Nm)
}

/// Constraint kinds outside [`RuleKind`] whose values are angles in degrees.
pub const ANGLE_KINDS: [&str; 3] = ["track_angle", "smd_entry_angle", "bend_track_angle"];

/// Constraint kinds outside [`RuleKind`] whose values are counts.
pub const COUNT_KINDS: [&str; 1] = ["microvia_stack_height"];

/// Constraint kinds outside [`RuleKind`] that take words (an expression, item types, layers or a
/// fill) instead of values.
pub const WORD_KINDS: [&str; 6] = ["assertion", "disallow", "via_in_pad", "vias_under_smd", "routing_layers", "permitted_layers"];

/// What a constraint's values are, as the reader parses them and the writer writes them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ValueUnit {
    /// A length: millimetres, or a number with an `mm`, `mil`, `in` or `um` suffix.
    Length,
    /// A delay in picoseconds.
    Picoseconds,
    /// A ratio (`0.05`) or a percentage (`5%`).
    Ratio,
    /// An integer count.
    Count,
    /// An angle in degrees.
    Angle,
    /// Words instead of values: sides, rotations, a connection style, item types, layers, a
    /// fill or an expression.
    Words,
}

/// The unit of the values of `kind`.
pub fn value_unit(kind: &RuleKind) -> ValueUnit {
    match kind {
        RuleKind::Delay => ValueUnit::Picoseconds,
        RuleKind::SolderPasteRelMargin => ValueUnit::Ratio,
        RuleKind::ThermalSpokeCount | RuleKind::ViaCount => ValueUnit::Count,
        RuleKind::ThermalSpokeAngle => ValueUnit::Angle,
        RuleKind::AllowedSide | RuleKind::AllowedRotation | RuleKind::ZoneConnection => ValueUnit::Words,
        RuleKind::Other(k) if COUNT_KINDS.contains(&k.as_str()) => ValueUnit::Count,
        RuleKind::Other(k) if ANGLE_KINDS.contains(&k.as_str()) => ValueUnit::Angle,
        RuleKind::Other(k) if WORD_KINDS.contains(&k.as_str()) => ValueUnit::Words,
        _ => ValueUnit::Length,
    }
}

/// An integer count (e.g. thermal spoke count).
pub(crate) fn parse_count(s: &str) -> Option<Nm> {
    s.parse::<i64>().ok()
}

/// An angle in degrees stored in millidegrees (`45` or `45deg` -> `45_000`).
pub(crate) fn parse_angle(s: &str) -> Option<Nm> {
    s.strip_suffix("deg").unwrap_or(s).parse::<f64>().ok().map(|d| (d * 1000.0).round() as Nm)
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
/// rule. The layout has no prefix when the blocks cannot be matched to the parsed rules.
pub(crate) fn parse_file(src: &str) -> (Vec<Rule>, Layout, Vec<String>) {
    let mut errors = Vec::new();
    let mut out: Vec<Rule> = Vec::new();
    // A rules file is a sequence of top-level lists; wrap to parse as one expression. Comments
    // are blanked first (same length, so byte positions still match the source).
    let Ok(root) = ticad_sexpr::parse(&format!("(rules {})", blank_comments(src))) else {
        return (Vec::new(), Layout::default(), errors);
    };
    let spans = rule_spans(src);
    // Chunks of the layout: the text of a block (or of the run of blocks that extend one rule),
    // the gap after it, and the range of `out` its rules occupy.
    let mut chunks: Vec<(String, String, usize, usize)> = Vec::new();
    let mut blocks = 0;
    // Whether the last block added rules at the end of `out` (a `more` block extends that rule).
    let mut prev_pushed = false;
    for (k, r) in root.children("rule").enumerate() {
        blocks += 1;
        let (start, end) = spans.get(k).copied().unwrap_or((0, 0));
        let next = spans.get(k + 1).map_or(src.len(), |s| s.0);
        let before = out.len();
        let meta = block_meta(&src[start..end]);
        let mut new: Vec<Rule> = Vec::new();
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
            // `(enabled no)` keeps the rule in the file but out of resolution.
            let enabled = !meta.disabled && r.child_str("enabled") != Some("no");
            // The position of the rule in the file; its constraints share it.
            let priority = before;
            let rule_msg = r.child_str("message").map(str::to_owned);
            let mut kinds: Vec<(RuleKind, MinOptMax, Vec<String>, Option<String>)> = Vec::new();
            for c in r.children("constraint") {
                let kind: RuleKind = c.arg(0).and_then(|a| a.as_str()).unwrap_or("").parse().unwrap();
                let mut v = MinOptMax::default();
                let mut choices = Vec::new();
                let msg = c.child_str("message").map(str::to_owned).or_else(|| rule_msg.clone());
                for x in c.args().iter().skip(1) {
                    let text = x.arg(0).and_then(|a| a.as_str());
                    // Delay is in picoseconds; relative paste margin is a ratio/percentage;
                    // spoke count is an integer; spoke angle is in millidegrees; every other
                    // constraint is a length.
                    let parse_val = |t: &str| match value_unit(&kind) {
                        ValueUnit::Picoseconds => parse_ps(t),
                        ValueUnit::Ratio => parse_ratio(t),
                        ValueUnit::Count => parse_count(t),
                        ValueUnit::Angle => parse_angle(t),
                        ValueUnit::Length | ValueUnit::Words => parse_len(t),
                    };
                    let val = text.and_then(parse_val);
                    match x.head() {
                        Some("min") => v.min = val,
                        Some("opt") | Some("value") => {
                            if val.is_some() {
                                v.opt = val;
                            } else if matches!(&kind, RuleKind::Other(k) if k == "via_in_pad" || k == "vias_under_smd")
                                && let Some(t) = text
                                && crate::resolver::parse_vip_fill(t).is_some()
                            {
                                choices.push(t.to_owned());
                            }
                        }
                        Some("max") => v.max = val,
                        // `(allowed top bottom)` and `(allowed 0 90)`: words, kept as written.
                        Some("allowed") => choices.extend(x.args().iter().filter_map(|w| w.as_str().map(str::to_owned))),
                        None => {
                            if let Some(atom) = x.as_str() {
                                if kind == RuleKind::ZoneConnection
                                    || matches!(&kind, RuleKind::Other(k) if WORD_KINDS.contains(&k.as_str()))
                                {
                                    choices.push(atom.to_owned());
                                } else if matches!(kind, RuleKind::ThermalSpokeCount | RuleKind::ThermalSpokeAngle) {
                                    v.opt = parse_val(atom);
                                } else if matches!(kind, RuleKind::NeckWidth | RuleKind::ParallelClearance) {
                                    v.min = parse_val(atom);
                                } else if matches!(kind, RuleKind::NeckLength | RuleKind::ViaCount | RuleKind::ParallelLength) {
                                    v.max = parse_val(atom);
                                }
                            }
                        }
                        _ => {}
                    }
                }
                // A word the constraint cannot use drops only this constraint, and says why.
                if let Some(bad) = bad_choice(&kind, &choices) {
                    errors.push(format!("rule \"{name}\" constraint dropped: {bad}"));
                    continue;
                }
                kinds.push((kind, v, choices, msg));
            }
            for (kind, v, choices, message) in kinds {
                let values = if meta.empty { LayerValues(Vec::new()) } else { LayerValues(vec![(layer.clone(), v)]) };
                new.push(Rule {
                    name: name.clone(),
                    kind,
                    condition: condition.clone(),
                    values,
                    choices,
                    message,
                    severity,
                    enabled,
                    priority,
                });
            }
        }
        // A `more` block that follows a rule of the same name and kind adds its entry to that rule.
        let extends = meta.more
            && prev_pushed
            && new.len() == 1
            && out.last().is_some_and(|l| l.name == new[0].name && l.kind == new[0].kind);
        if extends {
            let entry = new.pop().map(|r| r.values.0).unwrap_or_default();
            if let Some(last) = out.last_mut() {
                last.values.0.extend(entry);
            }
            if let Some(c) = chunks.last_mut() {
                let gap = std::mem::take(&mut c.1);
                c.0.push_str(&gap);
                c.0.push_str(&src[start..end]);
                c.1 = src[end..next].to_owned();
            }
        } else {
            prev_pushed = !new.is_empty();
            out.extend(new);
            chunks.push((src[start..end].to_owned(), src[end..next].to_owned(), before, out.len()));
        }
    }
    if spans.len() != blocks {
        return (out, Layout::default(), errors);
    }
    let layout = Layout {
        prefix: Some(src[..spans.first().map_or(src.len(), |s| s.0)].to_owned()),
        chunks: chunks.into_iter().map(|(text, gap, first, end)| Chunk { text, gap, rules: out[first..end].to_vec() }).collect(),
    };
    (out, layout, errors)
}

/// The flags of a block, from its `# ticad:` comment lines.
#[derive(Default)]
struct BlockMeta {
    disabled: bool,
    more: bool,
    empty: bool,
}

fn block_meta(text: &str) -> BlockMeta {
    let mut m = BlockMeta::default();
    for line in text.lines() {
        let Some(words) = line.trim_start().strip_prefix("# ticad:") else { continue };
        for w in words.split_whitespace() {
            match w {
                "disabled" => m.disabled = true,
                "more" => m.more = true,
                "empty" => m.empty = true,
                _ => {}
            }
        }
    }
    m
}

/// Why the words of an `allowed` list cannot be used for `kind`, if they cannot: an unknown side,
/// or a rotation that is not a number.
fn bad_choice(kind: &RuleKind, words: &[String]) -> Option<String> {
    match kind {
        RuleKind::AllowedSide => words
            .iter()
            .find(|w| !matches!(w.as_str(), "top" | "bottom"))
            .map(|w| format!("allowed side {w:?} is not top or bottom")),
        RuleKind::AllowedRotation => {
            words.iter().find(|w| w.parse::<f64>().is_err()).map(|w| format!("allowed rotation {w:?} is not a number"))
        }
        RuleKind::ZoneConnection => words
            .iter()
            .find(|w| !matches!(w.as_str(), "solid" | "full" | "thermal" | "none" | "thru_hole_only" | "tht_thermal"))
            .map(|w| format!("zone_connection {w:?} is not solid, thermal, none or thru_hole_only")),
        RuleKind::Other(k) if k == "via_in_pad" || k == "vias_under_smd" => words
            .iter()
            .find(|w| {
                crate::resolver::parse_vip_choice(w).is_none()
                    && crate::resolver::parse_vip_fill(w).is_none()
            })
            .map(|w| format!("{k} {w:?} is not yes/allow, no/forbid, filled, or capped")),
        RuleKind::Other(k) if k == "routing_layers" || k == "permitted_layers" => words
            .iter()
            .find(|w| !crate::resolver::is_valid_routing_layer_choice(w))
            .map(|w| format!("{k} {w:?} is not a copper layer or any/outer/inner")),
        _ => None,
    }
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
/// A rule with several layer entries is written as one block per entry (the later blocks carry
/// `# ticad: more`), and a rule with no entries as one `# ticad: empty` block; reading either
/// back gives the same rule. Priorities are not written (see the module doc).
pub fn write_rules(rs: &RuleSet) -> String {
    let (rules, lay) = (&rs.0, &rs.1);
    let mut out = match &lay.prefix {
        Some(p) => p.clone(),
        // No source text: the file starts with the version form that KiCad requires first.
        None => "(version 1)\n\n".to_owned(),
    };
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
pub(crate) fn same_rule(a: &Rule, b: &Rule) -> bool {
    let mut a = a.clone();
    a.priority = b.priority;
    a == *b
}

/// How many rules from the start of `rules` share one block: the same name, condition, severity,
/// enabled flag and layer, each with one layer entry. A rule with no entries or several entries
/// is a block of its own.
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
                && r.message == first.message
                && r.severity == first.severity
                && r.enabled == first.enabled
                && r.values.0[0].0 == first.values.0[0].0
        })
        .count()
}

/// The canonical text of one group of rules (see `group_len`).
fn canonical(rules: &[Rule]) -> String {
    let first = &rules[0];
    if rules.len() == 1 && first.values.0.is_empty() {
        return block(first, &LayerSel::Any, &[(&first.kind, &MinOptMax::default(), &first.choices)], false, true);
    }
    if rules.len() == 1 && first.values.0.len() > 1 {
        return first
            .values
            .0
            .iter()
            .enumerate()
            .map(|(k, (sel, v))| block(first, sel, &[(&first.kind, v, &first.choices)], k > 0, false))
            .collect();
    }
    let cons: Vec<(&RuleKind, &MinOptMax, &Vec<String>)> =
        rules.iter().map(|r| (&r.kind, &r.values.0[0].1, &r.choices)).collect();
    block(first, &first.values.0[0].0, &cons, false, false)
}

/// One `(rule ...)` block. Destructuring every field makes a new field fail to compile until the
/// writer covers it. `more` and `empty` are the `# ticad:` flags of the block (see the module doc).
fn block(r: &Rule, sel: &LayerSel, cons: &[(&RuleKind, &MinOptMax, &Vec<String>)], more: bool, empty: bool) -> String {
    let Rule { name, kind: _, condition, values: _, choices: _, message, severity, enabled, priority: _ } = r;
    let mut s = format!("(rule {}\n", quote(name));
    let mut flags = Vec::new();
    if !enabled {
        flags.push("disabled");
    }
    if more {
        flags.push("more");
    }
    if empty {
        flags.push("empty");
    }
    if !flags.is_empty() {
        s += &format!("\t# ticad: {}\n", flags.join(" "));
    }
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
    if let Some(m) = message {
        s += &format!("\t(message {})\n", quote(m));
    }
    if let Some(c) = condition {
        s += &format!("\t(condition {})\n", quote(&expr_text(c)));
    }
    for (kind, v, choices) in cons {
        s += &format!("\t(constraint {}", kind.as_str());
        for (head, val) in [("min", v.min), ("opt", v.opt), ("max", v.max)] {
            if let Some(n) = val {
                s += &format!(" ({head} {})", value_text(kind, n));
            }
        }
        if !choices.is_empty() {
            if **kind == RuleKind::ZoneConnection && choices.len() == 1 {
                s += &format!(" {}", choices[0]);
            } else if matches!(&**kind, RuleKind::Other(k) if k == "assertion") && choices.len() == 1 {
                s += &format!(" {}", quote(&choices[0]));
            } else if matches!(&**kind, RuleKind::Other(k) if k == "disallow") {
                s += &format!(" {}", choices.join(" "));
            } else {
                s += &format!(" (allowed {})", choices.join(" "));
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

/// A constraint value as `.kicad_dru` writes it: a delay in picoseconds, a length in millimetres
/// (exact to the nanometre).
fn value_text(kind: &RuleKind, n: Nm) -> String {
    match value_unit(kind) {
        ValueUnit::Picoseconds => format!("{n}ps"),
        ValueUnit::Ratio => format!("{}%", n as f64 / 10_000.0),
        ValueUnit::Count => format!("{n}"),
        ValueUnit::Angle => format!("{}", n as f64 / 1000.0),
        ValueUnit::Length | ValueUnit::Words => mm_text(n),
    }
}

/// A length as `.kicad_dru` writes it: millimetres, exact to the nanometre.
pub fn mm_text(n: Nm) -> String {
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
        Expr::Bool(b) => b.to_string(),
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

/// Updates the `(severity ...)` clause of custom rule `name` in place, preserving comments,
/// formatting, and other rules. Returns `None` if no rule named `name` is found.
pub fn set_rule_severity_in_place(src: &str, name: &str, severity: Severity) -> Option<String> {
    let sev_str = match severity {
        Severity::Ignore => "ignore",
        Severity::Warning => "warning",
        Severity::Error => "error",
    };
    let spans = rule_spans(src);
    let mut matches = Vec::new();
    for (start, end) in spans {
        let Ok(expr) = ticad_sexpr::parse(&blank_comments(&src[start..end])) else {
            continue;
        };
        if expr.arg(0).and_then(|a| a.as_str()) == Some(name) {
            matches.push((start, end));
        }
    }
    if matches.is_empty() {
        return None;
    }

    let mut out = String::with_capacity(src.len() + 32);
    let mut cursor = 0;
    for (start, end) in matches {
        out.push_str(&src[cursor..start]);
        let block = &src[start..end];
        if let Some((s0, s1)) = find_severity_clause(block) {
            out.push_str(&block[..s0]);
            out.push_str(&format!("(severity {sev_str})"));
            out.push_str(&block[s1..]);
        } else {
            let close = block.rfind(')').unwrap_or(block.len());
            if block[..close].contains('\n') {
                let line_start = block[..close].rfind('\n').map_or(0, |p| p + 1);
                if block[line_start..close].trim().is_empty() {
                    out.push_str(&block[..line_start]);
                    out.push_str(&format!("\t(severity {sev_str})\n"));
                    out.push_str(&block[line_start..]);
                } else {
                    out.push_str(&block[..close]);
                    out.push_str(&format!("\n\t(severity {sev_str})\n"));
                    out.push_str(&block[close..]);
                }
            } else {
                out.push_str(&block[..close]);
                out.push_str(&format!(" (severity {sev_str})"));
                out.push_str(&block[close..]);
            }
        }
        cursor = end;
    }
    out.push_str(&src[cursor..]);
    Some(out)
}

/// Finds the byte range `(start, end)` of the first `(severity ...)` child form inside a `(rule ...)` block.
fn find_severity_clause(block: &str) -> Option<(usize, usize)> {
    let b = block.as_bytes();
    let (mut depth, mut start, mut is_sev, mut i) = (0usize, 0usize, false, 0usize);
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
                if depth == 1 {
                    start = i;
                    let t = block[i + 1..].trim_start();
                    is_sev = t
                        .strip_prefix("severity")
                        .is_some_and(|r| r.is_empty() || r.starts_with(char::is_whitespace) || r.starts_with(')'));
                }
                depth += 1;
            }
            b')' => {
                if depth == 2 && is_sev {
                    return Some((start, i + 1));
                }
                depth = depth.saturating_sub(1);
            }
            _ => {}
        }
        i += 1;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::{parse_rules, write_rules};
    use crate::model::{RuleKind, RuleSet};

    #[test]
    fn track_angle_parses_and_writes_degrees() {
        let src = "(version 1)\n\n(rule \"angle_limits\"\n\t(constraint track_angle (min 45deg) (max 135.5))\n)\n";
        let rules = parse_rules(src);
        assert_eq!(rules.len(), 1);
        assert_eq!(rules[0].kind, RuleKind::Other("track_angle".into()));
        assert_eq!(rules[0].values.0[0].1.min, Some(45_000));
        assert_eq!(rules[0].values.0[0].1.max, Some(135_500));

        let rs = RuleSet(rules, Default::default());
        let written = write_rules(&rs);
        assert!(written.contains("(constraint track_angle (min 45) (max 135.5))"), "got:\n{written}");
        assert_eq!(parse_rules(&written), rs.0);
    }

    #[test]
    fn bend_track_angle_parses_and_writes_degrees() {
        let src = "(version 1)\n\n(rule \"bend_angle\"\n\t(constraint bend_track_angle (min 40deg) (max 120))\n)\n";
        let rules = parse_rules(src);
        assert_eq!(rules.len(), 1);
        assert_eq!(rules[0].kind, RuleKind::Other("bend_track_angle".into()));
        assert_eq!(rules[0].values.0[0].1.min, Some(40_000));
        assert_eq!(rules[0].values.0[0].1.max, Some(120_000));

        let rs = RuleSet(rules, Default::default());
        let written = write_rules(&rs);
        assert!(written.contains("(constraint bend_track_angle (min 40) (max 120))"), "got:\n{written}");
        assert_eq!(parse_rules(&written), rs.0);
    }
}
