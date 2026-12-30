//! Bulk property edit across a selection with relative expressions and
//! find-and-replace patterns (T2.432, REQ_UI_157, REQ_UI_158, ARCH_EDIT_004, ARCH_UNIT_001).

use std::collections::HashSet;
use ticad_core::mech_owner;
use ticad_core::ops::{find_item, BoardPart, ItemRef};
use ticad_core::{Op, Snapshot};
use ticad_lib::padstack_expr;
use ticad_model::annot::{Barcode, Dimension, Leader, Table, TextItem};
use ticad_model::area::Area;
use ticad_model::board::{Board, Footprint, Graphic, Pad, Track, Via, Zone};
use ticad_model::expr::{eval, eval_angle, eval_ratio};
use ticad_model::fab::FabNote;
use ticad_model::group::{Generated, Group};
use ticad_model::item::{Item, ItemKind};
use ticad_model::model_pose;
use ticad_model::layer::LayerSet;
use ticad_model::netclass::{Captures, Regex};
use ticad_model::numeric::{parse_angle, parse_length, LengthUnit, Udeg, UDEG_PER_DEG};
use ticad_model::padshape::PadShapeDef;
use ticad_model::padstack::Padstack;
use ticad_model::reflect::{back_drill_resolve, Reflect, Value, ValueError, ValueType};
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
    Generated => Generated,
    FabNote => FabNote,
    Region => BoardRegion,
    Barcode => Barcode,
    Leader => Leader,
    WireBond => ticad_model::wire_bond::WireBond,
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

fn parse_pair(t: &str, default_unit: LengthUnit) -> Result<(Nm, Nm), String> {
    let mut parts = t.split_whitespace();
    let (Some(a), Some(b), None) = (parts.next(), parts.next(), parts.next()) else {
        return Err("expected two lengths separated by a space".into());
    };
    let x = parse_length(a, default_unit).map_err(|e| e.to_string())?;
    let y = parse_length(b, default_unit).map_err(|e| e.to_string())?;
    Ok((x, y))
}

fn value_type_name(ty: ValueType) -> &'static str {
    match ty {
        ValueType::Bool => "bool (true or false)",
        ValueType::Int => "integer",
        ValueType::Float => "number",
        ValueType::OptFloat => "number, or - for none",
        ValueType::Str => "text",
        ValueType::Length | ValueType::OptLength => {
            "length (number with optional unit: mm, mil, in, um)"
        }
        ValueType::Angle | ValueType::OptAngle => "angle in degrees",
        ValueType::Point => "point (two lengths separated by a space)",
        ValueType::Size => "size (two lengths separated by a space)",
        ValueType::Net => "net name",
        ValueType::Layer => "layer name",
        ValueType::Layers => "layer names separated by commas",
    }
}

/// Parse one literal property value by its declared [`ValueType`].
pub fn parse_literal_value(
    b: &Board,
    ty: ValueType,
    text: &str,
    default_unit: LengthUnit,
) -> Result<Value, String> {
    let t = text.trim();
    let bad = || format!("expected {}, got '{t}'", value_type_name(ty));
    let absent = t.is_empty() || t == "-";
    let length = |s: &str| parse_length(s, default_unit).map_err(|e| e.to_string());
    let angle = |s: &str| {
        parse_angle(s)
            .map(|u| u as f64 / UDEG_PER_DEG as f64)
            .map_err(|e| e.to_string())
    };
    let float = |s: &str| {
        s.parse::<f64>()
            .ok()
            .filter(|f| f.is_finite())
            .ok_or_else(bad)
    };
    Ok(match ty {
        ValueType::Bool => match t {
            "true" | "yes" | "on" | "1" => Value::Bool(true),
            "false" | "no" | "off" | "0" => Value::Bool(false),
            _ => return Err(bad()),
        },
        ValueType::Int => Value::Int(t.parse::<i64>().map_err(|_| bad())?),
        ValueType::Float => Value::Float(float(t)?),
        ValueType::OptFloat => Value::OptFloat(if absent { None } else { Some(float(t)?) }),
        ValueType::Str => Value::Str(text.to_owned()),
        ValueType::Length => Value::Length(length(t)?),
        ValueType::OptLength => Value::OptLength(if absent { None } else { Some(length(t)?) }),
        ValueType::Angle => Value::Angle(angle(t)?),
        ValueType::OptAngle => Value::OptAngle(if absent { None } else { Some(angle(t)?) }),
        ValueType::Point => {
            let (x, y) = parse_pair(t, default_unit)?;
            Value::Point(Point::new(x, y))
        }
        ValueType::Size => {
            let (x, y) = parse_pair(t, default_unit)?;
            Value::Size(x, y)
        }
        ValueType::Net => Value::Net(
            *b.net_index
                .get(t)
                .ok_or_else(|| format!("no net '{t}'"))?,
        ),
        ValueType::Layer => Value::Layer(crate::resolve_layer(b, t).map_err(|e| e.0)?),
        ValueType::Layers => {
            let mut set = LayerSet(0);
            for part in t.split(',') {
                set.insert(crate::resolve_layer(b, part.trim()).map_err(|e| e.0)?);
            }
            Value::Layers(set)
        }
    })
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

/// Desugar bare wildcard `*` (as `.*`) and `?` (as `.`) when they appear in atom position.
fn desugar_wildcards(pat: &str) -> String {
    let chars: Vec<char> = pat.chars().collect();
    let mut out = String::with_capacity(pat.len());
    let mut i = 0;
    let mut expect_atom = true;
    while i < chars.len() {
        let c = chars[i];
        if c == '\\' && i + 1 < chars.len() {
            out.push(c);
            out.push(chars[i + 1]);
            i += 2;
            expect_atom = false;
            continue;
        }
        if c == '[' {
            out.push('[');
            i += 1;
            if i < chars.len() && chars[i] == '^' {
                out.push('^');
                i += 1;
            }
            let mut first = true;
            while i < chars.len() {
                let cc = chars[i];
                out.push(cc);
                i += 1;
                if cc == '\\' && i < chars.len() {
                    out.push(chars[i]);
                    i += 1;
                } else if cc == ']' && !first {
                    break;
                }
                first = false;
            }
            expect_atom = false;
            continue;
        }
        match c {
            '(' => {
                out.push('(');
                i += 1;
                if i + 1 < chars.len() && chars[i] == '?' && chars[i + 1] == ':' {
                    out.push_str("?:");
                    i += 2;
                }
                expect_atom = true;
            }
            '|' | '^' => {
                out.push(c);
                i += 1;
                expect_atom = true;
            }
            '*' if expect_atom => {
                out.push_str(".*");
                i += 1;
                expect_atom = false;
            }
            '?' if expect_atom => {
                out.push('.');
                i += 1;
                expect_atom = false;
            }
            ')' | '$' | '+' | '*' | '?' => {
                out.push(c);
                i += 1;
                expect_atom = false;
            }
            '{' if !expect_atom => {
                out.push('{');
                i += 1;
                while i < chars.len() {
                    let cc = chars[i];
                    out.push(cc);
                    i += 1;
                    if cc == '}' {
                        break;
                    }
                }
                expect_atom = false;
            }
            _ => {
                out.push(c);
                i += 1;
                expect_atom = false;
            }
        }
    }
    out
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
    let re = Regex::new_ci(&desugar_wildcards(&sub.pattern), sub.case_insensitive)?;
    let text: Vec<char> = input.chars().collect();
    let mut out = String::new();
    let mut pos = 0;
    let mut replaced = false;
    while pos <= text.len() {
        if let Some(caps) = re.find_at(&text, pos) {
            let (start, end) = caps[0].expect("group 0 always set on match");
            out.extend(&text[pos..start]);
            out.push_str(&expand_replacement(&sub.replacement, &text, &caps));
            replaced = true;
            if !sub.global {
                out.extend(&text[end..]);
                return Ok(out);
            }
            if end == start {
                if start < text.len() {
                    out.push(text[start]);
                }
                pos = start + 1;
            } else {
                pos = end;
            }
        } else {
            out.extend(&text[pos..]);
            break;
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

pub(crate) fn eval_item_value(
    b: &Board,
    name: &str,
    cur: &Value,
    raw_value: &str,
    default_unit: LengthUnit,
) -> Result<Value, String> {
    let t = raw_value.trim();
    let absent = t.is_empty() || t == "-";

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
        Value::Bool(_) => parse_literal_value(b, ValueType::Bool, raw_value, default_unit)?,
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
                    return parse_literal_value(b, ValueType::OptFloat, raw_value, default_unit);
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
        Value::Point(_) => parse_literal_value(b, ValueType::Point, raw_value, default_unit)?,
        Value::Size(_, _) => parse_literal_value(b, ValueType::Size, raw_value, default_unit)?,
        Value::Net(_) => parse_literal_value(b, ValueType::Net, raw_value, default_unit)?,
        Value::Layer(_) => parse_literal_value(b, ValueType::Layer, raw_value, default_unit)?,
        Value::Layers(_) => parse_literal_value(b, ValueType::Layers, raw_value, default_unit)?,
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
    if name == mech_owner::PROPERTY {
        return bulk_set_owned(b, selection, raw_value, default_unit);
    }
    if model_pose::PROPERTIES.contains(&name) {
        return bulk_set_model_pose(b, selection, name, raw_value);
    }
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
        // A dependent padstack dimension given as an expression is recorded, and every one is
        // recomputed in this commit (REQ_LIB_035).
        let change = padstack_expr::change_for(&item, name, raw_value);
        let text = change.as_ref().map_or(raw_value, |c| c.plain());
        let new_val = eval_item_value(b, name, &cur, text, default_unit)
            .map_err(|e| EngineError(format!("edit.set: {name}: {e}")))?;
        reflected_set(&mut item, name, new_val)
            .map_err(|e| EngineError(format!("edit.set: {e}")))?;
        if let Some(c) = &change {
            padstack_expr::record_item(&mut item, c);
        }
        padstack_expr::resolve_item(&mut item).map_err(|e| EngineError(format!("edit.set: {e}")))?;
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

/// A 3D model property across a selection (REQ_LIB_115). The board holds the poses, so the whole
/// selection is one operation; items with no 3D model are skipped.
fn bulk_set_model_pose(b: &Board, selection: &[String], name: &str, raw_value: &str) -> Result<BulkSetOutcome, EngineError> {
    let mut seen = HashSet::new();
    let mut poses = b.model_poses.clone();
    let mut updated = 0usize;
    let mut skipped = 0usize;
    for uuid in selection {
        if !seen.insert(uuid.as_str()) {
            continue;
        }
        let item = find_any_item(b, uuid).ok_or_else(|| EngineError(format!("no object {uuid}")))?;
        if item.kind() == ItemKind::Footprint && b.model_paths.contains_key(uuid) {
            model_pose::set_of_footprint(b, &mut poses, uuid, name, raw_value).map_err(|m| EngineError(format!("edit.set: {m}")))?;
            updated += 1;
        } else {
            skipped += 1;
        }
    }
    let ops = if poses == b.model_poses { vec![] } else { vec![Op::SetBoardPart(BoardPart::ModelPoses(poses))] };
    Ok(BulkSetOutcome { ops, updated, skipped, property: name.to_owned() })
}

/// The mechanically owned flag across a selection. It is held by the board, so the whole selection
/// is one operation.
fn bulk_set_owned(
    b: &Board,
    selection: &[String],
    raw_value: &str,
    default_unit: LengthUnit,
) -> Result<BulkSetOutcome, EngineError> {
    let name = mech_owner::PROPERTY;
    let owned = match eval_item_value(b, name, &Value::Bool(false), raw_value, default_unit) {
        Ok(Value::Bool(v)) => v,
        Ok(_) => return Err(EngineError(format!("edit.set: {name}: expected true or false"))),
        Err(e) => return Err(EngineError(format!("edit.set: {name}: {e}"))),
    };
    let mut seen = HashSet::new();
    let mut items = Vec::new();
    let mut skipped = 0usize;
    for uuid in selection {
        if !seen.insert(uuid.as_str()) {
            continue;
        }
        let item = find_any_item(b, uuid).ok_or_else(|| EngineError(format!("no object {uuid}")))?;
        if mech_owner::can_be_owned(item.kind()) {
            items.push(ItemRef::new(item.kind(), uuid));
        } else {
            skipped += 1;
        }
    }
    let op = mech_owner::set_owned_op(b, &items, owned).map_err(|e| EngineError(format!("edit.set: {}", e.0)))?;
    Ok(BulkSetOutcome {
        ops: op.into_iter().collect(),
        updated: items.len(),
        skipped,
        property: name.to_owned(),
    })
}
