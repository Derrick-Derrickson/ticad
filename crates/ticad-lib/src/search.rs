//! Search over library indexes (T3.088, REQ_LIB_073, REQ_LIB_074).
//!
//! [`search`] reads only the indexes: it never opens a footprint file. A pattern is a list of
//! wildcard terms (`*` any run of characters, `?` any one character, case-insensitive) that must
//! each occur in the name, the description or the keywords of a footprint, or one regular
//! expression that must match one of those three. Filters narrow the result by library, pad
//! count and the footprint filter patterns of the schematic symbol. Results are in library and
//! name order.

use crate::index::{FootprintMeta, LibraryIndex};
use ticad_model::netclass::Regex;

/// What to look for in names, descriptions and keywords.
#[derive(Clone, Debug)]
pub enum Pattern {
    /// Wildcard terms, every one of which must occur (matched anywhere in a field, so `res`
    /// finds `R_0603_Resistor` and `*` alone finds everything). No terms matches everything.
    Wildcard(Vec<WildTerm>),
    /// One regular expression, searched for anywhere in a field, ignoring ASCII case.
    Regex(Regex),
}

/// A wildcard term, compiled for matching anywhere in a lower-case field.
#[derive(Clone, Debug)]
pub enum WildTerm {
    /// Only `*`: the literal pieces between the stars, found in order. Uses the standard
    /// substring search, which is the fast path for ordinary words.
    Pieces(Vec<String>),
    /// With `?`: an unanchored glob over the bytes.
    Glob(Vec<u8>),
}

impl WildTerm {
    fn new(term: &str) -> WildTerm {
        let lower = term.to_lowercase();
        if lower.contains('?') {
            let mut g = Vec::with_capacity(lower.len() + 2);
            g.push(b'*');
            g.extend_from_slice(lower.as_bytes());
            g.push(b'*');
            WildTerm::Glob(g)
        } else {
            WildTerm::Pieces(lower.split('*').filter(|p| !p.is_empty()).map(str::to_owned).collect())
        }
    }

    /// Whether the term occurs in `text`, which is in lower case.
    fn matches(&self, text: &str) -> bool {
        match self {
            WildTerm::Pieces(pieces) => {
                let mut rest = text;
                for p in pieces {
                    match rest.find(p.as_str()) {
                        Some(i) => rest = &rest[i + p.len()..],
                        None => return false,
                    }
                }
                true
            }
            WildTerm::Glob(g) => glob(g, text.as_bytes()),
        }
    }
}

impl Pattern {
    /// A wildcard pattern: whitespace separated terms. Never fails.
    pub fn wildcard(text: &str) -> Pattern {
        Pattern::Wildcard(text.split_whitespace().map(WildTerm::new).collect())
    }

    /// A regular expression, or the message saying why `text` is not one.
    pub fn regex(text: &str) -> Result<Pattern, String> {
        Regex::new_ci(text, true).map(Pattern::Regex).map_err(|e| format!("invalid regular expression `{text}`: {e}"))
    }

    fn matches(&self, m: &FootprintMeta) -> bool {
        match self {
            Pattern::Wildcard(terms) => {
                let fields = m.lower_fields();
                terms.iter().all(|t| fields.iter().any(|f| t.matches(f)))
            }
            Pattern::Regex(r) => [m.name.as_str(), m.description.as_str(), m.keywords.as_str()].iter().any(|f| r.is_match(f)),
        }
    }
}

/// Whether `pat` matches the whole of `text`, ignoring ASCII case. `*` matches any run, `?` any
/// one character. Linear in the text for patterns of few stars.
fn glob(pat: &[u8], text: &[u8]) -> bool {
    let (mut p, mut t) = (0, 0);
    // Where the last `*` was, and the text position it currently covers up to.
    let mut star: Option<(usize, usize)> = None;
    let char_len = |t: usize| {
        let mut n = 1;
        while t + n < text.len() && (text[t + n] & 0xC0) == 0x80 {
            n += 1;
        }
        n
    };
    while t < text.len() {
        match pat.get(p) {
            Some(b'*') => {
                star = Some((p, t));
                p += 1;
            }
            Some(b'?') => {
                p += 1;
                t += char_len(t);
            }
            Some(c) if c.eq_ignore_ascii_case(&text[t]) => {
                p += 1;
                t += 1;
            }
            _ => match star {
                Some((sp, st)) => {
                    let next = st + char_len(st);
                    star = Some((sp, next));
                    p = sp + 1;
                    t = next;
                }
                None => return false,
            },
        }
    }
    pat[p..].iter().all(|&c| c == b'*')
}

/// Whether a footprint filter pattern of a symbol matches a footprint: a wildcard over the whole
/// name, or over `library:name` when the pattern names a library; case-insensitive.
fn filter_matches(pat: &str, library: &str, name: &str) -> bool {
    if pat.contains(':') {
        glob(pat.as_bytes(), format!("{library}:{name}").as_bytes())
    } else {
        glob(pat.as_bytes(), name.as_bytes())
    }
}

/// Narrowing of a search; an empty or absent member does not narrow.
#[derive(Clone, Debug, Default)]
pub struct SearchFilters {
    /// Only these libraries (nicknames).
    pub libraries: Vec<String>,
    /// At least this many pads.
    pub min_pads: Option<usize>,
    /// At most this many pads.
    pub max_pads: Option<usize>,
    /// Footprint filter patterns of the schematic symbol (`R_*`, `SOIC*3.9mm*`); a footprint
    /// must match at least one.
    pub footprint_filters: Vec<String>,
}

impl SearchFilters {
    /// Exactly `n` pads.
    pub fn with_pad_count(mut self, n: usize) -> SearchFilters {
        self.min_pads = Some(n);
        self.max_pads = Some(n);
        self
    }

    /// The pad count filter from text: `8`, `4-8`, `4-` (at least 4) or `-8` (at most 8).
    pub fn parse_pads(text: &str) -> Result<(Option<usize>, Option<usize>), String> {
        let bad = || format!("invalid pad count `{text}`: use N, MIN-MAX, MIN- or -MAX");
        let num = |s: &str| s.trim().parse::<usize>().map_err(|_| bad());
        let t = text.trim();
        match t.split_once('-') {
            None => num(t).map(|n| (Some(n), Some(n))),
            Some((a, b)) => {
                let lo = if a.trim().is_empty() { None } else { Some(num(a)?) };
                let hi = if b.trim().is_empty() { None } else { Some(num(b)?) };
                if lo.is_none() && hi.is_none() {
                    return Err(bad());
                }
                if let (Some(l), Some(h)) = (lo, hi)
                    && l > h
                {
                    return Err(format!("invalid pad count `{text}`: minimum is above maximum"));
                }
                Ok((lo, hi))
            }
        }
    }

    fn admits(&self, library: &str, m: &FootprintMeta) -> bool {
        self.min_pads.is_none_or(|n| m.pad_count >= n)
            && self.max_pads.is_none_or(|n| m.pad_count <= n)
            && (self.footprint_filters.is_empty() || self.footprint_filters.iter().any(|f| filter_matches(f, library, &m.name)))
    }
}

/// One footprint found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SearchHit<'a> {
    pub library: &'a str,
    pub meta: &'a FootprintMeta,
}

impl SearchHit<'_> {
    /// The library-qualified identifier, `library:name`.
    pub fn id(&self) -> String {
        format!("{}:{}", self.library, self.meta.name)
    }
}

/// The footprints of `indexes` that match `pattern` and pass `filters`, in library and name
/// order. Entries whose file could not be read are not results.
pub fn search<'a>(indexes: &'a [LibraryIndex], pattern: &Pattern, filters: &SearchFilters) -> Vec<SearchHit<'a>> {
    let mut hits: Vec<SearchHit<'a>> = indexes
        .iter()
        .filter(|ix| filters.libraries.is_empty() || filters.libraries.contains(&ix.library))
        .flat_map(|ix| ix.entries().iter().map(move |m| SearchHit { library: ix.library.as_str(), meta: m }))
        .filter(|h| h.meta.error.is_none() && filters.admits(h.library, h.meta) && pattern.matches(h.meta))
        .collect();
    hits.sort_by(|a, b| (a.library, a.meta.name.as_str()).cmp(&(b.library, b.meta.name.as_str())));
    hits
}
