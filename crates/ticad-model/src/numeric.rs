//! Locale-independent numeric input with unit suffixes (ARCH_UNIT_001).
//!
//! Everything here is plain integer arithmetic on the decimal digits: no float round trip and
//! no call to any locale-aware routine. The decimal separator is always `.`.

use crate::units::Nm;
use std::fmt;

/// Angle in millionths of a degree (exact decimal degrees, like `Nm` for lengths).
pub type Udeg = i64;

pub const UDEG_PER_DEG: i64 = 1_000_000;

/// Unit of a length input.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LengthUnit {
    Mm,
    Mil,
    In,
    Um,
}

impl LengthUnit {
    pub fn nm(self) -> i64 {
        match self {
            LengthUnit::Mm => 1_000_000,
            LengthUnit::Mil => 25_400,
            LengthUnit::In => 25_400_000,
            LengthUnit::Um => 1_000,
        }
    }
}

impl LengthUnit {
    /// The suffix `parse_length` reads back.
    pub fn suffix(self) -> &'static str {
        match self {
            LengthUnit::Mm => "mm",
            LengthUnit::Mil => "mil",
            LengthUnit::In => "in",
            LengthUnit::Um => "um",
        }
    }
}

/// Format `nm` in `unit` with exactly `precision` decimals (rounded half away from zero, display
/// only) and the unit suffix, e.g. `format_length(25_400_000, Mil, 1)` is `"1000.0mil"`.
pub fn format_length(nm: Nm, unit: LengthUnit, precision: u32) -> String {
    let precision = precision.min(9);
    let pow = 10i128.pow(precision);
    let u = unit.nm() as i128;
    let num = (nm as i128).abs() * pow;
    let mut q = num / u;
    if (num % u) * 2 >= u {
        q += 1;
    }
    let (int, frac) = (q / pow, q % pow);
    let sign = if nm < 0 && q != 0 { "-" } else { "" };
    let sfx = unit.suffix();
    if precision == 0 {
        format!("{sign}{int}{sfx}")
    } else {
        format!("{sign}{int}.{frac:0w$}{sfx}", w = precision as usize)
    }
}

/// A parse failure with the 1-based character column where it was detected.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NumError {
    pub column: usize,
    pub message: String,
}

impl fmt::Display for NumError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "column {}: {}", self.column, self.message)
    }
}

impl std::error::Error for NumError {}

fn err<T>(column: usize, message: impl Into<String>) -> Result<T, NumError> {
    Err(NumError { column, message: message.into() })
}

struct Split<'a> {
    neg: bool,
    mant: i128,
    scale: u32,
    suffix: &'a str,
    suffix_col: usize,
    num_col: usize,
}

/// Parse a length such as `10mil`, `0.1in`, `25um`, `1.5mm` or a bare number in `default_unit`.
pub fn parse_length(text: &str, default_unit: LengthUnit) -> Result<Nm, NumError> {
    let s = split(text, true)?;
    let sfx = s.suffix;
    let unit = if sfx.is_empty() {
        default_unit
    } else if sfx.eq_ignore_ascii_case("mm") {
        LengthUnit::Mm
    } else if sfx.eq_ignore_ascii_case("mil") {
        LengthUnit::Mil
    } else if sfx.eq_ignore_ascii_case("in") {
        LengthUnit::In
    } else if sfx.eq_ignore_ascii_case("um") {
        LengthUnit::Um
    } else {
        let o = sfx.to_ascii_lowercase();
        return err(s.suffix_col, format!("unknown length unit '{o}' (use mm, mil, in or um)"));
    };
    scaled(&s, unit.nm() as i128)
}

/// Parse a quantity of a unit that is not a length or an angle, such as `0.5V`, `2V/ns` or a
/// bare number. The suffix, when written, must be `unit` (any letter case). The result is the
/// number times `factor`, so `0.5V` with a factor of 1_000_000 is 500_000 microvolts.
pub fn parse_quantity(text: &str, unit: &str, factor: i64) -> Result<i64, NumError> {
    let t = text.trim_end_matches([' ', '\t']);
    let number = match t.len().checked_sub(unit.len()).and_then(|i| Some((t.get(..i)?, t.get(i..)?))) {
        Some((number, suffix)) if suffix.eq_ignore_ascii_case(unit) => number,
        _ => t,
    };
    let s = split(number, true)?;
    if !s.suffix.is_empty() {
        return err(s.suffix_col, format!("unknown unit '{}' (use {unit})", s.suffix));
    }
    scaled(&s, factor as i128)
}

/// Parse a bare decimal number of `unit` with no suffix and no whitespace (file-format literals).
pub fn parse_length_plain(text: &str, unit: LengthUnit) -> Result<Nm, NumError> {
    let s = split(text, false)?;
    scaled(&s, unit.nm() as i128)
}

/// Parse an angle such as `45deg` or a bare number in degrees; the result is in `Udeg`.
pub fn parse_angle(text: &str) -> Result<Udeg, NumError> {
    let s = split(text, true)?;
    if !(s.suffix.is_empty() || s.suffix.eq_ignore_ascii_case("deg")) {
        let o = s.suffix.to_ascii_lowercase();
        return err(s.suffix_col, format!("unknown angle unit '{o}' (use deg)"));
    }
    scaled(&s, UDEG_PER_DEG as i128)
}

/// value = mant / 10^scale * factor, rounded half away from zero.
fn scaled(s: &Split<'_>, factor: i128) -> Result<i64, NumError> {
    let end = s.num_col;
    let Some(num) = s.mant.checked_mul(factor) else {
        return err(end, "number too large");
    };
    let den = 10i128.pow(s.scale);
    let mut q = num / den;
    if (num % den) * 2 >= den {
        q += 1;
    }
    let q = if s.neg { -q } else { q };
    match i64::try_from(q) {
        Ok(v) => Ok(v),
        Err(_) => err(end, "number too large"),
    }
}

/// 1-based character column of byte offset `i` (only used on error paths).
fn col(text: &str, i: usize) -> usize {
    text[..i].chars().count() + 1
}

/// Space or tab: the only whitespace numeric input skips.
pub(crate) fn is_blank(c: u8) -> bool {
    c == b' ' || c == b'\t'
}

/// Scan `[digits][.digits]` from byte `i`. Returns the mantissa, the number of decimal places and
/// the end offset. Shared by `split` and the expression parser so both give the same errors.
pub(crate) fn scan_digits(text: &str, mut i: usize) -> Result<(i128, u32, usize), NumError> {
    let b = text.as_bytes();
    let (mut mant, mut digits, mut scale, mut seen_dot) = (0i128, 0usize, 0u32, false);
    while i < b.len() {
        let c = b[i];
        if c.is_ascii_digit() {
            if digits >= 30 {
                return err(col(text, i), "too many digits");
            }
            mant = mant * 10 + (c - b'0') as i128;
            digits += 1;
            if seen_dot {
                scale += 1;
            }
        } else if c == b'.' && !seen_dot {
            seen_dot = true;
        } else if c == b',' {
            return err(
                col(text, i),
                "',' is not accepted; the decimal separator is '.' and digits are not grouped",
            );
        } else {
            break;
        }
        i += 1;
    }
    if digits == 0 {
        return match text[i..].chars().next() {
            Some(c) => err(col(text, i), format!("expected a number, found '{c}'")),
            None => err(col(text, i), "expected a number"),
        };
    }
    Ok((mant, scale, i))
}

/// Skip blanks, then scan an alphabetic unit suffix (possibly empty) from byte `i`. Returns the
/// suffix, its 1-based column and the end offset (just after the suffix). Rejects `e` exponents.
pub(crate) fn scan_suffix(text: &str, mut i: usize) -> Result<(&str, usize, usize), NumError> {
    let b = text.as_bytes();
    while i < b.len() && is_blank(b[i]) {
        i += 1;
    }
    let col_ = col(text, i);
    let start = i;
    while i < b.len() && b[i].is_ascii_alphabetic() {
        i += 1;
    }
    let suffix = &text[start..i];
    if (suffix == "e" || suffix == "E") && b.get(i).is_some_and(|c| c.is_ascii_digit() || *c == b'-' || *c == b'+') {
        return err(col_, "exponent notation ('e') is not supported");
    }
    Ok((suffix, col_, i))
}

/// Scan `text` in place, without allocating. With `allow_tail` false the text must be exactly
/// `[+-]digits[.digits]`: no spaces and no suffix.
fn split(text: &str, allow_tail: bool) -> Result<Split<'_>, NumError> {
    let b = text.as_bytes();
    let mut i = 0;
    if allow_tail {
        while i < b.len() && is_blank(b[i]) {
            i += 1;
        }
    }
    let mut neg = false;
    if i < b.len() && (b[i] == b'-' || b[i] == b'+') {
        neg = b[i] == b'-';
        i += 1;
    }
    let num_col = col(text, i);
    let (mant, scale, end) = scan_digits(text, i)?;
    i = end;
    let mut suffix = "";
    let mut suffix_col = col(text, i);
    if allow_tail {
        let (sfx, sfx_col, end) = scan_suffix(text, i)?;
        suffix = sfx;
        suffix_col = sfx_col;
        i = end;
        while i < b.len() && is_blank(b[i]) {
            i += 1;
        }
    }
    if let Some(c) = text[i..].chars().next() {
        let msg = if c == '.' {
            "a second '.' in the number".to_string()
        } else if !c.is_ascii() {
            format!("'{c}' is not an ASCII digit or letter; digit grouping and locale digits are not accepted")
        } else {
            format!("unexpected '{c}'")
        };
        return err(col(text, i), msg);
    }
    Ok(Split { neg, mant, scale, suffix, suffix_col, num_col })
}
