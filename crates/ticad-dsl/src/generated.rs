//! tl lines for registry commands, generated from the `CommandSpec`s (no per-command parser).
//!
//! `<id-or-alias> v1 v2 name=v3 ...`: positional values follow the declared parameter order, then
//! `name=value` pairs in any order. Values with spaces, quotes, `#` or `=` are double-quoted; a
//! quoted token is always a value, never a `name=value` pair. [`quote`] is the one place that
//! decides this, for printing; the tokenizer reads it back.

pub use ticad_edit::tl::{format_line, parse_line, quote, strip_comment, usage};
use ticad_edit::Registry;
use crate::Tl;
use ticad_engine::Reply;

/// Every name of the word a line starts with: the word itself, the ID of the registry command it
/// runs, that command's aliases and tl short form, and the tl short forms that run it. A word
/// that is neither a registry name nor a short form gives just itself.
pub fn names<X: Tl + ?Sized>(e: &mut X, word: &str) -> Vec<String> {
    let id = crate::short::find(word).map_or(word, |s| s.id).to_owned();
    let Some(d) = e.tl_registry() else { return vec![word.to_owned()] };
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
pub fn exec<X: Tl + ?Sized>(e: &mut X, line: &str) -> Option<Reply> {
    // Short forms and long names both run through the registry.
    let d = e.tl_registry()?;
    let reg = d.as_any().downcast_ref::<Registry>()?;
    match parse_line(reg, line) {
        Ok(None) => None,
        Ok(Some((id, params))) => Some(e.tl_invoke(&id, params)),
        Err(m) => Some(Reply::error(m)),
    }
}
