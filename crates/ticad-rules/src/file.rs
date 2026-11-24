//! Rules file (`.kicad_dru`) parser.

use crate::model::{LayerSel, LayerValues, MinOptMax, Rule, RuleKind, Severity};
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
                let val = x.arg(0).and_then(|a| a.as_str()).and_then(parse_len);
                match x.head() {
                    Some("min") => v.min = val,
                    Some("opt") => v.opt = val,
                    Some("max") => v.max = val,
                    // `(allowed top bottom)` and `(allowed 0 90)`: words, kept as written.
                    Some("allowed") => choices.extend(x.args().iter().filter_map(|w| w.as_str().map(str::to_owned))),
                    _ => {}
                }
            }
            kinds.push((kind, v, choices));
        }
        for (kind, v, choices) in kinds {
            out.push(Rule { name: name.clone(), kind, condition: condition.clone(), values: LayerValues(vec![(layer.clone(), v)]), choices, severity, enabled: true, priority });
        }
    }
    (out, errors)
}

// ------------------------------------------------------------------ expressions

