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

struct Split {
    neg: bool,
    mant: i128,
    scale: u32,
    suffix: String,
    suffix_col: usize,
}

/// Parse a length such as `10mil`, `0.1in`, `25um`, `1.5mm` or a bare number in `default_unit`.
pub fn parse_length(text: &str, default_unit: LengthUnit) -> Result<Nm, NumError> {
    let s = split(text)?;
    let unit = match s.suffix.as_str() {
        "" => default_unit,
        "mm" => LengthUnit::Mm,
        "mil" => LengthUnit::Mil,
        "in" => LengthUnit::In,
        "um" => LengthUnit::Um,
        o => return err(s.suffix_col, format!("unknown length unit '{o}' (use mm, mil, in or um)")),
    };
    scaled(&s, unit.nm() as i128, text)
}

/// Parse an angle such as `45deg` or a bare number in degrees; the result is in `Udeg`.
pub fn parse_angle(text: &str) -> Result<Udeg, NumError> {
    let s = split(text)?;
    match s.suffix.as_str() {
        "" | "deg" => {}
        o => return err(s.suffix_col, format!("unknown angle unit '{o}' (use deg)")),
    }
    scaled(&s, UDEG_PER_DEG as i128, text)
}

/// value = mant / 10^scale * factor, rounded half away from zero.
fn scaled(s: &Split, factor: i128, text: &str) -> Result<i64, NumError> {
    let end = text.chars().count() + 1;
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

fn split(text: &str) -> Result<Split, NumError> {
    let chars: Vec<char> = text.chars().collect();
    let mut i = 0;
    while i < chars.len() && chars[i] == ' ' {
        i += 1;
    }
    let mut neg = false;
    if i < chars.len() && (chars[i] == '-' || chars[i] == '+') {
        neg = chars[i] == '-';
        i += 1;
    }
    let mut mant: i128 = 0;
    let mut digits = 0usize;
    let mut scale = 0u32;
    let mut seen_dot = false;
    while i < chars.len() {
        let c = chars[i];
        if c.is_ascii_digit() {
            if digits >= 30 {
                return err(i + 1, "too many digits");
            }
            mant = mant * 10 + (c as u8 - b'0') as i128;
            digits += 1;
            if seen_dot {
                scale += 1;
            }
        } else if c == '.' && !seen_dot {
            seen_dot = true;
        } else if c == ',' {
            return err(
                i + 1,
                "',' is not accepted; the decimal separator is '.' and digits are not grouped",
            );
        } else {
            break;
        }
        i += 1;
    }
    if digits == 0 {
        return match chars.get(i) {
            Some(c) => err(i + 1, format!("expected a number, found '{c}'")),
            None => err(i + 1, "expected a number"),
        };
    }
    while i < chars.len() && chars[i] == ' ' {
        i += 1;
    }
    let suffix_col = i + 1;
    let mut suffix = String::new();
    while i < chars.len() && chars[i].is_ascii_alphabetic() {
        suffix.push(chars[i].to_ascii_lowercase());
        i += 1;
    }
    while i < chars.len() && chars[i] == ' ' {
        i += 1;
    }
    if let Some(c) = chars.get(i) {
        let msg = if *c == '.' {
            "a second '.' in the number".to_string()
        } else if !c.is_ascii() {
            format!("'{c}' is not an ASCII digit or letter; digit grouping and locale digits are not accepted")
        } else {
            format!("unexpected '{c}'")
        };
        return err(i + 1, msg);
    }
    Ok(Split { neg, mant, scale, suffix, suffix_col })
}
