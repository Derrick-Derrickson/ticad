//! `lib.search` (T3.088, REQ_LIB_073, REQ_LIB_074): search the footprint libraries of the library
//! tables by name, description and keywords, filtered by library, pad count and the footprint
//! filters of the schematic symbol. It reads the metadata index of each library, which a
//! background job brings up to date (only changed files are parsed) and caches on disk; it never
//! parses a footprint file for the search itself. It does not change the board, so it makes no
//! history entry.

use crate::params::{ParamSpec, ParamType};
use crate::registry::{CommandSpec, Registry};
use ticad_core::jobs::JobClass;
use ticad_engine::command::{Params, Value};
use ticad_engine::{Engine, Reply};
use ticad_lib::{LibraryIndex, Pattern, Resolver, SearchFilters, search};

/// Most results listed unless `limit` says otherwise.
const DEFAULT_LIMIT: i64 = 100;

/// Split a list given as commas and spaces.
fn words(text: &str) -> Vec<String> {
    text.split(|c: char| c == ',' || c.is_whitespace()).filter(|w| !w.is_empty()).map(str::to_owned).collect()
}

fn run(e: &mut Engine, p: &Params) -> Reply {
    let text = p.str("pattern").unwrap_or_default();
    let pattern = if p.bool("regex").unwrap_or(false) {
        match Pattern::regex(text) {
            Ok(p) => p,
            Err(m) => return Reply::error(m),
        }
    } else {
        Pattern::wildcard(text)
    };
    let mut filters = SearchFilters {
        libraries: p.str("library").map(words).unwrap_or_default(),
        footprint_filters: p.str("filters").map(words).unwrap_or_default(),
        ..SearchFilters::default()
    };
    if let Some(t) = p.str("pads").filter(|t| !t.trim().is_empty()) {
        match SearchFilters::parse_pads(t) {
            Ok((lo, hi)) => (filters.min_pads, filters.max_pads) = (lo, hi),
            Err(m) => return Reply::error(m),
        }
    }
    let limit = usize::try_from(p.int("limit").unwrap_or(DEFAULT_LIMIT)).unwrap_or(0);

    // The libraries to search: enabled, visible KiCad libraries of the tables.
    let (resolver, problems) = Resolver::for_board(e.board_path().as_deref());
    let mut notes: Vec<String> = problems.iter().map(|p| format!("warning: {p}")).collect();
    let mut jobs_in: Vec<(String, std::path::PathBuf)> = Vec::new();
    for r in resolver.entries() {
        let en = &r.entry;
        if !en.enabled || !en.visible || !en.format.eq_ignore_ascii_case("kicad") {
            continue;
        }
        if !filters.libraries.is_empty() && !filters.libraries.contains(&en.nickname) {
            continue;
        }
        match r.location {
            Ok(dir) => jobs_in.push((en.nickname.clone(), dir)),
            Err(err) => notes.push(format!("warning: library {}: {err}", en.nickname)),
        }
    }
    if let Some(missing) = filters.libraries.iter().find(|l| !resolver.entries().iter().any(|r| &r.entry.nickname == *l)) {
        return Reply::error(format!("unknown library `{missing}`: see lib.table_list"));
    }

    // One background job refreshes every index, one task per footprint file.
    let handle = e.jobs().spawn(JobClass::Background, "lib.index", move |ctx| {
        let tasks = ctx.tasks();
        let mut out: Vec<(LibraryIndex, Option<String>)> = Vec::new();
        for (nick, dir) in jobs_in {
            let cache = LibraryIndex::cache_file(&nick, &dir);
            let existing = cache.as_deref().map(|c| LibraryIndex::load(&nick, c));
            let fresh = existing.is_none();
            let mut index = existing.unwrap_or_else(|| LibraryIndex::new(&nick));
            let mut note = None;
            match index.refresh(&dir, &tasks) {
                Ok(stats) => {
                    let changed = stats.parsed + stats.touched + stats.removed > 0;
                    if let Some(c) = cache.filter(|_| changed || fresh)
                        && let Err(err) = index.save(&c)
                    {
                        note = Some(format!("warning: library index of {nick} not cached: {err}"));
                    }
                }
                Err(err) => note = Some(format!("warning: library {nick}: {err}")),
            }
            out.push((index, note));
        }
        out
    });
    let Some(Ok(built)) = handle.recv() else { return Reply::error("library index job did not finish") };
    let mut indexes = Vec::new();
    for (ix, note) in built {
        notes.extend(note);
        for (name, why) in ix.problems() {
            notes.push(format!("warning: {}:{name} is not a readable footprint: {why}", ix.library));
        }
        indexes.push(ix);
    }

    let hits = search(&indexes, &pattern, &filters);
    let mut lines = notes;
    for h in hits.iter().take(limit) {
        let m = h.meta;
        lines.push(format!("{}\t{}\t{}", h.id(), m.pad_count, m.description));
    }
    if hits.len() > limit {
        lines.push(format!("... {} more (limit {limit})", hits.len() - limit));
    }
    if hits.is_empty() {
        lines.push("no footprints found".into());
    }
    Reply::text(lines.join("\n"))
}

pub fn register(reg: &mut Registry) -> Result<(), String> {
    let mut s = CommandSpec::new("lib.search", "Search Footprint Libraries");
    s.description = "Search the footprint libraries of the library tables: `pattern` is whitespace-separated wildcard terms (`*` any run, `?` one character, case-insensitive) that must each occur in a footprint's name, description or keywords, or with regex=true one regular expression over those fields; filter by `library` (nicknames), `pads` (N, MIN-MAX, MIN- or -MAX) and `filters` (the symbol's footprint filter patterns, for example `R_*` and `C_*`, of which a footprint must match one); each line lists library:name, pad count and description.".into();
    s.menu = Some("File/Library tables".into());
    s.keywords = ["library", "footprint", "search", "find", "browser", "keywords", "pad count", "filter", "regex", "wildcard"].iter().map(|k| k.to_string()).collect();
    s.params = vec![
        ParamSpec::optional("pattern", ParamType::Text, Value::Text(String::new())).doc("Wildcard terms (default: every footprint), or a regular expression with regex=true."),
        ParamSpec::optional("regex", ParamType::Bool, Value::Bool(false)).doc("Read `pattern` as a regular expression, searched for anywhere in the name, description or keywords."),
        ParamSpec::optional_keep("library", ParamType::TextList).doc("Only these library nicknames, e.g. [\"Resistor_SMD\"] or \"Resistor_SMD,Capacitor_SMD\". Default: all enabled libraries."),
        ParamSpec::optional_keep("pads", ParamType::Text).doc("Pad count: `8`, `4-8`, `4-` (at least 4) or `-8` (at most 8)."),
        ParamSpec::optional_keep("filters", ParamType::TextList).doc("Footprint filter patterns of the schematic symbol (`*` and `?`, case-insensitive, matched against the whole name or `library:name`); a footprint must match at least one."),
        ParamSpec::optional("limit", ParamType::Int, Value::Int(DEFAULT_LIMIT)).doc("Most footprints to list (default 100)."),
    ];
    s.example = Some("lib.search resistor pads=2".into());
    s.read_only = true;
    reg.register(s, Box::new(|e: &mut Engine, p: &Params| run(e, p)))
}
