//! The tl text and parser for registry commands: `quote`, `format_line` (the canonical line
//! of an invocation, which the registry titles its history entry with), `usage`, `strip_comment`,
//! and `parse_line`. `ticad-dsl` re-exports these.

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
    format_line_with_command_name(spec, &spec.id, params)
}

/// Like [`format_line`], but uses the command's `tl_short` form when one is declared.
/// Returns `Ok(None)` if the command has no short form.
pub fn format_line_short(reg: &Registry, id: &str, params: &Params) -> Result<Option<String>, String> {
    let spec = reg.get(id).ok_or_else(|| format!("unknown command '{id}'"))?;
    let Some(short) = &spec.tl_short else {
        return Ok(None);
    };
    format_line_with_command_name(spec, short, params).map(Some)
}

fn format_line_with_command_name(
    spec: &CommandSpec,
    cmd_name: &str,
    params: &Params,
) -> Result<String, String> {
    if let Some(n) = params.0.keys().find(|n| !spec.params.iter().any(|p| &p.name == *n)) {
        return Err(format!("{}: unknown parameter '{n}'; usage: {}", spec.id, usage(spec)));
    }
    let mut line = cmd_name.to_owned();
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

/// A line without its `#` comment; a `#` inside double quotes does not start one.
pub fn strip_comment(line: &str) -> &str {
    let (mut inq, mut esc) = (false, false);
    for (i, c) in line.char_indices() {
        match c {
            _ if esc => esc = false,
            '\\' if inq => esc = true,
            '"' => inq = !inq,
            '#' if !inq => return &line[..i],
            _ => {}
        }
    }
    line
}

fn tokenize(line: &str) -> Result<Vec<(String, Option<usize>)>, String> {
    let mut out = Vec::new();
    let mut chars = line.chars().peekable();
    while let Some(&c) = chars.peek() {
        if c.is_whitespace() {
            chars.next();
            continue;
        }
        let (mut tok, mut quoted) = (String::new(), None);
        while let Some(&c) = chars.peek() {
            if c.is_whitespace() {
                break;
            }
            chars.next();
            if c == '"' {
                quoted.get_or_insert(tok.len());
                loop {
                    match chars.next() {
                        None => return Err("unterminated quote".into()),
                        Some('"') => break,
                        Some('\\') => tok.push(chars.next().ok_or("unterminated quote")?),
                        Some(c) => tok.push(c),
                    }
                }
            } else {
                tok.push(c);
            }
        }
        out.push((tok, quoted));
    }
    Ok(out)
}

/// Parse a registry command line into its canonical ID and text-valued parameters.
/// Returns `Ok(None)` when the line is empty or the first word is not a registry ID or alias.
pub fn parse_line(reg: &Registry, line: &str) -> Result<Option<(String, Params)>, String> {
    let line = strip_comment(line);
    let toks = tokenize(line)?;
    let Some((first, _)) = toks.first() else { return Ok(None) };
    let Some(spec) = reg.get(first) else { return Ok(None) };
    let mut params = Params::new();
    let mut next = 0;
    let mut named_seen = false;
    let rest_at = spec.params.iter().position(|p| p.rest);
    let mut rest_words: Vec<String> = Vec::new();
    for (tok, quote_at) in &toks[1..] {
        let named = tok.split_once('=').filter(|(n, _)| n.len() < quote_at.unwrap_or(usize::MAX));
        if let Some(ri) = rest_at {
            let unknown = named.is_some_and(|(n, _)| !spec.params.iter().any(|p| p.name == n));
            if unknown || (named.is_none() && next >= ri) {
                rest_words.push(tok.clone());
                continue;
            }
        }
        let (p, val) = match named {
            Some((n, v)) => {
                named_seen = true;
                let p = spec
                    .params
                    .iter()
                    .find(|p| p.name == n)
                    .ok_or_else(|| format!("{}: unknown parameter '{n}'; usage: {}", spec.id, usage(spec)))?;
                (p, v)
            }
            None => {
                if named_seen {
                    return Err(format!("{}: positional value '{tok}' after a name=value; usage: {}", spec.id, usage(spec)));
                }
                let p = spec
                    .params
                    .get(next)
                    .ok_or_else(|| format!("{}: too many values; usage: {}", spec.id, usage(spec)))?;
                next += 1;
                (p, tok.as_str())
            }
        };
        if params.get(&p.name).is_some() {
            return Err(format!("{}: parameter '{}' given twice; usage: {}", spec.id, p.name, usage(spec)));
        }
        params = params.text(&p.name, val);
    }
    if let Some(ri) = rest_at {
        let name = &spec.params[ri].name;
        if !rest_words.is_empty() {
            if params.get(name).is_some() {
                return Err(format!("{}: parameter '{name}' given twice; usage: {}", spec.id, usage(spec)));
            }
            params = params.text(name, &rest_words.join(" "));
        }
    }
    Ok(Some((spec.id.clone(), params)))
}
