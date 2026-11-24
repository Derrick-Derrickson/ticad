//! Rules file (`.kicad_dru`) parser.

use crate::model::{LayerSel, LayerValues, MinOptMax, Rule, RuleKind, RuleSet, Severity};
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

pub fn parse_rules(src: &str) -> Vec<Rule> {
    parse_rules_checked(src).0
}

/// The rules of a file, and one message per rule that was dropped (its name and the reason).
pub fn parse_rules_checked(src: &str) -> (Vec<Rule>, Vec<String>) {
    let mut errors = Vec::new();
    // A rules file is a sequence of top-level lists; wrap to parse as one expression.
    let Ok(root) = ticad_sexpr::parse(&format!("(rules {src})")) else { return (Vec::new(), errors) };
    let mut out = Vec::new();
    for r in root.children("rule") {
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
                    continue;
                }
            },
        };
        // `(enabled no)` keeps the rule in the file but out of resolution.
        let enabled = r.child_str("enabled") != Some("no");
        let severity = match r.child_str("severity") {
            Some("ignore") => Severity::Ignore,
            Some("warning") => Severity::Warning,
            _ => Severity::Error,
        };
        // The position of the rule in the file; its constraints share it.
        let priority = out.len();
        let mut kinds: Vec<(RuleKind, MinOptMax, Vec<String>)> = Vec::new();
        for c in r.children("constraint") {
            let kind: RuleKind = c.arg(0).and_then(|a| a.as_str()).unwrap_or("").parse().unwrap();
            let mut v = MinOptMax::default();
            let mut choices = Vec::new();
            for x in c.args().iter().skip(1) {
                let text = x.arg(0).and_then(|a| a.as_str());
                // Delay is in picoseconds; every other constraint is a length.
                let val = text.and_then(|t| if kind == RuleKind::Delay { parse_ps(t) } else { parse_len(t) });
                match x.head() {
                    Some("min") => v.min = val,
                    Some("opt") => v.opt = val,
                    Some("max") => v.max = val,
                    // `(allowed top bottom)` and `(allowed 0 90)`: words, kept as written.
                    Some("allowed") => choices.extend(x.args().iter().filter_map(|w| w.as_str().map(str::to_owned))),
                    _ => {}
                }
            }
            // A word the constraint cannot use drops only this constraint, and says why.
            if let Some(bad) = bad_choice(&kind, &choices) {
                errors.push(format!("rule \"{name}\" constraint dropped: {bad}"));
                continue;
            }
            kinds.push((kind, v, choices));
        }
        for (kind, v, choices) in kinds {
            out.push(Rule { name: name.clone(), kind, condition: condition.clone(), values: LayerValues(vec![(layer.clone(), v)]), choices, severity, enabled, priority });
        }
    }
    (out, errors)
}

// ------------------------------------------------------------------ expressions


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
        _ => None,
    }
}

// ------------------------------------------------------------------ writer

/// A length in nanometres as exact mm text: `127000` is `0.127mm`, `8000` is `0.008mm`, and a
/// whole number of mm has no fraction (`2mm`). `parse_len` reads every form back to the same value.
pub fn mm_text(n: Nm) -> String {
    let sign = if n < 0 { "-" } else { "" };
    let a = n.unsigned_abs();
    let (whole, frac) = (a / 1_000_000, a % 1_000_000);
    if frac == 0 {
        format!("{sign}{whole}mm")
    } else {
        format!("{sign}{whole}.{}mm", format!("{frac:06}").trim_end_matches('0'))
    }
}

/// A value of `kind` as text: delays in picoseconds, every other constraint in mm (so a
/// dimensionless value stored in the nanometre field, such as an aspect ratio in thousandths,
/// is written with the mm spelling; `parse_len` reads it back to the same stored value).
fn value_text(kind: &RuleKind, n: Nm) -> String {
    if *kind == RuleKind::Delay {
        format!("{n}ps")
    } else {
        mm_text(n)
    }
}

/// A rule name, or a word of a constraint, that the reader can take back as it is.
fn plain_word(s: &str) -> bool {
    !s.is_empty() && !s.contains(['"', '\\', '(', ')']) && !s.chars().any(char::is_whitespace)
}

/// The text of a rule set: one `(rule ...)` form per line, in order. A rule with a layer
/// selector or a constraint with several layer values is written once per value, so the reader
/// gives back the same rules in the same order. A rule with a condition has no text form yet
/// (its expression is not kept as text), and a name or word that the reader cannot take back is
/// refused; both are errors that name the rule.
pub fn write_rules(set: &RuleSet) -> Result<String, String> {
    let mut out = String::new();
    for r in set.0.iter() {
        if r.condition.is_some() {
            return Err(format!("rule \"{}\" has a condition, which cannot be written as text", r.name));
        }
        if r.name.contains(['"', '\\']) {
            return Err(format!("rule name {:?} cannot be written as text", r.name));
        }
        if !r.choices.iter().all(|w| plain_word(w)) {
            return Err(format!("rule \"{}\": a choice cannot be written as text", r.name));
        }
        for (sel, v) in &r.values.0 {
            let mut line = format!("(rule \"{}\"", r.name);
            match sel {
                LayerSel::Any => {}
                LayerSel::Outer => line.push_str(" (layer outer)"),
                LayerSel::Inner => line.push_str(" (layer inner)"),
                LayerSel::One(l) => line.push_str(&format!(" (layer {})", l.name())),
            }
            match r.severity {
                Severity::Error => {}
                Severity::Warning => line.push_str(" (severity warning)"),
                Severity::Ignore => line.push_str(" (severity ignore)"),
            }
            if !r.enabled {
                line.push_str(" (enabled no)");
            }
            line.push_str(&format!(" (constraint {}", r.kind.as_str()));
            if let Some(n) = v.min {
                line.push_str(&format!(" (min {})", value_text(&r.kind, n)));
            }
            if let Some(n) = v.opt {
                line.push_str(&format!(" (opt {})", value_text(&r.kind, n)));
            }
            if let Some(n) = v.max {
                line.push_str(&format!(" (max {})", value_text(&r.kind, n)));
            }
            if !r.choices.is_empty() {
                line.push_str(&format!(" (allowed {})", r.choices.join(" ")));
            }
            line.push_str("))\n");
            out.push_str(&line);
        }
    }
    Ok(out)
}
