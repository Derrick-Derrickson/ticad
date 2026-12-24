//! Component parameter filters over library records (T4.033, REQ_LIB_102).
//!
//! A record is a library footprint's name and parameters. A filter is `name operator value`, for
//! example `capacitance >= 100 nF` or `package = 0603`; filters combine with `;`, `&&` or `and`,
//! and a record must pass all of them. A value with a unit or an SI prefix compares as a number
//! (`100 nF` equals `0.1uF` and `100n`); a bare value compares `=` and `!=` as text, so the
//! package `0603` is not the number 603. A record without the parameter never passes.

use crate::table::Resolver;
use std::ops::ControlFlow;
use std::path::PathBuf;
use ticad_model::component::{param_type, ParamType};
use ticad_model::Footprint;

/// One library item with its parameters, in file order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PartRecord {
    pub library: String,
    pub name: String,
    pub params: Vec<(String, String)>,
}

impl PartRecord {
    /// The record of footprint `name` of library `library`: its value, description, keywords and
    /// datasheet where set, and its user fields. A bare number of a typed numeric parameter is
    /// given that parameter's unit.
    pub fn from_footprint(library: &str, name: &str, fp: &Footprint) -> PartRecord {
        let mut params: Vec<(String, String)> = vec![("Value".to_owned(), fp.value.clone())];
        for f in fp.user_fields() {
            let mut text = f.text.clone();
            // A unit the filter cannot read is left off: `K` or `ppx` after the number would
            // read as a prefix or not at all.
            if let Some(ParamType::Number { unit }) = param_type(fp, &f.name)
                && parse_quantity(&text).is_some_and(|q| q.is_bare())
                && parse_quantity(&format!("1{unit}")).is_some_and(|q| !q.unit.is_empty())
            {
                text = format!("{}{unit}", text.trim());
            }
            params.push((f.name.clone(), text));
        }
        for (key, text) in [("Description", &fp.description), ("Keywords", &fp.keywords), ("Datasheet", &fp.datasheet)] {
            if !text.is_empty() && !params.iter().any(|(n, _)| n.eq_ignore_ascii_case(key)) {
                params.push((key.to_owned(), text.clone()));
            }
        }
        PartRecord { library: library.to_owned(), name: name.to_owned(), params }
    }

    /// `library:name`.
    pub fn id(&self) -> String {
        format!("{}:{}", self.library, self.name)
    }

    /// The text of parameter `name` (any case). `name` and `library` are the item's own.
    pub fn get(&self, name: &str) -> Option<&str> {
        if name.eq_ignore_ascii_case("name") {
            return Some(&self.name);
        }
        if name.eq_ignore_ascii_case("library") {
            return Some(&self.library);
        }
        self.params.iter().find(|(n, _)| n.eq_ignore_ascii_case(name)).map(|(_, v)| v.as_str())
    }
}

/// A number with its unit, scaled to the unit without prefix.
#[derive(Clone, Debug, PartialEq)]
pub struct Quantity {
    pub value: f64,
    /// Empty when the text names none.
    pub unit: &'static str,
    prefixed: bool,
}

impl Quantity {
    /// No unit and no prefix.
    fn is_bare(&self) -> bool {
        self.unit.is_empty() && !self.prefixed
    }
}

fn unit_of(s: &str) -> Option<&'static str> {
    Some(match s {
        "" => "",
        "F" => "F",
        "H" => "H",
        "Ω" | "\u{2126}" | "R" | "ohm" | "Ohm" | "ohms" | "Ohms" => "Ω",
        "V" => "V",
        "A" => "A",
        "W" => "W",
        "Hz" => "Hz",
        "%" => "%",
        "ppm" => "ppm",
        "m" => "m",
        "s" => "s",
        "h" => "h",
        "°C" => "°C",
        _ => return None,
    })
}

fn prefix_of(c: char) -> Option<f64> {
    Some(match c {
        'f' => 1e-15,
        'p' => 1e-12,
        'n' => 1e-9,
        'u' | 'µ' | 'μ' => 1e-6,
        'm' => 1e-3,
        'k' | 'K' => 1e3,
        'M' => 1e6,
        'G' => 1e9,
        'T' => 1e12,
        _ => return None,
    })
}

/// Split a leading run of ASCII digits off `s`.
fn digits(s: &str) -> (&str, &str) {
    s.split_at(s.find(|c: char| !c.is_ascii_digit()).unwrap_or(s.len()))
}

/// Read `100nF`, `0.1 uF`, `4k7`, `4R7`, `3V3`, `±1%` or `25`. None for anything else. A lone
/// `m` is milli, not metres: `10m` is a 10 milliohm resistor's value.
pub fn parse_quantity(text: &str) -> Option<Quantity> {
    let t = text.trim();
    let t = t.strip_prefix('±').or_else(|| t.strip_prefix("+-")).unwrap_or(t).trim_start();
    let (sign, t) = match t.strip_prefix('-') {
        Some(rest) => (-1.0, rest),
        None => (1.0, t.strip_prefix('+').unwrap_or(t)),
    };
    let (int, mut rest) = digits(t);
    let mut number = int.to_owned();
    if let Some(after) = rest.strip_prefix('.') {
        let (frac, after) = digits(after);
        number = format!("{number}.{frac}");
        rest = after;
    }
    if !number.bytes().any(|b| b.is_ascii_digit()) {
        return None;
    }
    // The letter of `4k7`, `4R7` or `3V3` stands for the decimal point.
    let mut chars = rest.chars();
    if let Some(c) = chars.next()
        && !number.contains('.')
        && (c == 'R' || c == 'V' || prefix_of(c).is_some())
    {
        let (frac, after) = digits(chars.as_str());
        if !frac.is_empty() {
            let value: f64 = format!("{number}.{frac}").parse().ok()?;
            let (scale, unit, prefixed) = match c {
                'R' if after.is_empty() => (1.0, "Ω", false),
                'V' if after.is_empty() => (1.0, "V", false),
                'R' | 'V' => return None,
                _ => (prefix_of(c)?, unit_of(after.trim_start())?, true),
            };
            let value = sign * value * scale;
            return value.is_finite().then_some(Quantity { value, unit, prefixed });
        }
    }
    let value: f64 = number.parse().ok()?;
    let suffix = rest.trim_start();
    let (scale, unit, prefixed) = match unit_of(suffix).filter(|_| suffix != "m") {
        Some(unit) => (1.0, unit, false),
        None => {
            let mut chars = suffix.chars();
            let scale = prefix_of(chars.next()?)?;
            (scale, unit_of(chars.as_str())?, true)
        }
    };
    let value = sign * value * scale;
    value.is_finite().then_some(Quantity { value, unit, prefixed })
}

/// A filter's comparison.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Op {
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    /// The text contains the value.
    Contains,
}

impl Op {
    pub const ALL: [Op; 7] = [Op::Eq, Op::Ne, Op::Lt, Op::Le, Op::Gt, Op::Ge, Op::Contains];

    pub fn symbol(self) -> &'static str {
        match self {
            Op::Eq => "=",
            Op::Ne => "!=",
            Op::Lt => "<",
            Op::Le => "<=",
            Op::Gt => ">",
            Op::Ge => ">=",
            Op::Contains => "~",
        }
    }

    fn is_ordering(self) -> bool {
        matches!(self, Op::Lt | Op::Le | Op::Gt | Op::Ge)
    }
}

/// One `name operator value` filter.
#[derive(Clone, Debug, PartialEq)]
pub struct ParamFilter {
    name: String,
    op: Op,
    value: String,
    quantity: Option<Quantity>,
}

impl ParamFilter {
    /// An ordering operator needs a number as its value.
    pub fn new(name: &str, op: Op, value: &str) -> Result<ParamFilter, String> {
        let (name, value) = (name.trim(), unquote(value.trim()));
        if name.is_empty() {
            return Err("a filter needs a parameter name".to_owned());
        }
        if value.is_empty() {
            return Err(format!("`{name} {}` needs a value", op.symbol()));
        }
        let quantity = parse_quantity(value);
        if op.is_ordering() && quantity.is_none() {
            return Err(format!("`{}` needs a number with an optional unit, such as 100 nF, not `{value}`", op.symbol()));
        }
        Ok(ParamFilter { name: name.to_owned(), op, value: value.to_owned(), quantity })
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn matches(&self, record: &PartRecord) -> bool {
        let Some(text) = record.get(&self.name) else { return false };
        match self.op {
            Op::Contains => text.to_lowercase().contains(&self.value.to_lowercase()),
            Op::Eq => self.equals(text),
            Op::Ne => !self.equals(text),
            Op::Lt | Op::Le | Op::Gt | Op::Ge => {
                let (Some(want), Some(have)) = (&self.quantity, parse_quantity(text)) else { return false };
                if !compatible(want, &have) {
                    return false;
                }
                let same = close(have.value, want.value);
                match self.op {
                    Op::Lt => !same && have.value < want.value,
                    Op::Le => same || have.value < want.value,
                    Op::Gt => !same && have.value > want.value,
                    _ => same || have.value > want.value,
                }
            }
        }
    }

    fn equals(&self, text: &str) -> bool {
        if text.trim().to_lowercase() == self.value.to_lowercase() {
            return true;
        }
        match (&self.quantity, parse_quantity(text)) {
            (Some(want), Some(have)) => !(want.is_bare() && have.is_bare()) && compatible(want, &have) && close(have.value, want.value),
            _ => false,
        }
    }
}

fn compatible(a: &Quantity, b: &Quantity) -> bool {
    a.unit.is_empty() || b.unit.is_empty() || a.unit == b.unit
}

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() <= 1e-9 * a.abs().max(b.abs())
}

fn unquote(s: &str) -> &str {
    ['"', '\'']
        .iter()
        .find_map(|&q| s.strip_prefix(q).and_then(|s| s.strip_suffix(q)))
        .unwrap_or(s)
}

/// Split at `;`, `&&` and the word `and`, outside double quotes. Single quotes do not protect a
/// separator: an apostrophe in a value would otherwise open a quotation.
fn clauses(text: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let (mut start, mut skip_to, mut quoted) = (0, 0, false);
    for (i, c) in text.char_indices() {
        if c == '"' {
            quoted = !quoted;
        }
        if quoted || i < skip_to {
            continue;
        }
        let rest = &text.as_bytes()[i..];
        let len = if c == ';' {
            1
        } else if rest.starts_with(b"&&") {
            2
        } else if rest.len() >= 5 && rest[..5].eq_ignore_ascii_case(b" and ") {
            5
        } else {
            continue;
        };
        out.push(&text[start..i]);
        start = i + len;
        skip_to = start;
    }
    out.push(&text[start..]);
    out
}

/// Read a filter expression. Empty text is no filter.
pub fn parse_filters(text: &str) -> Result<Vec<ParamFilter>, String> {
    let mut out = Vec::new();
    for clause in clauses(text).into_iter().map(str::trim).filter(|c| !c.is_empty()) {
        let at = clause.find(['=', '<', '>', '~', '!']);
        let found = at.and_then(|at| {
            let tail = &clause[at..];
            [(">=", Op::Ge), ("<=", Op::Le), ("!=", Op::Ne), ("==", Op::Eq), ("=", Op::Eq), (">", Op::Gt), ("<", Op::Lt), ("~", Op::Contains)]
                .into_iter()
                .find(|(s, _)| tail.starts_with(s))
                .map(|(s, op)| (&clause[..at], op, &tail[s.len()..]))
        });
        let Some((name, op, value)) = found else {
            return Err(format!("`{clause}` has no operator: use =, !=, <, <=, >, >= or ~"));
        };
        out.push(ParamFilter::new(name, op, value)?);
    }
    Ok(out)
}

/// The records that pass every filter, in order.
pub fn matching<'a>(records: &'a [PartRecord], filters: &'a [ParamFilter]) -> impl Iterator<Item = &'a PartRecord> {
    records.iter().filter(move |r| filters.iter().all(|f| f.matches(r)))
}

/// A `.pretty` directory to read, under its library nickname.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LibrarySource {
    pub nickname: String,
    pub dir: PathBuf,
}

/// The enabled, visible KiCad libraries of the tables, and why any other enabled and visible entry
/// cannot be read.
pub fn sources(resolver: &Resolver) -> (Vec<LibrarySource>, Vec<String>) {
    let mut out = Vec::new();
    let mut problems = Vec::new();
    for r in resolver.entries().into_iter().filter(|r| r.entry.enabled && r.entry.visible) {
        match resolver.library_dir(&r.entry.nickname) {
            Ok(dir) => out.push(LibrarySource { nickname: r.entry.nickname, dir }),
            Err(e) => problems.push(e.to_string()),
        }
    }
    (out, problems)
}

/// Read every footprint of `sources`, in order, handing them to `on_batch` in batches of up to
/// `batch` so that first results show before a large library is read. `Break` stops the reading.
/// Returns what could not be read.
pub fn scan(sources: &[LibrarySource], batch: usize, mut on_batch: impl FnMut(Vec<PartRecord>) -> ControlFlow<()>) -> Vec<String> {
    let mut problems = Vec::new();
    let mut pending = Vec::new();
    for source in sources {
        let mut files: Vec<PathBuf> = match std::fs::read_dir(&source.dir) {
            Ok(entries) => entries.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "kicad_mod")).collect(),
            Err(e) => {
                problems.push(format!("{}: {e}", source.nickname));
                continue;
            }
        };
        files.sort();
        for file in files {
            let Some(name) = file.file_stem().and_then(|s| s.to_str()) else { continue };
            let read = std::fs::read_to_string(&file)
                .map_err(|e| e.to_string())
                .and_then(|src| ticad_model::read::read_footprint_file(&src).map_err(|e| e.to_string()));
            match read {
                Ok((fp, _)) => pending.push(PartRecord::from_footprint(&source.nickname, name, &fp)),
                Err(e) => problems.push(format!("{}:{name}: {e}", source.nickname)),
            }
            if pending.len() >= batch.max(1) && on_batch(std::mem::take(&mut pending)).is_break() {
                return problems;
            }
        }
    }
    if !pending.is_empty() {
        let _ = on_batch(pending);
    }
    problems
}
