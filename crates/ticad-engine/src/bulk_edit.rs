//! Bulk property edit across a selection with relative expressions and
//! find-and-replace patterns (T2.432, REQ_UI_157, REQ_UI_158, ARCH_EDIT_004, ARCH_UNIT_001).

use std::collections::HashSet;
use ticad_core::ops::{find_item, ItemRef};
use ticad_core::{Op, Snapshot};
use ticad_model::annot::{Barcode, Dimension, Leader, Table, TextItem};
use ticad_model::area::Area;
use ticad_model::board::{Board, Footprint, Graphic, Pad, Track, Via, Zone};
use ticad_model::expr::{eval, eval_angle, eval_ratio};
use ticad_model::fab::FabNote;
use ticad_model::group::Group;
use ticad_model::item::{Item, ItemKind};
use ticad_model::layer::{LayerId, LayerSet};
use ticad_model::numeric::{parse_length, LengthUnit, Udeg, UDEG_PER_DEG};
use ticad_model::padshape::PadShapeDef;
use ticad_model::padstack::Padstack;
use ticad_model::reflect::{back_drill_resolve, Reflect, Value, ValueError};
use ticad_model::region::BoardRegion;
use ticad_model::stack::{StackKind, Stackup};
use ticad_model::units::{fmt_mm, Nm, Point};
use ticad_model::variant::Variant;

use crate::EngineError;

/// Result of planning a bulk property edit across a selection.
#[derive(Clone, Debug)]
pub struct BulkSetOutcome {
    /// Replacement operations for one commit (empty if nothing changed).
    pub ops: Vec<Op>,
    /// Number of items whose property was updated.
    pub updated: usize,
    /// Number of selected items that do not have the named property.
    pub skipped: usize,
    /// Property name that was edited.
    pub property: String,
}

impl BulkSetOutcome {
    /// Human-readable summary for command replies.
    pub fn summary(&self) -> String {
        if self.skipped == 0 {
            format!("updated {} item(s) ({})", self.updated, self.property)
        } else {
            format!(
                "updated {} item(s), skipped {} item(s) without '{}' ({})",
                self.updated, self.skipped, self.property, self.property
            )
        }
    }
}

macro_rules! reflected {
    ($($kind:ident => $t:ty),* $(,)?) => {
        fn has_property(kind: ItemKind, name: &str) -> bool {
            if name == "UUID" {
                return true;
            }
            match kind {
                $(ItemKind::$kind => <$t as Reflect>::property(name).is_some(),)*
            }
        }

        fn property_is_writable(kind: ItemKind, name: &str) -> bool {
            if name == "UUID" {
                return false;
            }
            match kind {
                $(ItemKind::$kind => <$t as Reflect>::property(name).is_some_and(|p| p.set.is_some()),)*
            }
        }

        fn reflected_get(item: &Item, name: &str) -> Result<Value, ValueError> {
            match item {
                $(Item::$kind(x) => <$t as Reflect>::get(x, name),)*
            }
        }

        fn reflected_set(item: &mut Item, name: &str, v: Value) -> Result<(), ValueError> {
            match item {
                $(Item::$kind(x) => <$t as Reflect>::set(x, name, v),)*
            }
        }
    };
}

reflected! {
    Track => Track,
    Via => Via,
    Pad => Pad,
    Footprint => Footprint,
    Zone => Zone,
    Graphic => Graphic,
    Text => TextItem,
    Dimension => Dimension,
    Table => Table,
    Stackup => Stackup,
    Padstack => Padstack,
    PadShape => PadShapeDef,
    Area => Area,
    Variant => Variant,
    Group => Group,
    FabNote => FabNote,
    Region => BoardRegion,
    Barcode => Barcode,
    Leader => Leader,
}

fn find_any_item(b: &Board, uuid: &str) -> Option<Item> {
    for kind in ItemKind::ALL {
        if let Some(item) = find_item(b, &ItemRef::new(kind, uuid)) {
            return Some(item);
        }
    }
    None
}

/// Replace whole-word `value` (case-sensitive) with `replacement` in `expr`.
fn bind_value(expr: &str, replacement: &str) -> (String, bool) {
    let bytes = expr.as_bytes();
    let mut out = String::with_capacity(expr.len());
    let mut i = 0;
    let mut bound = false;
    let is_ident = |b: u8| b.is_ascii_alphanumeric() || b == b'_';
    while i < bytes.len() {
        if bytes[i..].starts_with(b"value") {
            let prev_ok = i == 0 || !is_ident(bytes[i - 1]);
            let next_i = i + 5;
            let next_ok = next_i == bytes.len() || !is_ident(bytes[next_i]);
            if prev_ok && next_ok {
                out.push_str(replacement);
                i = next_i;
                bound = true;
                continue;
            }
        }
        let ch = expr[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    (out, bound)
}

fn is_relative_form(expr: &str, had_value_binding: bool) -> bool {
    had_value_binding || matches!(expr.trim_start().as_bytes().first(), Some(b'+' | b'*' | b'/'))
}

fn eval_length_expr(
    raw: &str,
    current: Nm,
    default_unit: LengthUnit,
) -> Result<Nm, String> {
    let cur_str = format!("({}mm)", fmt_mm(current));
    let (expr, _) = bind_value(raw.trim(), &cur_str);
    eval(&expr, current, default_unit).map_err(|e| e.to_string())
}

fn deg_to_udeg(deg: f64) -> Result<Udeg, String> {
    if !deg.is_finite() {
        return Err("current angle is not finite".into());
    }
    Ok((deg * UDEG_PER_DEG as f64).round() as Udeg)
}

fn eval_angle_expr(raw: &str, current_deg: f64) -> Result<f64, String> {
    let cur_udeg = deg_to_udeg(current_deg)?;
    let cur_str = format!("({}deg)", fmt_mm(cur_udeg));
    let (expr, _) = bind_value(raw.trim(), &cur_str);
    let udeg = eval_angle(&expr, cur_udeg).map_err(|e| e.to_string())?;
    Ok(udeg as f64 / UDEG_PER_DEG as f64)
}

fn round_ratio_i64(n: i128, d: i128) -> Result<i64, String> {
    let (mut quo, rem) = (n.unsigned_abs() / d as u128, n.unsigned_abs() % d as u128);
    if rem >= d as u128 - rem {
        quo += 1;
    }
    let signed = i128::try_from(quo)
        .ok()
        .map(|v| if n < 0 { -v } else { v })
        .and_then(|v| i64::try_from(v).ok());
    signed.ok_or_else(|| "number too large".to_string())
}

fn eval_int_expr(raw: &str, current: i64) -> Result<i64, String> {
    let t = raw.trim();
    let cur_str = format!("({current})");
    let (mut expr, bound) = bind_value(t, &cur_str);
    if !bound && matches!(t.as_bytes().first(), Some(b'+' | b'*' | b'/')) {
        expr = format!("{cur_str}{t}");
    }
    let (n, d) = eval_ratio(&expr).map_err(|e| e.to_string())?;
    round_ratio_i64(n, d)
}

fn eval_float_expr(raw: &str, current: f64) -> Result<f64, String> {
    let t = raw.trim();
    if !current.is_finite() {
        return Err("current value is not finite".into());
    }
    let cur_str = format!("({current})");
    let (mut expr, bound) = bind_value(t, &cur_str);
    if !bound && matches!(t.as_bytes().first(), Some(b'+' | b'*' | b'/')) {
        expr = format!("{cur_str}{t}");
    }
    if bound || matches!(t.as_bytes().first(), Some(b'+' | b'*' | b'/')) {
        let (n, d) = eval_ratio(&expr).map_err(|e| e.to_string())?;
        let val = n as f64 / d as f64;
        if !val.is_finite() {
            return Err("number too large".into());
        }
        return Ok(val);
    }
    t.parse::<f64>()
        .ok()
        .filter(|f| f.is_finite())
        .ok_or_else(|| format!("expected number, got '{t}'"))
}

fn resolve_layer(b: &Board, s: &str) -> Result<LayerId, String> {
    if let Some(n) = s
        .strip_prefix(['L', 'l'])
        .and_then(|n| n.parse::<usize>().ok())
    {
        let st = b.copper_stack();
        return st
            .get(n.wrapping_sub(1))
            .copied()
            .ok_or_else(|| format!("board has {} copper layers", st.len()));
    }
    crate::parse_layer(s).map_err(|e| e.0)
}

fn parse_pair(t: &str, default_unit: LengthUnit) -> Result<(Nm, Nm), String> {
    let mut parts = t.split_whitespace();
    let (Some(a), Some(b), None) = (parts.next(), parts.next(), parts.next()) else {
        return Err(format!("expected two lengths, got '{t}'"));
    };
    let x = parse_length(a, default_unit).map_err(|e| e.to_string())?;
    let y = parse_length(b, default_unit).map_err(|e| e.to_string())?;
    Ok((x, y))
}

// ---------------------------------------------------------------------------
// Find-and-replace pattern (`s/old/new/[gi]`) with wildcards & capture groups
// ---------------------------------------------------------------------------

struct SubPattern {
    pattern: String,
    replacement: String,
    global: bool,
    case_insensitive: bool,
}

fn parse_sub_pattern(raw: &str) -> Result<Option<SubPattern>, String> {
    let mut chars = raw.chars();
    if chars.next() != Some('s') {
        return Ok(None);
    }
    let Some(delim) = chars.next() else {
        return Ok(None);
    };
    if delim.is_ascii_alphanumeric() || delim.is_whitespace() || delim == '\\' {
        return Ok(None);
    }
    let rest: Vec<char> = chars.collect();
    let split_unescaped = |start: usize| -> Option<(String, usize)> {
        let mut out = String::new();
        let mut i = start;
        while i < rest.len() {
            let c = rest[i];
            if c == '\\' && i + 1 < rest.len() {
                let next = rest[i + 1];
                if next == delim {
                    out.push(delim);
                } else {
                    out.push('\\');
                    out.push(next);
                }
                i += 2;
                continue;
            }
            if c == delim {
                return Some((out, i + 1));
            }
            out.push(c);
            i += 1;
        }
        None
    };

    let Some((pattern, next_i)) = split_unescaped(0) else {
        return Err(format!("unterminated find-and-replace pattern '{raw}'"));
    };
    let Some((replacement, flags_i)) = split_unescaped(next_i) else {
        return Err(format!("unterminated replacement in pattern '{raw}'"));
    };
    let mut global = false;
    let mut case_insensitive = false;
    for &f in &rest[flags_i..] {
        match f {
            'g' => global = true,
            'i' => case_insensitive = true,
            other => return Err(format!("unknown pattern flag '{other}'")),
        }
    }
    Ok(Some(SubPattern {
        pattern,
        replacement,
        global,
        case_insensitive,
    }))
}

#[derive(Clone)]
enum Atom {
    Any,
    Char(char),
    Digit(bool),
    Word(bool),
    Space(bool),
    Class(Vec<(char, char)>, bool),
    Group(usize, Vec<Vec<ItemNode>>),
}

#[derive(Clone)]
enum ItemNode {
    Start,
    End,
    Atom(Atom),
    Rep(Atom, usize, Option<usize>),
}

struct PatParser<'a> {
    s: &'a [char],
    i: usize,
    next_group: usize,
}

impl<'a> PatParser<'a> {
    fn parse_alt(&mut self) -> Result<Vec<Vec<ItemNode>>, String> {
        let mut alts = vec![self.parse_seq()?];
        while self.i < self.s.len() && self.s[self.i] == '|' {
            self.i += 1;
            alts.push(self.parse_seq()?);
        }
        Ok(alts)
    }

    fn parse_seq(&mut self) -> Result<Vec<ItemNode>, String> {
        let mut seq = Vec::new();
        while self.i < self.s.len() {
            match self.s[self.i] {
                '|' | ')' => break,
                '^' => {
                    self.i += 1;
                    seq.push(ItemNode::Start);
                }
                '$' => {
                    self.i += 1;
                    seq.push(ItemNode::End);
                }
                '*' => {
                    // Bare `*` with no preceding atom acts as wildcard `.*`.
                    self.i += 1;
                    seq.push(ItemNode::Rep(Atom::Any, 0, None));
                }
                '?' => {
                    // Bare `?` with no preceding atom acts as single-char wildcard `.`.
                    self.i += 1;
                    seq.push(ItemNode::Atom(Atom::Any));
                }
                '+' => return Err("nothing to repeat before '+'".into()),
                _ => {
                    let atom = self.parse_atom()?;
                    if self.i < self.s.len() {
                        match self.s[self.i] {
                            '*' => {
                                self.i += 1;
                                seq.push(ItemNode::Rep(atom, 0, None));
                                continue;
                            }
                            '+' => {
                                self.i += 1;
                                seq.push(ItemNode::Rep(atom, 1, None));
                                continue;
                            }
                            '?' => {
                                self.i += 1;
                                seq.push(ItemNode::Rep(atom, 0, Some(1)));
                                continue;
                            }
                            _ => {}
                        }
                    }
                    seq.push(ItemNode::Atom(atom));
                }
            }
        }
        Ok(seq)
    }

    fn parse_atom(&mut self) -> Result<Atom, String> {
        let c = self.s[self.i];
        self.i += 1;
        match c {
            '.' => Ok(Atom::Any),
            '(' => {
                self.next_group += 1;
                let gid = self.next_group;
                if gid > 9 {
                    return Err("at most 9 capture groups are supported".into());
                }
                let inner = self.parse_alt()?;
                if self.i >= self.s.len() || self.s[self.i] != ')' {
                    return Err("unclosed '(' in pattern".into());
                }
                self.i += 1;
                Ok(Atom::Group(gid, inner))
            }
            '[' => self.parse_class(),
            '\\' => {
                if self.i >= self.s.len() {
                    return Err("trailing '\\' in pattern".into());
                }
                let e = self.s[self.i];
                self.i += 1;
                Ok(match e {
                    'd' => Atom::Digit(false),
                    'D' => Atom::Digit(true),
                    'w' => Atom::Word(false),
                    'W' => Atom::Word(true),
                    's' => Atom::Space(false),
                    'S' => Atom::Space(true),
                    other => Atom::Char(other),
                })
            }
            other => Ok(Atom::Char(other)),
        }
    }

    fn parse_class(&mut self) -> Result<Atom, String> {
        let neg = if self.i < self.s.len() && self.s[self.i] == '^' {
            self.i += 1;
            true
        } else {
            false
        };
        let mut ranges = Vec::new();
        let mut first = true;
        while self.i < self.s.len() {
            let c = self.s[self.i];
            if c == ']' && !first {
                self.i += 1;
                return Ok(Atom::Class(ranges, neg));
            }
            first = false;
            let lo = if c == '\\' && self.i + 1 < self.s.len() {
                self.i += 2;
                self.s[self.i - 1]
            } else {
                self.i += 1;
                c
            };
            if self.i + 1 < self.s.len() && self.s[self.i] == '-' && self.s[self.i + 1] != ']' {
                self.i += 1;
                let hi = if self.s[self.i] == '\\' && self.i + 1 < self.s.len() {
                    self.i += 2;
                    self.s[self.i - 1]
                } else {
                    self.i += 1;
                    self.s[self.i - 1]
                };
                if lo > hi {
                    return Err(format!("invalid character range '{lo}-{hi}'"));
                }
                ranges.push((lo, hi));
            } else {
                ranges.push((lo, lo));
            }
        }
        Err("unclosed '[' in pattern".into())
    }
}

fn char_eq(a: char, b: char, ci: bool) -> bool {
    if ci {
        a.eq_ignore_ascii_case(&b)
    } else {
        a == b
    }
}

fn atom_matches_char(atom: &Atom, c: char, ci: bool) -> bool {
    match atom {
        Atom::Any => true,
        Atom::Char(x) => char_eq(*x, c, ci),
        Atom::Digit(neg) => c.is_ascii_digit() ^ neg,
        Atom::Word(neg) => (c.is_ascii_alphanumeric() || c == '_') ^ neg,
        Atom::Space(neg) => c.is_whitespace() ^ neg,
        Atom::Class(ranges, neg) => {
            let hit = ranges.iter().any(|&(lo, hi)| {
                if ci {
                    let lc = c.to_ascii_lowercase();
                    lc >= lo.to_ascii_lowercase() && lc <= hi.to_ascii_lowercase()
                } else {
                    c >= lo && c <= hi
                }
            });
            hit ^ neg
        }
        Atom::Group(_, _) => unreachable!(),
    }
}

type Captures = [Option<(usize, usize)>; 10];

fn match_alts(
    alts: &[Vec<ItemNode>],
    text: &[char],
    pos: usize,
    ci: bool,
    caps: &Captures,
    cont: &mut dyn FnMut(usize, Captures) -> Option<(usize, Captures)>,
) -> Option<(usize, Captures)> {
    for alt in alts {
        if let Some(res) = match_seq(alt, 0, text, pos, ci, caps, cont) {
            return Some(res);
        }
    }
    None
}

fn match_seq(
    seq: &[ItemNode],
    idx: usize,
    text: &[char],
    pos: usize,
    ci: bool,
    caps: &Captures,
    cont: &mut dyn FnMut(usize, Captures) -> Option<(usize, Captures)>,
) -> Option<(usize, Captures)> {
    if idx == seq.len() {
        return cont(pos, *caps);
    }
    match &seq[idx] {
        ItemNode::Start => (pos == 0)
            .then(|| match_seq(seq, idx + 1, text, pos, ci, caps, cont))
            .flatten(),
        ItemNode::End => (pos == text.len())
            .then(|| match_seq(seq, idx + 1, text, pos, ci, caps, cont))
            .flatten(),
        ItemNode::Atom(atom) => match_atom(atom, text, pos, ci, caps, &mut |p2, c2| {
            match_seq(seq, idx + 1, text, p2, ci, &c2, cont)
        }),
        ItemNode::Rep(atom, min, max) => {
            match_rep(atom, *min, *max, 0, text, pos, ci, caps, &mut |p2, c2| {
                match_seq(seq, idx + 1, text, p2, ci, &c2, cont)
            })
        }
    }
}

fn match_atom(
    atom: &Atom,
    text: &[char],
    pos: usize,
    ci: bool,
    caps: &Captures,
    cont: &mut dyn FnMut(usize, Captures) -> Option<(usize, Captures)>,
) -> Option<(usize, Captures)> {
    if let Atom::Group(gid, alts) = atom {
        let gid = *gid;
        return match_alts(alts, text, pos, ci, caps, &mut |p2, mut c2| {
            c2[gid] = Some((pos, p2));
            cont(p2, c2)
        });
    }
    if pos < text.len() && atom_matches_char(atom, text[pos], ci) {
        cont(pos + 1, *caps)
    } else {
        None
    }
}

#[allow(clippy::too_many_arguments)]
fn match_rep(
    atom: &Atom,
    min: usize,
    max: Option<usize>,
    count: usize,
    text: &[char],
    pos: usize,
    ci: bool,
    caps: &Captures,
    cont: &mut dyn FnMut(usize, Captures) -> Option<(usize, Captures)>,
) -> Option<(usize, Captures)> {
    // Greedy: try matching one more repetition first if allowed.
    if max.is_none_or(|m| count < m) {
        let res = match_atom(atom, text, pos, ci, caps, &mut |p2, c2| {
            if p2 == pos && count >= min {
                return None;
            }
            match_rep(atom, min, max, count + 1, text, p2, ci, &c2, cont)
        });
        if res.is_some() {
            return res;
        }
    }
    if count >= min {
        cont(pos, *caps)
    } else {
        None
    }
}

fn expand_replacement(rep: &str, text: &[char], caps: &Captures) -> String {
    let mut out = String::new();
    let chars: Vec<char> = rep.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if (c == '$' || c == '\\') && i + 1 < chars.len() {
            let next = chars[i + 1];
            if next == c {
                out.push(c);
                i += 2;
                continue;
            }
            if let Some(d) = next.to_digit(10) {
                if let Some((a, b)) = caps[d as usize] {
                    out.extend(&text[a..b]);
                }
                i += 2;
                continue;
            }
        }
        if c == '&' {
            if let Some((a, b)) = caps[0] {
                out.extend(&text[a..b]);
            }
            i += 1;
            continue;
        }
        out.push(c);
        i += 1;
    }
    out
}

fn apply_sub_pattern(sub: &SubPattern, input: &str) -> Result<String, String> {
    let pat_chars: Vec<char> = sub.pattern.chars().collect();
    let mut parser = PatParser {
        s: &pat_chars,
        i: 0,
        next_group: 0,
    };
    let alts = parser.parse_alt()?;
    if parser.i < pat_chars.len() {
        return Err("unbalanced ')' in pattern".into());
    }
    let text: Vec<char> = input.chars().collect();
    let mut out = String::new();
    let mut pos = 0;
    let mut replaced = false;
    while pos <= text.len() {
        let mut caps: Captures = [None; 10];
        if let Some((end, mut c2)) =
            match_alts(&alts, &text, pos, sub.case_insensitive, &caps, &mut |p, c| {
                Some((p, c))
            })
        {
            c2[0] = Some((pos, end));
            caps = c2;
            out.push_str(&expand_replacement(&sub.replacement, &text, &caps));
            replaced = true;
            if !sub.global {
                out.extend(&text[end..]);
                return Ok(out);
            }
            if end == pos {
                if pos < text.len() {
                    out.push(text[pos]);
                }
                pos += 1;
            } else {
                pos = end;
            }
        } else {
            if pos < text.len() {
                out.push(text[pos]);
            }
            pos += 1;
        }
    }
    if !replaced {
        return Ok(input.to_owned());
    }
    Ok(out)
}

// ---------------------------------------------------------------------------
// Per-item property evaluation
// ---------------------------------------------------------------------------

fn eval_item_value(
    b: &Board,
    name: &str,
    cur: &Value,
    raw_value: &str,
    default_unit: LengthUnit,
) -> Result<Value, String> {
    let t = raw_value.trim();
    let absent = t.is_empty() || t == "-";
    let bad = |expected: &str| format!("expected {expected}, got '{t}'");

    // Back-drill layer name resolution (REQ_LIB_013).
    if let Some(bd_name) = match name {
        "Backdrill_Top" => Some("Backdrill_Top"),
        "Backdrill_Bottom" => Some("Backdrill_Bottom"),
        _ => None,
    } && let Value::Str(_) = cur
    {
        let resolved = back_drill_resolve(bd_name, raw_value, |n| {
            b.stack
                .layers
                .iter()
                .find(|l| l.name == n && l.kind == StackKind::Copper)
                .map(|l| l.uid)
        })
        .map_err(|e| e.to_string())?;
        return Ok(Value::Str(resolved));
    }

    Ok(match cur {
        Value::Bool(_) => match t {
            "true" | "yes" | "on" | "1" => Value::Bool(true),
            "false" | "no" | "off" | "0" => Value::Bool(false),
            _ => return Err(bad("bool")),
        },
        Value::Int(n) => Value::Int(eval_int_expr(raw_value, *n)?),
        Value::Float(f) => Value::Float(eval_float_expr(raw_value, *f)?),
        Value::OptFloat(opt) => {
            if absent {
                Value::OptFloat(None)
            } else {
                let (_, had_val) = bind_value(t, "0");
                let Some(cur_f) = opt else {
                    if is_relative_form(t, had_val) {
                        return Err(format!(
                            "cannot apply relative expression '{t}' when {name} is unset"
                        ));
                    }
                    return Ok(Value::OptFloat(Some(
                        t.parse::<f64>()
                            .ok()
                            .filter(|f| f.is_finite())
                            .ok_or_else(|| bad("number"))?,
                    )));
                };
                Value::OptFloat(Some(eval_float_expr(raw_value, *cur_f)?))
            }
        }
        Value::Str(s) => {
            if let Some(sub) = parse_sub_pattern(raw_value)? {
                Value::Str(apply_sub_pattern(&sub, s)?)
            } else {
                Value::Str(raw_value.to_owned())
            }
        }
        Value::Length(nm) => Value::Length(eval_length_expr(raw_value, *nm, default_unit)?),
        Value::OptLength(opt) => {
            if absent {
                Value::OptLength(None)
            } else {
                let (_, had_val) = bind_value(t, "0");
                let Some(cur_nm) = opt else {
                    if is_relative_form(t, had_val) {
                        return Err(format!(
                            "cannot apply relative expression '{t}' when {name} is unset"
                        ));
                    }
                    return Ok(Value::OptLength(Some(
                        eval(t, 0, default_unit).map_err(|e| e.to_string())?,
                    )));
                };
                Value::OptLength(Some(eval_length_expr(raw_value, *cur_nm, default_unit)?))
            }
        }
        Value::Angle(deg) => Value::Angle(eval_angle_expr(raw_value, *deg)?),
        Value::OptAngle(opt) => {
            if absent {
                Value::OptAngle(None)
            } else {
                let (_, had_val) = bind_value(t, "0");
                let Some(cur_deg) = opt else {
                    if is_relative_form(t, had_val) {
                        return Err(format!(
                            "cannot apply relative expression '{t}' when {name} is unset"
                        ));
                    }
                    let udeg = eval_angle(t, 0).map_err(|e| e.to_string())?;
                    return Ok(Value::OptAngle(Some(udeg as f64 / UDEG_PER_DEG as f64)));
                };
                Value::OptAngle(Some(eval_angle_expr(raw_value, *cur_deg)?))
            }
        }
        Value::Point(_) => {
            let (x, y) = parse_pair(t, default_unit)?;
            Value::Point(Point::new(x, y))
        }
        Value::Size(_, _) => {
            let (x, y) = parse_pair(t, default_unit)?;
            Value::Size(x, y)
        }
        Value::Net(_) => Value::Net(
            *b.net_index
                .get(t)
                .ok_or_else(|| format!("no net '{t}'"))?,
        ),
        Value::Layer(_) => Value::Layer(resolve_layer(b, t)?),
        Value::Layers(_) => {
            let mut set = LayerSet(0);
            for part in t.split(',') {
                set.insert(resolve_layer(b, part.trim())?);
            }
            Value::Layers(set)
        }
    })
}

/// Evaluate `name = value` across every selected item, returning ops for one atomic commit.
///
/// Items that do not have the named property are skipped and counted. If evaluation or
/// setting fails on any item that has the property, an error is returned and no ops are
/// produced.
pub fn bulk_set(
    snapshot: &Snapshot,
    selection: &[String],
    name: &str,
    raw_value: &str,
    default_unit: LengthUnit,
) -> Result<BulkSetOutcome, EngineError> {
    if selection.is_empty() {
        return Err(EngineError(
            "nothing selected; select objects or pass their UUIDs or references".into(),
        ));
    }
    let name = name.trim();
    if name.is_empty() {
        return Err(EngineError("property name must not be empty".into()));
    }

    let b = &snapshot.board;
    let mut seen = HashSet::new();
    let mut ops = Vec::new();
    let mut updated = 0usize;
    let mut skipped = 0usize;

    for uuid in selection {
        if !seen.insert(uuid.clone()) {
            continue;
        }
        let mut item = find_any_item(b, uuid)
            .ok_or_else(|| EngineError(format!("no object {uuid}")))?;
        let kind = item.kind();
        if !has_property(kind, name) {
            skipped += 1;
            continue;
        }
        if !property_is_writable(kind, name) {
            return Err(EngineError(format!("edit.set: {name} is read-only")));
        }
        let cur = reflected_get(&item, name)
            .map_err(|e| EngineError(format!("edit.set: {e}")))?;
        let new_val = eval_item_value(b, name, &cur, raw_value, default_unit)
            .map_err(|e| EngineError(format!("edit.set: {name}: {e}")))?;
        reflected_set(&mut item, name, new_val)
            .map_err(|e| EngineError(format!("edit.set: {e}")))?;
        ops.push(Op::Replace(item));
        updated += 1;
    }

    Ok(BulkSetOutcome {
        ops,
        updated,
        skipped,
        property: name.to_owned(),
    })
}
