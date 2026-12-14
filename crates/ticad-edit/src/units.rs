//! Display unit and precision as editor state (REQ_BRD_062, REQ_UI_070). Only text in and out
//! changes; stored geometry is always nanometres.

use std::sync::{Arc, Mutex};
use ticad_model::numeric::{LengthUnit, format_length, parse_length};

/// Fixed decimal precision for read-only readouts per UIG-126:
/// mm 4 decimals, mil 2, inch 5, µm 1.
pub fn readout_precision(unit: LengthUnit) -> u32 {
    match unit {
        LengthUnit::Mm => 4,
        LengthUnit::Mil => 2,
        LengthUnit::In => 5,
        LengthUnit::Um => 1,
    }
}

/// Human-facing unit suffix for readouts and fields (UIG-124).
pub fn display_unit_label(unit: LengthUnit) -> &'static str {
    match unit {
        LengthUnit::Mm => "mm",
        LengthUnit::Mil => "mil",
        LengthUnit::In => "in",
        LengthUnit::Um => "µm",
    }
}

/// Unit and decimals used to read bare lengths and to write lengths in replies.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DisplayUnits {
    pub unit: LengthUnit,
    pub precision: u32,
}

impl Default for DisplayUnits {
    /// Millimetres, 6 decimals (exact to the nanometre), so scripts keep their meaning.
    fn default() -> Self {
        DisplayUnits { unit: LengthUnit::Mm, precision: 6 }
    }
}

impl DisplayUnits {
    pub fn new(unit: LengthUnit, precision: u32) -> DisplayUnits {
        DisplayUnits { unit, precision }
    }

    /// Text for a length, in the display unit.
    pub fn format(&self, nm: i64) -> String {
        format_length(nm, self.unit, self.precision)
    }

    /// Fixed-precision read-only readout with a space before the unit (UIG-124, UIG-126).
    pub fn format_readout(&self, nm: i64) -> String {
        let s = format_length(nm, self.unit, readout_precision(self.unit));
        let num = s.strip_suffix(self.unit.suffix()).unwrap_or(&s);
        format!("{num} {}", display_unit_label(self.unit))
    }

    /// Signed fixed-precision read-only readout (`+` prefix for positive non-zero values).
    pub fn format_readout_signed(&self, nm: i64) -> String {
        let s = format_length(nm, self.unit, readout_precision(self.unit));
        let num = s.strip_suffix(self.unit.suffix()).unwrap_or(&s);
        let prefix = if nm > 0 && num.bytes().any(|b| b.is_ascii_digit() && b != b'0') {
            "+"
        } else {
            ""
        };
        format!("{prefix}{num} {}", display_unit_label(self.unit))
    }

    /// Text for a coordinate pair, `x,y`.
    pub fn format_xy(&self, x: i64, y: i64) -> String {
        format!("{},{}", self.format(x), self.format(y))
    }

    /// Read a length; a bare number is in the display unit, a suffix overrides it.
    pub fn parse(&self, text: &str) -> Result<i64, String> {
        parse_length(text, self.unit).map_err(|e| e.to_string())
    }
}

/// Shared, switchable handle: the registry and the handlers it runs see the same value.
#[derive(Clone, Debug, Default)]
pub struct UnitsHandle(Arc<Mutex<DisplayUnits>>);

impl UnitsHandle {
    pub fn get(&self) -> DisplayUnits {
        *self.0.lock().unwrap()
    }
    pub fn set(&self, u: DisplayUnits) {
        *self.0.lock().unwrap() = u;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn readout_precision_and_unit_labels_match_uig() {
        assert_eq!(readout_precision(LengthUnit::Mm), 4);
        assert_eq!(readout_precision(LengthUnit::Mil), 2);
        assert_eq!(readout_precision(LengthUnit::In), 5);
        assert_eq!(readout_precision(LengthUnit::Um), 1);

        assert_eq!(display_unit_label(LengthUnit::Mm), "mm");
        assert_eq!(display_unit_label(LengthUnit::Mil), "mil");
        assert_eq!(display_unit_label(LengthUnit::In), "in");
        assert_eq!(display_unit_label(LengthUnit::Um), "µm");
    }

    #[test]
    fn format_readout_uses_fixed_precision_and_space_before_unit() {
        let mm = DisplayUnits::new(LengthUnit::Mm, 6);
        assert_eq!(mm.format_readout(0), "0.0000 mm");
        assert_eq!(mm.format_readout(5_000_000), "5.0000 mm");
        assert_eq!(mm.format_readout(-2_500_000), "-2.5000 mm");

        let mil = DisplayUnits::new(LengthUnit::Mil, 1);
        assert_eq!(mil.format_readout(25_400), "1.00 mil");

        let inch = DisplayUnits::new(LengthUnit::In, 2);
        assert_eq!(inch.format_readout(25_400_000), "1.00000 in");

        let um = DisplayUnits::new(LengthUnit::Um, 0);
        assert_eq!(um.format_readout(1_500), "1.5 µm");
    }

    #[test]
    fn format_readout_signed_prefixes_positive_nonzero_values_only() {
        let mm = DisplayUnits::new(LengthUnit::Mm, 6);
        assert_eq!(mm.format_readout_signed(0), "0.0000 mm");
        assert_eq!(mm.format_readout_signed(1), "0.0000 mm");
        assert_eq!(mm.format_readout_signed(5_000_000), "+5.0000 mm");
        assert_eq!(mm.format_readout_signed(-5_000_000), "-5.0000 mm");
    }
}
