//! Rules file (`.kicad_dru`) parser.

use crate::model::{LayerSel, MinOptMax, Rule, Severity};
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
    // A rules file is a sequence of top-level lists; wrap to parse as one expression.
    let Ok(root) = ticad_sexpr::parse(&format!("(rules {src})")) else { return Vec::new() };
    let mut out = Vec::new();
    for r in root.children("rule") {
        let name = r.arg(0).and_then(|a| a.as_str()).unwrap_or("").to_owned();
        let layer = match r.child_str("layer") {
            None => LayerSel::Any,
            Some("outer") => LayerSel::Outer,
            Some("inner") => LayerSel::Inner,
            Some(l) => LayerId::from_name(l).map_or(LayerSel::Any, LayerSel::One),
        };
        let condition = r.child_str("condition").and_then(|c| Expr::parse(c).ok());
        let mut constraints = Vec::new();
        for c in r.children("constraint") {
            let kind = c.arg(0).and_then(|a| a.as_str()).unwrap_or("").to_owned();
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
            constraints.push((kind, v));
        }
        let severity = match r.child_str("severity") {
            Some("ignore") => Severity::Ignore,
            Some("warning") => Severity::Warning,
            _ => Severity::Error,
        };
        let priority = out.len();
        out.push(Rule { name, layer, severity, enabled: true, priority, condition, constraints });
    }
    out
}

// ------------------------------------------------------------------ expressions

