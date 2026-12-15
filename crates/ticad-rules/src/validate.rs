//! Rule file diagnostics (REQ_RUL_017, ARCH_RULE_004): syntax errors, unknown rule kinds,
//! clauses, properties and functions, values with a wrong or missing unit, and a minimum greater
//! than the maximum, each with the byte range of the source it is about, so an editor can
//! underline it, and a message that says what to change (UIG-114).
//!
//! The s-expression parser decides what is a syntax error; the rules reader (`file.rs`) and the
//! scope parser (`scope.rs`) are not changed. Where they give no position, this module finds it
//! from a light tree of the source that records where every list, word and string starts and
//! ends. Fast enough to run on every keystroke.

use std::ops::Range;

use crate::file::{bad_choice, blank_comments};
use crate::model::RuleKind;
use crate::scope::Expr;
use ticad_model::LayerId;

/// How bad a diagnostic is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level {
    /// The rule (or the file) cannot be used as written.
    Error,
    /// Read, but ticad does not use it.
    Warning,
}

/// One problem in a rules file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Diagnostic {
    /// Byte range in the text given to [`validate`].
    pub span: Range<usize>,
    pub level: Level,
    /// What is wrong and what to change.
    pub message: String,
}

impl Diagnostic {
    /// The 1-based line and column (in characters) where the span starts in `src`.
    pub fn line_col(&self, src: &str) -> (usize, usize) {
        let at = self.span.start.min(src.len());
        let before = &src[..at];
        let line = before.matches('\n').count() + 1;
        let col = before.rsplit('\n').next().map_or(0, |l| l.chars().count()) + 1;
        (line, col)
    }
}

/// Every problem of a rules file (`.kicad_dru` text), ordered by position.
pub fn validate(text: &str) -> Vec<Diagnostic> {
    let blanked = blank_comments(text);
    let tree = Tree::build(&blanked);
    // The s-expression parser is the authority on syntax.
    if let Err(e) = ticad_sexpr::parse(&format!("(rules {blanked})")) {
        return vec![syntax(text, &tree, e)];
    }
    let mut out = Vec::new();
    for node in &tree.roots {
        let Some((head, args)) = node.list(&blanked) else {
            out.push(err(node.span.clone(), "text outside a list: put it inside a (rule ...) block or remove it"));
            continue;
        };
        match head {
            "version" => {}
            "rule" => rule(&blanked, node, args, &mut out),
            other => out.push(err(
                node.head_span(),
                format!("unknown top-level item '{other}': a rules file holds only (version 1) and (rule ...) blocks"),
            )),
        }
    }
    out.sort_by_key(|d| (d.span.start, d.span.end, d.level));
    out
}

fn err(span: Range<usize>, message: impl Into<String>) -> Diagnostic {
    Diagnostic { span, level: Level::Error, message: message.into() }
}

fn warn(span: Range<usize>, message: impl Into<String>) -> Diagnostic {
    Diagnostic { span, level: Level::Warning, message: message.into() }
}

/// The diagnostic for a syntax error, at the unclosed list or string or the stray `)` where the
/// tree finds one, else at the parser's position.
fn syntax(text: &str, tree: &Tree, e: ticad_sexpr::ParseError) -> Diagnostic {
    if let Some(at) = tree.open_string {
        return err(at..at + 1, "this string is not closed: add the closing '\"'");
    }
    if let Some(at) = tree.stray_close {
        return err(at..at + 1, "unexpected ')': remove it, or add the '(' it closes");
    }
    if let Some(&at) = tree.unclosed.last() {
        return err(at..at + 1, "this list is not closed: add a ')' at its end");
    }
    // The parser's offset counts the "(rules " prefix it was given.
    let at = e.offset.saturating_sub(7).min(text.len());
    err(at..(at + 1).min(text.len()), format!("syntax error: {}; check the parentheses and quotes here", e.msg))
}

/// The clauses a `(rule ...)` block may hold.
const RULE_CLAUSES: &[&str] = &["constraint", "condition", "layer", "severity", "message", "enabled"];

fn rule(src: &str, node: &Node, args: &[Node], out: &mut Vec<Diagnostic>) {
    let name = args.first().and_then(|a| a.word(src));
    if name.is_none() {
        out.push(err(node.head_span(), "this rule has no name: write (rule \"name\" ...)"));
    }
    let mut constraints = 0;
    for clause in args.iter().skip(1) {
        let Some((head, cargs)) = clause.list(src) else {
            out.push(err(clause.span.clone(), "a rule holds only clauses in parentheses, such as (constraint ...) or (condition \"...\")"));
            continue;
        };
        match head {
            "constraint" => {
                constraints += 1;
                constraint(src, clause, cargs, out);
            }
            "condition" => match cargs.first() {
                Some(Node { kind: Kind::Str { text, map }, .. }) => condition(text, map, out),
                _ => out.push(err(clause.span.clone(), "a condition is one quoted expression: (condition \"A.NetClass == 'Power'\")")),
            },
            "layer" => {
                let l = cargs.first().and_then(|a| a.word(src)).unwrap_or("");
                if !matches!(l, "outer" | "inner") && LayerId::from_name(l).is_none() {
                    let span = cargs.first().map_or(clause.span.clone(), |a| a.span.clone());
                    out.push(err(span, format!("unknown layer '{l}': use outer, inner or a layer name such as F.Cu or In1.Cu")));
                }
            }
            "severity" => {
                let s = cargs.first().and_then(|a| a.word(src)).unwrap_or("");
                if !matches!(s, "error" | "warning" | "ignore" | "exclusion") {
                    let span = cargs.first().map_or(clause.span.clone(), |a| a.span.clone());
                    out.push(err(span, format!("unknown severity '{s}': use error, warning or ignore")));
                }
            }
            "message" | "enabled" => {}
            other => out.push(err(
                clause.head_span(),
                format!("unknown clause '{other}' in a rule{}: a rule holds {}", suggest(other, RULE_CLAUSES), RULE_CLAUSES.join(", ")),
            )),
        }
    }
    if constraints == 0 {
        out.push(warn(node.head_span(), "this rule has no constraint, so it checks nothing: add one such as (constraint clearance (min 0.2mm))"));
    }
}

/// How a constraint's numbers are written.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Unit {
    Length,
    Delay,
    Ratio,
    Count,
    Angle,
    /// Words, or values this module does not check.
    Unchecked,
}

/// Constraint kinds ticad or KiCad read that `RuleKind` holds as `Other`, with their units.
const OTHER_KINDS: &[(&str, Unit)] = &[
    ("assertion", Unit::Unchecked),
    ("disallow", Unit::Unchecked),
    ("via_in_pad", Unit::Unchecked),
    ("vias_under_smd", Unit::Unchecked),
    ("routing_layers", Unit::Unchecked),
    ("permitted_layers", Unit::Unchecked),
    ("smd_entry_side", Unit::Unchecked),
    ("fanout_style", Unit::Unchecked),
    ("fanout_via", Unit::Unchecked),
    ("bridged_mask", Unit::Unchecked),
    ("via_dangling", Unit::Unchecked),
    ("microvia_stagger", Unit::Unchecked),
    ("same_net_spacing", Unit::Unchecked),
    ("aspect_ratio", Unit::Unchecked),
    ("microvia_stack_height", Unit::Count),
    ("min_resolved_spokes", Unit::Count),
    ("track_angle", Unit::Angle),
    ("smd_entry_angle", Unit::Angle),
    ("bend_track_angle", Unit::Angle),
    ("courtyard_clearance", Unit::Length),
    ("silk_clearance", Unit::Length),
    ("edge_clearance", Unit::Length),
    ("hole_to_hole", Unit::Length),
    ("physical_clearance", Unit::Length),
    ("physical_hole_clearance", Unit::Length),
    ("text_height", Unit::Length),
    ("text_thickness", Unit::Length),
    ("connection_width", Unit::Length),
    ("track_segment_length", Unit::Length),
    ("creepage", Unit::Length),
    ("copper_sliver", Unit::Length),
    ("mask_web", Unit::Length),
    ("smd_to_corner", Unit::Length),
    ("fanout_length", Unit::Length),
    ("microvia_hole_size", Unit::Length),
];

/// The kinds `RuleKind` names, as written in a file.
const NAMED_KINDS: &[&str] = &[
    "clearance", "hole_clearance", "track_width", "via_diameter", "hole_size", "annular_width", "diff_pair_width",
    "diff_pair_gap", "diff_pair_uncoupled", "length", "delay", "skew", "allowed_side", "allowed_rotation", "height",
    "solder_mask_expansion", "solder_paste_abs_margin", "solder_paste_rel_margin", "zone_connection",
    "thermal_relief_gap", "thermal_spoke_width", "thermal_spoke_count", "thermal_spoke_angle", "neck_width",
    "neck_length", "via_count", "parallel_length", "parallel_clearance",
];

/// The unit of `kind`, or None when no reader knows the kind.
fn unit_of(kind: &RuleKind) -> Option<Unit> {
    Some(match kind {
        RuleKind::Delay => Unit::Delay,
        RuleKind::SolderPasteRelMargin => Unit::Ratio,
        RuleKind::ThermalSpokeCount | RuleKind::ViaCount => Unit::Count,
        RuleKind::ThermalSpokeAngle => Unit::Angle,
        RuleKind::AllowedSide | RuleKind::AllowedRotation | RuleKind::ZoneConnection => Unit::Unchecked,
        RuleKind::Other(k) => return OTHER_KINDS.iter().find(|(n, _)| n == k).map(|(_, u)| *u),
        _ => Unit::Length,
    })
}

fn constraint(src: &str, node: &Node, args: &[Node], out: &mut Vec<Diagnostic>) {
    let Some(kind_node) = args.first() else {
        out.push(err(node.span.clone(), "a constraint names its kind: (constraint clearance (min 0.2mm))"));
        return;
    };
    let kind_text = kind_node.word(src).unwrap_or("");
    let kind: RuleKind = kind_text.parse().unwrap_or(RuleKind::Other(String::new()));
    let Some(unit) = unit_of(&kind) else {
        let known: Vec<&str> = NAMED_KINDS.iter().copied().chain(OTHER_KINDS.iter().map(|(n, _)| *n)).collect();
        out.push(err(
            kind_node.span.clone(),
            format!("unknown constraint kind '{kind_text}'{}: use a kind such as clearance, track_width, hole_size or length", suggest(kind_text, &known)),
        ));
        return;
    };
    let mut min: Option<(i128, &str)> = None;
    let mut max: Option<(i128, &str)> = None;
    let mut words: Vec<String> = Vec::new();
    for clause in &args[1..] {
        match clause.list(src) {
            Some((head @ ("min" | "opt" | "max" | "value"), vals)) => {
                let Some(v) = vals.first() else {
                    out.push(err(clause.span.clone(), format!("({head}) needs a value, such as ({head} 0.2mm)")));
                    continue;
                };
                let t = v.word(src).unwrap_or("");
                match value(t, unit, kind_text) {
                    Ok(Some(n)) if head == "min" => min = Some((n, t)),
                    Ok(Some(n)) if head == "max" => max = Some((n, t)),
                    Ok(_) => {}
                    Err(m) => out.push(err(v.span.clone(), m)),
                }
            }
            Some(("allowed", vals)) => words.extend(vals.iter().filter_map(|w| w.word(src).map(str::to_owned))),
            Some((head, _)) => out.push(warn(
                clause.head_span(),
                format!("'{head}' is not read in a {kind_text} constraint: use (min ...), (opt ...) or (max ...)"),
            )),
            None => {
                // A bare word: the value of a choice constraint, or a positional number.
                if let Some(t) = clause.word(src) {
                    words.push(t.to_owned());
                    if t.starts_with(|c: char| c.is_ascii_digit() || c == '.' || c == '-')
                        && let Err(m) = value(t, unit, kind_text)
                    {
                        out.push(err(clause.span.clone(), m));
                    }
                }
            }
        }
    }
    if let Some(m) = bad_choice(&kind, &words) {
        out.push(err(node.span.clone(), format!("{m}: use one of the words this constraint accepts")));
    }
    if let (Some((lo, lt)), Some((hi, ht))) = (min, max)
        && lo > hi
    {
        out.push(err(node.span.clone(), format!("min {lt} is greater than max {ht}: lower the minimum or raise the maximum")));
    }
}

/// The value of `t` in a comparable integer unit, None for a word that is not checked, or the
/// message saying how to write it.
fn value(t: &str, unit: Unit, kind: &str) -> Result<Option<i128>, String> {
    let num = |s: &str| s.parse::<f64>().ok().filter(|v| v.is_finite());
    match unit {
        Unit::Length => {
            for (suffix, nm) in [("mm", 1e6), ("mil", 25_400.0), ("um", 1e3), ("in", 25.4e6)] {
                if let Some(v) = t.strip_suffix(suffix) {
                    return num(v)
                        .map(|v| Some((v * nm).round() as i128))
                        .ok_or_else(|| format!("'{t}' is not a length: write a number and a unit, such as 0.2mm"));
                }
            }
            if num(t).is_some() {
                Err(format!("the {kind} value {t} has no unit: write it with one, such as {t}mm or {t}mil"))
            } else {
                Err(format!("'{t}' is not a length: write a number and a unit, such as 0.2mm"))
            }
        }
        Unit::Delay => num(t.strip_suffix("ps").unwrap_or(t))
            .map(|v| Some(v.round() as i128))
            .ok_or_else(|| format!("'{t}' is not a delay: write picoseconds, such as 15ps")),
        Unit::Ratio => num(t.strip_suffix('%').unwrap_or(t))
            .map(|v| Some((v * if t.ends_with('%') { 1e4 } else { 1e6 }).round() as i128))
            .ok_or_else(|| format!("'{t}' is not a ratio: write a percentage such as 5% or a fraction such as 0.05")),
        Unit::Count => t.parse::<i64>().map(|v| Some(v as i128)).map_err(|_| format!("'{t}' is not a count: write a whole number such as 2")),
        Unit::Angle => num(t.strip_suffix("deg").unwrap_or(t))
            .map(|v| Some((v * 1000.0).round() as i128))
            .ok_or_else(|| format!("'{t}' is not an angle: write degrees, such as 45deg")),
        Unit::Unchecked => Ok(None),
    }
}

/// Functions a condition may call: those the evaluator knows, and KiCad's.
const FUNCTIONS: &[&str] = &[
    "intersectsArea", "enclosedByArea", "insideArea", "hasComponentClass", "inDiffPair", "isCoupledDiffPair",
    "inNetGroup", "inPinPair", "hasNetclass", "hasExactNetclass", "isPlated", "memberOf", "memberOfGroup",
    "memberOfFootprint", "getField", "isBlindVia", "isBuriedVia", "isBlindBuriedVia", "existsOnLayer", "fromTo",
    "isMicroVia", "insideCourtyard", "insideFrontCourtyard", "insideBackCourtyard", "memberOfSheet",
    "memberOfSheetOrChildren",
];

/// Diagnostics of one condition string: `text` is its unescaped content and `map` the source
/// byte of each of its bytes (and of its end).
fn condition(text: &str, map: &[usize], out: &mut Vec<Diagnostic>) {
    let span_at = |byte: usize, len: usize| map[byte.min(text.len())]..map[(byte + len.max(1)).min(text.len())].max(map[byte.min(text.len())] + 1);
    match Expr::parse_located(text) {
        Err(e) => {
            let byte = text.char_indices().nth(e.position).map_or(text.len(), |(b, _)| b);
            let word = text[byte..].find(|c: char| !(c.is_alphanumeric() || c == '_' || c == '.')).unwrap_or(text.len() - byte);
            let fix = if e.message.starts_with("unknown property") {
                "check the spelling, or use a property such as A.NetClass, A.NetName, A.Type or A.Layer"
            } else {
                "check the expression here"
            };
            out.push(err(span_at(byte, word), format!("condition: {}: {fix}", e.message)));
        }
        Ok(expr) => {
            let mut calls = Vec::new();
            collect_calls(&expr, &mut calls);
            let mut from = 0;
            for name in calls {
                if FUNCTIONS.contains(&name.as_str()) {
                    continue;
                }
                let byte = find_call(text, &name, from).unwrap_or(0);
                from = byte + name.len();
                out.push(err(
                    span_at(byte, name.len()),
                    format!("condition: unknown function '{name}'{}: use a function such as intersectsArea, inDiffPair or memberOfFootprint", suggest(&name, FUNCTIONS)),
                ));
            }
        }
    }
}

fn collect_calls(e: &Expr, out: &mut Vec<String>) {
    match e {
        Expr::Call(_, name, args) => {
            out.push(name.clone());
            args.iter().for_each(|a| collect_calls(a, out));
        }
        Expr::Not(x) => collect_calls(x, out),
        Expr::Bin(a, _, b) => {
            collect_calls(a, out);
            collect_calls(b, out);
        }
        _ => {}
    }
}

/// Byte position of the call `name(` in `text` at or after `from`, as a whole word.
fn find_call(text: &str, name: &str, from: usize) -> Option<usize> {
    let mut at = from.min(text.len());
    while let Some(i) = text[at..].find(name) {
        let start = at + i;
        let end = start + name.len();
        let before_ok = text[..start].chars().next_back().is_none_or(|c| !(c.is_alphanumeric() || c == '_'));
        let after_ok = text[end..].trim_start().starts_with('(');
        if before_ok && after_ok {
            return Some(start);
        }
        at = end;
    }
    None
}

/// ", did you mean 'x'?" for the known name closest to `word`, when one is close.
fn suggest(word: &str, known: &[&str]) -> String {
    let best = known.iter().map(|k| (edit_distance(&word.to_lowercase(), &k.to_lowercase()), *k)).min();
    match best {
        Some((d, k)) if d > 0 && d <= 2.max(word.len() / 4) => format!(" (did you mean '{k}'?)"),
        _ => String::new(),
    }
}

fn edit_distance(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.chars().enumerate() {
        let mut prev = row[0];
        row[0] = i + 1;
        for (j, cb) in b.iter().enumerate() {
            let cur = row[j + 1];
            row[j + 1] = (prev + usize::from(ca != *cb)).min(row[j] + 1).min(row[j + 1] + 1);
            prev = cur;
        }
    }
    row[b.len()]
}

// ------------------------------------------------------------------ source tree

/// A list, word or string of the source, with its byte range.
struct Node {
    span: Range<usize>,
    kind: Kind,
}

enum Kind {
    List(Vec<Node>),
    Word,
    /// `text` unescaped; `map[i]` is the source byte of `text`'s byte `i` (`map[len]` its end).
    Str { text: String, map: Vec<usize> },
}

impl Node {
    /// The head word and the rest of a list.
    fn list<'s>(&'s self, src: &'s str) -> Option<(&'s str, &'s [Node])> {
        match &self.kind {
            Kind::List(v) => Some((v.first().and_then(|h| h.word(src)).unwrap_or(""), v.get(1..).unwrap_or(&[]))),
            _ => None,
        }
    }

    /// The text of a word, or the content of a string.
    fn word<'s>(&'s self, src: &'s str) -> Option<&'s str> {
        match &self.kind {
            Kind::Word => Some(&src[self.span.clone()]),
            Kind::Str { text, .. } => Some(text),
            Kind::List(_) => None,
        }
    }

    /// The span of a list's head word (the whole node otherwise).
    fn head_span(&self) -> Range<usize> {
        match &self.kind {
            Kind::List(v) => v.first().map_or(self.span.clone(), |h| h.span.clone()),
            _ => self.span.clone(),
        }
    }
}

/// The top-level nodes of a source, and where its structure breaks.
struct Tree {
    roots: Vec<Node>,
    /// Starts of lists still open at the end.
    unclosed: Vec<usize>,
    stray_close: Option<usize>,
    open_string: Option<usize>,
}

impl Tree {
    fn build(src: &str) -> Tree {
        let b = src.as_bytes();
        let mut stack: Vec<(usize, Vec<Node>)> = vec![(0, Vec::new())];
        let (mut stray_close, mut open_string) = (None, None);
        let mut i = 0;
        while i < b.len() {
            match b[i] {
                c if c.is_ascii_whitespace() => i += 1,
                b'(' => {
                    stack.push((i, Vec::new()));
                    i += 1;
                }
                b')' => {
                    if stack.len() > 1 {
                        let (start, kids) = stack.pop().unwrap_or_default();
                        if let Some(top) = stack.last_mut() {
                            top.1.push(Node { span: start..i + 1, kind: Kind::List(kids) });
                        }
                    } else if stray_close.is_none() {
                        stray_close = Some(i);
                    }
                    i += 1;
                }
                b'"' => {
                    let start = i;
                    let mut text = Vec::new();
                    let mut map = Vec::new();
                    i += 1;
                    let mut closed = false;
                    while i < b.len() {
                        match b[i] {
                            b'"' => {
                                closed = true;
                                break;
                            }
                            b'\\' if i + 1 < b.len() => {
                                map.push(i);
                                text.push(match b[i + 1] {
                                    b'n' => b'\n',
                                    b't' => b'\t',
                                    c => c,
                                });
                                i += 2;
                            }
                            c => {
                                map.push(i);
                                text.push(c);
                                i += 1;
                            }
                        }
                    }
                    map.push(i.min(b.len()));
                    if !closed && open_string.is_none() {
                        open_string = Some(start);
                    }
                    i = (i + 1).min(b.len());
                    let text = String::from_utf8(text).unwrap_or_default();
                    if let Some(top) = stack.last_mut() {
                        top.1.push(Node { span: start..i, kind: Kind::Str { text, map } });
                    }
                }
                _ => {
                    let start = i;
                    while i < b.len() && !b[i].is_ascii_whitespace() && !matches!(b[i], b'(' | b')' | b'"') {
                        i += 1;
                    }
                    if let Some(top) = stack.last_mut() {
                        top.1.push(Node { span: start..i, kind: Kind::Word });
                    }
                }
            }
        }
        let unclosed: Vec<usize> = stack.iter().skip(1).map(|(s, _)| *s).collect();
        // Close what is still open so the tree is complete.
        while stack.len() > 1 {
            let (start, kids) = stack.pop().unwrap_or_default();
            if let Some(top) = stack.last_mut() {
                top.1.push(Node { span: start..b.len(), kind: Kind::List(kids) });
            }
        }
        Tree { roots: stack.pop().map(|(_, v)| v).unwrap_or_default(), unclosed, stray_close, open_string }
    }
}
