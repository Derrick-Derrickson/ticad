//! The tl text of a registry command: `quote` and `format_line` (the canonical line of an
//! invocation, which the registry titles its history entry with) and `usage`. The tl parser and
//! tokenizer live in `ticad-dsl`.

use crate::params::ParamSpec;
use crate::registry::{CommandSpec, Registry};
use ticad_engine::command::{Params, Value};

/// A value as it is written in tl: bare when that reads back as the same single token.
pub fn quote(s: &str) -> String {
    let bare = !s.is_empty() && !s.chars().any(|c| c.is_whitespace() || matches!(c, '"' | '\\' | '#' | '='));
    if bare {
        return s.to_string();
    }
    let mut o = String::from('"');
    for c in s.chars() {
        if matches!(c, '"' | '\\') {
            o.push('\\');
        }
        o.push(c);
    }
    o.push('"');
    o
}

fn type_label(p: &ParamSpec) -> String {
    match &p.unit {
        Some(u) => format!("{}({u})", p.ty.name()),
        None => p.ty.name().to_string(),
    }
}

fn value_text(v: &Value) -> String {
    match v {
        Value::Text(s) => s.clone(),
        Value::Int(i) => i.to_string(),
        Value::Num(n) | Value::Angle(n) => n.to_string(),
        Value::Bool(b) => b.to_string(),
        Value::Length(nm) => ticad_model::units::fmt_mm(*nm),
    }
}

/// One-line usage of a command: `id <req:type> [opt:type=default]`.
pub fn usage(spec: &CommandSpec) -> String {
    let mut s = spec.id.clone();
    for p in &spec.params {
        match &p.default {
            None if p.keep => s.push_str(&format!(" [{}:{}]", p.name, type_label(p))),
            Some(d) if p.rest => s.push_str(&format!(" [{}:{}...={}]", p.name, type_label(p), quote(&value_text(d)))),
            None if p.rest => s.push_str(&format!(" <{}:{}...>", p.name, type_label(p))),
            None => s.push_str(&format!(" <{}:{}>", p.name, type_label(p))),
            Some(d) => s.push_str(&format!(" [{}:{}={}]", p.name, type_label(p), quote(&value_text(d)))),
        }
    }
    s
}

/// The canonical tl line of an invocation: parameters positional in declared order while none is
/// skipped, `name=value` after the first skipped one. Used for the console echo.
pub fn format_line(reg: &Registry, id: &str, params: &Params) -> Result<String, String> {
    let spec = reg.get(id).ok_or_else(|| format!("unknown command '{id}'"))?;
    if let Some(n) = params.0.keys().find(|n| !spec.params.iter().any(|p| &p.name == *n)) {
        return Err(format!("{}: unknown parameter '{n}'; usage: {}", spec.id, usage(spec)));
    }
    let mut line = spec.id.clone();
    let mut positional = true;
    for p in &spec.params {
        match params.get(&p.name) {
            Some(v) if positional => line.push_str(&format!(" {}", quote(&value_text(v)))),
            Some(v) => line.push_str(&format!(" {}={}", p.name, quote(&value_text(v)))),
            None => positional = false,
        }
        // Trailing words swallow every later positional value, so what follows a rest parameter is named.
        if p.rest {
            positional = false;
        }
    }
    Ok(line)
}
