//! Typed component parameters and alternate manufacturer parts (T1.099).
//!
//! A parameter is a footprint field. The value of a parameter is the text of its field, so
//! fields carried from a netlist show up as parameters, and a parameter written through
//! [`set_param`] or the `Reflect` table of [`Footprint`] is the same field, not a copy. The
//! built-in parameters (Value, Tolerance, Rating, Manufacturer, Manufacturer Part Number) have a
//! fixed type. A user-defined parameter keeps its type in a hidden companion field named
//! `<name>:type`, so the type is saved with the board like the value. Alternate manufacturer
//! parts are numbered field pairs on the footprint, so they use the component's footprint and
//! its pads by construction.
//!
//! The companion fields (`<name>:type` and `Alternate Part N ...`) are component records. They are
//! saved with the footprint but are not user fields: [`Footprint::user_fields`] and `prop()` skip
//! them, so the BOM, field outputs and the `[fields]` mapping never list them.
//!
//! A number is stored with its unit, as KiCad writes it (`5%`, `2000h`). Reading accepts an
//! optional leading `±`, the unit with or without a space, and KiCad's `~` for no value. Text
//! that is present but is not a number is an error ([`ParamError::Unparsable`]), never `None`.

use std::collections::BTreeMap;

use crate::board::Footprint;
use crate::footprint::Field;

/// The type of a parameter.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ParamType {
    Text,
    /// A number in the given unit (for example `%` or `h`), stored after the number.
    Number { unit: String },
    Link,
}

/// A parameter value; its variant must match the parameter's [`ParamType`].
#[derive(Clone, Debug, PartialEq)]
pub enum ParamValue {
    Text(String),
    Number(f64),
    Link(String),
}

#[derive(Clone, Debug, PartialEq)]
pub enum ParamError {
    /// No parameter with this name, and none was defined.
    Unknown(String),
    /// The value is not of the parameter's type.
    Type { name: String, expected: ParamType },
    /// A number that is not finite.
    NotFinite(String),
    /// Field text that is present but is not a number of the parameter's type.
    Unparsable { name: String, text: String },
    /// The name belongs to a built-in parameter, which cannot be redefined.
    Reserved(String),
}

impl std::fmt::Display for ParamError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ParamError::Unknown(n) => write!(f, "unknown parameter '{n}'"),
            ParamError::Type { name, expected } => write!(f, "{name}: expected {expected:?}"),
            ParamError::NotFinite(n) => write!(f, "{n}: the number is not finite"),
            ParamError::Unparsable { name, text } => write!(f, "{name}: '{text}' is not a number"),
            ParamError::Reserved(n) => write!(f, "'{n}' is a built-in parameter"),
        }
    }
}
impl std::error::Error for ParamError {}

/// One parameter as listed by [`parameters`]. `value` is `Ok(None)` when the parameter has no
/// text, and an error when the text is present but cannot be read as its type.
#[derive(Clone, Debug, PartialEq)]
pub struct Parameter {
    pub name: String,
    pub ty: ParamType,
    pub value: Result<Option<ParamValue>, ParamError>,
}

/// An alternate manufacturer part of a component.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct AltPart {
    pub manufacturer: String,
    pub manufacturer_part_number: String,
}

/// Built-in parameter names, in the order they are listed. `Value` is the footprint's value.
pub const BUILTIN: [&str; 5] = ["Value", "Tolerance", "Rating", "Manufacturer", "Manufacturer Part Number"];

const ALT_PREFIX: &str = "Alternate Part ";
const TYPE_SUFFIX: &str = ":type";
/// KiCad's placeholder for a field with no value.
const NO_VALUE: &str = "~";

fn builtin_name(name: &str) -> Option<&'static str> {
    BUILTIN.iter().copied().find(|b| b.eq_ignore_ascii_case(name))
}

fn builtin_type(name: &str) -> Option<ParamType> {
    match builtin_name(name)? {
        "Tolerance" => Some(ParamType::Number { unit: "%".into() }),
        _ => Some(ParamType::Text),
    }
}

fn starts_with_ci(name: &str, prefix: &str) -> bool {
    name.get(..prefix.len()).is_some_and(|h| h.eq_ignore_ascii_case(prefix))
}

fn ends_with_ci(name: &str, suffix: &str) -> bool {
    name.len() >= suffix.len() && name.get(name.len() - suffix.len()..).is_some_and(|t| t.eq_ignore_ascii_case(suffix))
}

/// True for the component's own records: a parameter's type (`<name>:type`) and the alternate
/// parts (`Alternate Part ...`), matched case-insensitively. They are not parameters or user
/// fields, and a user parameter cannot take one of these names.
pub fn is_record_name(name: &str) -> bool {
    starts_with_ci(name, ALT_PREFIX)
        || ends_with_ci(name, TYPE_SUFFIX)
        || starts_with_ci(name, "ticad_lib:")
}

fn field_index(fp: &Footprint, name: &str) -> Option<usize> {
    fp.fields.iter().position(|f| !f.is_fixed() && f.name.eq_ignore_ascii_case(name))
}

fn encode_type(ty: &ParamType) -> String {
    match ty {
        ParamType::Text => "text".into(),
        ParamType::Link => "link".into(),
        ParamType::Number { unit } => format!("number:{unit}"),
    }
}

fn decode_type(s: &str) -> Option<ParamType> {
    match s {
        "text" => Some(ParamType::Text),
        "link" => Some(ParamType::Link),
        _ => s.strip_prefix("number:").map(|u| ParamType::Number { unit: u.to_owned() }),
    }
}

/// Set the text of a non-fixed field, creating a hidden field if there is none.
fn write_text(fp: &mut Footprint, name: &str, text: &str) {
    match field_index(fp, name) {
        Some(i) => fp.fields[i].text = text.to_owned(),
        None => fp.fields.push(Field::user(name, text)),
    }
}

/// The type of parameter `name`, or `None` if there is no such parameter. A user field without
/// a type record is a text parameter.
pub fn param_type(fp: &Footprint, name: &str) -> Option<ParamType> {
    if let Some(t) = builtin_type(name) {
        return Some(t);
    }
    let i = field_index(fp, name)?;
    let key = format!("{}{TYPE_SUFFIX}", fp.fields[i].name);
    match field_index(fp, &key) {
        Some(j) => decode_type(&fp.fields[j].text).or(Some(ParamType::Text)),
        None => Some(ParamType::Text),
    }
}

/// A number from a Number field's text: an optional leading `±` (or `+-`), the number, and the
/// unit as a suffix, with or without a space (`±1%`, `1 %`, `1%`). None if no finite number is
/// left.
fn parse_number(text: &str, unit: &str) -> Option<f64> {
    let t = text.trim();
    let t = t.strip_prefix('±').or_else(|| t.strip_prefix("+-")).unwrap_or(t).trim_start();
    let t = t.strip_suffix(unit).unwrap_or(t).trim_end();
    t.parse::<f64>().ok().filter(|n| n.is_finite())
}

/// The value of parameter `name`; `Ok(None)` when it has no text. A number whose text is `~` or
/// blank has no value; other text that is not a number is an error.
pub fn get_param(fp: &Footprint, name: &str) -> Result<Option<ParamValue>, ParamError> {
    let ty = param_type(fp, name).ok_or_else(|| ParamError::Unknown(name.to_owned()))?;
    let text = if builtin_name(name) == Some("Value") {
        fp.value.clone()
    } else {
        field_index(fp, name).map(|i| fp.fields[i].text.clone()).unwrap_or_default()
    };
    let absent = match ty {
        ParamType::Number { .. } => matches!(text.trim(), "" | NO_VALUE),
        _ => text.is_empty(),
    };
    if absent {
        return Ok(None);
    }
    Ok(Some(match &ty {
        ParamType::Text => ParamValue::Text(text),
        ParamType::Link => ParamValue::Link(text),
        ParamType::Number { unit } => match parse_number(&text, unit) {
            Some(n) => ParamValue::Number(n),
            None => return Err(ParamError::Unparsable { name: name.to_owned(), text }),
        },
    }))
}

/// Set the value of parameter `name`. The value must have the parameter's type; a number is
/// stored as its shortest exact text followed by the unit (`5%`).
pub fn set_param(fp: &mut Footprint, name: &str, v: ParamValue) -> Result<(), ParamError> {
    let ty = param_type(fp, name).ok_or_else(|| ParamError::Unknown(name.to_owned()))?;
    let text = match (&ty, v) {
        (ParamType::Text, ParamValue::Text(s)) | (ParamType::Link, ParamValue::Link(s)) => s,
        (ParamType::Number { unit }, ParamValue::Number(n)) => {
            if !n.is_finite() {
                return Err(ParamError::NotFinite(name.to_owned()));
            }
            format!("{n}{unit}")
        }
        _ => return Err(ParamError::Type { name: name.to_owned(), expected: ty }),
    };
    store_text(fp, name, &text);
    Ok(())
}

/// Store the text of parameter `name`. Empty text on an absent field creates nothing, so
/// reading a parameter that has no text and writing it back leaves the footprint unchanged.
fn store_text(fp: &mut Footprint, name: &str, text: &str) {
    if builtin_name(name) == Some("Value") {
        fp.value = text.to_owned();
    } else if !(text.is_empty() && field_index(fp, name).is_none()) {
        let canonical = builtin_name(name).unwrap_or(name).to_owned();
        write_text(fp, &canonical, text);
    }
}

/// Define a user parameter of type `ty`. It starts with no text if it does not exist yet, and
/// an existing field of that name becomes a parameter of that type. Built-in names and the
/// component's records are reserved.
pub fn define_param(fp: &mut Footprint, name: &str, ty: ParamType) -> Result<(), ParamError> {
    if builtin_name(name).is_some() {
        return Err(ParamError::Reserved(name.to_owned()));
    }
    if is_record_name(name) {
        return Err(ParamError::Unknown(name.to_owned()));
    }
    if field_index(fp, name).is_none() {
        write_text(fp, name, "");
    }
    let canonical = fp.fields[field_index(fp, name).unwrap()].name.clone();
    write_text(fp, &format!("{canonical}{TYPE_SUFFIX}"), &encode_type(&ty));
    Ok(())
}

/// The built-in parameters, then the user parameters in file order.
pub fn parameters(fp: &Footprint) -> Vec<Parameter> {
    let mut out = Vec::new();
    for name in BUILTIN {
        let ty = builtin_type(name).expect("built-in parameter has a type");
        out.push(Parameter { name: name.to_owned(), ty, value: get_param(fp, name) });
    }
    for f in fp.user_fields() {
        let ty = param_type(fp, &f.name).unwrap_or(ParamType::Text);
        out.push(Parameter { name: f.name.clone(), ty, value: get_param(fp, &f.name) });
    }
    out
}

fn alt_name(n: usize, mpn: bool) -> String {
    if mpn {
        format!("{ALT_PREFIX}{n} Manufacturer Part Number")
    } else {
        format!("{ALT_PREFIX}{n} Manufacturer")
    }
}

/// The number and part of an alternate-part field name: `Alternate Part 3 Manufacturer` is
/// `(3, false)`, `Alternate Part 3 Manufacturer Part Number` is `(3, true)`. Case-insensitive.
fn alt_field(name: &str) -> Option<(usize, bool)> {
    let rest = name.get(ALT_PREFIX.len()..).filter(|_| starts_with_ci(name, ALT_PREFIX))?;
    let digits = rest.find(|c: char| !c.is_ascii_digit()).unwrap_or(rest.len());
    let n: usize = rest[..digits].parse().ok().filter(|&n| n > 0)?;
    let tail = rest[digits..].strip_prefix(' ')?;
    if tail.eq_ignore_ascii_case("Manufacturer") {
        Some((n, false))
    } else if tail.eq_ignore_ascii_case("Manufacturer Part Number") {
        Some((n, true))
    } else {
        None
    }
}

/// The alternate parts by number. Numbers need not be contiguous: a gap never hides the parts
/// after it.
fn alt_table(fp: &Footprint) -> BTreeMap<usize, AltPart> {
    let mut table: BTreeMap<usize, AltPart> = BTreeMap::new();
    for f in &fp.fields {
        if let Some((n, mpn)) = alt_field(&f.name) {
            let part = table.entry(n).or_default();
            if mpn {
                part.manufacturer_part_number = f.text.clone();
            } else {
                part.manufacturer = f.text.clone();
            }
        }
    }
    table
}

/// The alternate manufacturer parts of the component, in number order.
pub fn alternates(fp: &Footprint) -> Vec<AltPart> {
    alt_table(fp).into_values().collect()
}

/// Append an alternate manufacturer part, numbered after the highest number in use.
pub fn add_alternate(fp: &mut Footprint, alt: AltPart) {
    let n = alt_table(fp).keys().next_back().map_or(1, |&n| n + 1);
    write_text(fp, &alt_name(n, false), &alt.manufacturer);
    write_text(fp, &alt_name(n, true), &alt.manufacturer_part_number);
}

/// Remove the alternate at `index` (0-based, in number order) and renumber the others from 1.
/// False if there is none.
pub fn remove_alternate(fp: &mut Footprint, index: usize) -> bool {
    let mut alts = alternates(fp);
    if index >= alts.len() {
        return false;
    }
    alts.remove(index);
    // Every alternate field goes, whatever its number, so no gap can keep one from being removed.
    fp.fields.retain(|f| alt_field(&f.name).is_none());
    for a in alts {
        add_alternate(fp, a);
    }
    true
}

/// The text a `Reflect` property of a parameter reads: empty when there is no text.
pub fn reflect_text(fp: &Footprint, name: &str) -> String {
    match get_param(fp, name).ok().flatten() {
        Some(ParamValue::Text(s)) | Some(ParamValue::Link(s)) => s,
        Some(ParamValue::Number(n)) => format!("{n}"),
        None => String::new(),
    }
}

/// The number a `Reflect` property of a numeric parameter reads. None when there is no text. A
/// `Reflect` read cannot carry an error, so text that is not a number also reads None here; the
/// error is reported by [`parameters`] and by [`reflect_set_number`], which refuses to clear it.
pub fn reflect_number(fp: &Footprint, name: &str) -> Option<f64> {
    match get_param(fp, name) {
        Ok(Some(ParamValue::Number(n))) => Some(n),
        _ => None,
    }
}

/// Write a numeric parameter from a `Reflect` property; `None` clears the text. Clearing does not
/// discard text that is present but not a number: that is an error, and the text is kept.
pub fn reflect_set_number(fp: &mut Footprint, name: &str, n: Option<f64>) -> Result<(), ParamError> {
    match n {
        None => {
            get_param(fp, name)?;
            store_text(fp, name, "");
            Ok(())
        }
        Some(n) => set_param(fp, name, ParamValue::Number(n)),
    }
}
