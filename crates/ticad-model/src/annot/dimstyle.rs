//! Dimension text and arrow styles (T1.118).
//!
//! A [`DimStyle`] holds the units, precision and affixes of a dimension's text, its tolerances,
//! an optional second unit shown in brackets, and the arrow, text and extension-line parameters.
//! Each dimension carries its own copy. The board holds the defaults, which a new dimension
//! copies, so changing a default never changes an existing dimension. Numbers are formatted by
//! [`format_length`] (T1.022); the style is stored in the board's extension properties by
//! [`DimStyle::to_value`] and read back by [`DimStyle::from_value`].

use crate::ext::Value;
use crate::numeric::{format_length, LengthUnit};
use crate::units::Nm;
use std::collections::BTreeMap;

/// Default arrow length (1 mm).
pub const ARROW_SIZE: Nm = 1_000_000;

/// Tolerance shown after the value. The magnitudes are positive.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Tolerance {
    #[default]
    None,
    /// `±t`.
    Symmetric(Nm),
    /// `+plus/-minus`.
    Asymmetric { plus: Nm, minus: Nm },
}

/// A tolerance as the text a user types and a dimension reads back: `none`, `±0.05` (symmetric)
/// or `+0.1/-0` (asymmetric). The magnitudes are millimetres, to at most six decimals.
pub fn tolerance_text(t: Tolerance) -> String {
    match t {
        Tolerance::None => "none".to_owned(),
        Tolerance::Symmetric(x) => format!("±{}", mm_text(x)),
        Tolerance::Asymmetric { plus, minus } => format!("+{}/-{}", mm_text(plus), mm_text(minus)),
    }
}

/// Reads a tolerance written by [`tolerance_text`] (`+-` is accepted for `±`). None if malformed.
pub fn parse_tolerance(s: &str) -> Option<Tolerance> {
    let s = s.trim();
    if s == "none" {
        return Some(Tolerance::None);
    }
    if let Some(rest) = s.strip_prefix('±').or_else(|| s.strip_prefix("+-")) {
        return mm_nm(rest).map(Tolerance::Symmetric);
    }
    let (plus, minus) = s.strip_prefix('+')?.split_once("/-")?;
    Some(Tolerance::Asymmetric { plus: mm_nm(plus)?, minus: mm_nm(minus)? })
}

/// A non-negative millimetre decimal (at most six places) as nanometres.
fn mm_nm(s: &str) -> Option<Nm> {
    let (whole, frac) = s.split_once('.').unwrap_or((s, ""));
    let digits = |x: &str| x.chars().all(|c| c.is_ascii_digit());
    if (whole.is_empty() && frac.is_empty()) || frac.len() > 6 || !digits(whole) || !digits(frac) {
        return None;
    }
    let whole: Nm = if whole.is_empty() { 0 } else { whole.parse().ok()? };
    let frac: Nm = format!("{frac:0<6}").parse().ok()?;
    whole.checked_mul(1_000_000)?.checked_add(frac)
}

/// Nanometres as a millimetre decimal without trailing zeros (`0.05`, `1`).
fn mm_text(nm: Nm) -> String {
    let (whole, frac) = (nm / 1_000_000, nm % 1_000_000);
    if frac == 0 {
        whole.to_string()
    } else {
        format!("{whole}.{frac:06}").trim_end_matches('0').to_owned()
    }
}

/// Shape at each end of the dimension line.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum ArrowKind {
    /// Two wings at each end.
    #[default]
    Closed,
    /// A short stroke across the line at 45 degrees.
    Tick,
    None,
}

/// The name of an arrow kind in commands and settings.
pub fn arrow_name(k: ArrowKind) -> &'static str {
    match k {
        ArrowKind::Closed => "closed",
        ArrowKind::Tick => "tick",
        ArrowKind::None => "none",
    }
}

/// The arrow kind a name stands for (see [`arrow_name`]).
pub fn arrow_from_name(s: &str) -> Option<ArrowKind> {
    Some(match s {
        "closed" => ArrowKind::Closed,
        "tick" => ArrowKind::Tick,
        "none" => ArrowKind::None,
        _ => return None,
    })
}

/// The name of a text orientation in commands and settings.
pub fn orientation_name(o: TextOrientation) -> &'static str {
    match o {
        TextOrientation::Aligned => "aligned",
        TextOrientation::Horizontal => "horizontal",
    }
}

/// The text orientation a name stands for (see [`orientation_name`]).
pub fn orientation_from_name(s: &str) -> Option<TextOrientation> {
    Some(match s {
        "aligned" => TextOrientation::Aligned,
        "horizontal" => TextOrientation::Horizontal,
        _ => return None,
    })
}

/// Whether the text follows the dimension line or is drawn horizontally.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum TextOrientation {
    #[default]
    Aligned,
    Horizontal,
}

/// Text, arrow and extension-line style of one dimension.
#[derive(Clone, Debug, PartialEq)]
pub struct DimStyle {
    pub unit: LengthUnit,
    /// Decimals. None keeps up to six, trailing zeros removed (the plain text of earlier versions).
    pub precision: Option<u32>,
    pub prefix: String,
    pub suffix: String,
    pub tolerance: Tolerance,
    /// Second unit, shown in brackets beside the first.
    pub second_unit: Option<LengthUnit>,
    pub arrow: ArrowKind,
    pub arrow_size: Nm,
    pub text_size: Nm,
    /// Distance of the text from the dimension line, along its normal, nm.
    pub text_offset: Nm,
    pub text_orientation: TextOrientation,
    /// Gap between a measured point and the start of its extension line, nm.
    pub ext_offset: Nm,
}

impl Default for DimStyle {
    fn default() -> DimStyle {
        DimStyle {
            unit: LengthUnit::Mm,
            precision: None,
            prefix: String::new(),
            suffix: String::new(),
            tolerance: Tolerance::None,
            second_unit: None,
            arrow: ArrowKind::Closed,
            arrow_size: ARROW_SIZE,
            text_size: 1_000_000,
            text_offset: 0,
            text_orientation: TextOrientation::Aligned,
            ext_offset: 0,
        }
    }
}

/// Decimals of a second unit's value. Chosen per unit, so that a value in inches or mils keeps
/// the resolution a reader needs (10 mm is `0.394in`, not `0.39in`) whatever the primary precision.
pub fn second_precision(unit: LengthUnit) -> u32 {
    match unit {
        LengthUnit::Mm => 2,
        LengthUnit::Mil => 1,
        LengthUnit::In => 3,
        LengthUnit::Um => 0,
    }
}

/// The number of `nm` in `unit`, without the unit suffix.
pub fn value_text(nm: Nm, unit: LengthUnit, precision: Option<u32>) -> String {
    match precision {
        Some(p) => strip_unit(format_length(nm, unit, p), unit),
        None => {
            let s = strip_unit(format_length(nm, unit, 6), unit);
            if s.contains('.') {
                s.trim_end_matches('0').trim_end_matches('.').to_owned()
            } else {
                s
            }
        }
    }
}

fn strip_unit(s: String, unit: LengthUnit) -> String {
    match s.strip_suffix(unit.suffix()) {
        Some(v) => v.to_owned(),
        None => s,
    }
}

impl DimStyle {
    /// The value in the style's unit, then the second unit in brackets if one is set. This is
    /// what a table length cell shows; a dimension's text adds the affixes and tolerance.
    pub fn length_text(&self, nm: Nm) -> String {
        format!("{}{}", value_text(nm, self.unit, self.precision), self.second_text(nm))
    }

    /// The text of a dimension measuring `nm`: prefix, value, tolerance, second unit, suffix.
    pub fn text(&self, nm: Nm) -> String {
        let v = |x: Nm| value_text(x, self.unit, self.precision);
        let tol = match self.tolerance {
            Tolerance::None => String::new(),
            Tolerance::Symmetric(t) => format!(" ±{}", v(t)),
            Tolerance::Asymmetric { plus, minus } => format!(" +{}/-{}", v(plus), v(minus)),
        };
        format!("{}{}{}{}{}", self.prefix, v(nm), tol, self.second_text(nm), self.suffix)
    }

    /// " [value unit]" for the second unit, or nothing. The second unit has its own precision
    /// (see [`second_precision`]), not the primary unit's.
    fn second_text(&self, nm: Nm) -> String {
        match self.second_unit {
            Some(u) => format!(" [{}]", format_length(nm, u, second_precision(u))),
            None => String::new(),
        }
    }

    /// The style as an extension-property map.
    pub fn to_value(&self) -> Value {
        let mut m = BTreeMap::new();
        let s = |x: &str| Value::Str(x.to_owned());
        let (tol, plus, minus) = match self.tolerance {
            Tolerance::None => ("none", 0, 0),
            Tolerance::Symmetric(t) => ("sym", t, 0),
            Tolerance::Asymmetric { plus, minus } => ("asym", plus, minus),
        };
        m.insert("unit".to_owned(), s(self.unit.suffix()));
        m.insert("precision".to_owned(), Value::Int(self.precision.map_or(-1, i64::from)));
        m.insert("prefix".to_owned(), s(&self.prefix));
        m.insert("suffix".to_owned(), s(&self.suffix));
        m.insert("tolerance".to_owned(), s(tol));
        m.insert("tol_plus".to_owned(), Value::Length(plus));
        m.insert("tol_minus".to_owned(), Value::Length(minus));
        m.insert("second".to_owned(), s(self.second_unit.map_or("", LengthUnit::suffix)));
        m.insert(
            "arrow".to_owned(),
            s(match self.arrow {
                ArrowKind::Closed => "closed",
                ArrowKind::Tick => "tick",
                ArrowKind::None => "none",
            }),
        );
        m.insert("arrow_size".to_owned(), Value::Length(self.arrow_size));
        m.insert("text_size".to_owned(), Value::Length(self.text_size));
        m.insert("text_offset".to_owned(), Value::Length(self.text_offset));
        m.insert(
            "text_orient".to_owned(),
            s(match self.text_orientation {
                TextOrientation::Aligned => "aligned",
                TextOrientation::Horizontal => "horizontal",
            }),
        );
        m.insert("ext_offset".to_owned(), Value::Length(self.ext_offset));
        Value::Map(m)
    }

    /// Reads a style written by [`DimStyle::to_value`]. None if a key is missing or malformed.
    pub fn from_value(v: &Value) -> Option<DimStyle> {
        let Value::Map(m) = v else { return None };
        let s = |k: &str| match m.get(k) {
            Some(Value::Str(x)) => Some(x.as_str()),
            _ => None,
        };
        let l = |k: &str| match m.get(k) {
            Some(Value::Length(x)) => Some(*x),
            _ => None,
        };
        let unit = |x: &str| match x {
            "mm" => Some(LengthUnit::Mm),
            "mil" => Some(LengthUnit::Mil),
            "in" => Some(LengthUnit::In),
            "um" => Some(LengthUnit::Um),
            _ => None,
        };
        let tolerance = match s("tolerance")? {
            "sym" => Tolerance::Symmetric(l("tol_plus")?),
            "asym" => Tolerance::Asymmetric { plus: l("tol_plus")?, minus: l("tol_minus")? },
            _ => Tolerance::None,
        };
        let precision = match m.get("precision") {
            // Clamped to the most decimals format_length shows (9), not truncated.
            Some(Value::Int(p)) if *p >= 0 => Some((*p).min(9) as u32),
            Some(Value::Int(_)) => None,
            _ => return None,
        };
        let second_unit = match s("second")? {
            "" => None,
            u => Some(unit(u)?),
        };
        Some(DimStyle {
            unit: unit(s("unit")?)?,
            precision,
            prefix: s("prefix")?.to_owned(),
            suffix: s("suffix")?.to_owned(),
            tolerance,
            second_unit,
            arrow: match s("arrow")? {
                "tick" => ArrowKind::Tick,
                "none" => ArrowKind::None,
                _ => ArrowKind::Closed,
            },
            arrow_size: l("arrow_size")?,
            text_size: l("text_size")?,
            text_offset: l("text_offset")?,
            text_orientation: match s("text_orient")? {
                "horizontal" => TextOrientation::Horizontal,
                _ => TextOrientation::Aligned,
            },
            ext_offset: l("ext_offset")?,
        })
    }
}
