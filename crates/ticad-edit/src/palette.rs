//! Command palette search: fuzzy matching of typed text against the registry, ranked
//! deterministically (score, then command ID), each match carrying what the palette shows.

use crate::registry::{CommandSpec, Registry};
use ticad_engine::command::Params;
use ticad_engine::{Engine, Reply};

/// Pre-lowercased command text and character bitmasks built once at registration.
pub(crate) struct PaletteEntry {
    title: String,
    id: String,
    description: String,
    menu: String,
    keywords: Vec<(String, u64)>,
    title_mask: u64,
    id_mask: u64,
    desc_mask: u64,
    menu_mask: u64,
    all_mask: u64,
}

impl PaletteEntry {
    pub(crate) fn new(spec: &CommandSpec) -> Self {
        let title = spec.title.to_lowercase();
        let id = spec.id.to_lowercase();
        let description = spec.description.to_lowercase();
        let menu = spec.menu.as_deref().unwrap_or("").to_lowercase();
        let title_mask = char_mask(&title);
        let id_mask = char_mask(&id);
        let desc_mask = char_mask(&description);
        let menu_mask = char_mask(&menu);
        let mut all_mask = title_mask | id_mask | desc_mask | menu_mask;
        let keywords = spec
            .keywords
            .iter()
            .map(|k| {
                let low = k.to_lowercase();
                let m = char_mask(&low);
                all_mask |= m;
                (low, m)
            })
            .collect();
        Self {
            title,
            id,
            description,
            menu,
            keywords,
            title_mask,
            id_mask,
            desc_mask,
            menu_mask,
            all_mask,
        }
    }
}

/// Bitmask of ASCII alphanumeric characters present in a lowercased string.
fn char_mask(s: &str) -> u64 {
    let mut mask = 0u64;
    for b in s.bytes() {
        let bit = match b {
            b'a'..=b'z' => b - b'a',
            b'0'..=b'9' => 26 + (b - b'0'),
            _ => continue,
        };
        mask |= 1u64 << bit;
    }
    mask
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Match {
    pub id: String,
    pub title: String,
    /// The current (first) key binding, if any.
    pub binding: Option<String>,
    pub enabled: bool,
    /// Why the command cannot run now; `Some` exactly when `enabled` is false.
    pub disabled_reason: Option<String>,
    pub score: u32,
}

/// Edit distance of two words, or `None` when it exceeds `max` (also for words over 32 bytes).
fn edit_distance(a: &str, b: &str, max: usize) -> Option<usize> {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    if a.len().abs_diff(b.len()) > max || b.len() > 32 {
        return None;
    }
    let mut prev = [0u8; 33];
    let mut cur = [0u8; 33];
    for (j, p) in prev.iter_mut().enumerate().take(b.len() + 1) {
        *p = j as u8;
    }
    for i in 1..=a.len() {
        cur[0] = i as u8;
        for j in 1..=b.len() {
            cur[j] = (prev[j] + 1)
                .min(cur[j - 1] + 1)
                .min(prev[j - 1] + u8::from(a[i - 1] != b[j - 1]));
        }
        std::mem::swap(&mut prev, &mut cur);
    }
    let dist = prev[b.len()] as usize;
    (dist <= max).then_some(dist)
}

fn is_subsequence(q: &str, s: &str) -> bool {
    if q.is_ascii() && s.is_ascii() {
        let mut sb = s.as_bytes();
        for &qb in q.as_bytes() {
            let Some(pos) = sb.iter().position(|&b| b == qb) else {
                return false;
            };
            sb = &sb[pos + 1..];
        }
        return true;
    }
    let mut it = s.chars();
    q.chars().all(|c| it.any(|d| d == c))
}

fn words(s: &str) -> impl Iterator<Item = &str> {
    s.split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
}

/// How well one query word matches one lowercase field; 0 = not at all.
fn word_score(q: &str, qlen: usize, q_mask: u64, field: &str, field_mask: u64, typo: bool) -> u32 {
    let max_edits = if typo && qlen >= 4 {
        (qlen / 4).min(2)
    } else {
        0
    };
    if (q_mask & !field_mask).count_ones() > max_edits as u32 {
        return 0;
    }
    let mut best = 0;
    if field.is_ascii() && q.is_ascii() {
        let fb = field.as_bytes();
        let mut i = 0;
        while i < fb.len() {
            while i < fb.len() && !fb[i].is_ascii_alphanumeric() {
                i += 1;
            }
            let start = i;
            while i < fb.len() && fb[i].is_ascii_alphanumeric() {
                i += 1;
            }
            if start < i {
                let w = &field[start..i];
                if w == q {
                    return 100;
                } else if w.starts_with(q) {
                    best = best.max(80);
                } else if best < 25 && max_edits > 0 && edit_distance(q, w, max_edits).is_some() {
                    best = 25;
                }
            }
        }
    } else {
        for w in words(field) {
            if w == q {
                return 100;
            } else if w.starts_with(q) {
                best = best.max(80);
            } else if best < 25 && max_edits > 0 && edit_distance(q, w, max_edits).is_some() {
                best = 25;
            }
        }
    }
    if best < 60 && field.contains(q) {
        best = 60;
    }
    // Letters scattered through the field are weaker evidence than a one-typo whole word (25),
    // so a subsequence scores below it.
    if best == 0 && qlen >= 2 && is_subsequence(q, field) {
        best = 20;
    }
    best
}

fn search_entries<'a>(
    registry: &'a Registry,
    text: &str,
) -> Vec<(&'a CommandSpec, Option<&'a crate::registry::Enabled>, u32)> {
    let lower = text.to_lowercase();
    let query: Vec<(&str, usize, u64, u32)> = lower
        .split_whitespace()
        .map(|q| {
            let qlen = q.chars().count();
            let max_edits = if qlen >= 4 {
                (qlen / 4).min(2) as u32
            } else {
                0
            };
            (q, qlen, char_mask(q), max_edits)
        })
        .collect();
    let mut out = Vec::new();
    for (spec, entry, enabled_fn) in registry.palette_entries() {
        let mut score = 0;
        if !query.is_empty() {
            if query.iter().any(|&(_, _, q_mask, max_edits)| {
                (q_mask & !entry.all_mask).count_ones() > max_edits
            }) {
                continue;
            }
            let mut ok = true;
            for &(q, qlen, q_mask, _) in &query {
                let kw = entry
                    .keywords
                    .iter()
                    .map(|(k, km)| word_score(q, qlen, q_mask, k, *km, true))
                    .max()
                    .unwrap_or(0);
                let s = (4 * word_score(q, qlen, q_mask, &entry.title, entry.title_mask, true))
                    .max(3 * kw)
                    .max(2 * word_score(q, qlen, q_mask, &entry.id, entry.id_mask, false))
                    .max(2 * word_score(q, qlen, q_mask, &entry.menu, entry.menu_mask, false))
                    .max(word_score(
                        q,
                        qlen,
                        q_mask,
                        &entry.description,
                        entry.desc_mask,
                        false,
                    ));
                if s == 0 {
                    ok = false;
                    break;
                }
                score += s;
            }
            if !ok {
                continue;
            }
        }
        out.push((spec, enabled_fn, score));
    }
    out
}

/// Search the whole registry without touching `Engine`, returning matching specs and scores.
pub fn search_specs<'a>(registry: &'a Registry, text: &str) -> Vec<(&'a CommandSpec, u32)> {
    search_entries(registry, text)
        .into_iter()
        .map(|(spec, _, score)| (spec, score))
        .collect()
}

/// Search the whole registry. Empty text lists every command by ID. All words of the text must
/// match; higher score first, ties broken by ID.
pub fn search(registry: &Registry, text: &str, engine: &Engine) -> Vec<Match> {
    let mut out: Vec<Match> = search_entries(registry, text)
        .into_iter()
        .map(|(spec, enabled_fn, score)| {
            let state = crate::registry::read_only_block(spec, engine).and_then(|()| enabled_fn.map_or(Ok(()), |f| f(engine)));
            Match {
                id: spec.id.clone(),
                title: spec.title.clone(),
                binding: spec.bindings.first().cloned(),
                enabled: state.is_ok(),
                disabled_reason: state.err(),
                score,
            }
        })
        .collect();
    out.sort_by(|a, b| b.score.cmp(&a.score).then_with(|| a.id.cmp(&b.id)));
    out
}

/// Invoke the command of a match. A disabled command replies with its reason.
pub fn run(registry: &Registry, engine: &mut Engine, m: &Match, params: Params) -> Reply {
    registry.invoke(engine, &m.id, params)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ref_word_score(q: &str, field: &str, typo: bool) -> u32 {
        let qlen = q.chars().count();
        let mut best = 0;
        for w in words(field) {
            let s = if w == q {
                100
            } else if w.starts_with(q) {
                80
            } else if typo && qlen >= 4 && edit_distance(q, w, (qlen / 4).min(2)).is_some() {
                25
            } else {
                0
            };
            best = best.max(s);
        }
        if best < 60 && field.contains(q) {
            best = 60;
        }
        if best == 0 && qlen >= 2 && is_subsequence(q, field) {
            best = 20;
        }
        best
    }

    #[test]
    fn word_score_matches_reference_for_ascii_and_unicode() {
        let fields = [
            "do thing number 42 to the board",
            "nudge-footprint_v2",
            "café naïve über",
            "",
            "alpha",
        ];
        let queries = [
            "do", "thng", "bord", "42", "nud", "fp", "café", "ü", "zzzz", "a",
        ];
        for field in fields {
            let fmask = char_mask(field);
            for q in queries {
                let qlen = q.chars().count();
                let qmask = char_mask(q);
                for typo in [false, true] {
                    assert_eq!(
                        word_score(q, qlen, qmask, field, fmask, typo),
                        ref_word_score(q, field, typo),
                        "mismatch for q={q:?} field={field:?} typo={typo}"
                    );
                }
            }
        }
    }
}
