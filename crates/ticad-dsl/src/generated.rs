//! tl lines for registry commands, generated from the `CommandSpec`s (no per-command parser).
//!
//! `<id-or-alias> v1 v2 name=v3 ...`: positional values follow the declared parameter order, then
//! `name=value` pairs in any order. Values with spaces, quotes, `#` or `=` are double-quoted; a
//! quoted token is always a value, never a `name=value` pair. [`quote`] is the one place that
//! decides this, for printing; the tokenizer reads it back.

pub use ticad_edit::tl::{format_line, quote, usage};
use ticad_edit::Registry;
use ticad_engine::command::Params;
use ticad_engine::{Engine, Reply};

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

/// Split a line into (text, quote_at) tokens, `quote_at` being the byte offset in `text` where the
/// first quoted part starts. A `name=` prefix is only an `=` before that offset, so a token that
/// begins with a quote is a pure value while `name="v"` is a pair.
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

/// Parse a registry command line into its canonical ID and text-valued parameters (typed later
/// by the registry). `Ok(None)` when the first word is not a registry ID or alias.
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
        // Trailing-words parameter: a word naming no declared parameter, or a positional value once
        // the positions before it are filled, joins it.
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
                let p = spec.params.iter().find(|p| p.name == n).ok_or_else(|| format!("{}: unknown parameter '{n}'; usage: {}", spec.id, usage(spec)))?;
                (p, v)
            }
            None => {
                if named_seen {
                    return Err(format!("{}: positional value '{tok}' after a name=value; usage: {}", spec.id, usage(spec)));
                }
                let p = spec.params.get(next).ok_or_else(|| format!("{}: too many values; usage: {}", spec.id, usage(spec)))?;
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

/// Every name of the word a line starts with: the word itself, the ID of the registry command it
/// runs, that command's aliases and tl short form, and the tl short forms that run it. A word
/// that is neither a registry name nor a short form gives just itself.
pub fn names(e: &mut Engine, word: &str) -> Vec<String> {
    let id = crate::short::find(word).map_or(word, |s| s.id).to_owned();
    if e.dispatcher().is_none() {
        e.set_dispatch(std::sync::Arc::new(ticad_edit::commands::registry()));
    }
    let Some(d) = e.dispatcher() else { return vec![word.to_owned()] };
    let Some(reg) = d.as_any().downcast_ref::<Registry>() else { return vec![word.to_owned()] };
    let mut out = vec![word.to_owned()];
    if let Some(spec) = reg.get(&id) {
        out.push(spec.id.clone());
        out.extend(spec.aliases.iter().cloned());
        out.extend(spec.tl_short.iter().cloned());
        out.extend(crate::short::SHORT_FORMS.iter().filter(|s| s.id == spec.id).map(|s| s.word.to_owned()));
    }
    out
}

/// The fall-through from `exec_line`: run `line` as a registry command when its first word is
/// one. `None` means it is not, and the caller carries on with its own diagnosis.
pub fn exec(e: &mut Engine, line: &str) -> Option<Reply> {
    // Short forms and long names both run through the registry; a front end that did not install
    // one gets the standard registry the first time tl needs it.
    if e.dispatcher().is_none() {
        e.set_dispatch(std::sync::Arc::new(ticad_edit::commands::registry()));
    }
    let d = e.dispatcher()?;
    let reg = d.as_any().downcast_ref::<Registry>()?;
    match parse_line(reg, line) {
        Ok(None) => None,
        Ok(Some((id, params))) => Some(e.invoke(&id, params)),
        Err(m) => Some(Reply::error(m)),
    }
}
