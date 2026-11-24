//! Registry lint rules (REQ_UI_236, UIG-063, UIG-064), shared by the registry test and the
//! per-family completeness tests.

use crate::{ParamType, Registry};

/// Every problem found in the registry, one line each. The `<group>.<action>` shape of an ID is
/// guaranteed by `Registry::register` and so is not re-checked here.
///
/// A description must be one sentence ending in a full stop. The check is a heuristic: an inner
/// ". " followed by an uppercase letter counts as a second sentence, so abbreviations such as
/// "e.g. the" are fine.
pub fn lint(r: &Registry) -> Vec<String> {
    let mut out = Vec::new();
    for s in r.iter() {
        let id = &s.id;
        if s.title.trim().is_empty() {
            out.push(format!("{id}: no title"));
        }
        let d = s.description.trim();
        if d.is_empty() || !d.ends_with('.') || second_sentence(d.trim_end_matches('.')) {
            out.push(format!("{id}: description must be one sentence ending in a full stop"));
        }
        if s.keywords.is_empty() || s.keywords.iter().any(|k| k.trim().is_empty()) {
            out.push(format!("{id}: no keywords"));
        }
        if s.menu.as_deref().map_or(true, |m| m.trim().is_empty()) {
            out.push(format!("{id}: no menu location"));
        }
        if s.example.as_deref().map_or(true, |m| m.trim().is_empty()) {
            out.push(format!("{id}: no example"));
        }
        for p in &s.params {
            if matches!(p.ty, ParamType::Length | ParamType::Angle) && p.unit.as_deref().map_or(true, str::is_empty) {
                out.push(format!("{id}: parameter '{}' is a {} without a unit", p.name, p.ty.name()));
            }
        }
    }
    out
}

/// A sentence stop (". ", "? " or "! ") followed by an uppercase letter.
fn second_sentence(d: &str) -> bool {
    let b = d.as_bytes();
    (0..b.len().saturating_sub(2))
        .any(|i| matches!(b[i], b'.' | b'?' | b'!') && b[i + 1] == b' ' && b[i + 2].is_ascii_uppercase())
}

/// IDs in `released` that neither exist in the registry nor are an alias.
pub fn missing(r: &Registry, released: &[String]) -> Vec<String> {
    released.iter().filter(|id| r.get(id).is_none()).cloned().collect()
}
