//! Command palette search: fuzzy matching of typed text against the registry, ranked
//! deterministically (score, then command ID), each match carrying what the palette shows.

use crate::registry::Registry;
use ticad_engine::command::Params;
use ticad_engine::{Engine, Reply};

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
    let mut prev = [0usize; 33];
    let mut cur = [0usize; 33];
    for (j, p) in prev.iter_mut().enumerate().take(b.len() + 1) {
        *p = j;
    }
    for i in 1..=a.len() {
        cur[0] = i;
        for j in 1..=b.len() {
            cur[j] = (prev[j] + 1).min(cur[j - 1] + 1).min(prev[j - 1] + usize::from(a[i - 1] != b[j - 1]));
        }
        std::mem::swap(&mut prev, &mut cur);
    }
    Some(prev[b.len()]).filter(|d| *d <= max)
}

fn is_subsequence(q: &str, s: &str) -> bool {
    let mut it = s.chars();
    q.chars().all(|c| it.any(|d| d == c))
}

fn words(s: &str) -> impl Iterator<Item = &str> {
    s.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty())
}

/// How well one query word matches one lowercase field; 0 = not at all.
fn word_score(q: &str, field: &str, typo: bool) -> u32 {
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
        best = 30;
    }
    best
}

/// Search the whole registry. Empty text lists every command by ID. All words of the text must
/// match; higher score first, ties broken by ID.
pub fn search(registry: &Registry, text: &str, engine: &Engine) -> Vec<Match> {
    let lower = text.to_lowercase();
    let query: Vec<&str> = lower.split_whitespace().collect();
    let mut out = Vec::new();
    for spec in registry.iter() {
        let mut score = 0;
        if !query.is_empty() {
            let title = spec.title.to_lowercase();
            let id = spec.id.to_lowercase();
            let desc = spec.description.to_lowercase();
            let kws: Vec<String> = spec.keywords.iter().map(|k| k.to_lowercase()).collect();
            let mut ok = true;
            for q in &query {
                let kw = kws.iter().map(|k| word_score(q, k, true)).max().unwrap_or(0);
                let s = (4 * word_score(q, &title, true)).max(3 * kw).max(2 * word_score(q, &id, false)).max(word_score(q, &desc, false));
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
        let state = registry.enabled(&spec.id, engine);
        out.push(Match {
            id: spec.id.clone(),
            title: spec.title.clone(),
            binding: spec.bindings.first().cloned(),
            enabled: state.is_ok(),
            disabled_reason: state.err(),
            score,
        });
    }
    out.sort_by(|a, b| b.score.cmp(&a.score).then_with(|| a.id.cmp(&b.id)));
    out
}

/// Invoke the command of a match. A disabled command replies with its reason.
pub fn run(registry: &Registry, engine: &mut Engine, m: &Match, params: Params) -> Reply {
    registry.invoke(engine, &m.id, params)
}
