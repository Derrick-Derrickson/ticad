//! Gerber coordinate units, digit format, rounding, and overflow checks (T2.562, REQ_OUT_006, REQ_OUT_007).

use super::settings::{GerberSettings, GerberUnits};
use ticad_model::{Nm, Point};

/// Validated Gerber coordinate format: unit, integer digits, and decimal digits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GerberFormat {
    pub units: GerberUnits,
    pub integer_digits: u8,
    pub decimal_digits: u8,
}

impl Default for GerberFormat {
    fn default() -> Self {
        Self {
            units: GerberUnits::Mm,
            integer_digits: 4,
            decimal_digits: 6,
        }
    }
}

impl GerberFormat {
    /// Construct and validate a Gerber coordinate format.
    ///
    /// Both `integer_digits` and `decimal_digits` must be in `1..=6` per the RS-274X / X2 `%FS` syntax.
    pub fn new(units: GerberUnits, integer_digits: u8, decimal_digits: u8) -> Result<Self, String> {
        if !(1..=6).contains(&integer_digits) {
            return Err(format!(
                "invalid Gerber integer_digits `{integer_digits}` (expected 1..=6)"
            ));
        }
        if !(1..=6).contains(&decimal_digits) {
            return Err(format!(
                "invalid Gerber decimal_digits `{decimal_digits}` (expected 1..=6)"
            ));
        }
        Ok(Self {
            units,
            integer_digits,
            decimal_digits,
        })
    }

    /// Build a [`GerberFormat`] from [`GerberSettings`].
    pub fn from_settings(settings: &GerberSettings) -> Result<Self, String> {
        Self::new(
            settings.units,
            settings.integer_digits,
            settings.decimal_digits,
        )
    }

    /// Return the `%FSLAX..Y..*%` format specification line.
    pub fn format_spec_directive(&self) -> String {
        format!(
            "%FSLAX{i}{d}Y{i}{d}*%\n",
            i = self.integer_digits,
            d = self.decimal_digits
        )
    }

    /// Return the `%MOMM*%` or `%MOIN*%` unit directive line.
    pub fn unit_directive(&self) -> &'static str {
        match self.units {
            GerberUnits::Mm => "%MOMM*%\n",
            GerberUnits::Inch => "%MOIN*%\n",
        }
    }

    /// Scale a nanometre value into integer format units, rounding to nearest with a fixed tie
    /// rule (half away from zero).
    pub fn scale_nm(&self, val_nm: i128) -> i128 {
        let denom: u128 = match self.units {
            GerberUnits::Mm => 1_000_000,
            GerberUnits::Inch => 25_400_000,
        };
        let scale = 10u128.pow(self.decimal_digits as u32);
        let abs_scaled = (val_nm.unsigned_abs() * scale + denom / 2) / denom;
        if val_nm < 0 {
            -(abs_scaled as i128)
        } else {
            abs_scaled as i128
        }
    }

    /// Format a single coordinate value in Gerber integer-coordinate syntax, refusing any value
    /// that overflows `integer_digits.decimal_digits`.
    pub fn fmt_coord(&self, val_nm: i128) -> Result<String, String> {
        let scaled = self.scale_nm(val_nm);
        let total_digits = self.integer_digits as u32 + self.decimal_digits as u32;
        let limit = 10u128.pow(total_digits);
        if scaled.unsigned_abs() >= limit {
            let unit_label = match self.units {
                GerberUnits::Mm => "mm",
                GerberUnits::Inch => "inch",
            };
            return Err(format!(
                "coordinate {val_nm} nm overflows {}.{} {unit_label} format (max < 10^{} {unit_label}); raise setting `integer_digits` (Gerber plots) or `coordinate_format` (Gerber drill files)",
                self.integer_digits, self.decimal_digits, self.integer_digits
            ));
        }
        Ok(scaled.to_string())
    }

    /// Format a board point `(x, y)` in Gerber Y-up coordinates `X<x>Y<-y>`.
    pub fn fmt_xy(&self, p: Point) -> Result<String, String> {
        let x = self.fmt_coord(p.x as i128)?;
        let y = self.fmt_coord(-(p.y as i128))?;
        Ok(format!("X{x}Y{y}"))
    }

    /// Format a dimension (aperture diameter, macro coordinate, or line width) in the configured
    /// units with `decimal_digits` precision, stripping trailing fractional zeros.
    pub fn fmt_dim(&self, val_nm: i128) -> String {
        let scaled = self.scale_nm(val_nm);
        if scaled == 0 {
            return "0".to_string();
        }
        let neg = scaled < 0;
        let abs = scaled.unsigned_abs();
        let scale = 10u128.pow(self.decimal_digits as u32);
        let int_part = abs / scale;
        let frac_part = abs % scale;
        let mut s = String::new();
        if neg {
            s.push('-');
        }
        s.push_str(&int_part.to_string());
        if frac_part != 0 {
            let f = format!("{frac_part:0width$}", width = self.decimal_digits as usize);
            s.push('.');
            s.push_str(f.trim_end_matches('0'));
        }
        s
    }

    /// Format an aperture dimension from `Nm`.
    pub fn fmt_nm_dim(&self, val_nm: Nm) -> String {
        self.fmt_dim(val_nm as i128)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rounding_tie_rule_is_half_away_from_zero() {
        // 5 decimal digits in mm: 1 unit = 10 nm, half-way tie = 5 nm.
        let f = GerberFormat::new(GerberUnits::Mm, 4, 5).unwrap();
        assert_eq!(f.scale_nm(15), 2);
        assert_eq!(f.scale_nm(-15), -2);
        assert_eq!(f.scale_nm(14), 1);
        assert_eq!(f.scale_nm(-14), -1);
    }

    #[test]
    fn overflow_is_refused_never_truncated() {
        let f = GerberFormat::new(GerberUnits::Mm, 1, 5).unwrap();
        // Max < 10 mm -> 9.99999 mm fits, 10 mm overflows.
        assert_eq!(f.fmt_coord(9_999_990).unwrap(), "999999");
        assert!(f.fmt_coord(10_000_000).is_err());
        assert!(f.fmt_coord(-10_000_000).is_err());
    }

    #[test]
    fn inch_conversion_exact_for_25_4_mm() {
        let f = GerberFormat::new(GerberUnits::Inch, 2, 6).unwrap();
        assert_eq!(f.fmt_coord(25_400_000).unwrap(), "1000000");
        assert_eq!(f.fmt_dim(25_400_000), "1");
        assert_eq!(f.fmt_dim(12_700_000), "0.5");
    }

    #[test]
    fn invalid_digit_counts_rejected() {
        assert!(GerberFormat::new(GerberUnits::Mm, 0, 6).is_err());
        assert!(GerberFormat::new(GerberUnits::Mm, 7, 6).is_err());
        assert!(GerberFormat::new(GerberUnits::Mm, 4, 0).is_err());
        assert!(GerberFormat::new(GerberUnits::Mm, 4, 7).is_err());
    }
}
