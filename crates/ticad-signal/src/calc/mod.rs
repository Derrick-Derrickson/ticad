//! Stand-alone engineering calculators (ARCH_SIG_004) and the typed quantities they share.
//!
//! Board lengths are [`Nm`] like everywhere else. The electrical and thermal quantities are
//! newtypes over `f64` so that a current cannot be passed where a temperature is wanted; their
//! `Display` writes the value with its unit. Calculator results are estimates for the engineer to
//! read; none of them decides geometry.

pub mod auxiliary;
pub mod current;
pub mod spacing;
pub mod via;
pub mod wave;

use std::fmt;

use ticad_model::Nm;

/// Resistivity of annealed copper at 20 degC, ohm metres (IEC 60028, the IACS standard).
pub const COPPER_RESISTIVITY_20C: f64 = 1.724e-8;
/// Temperature coefficient of resistance of annealed copper at 20 degC, per degC (IEC 60028).
pub const COPPER_TEMP_COEFFICIENT: f64 = 0.003_93;
/// Square millimetres in one square mil.
const MM2_PER_MIL2: f64 = 0.000_645_16;

/// Why a calculator could not answer, as one plain sentence.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CalcError(pub String);

impl fmt::Display for CalcError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for CalcError {}

macro_rules! quantity {
    ($(#[$doc:meta])* $name:ident, $unit:literal) => {
        $(#[$doc])*
        #[derive(Clone, Copy, Debug, PartialEq, PartialOrd)]
        pub struct $name(pub f64);

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(&format_si(self.0, $unit))
            }
        }
    };
}

quantity!(/// Current in amperes.
    Amps, "A");
quantity!(/// Time in seconds.
    Seconds, "s");
quantity!(/// Resistance in ohms.
    Ohms, "Ω");
quantity!(/// Potential difference in volts.
    Volts, "V");
quantity!(/// Power in watts.
    Watts, "W");
quantity!(/// Thermal resistance, kelvin of temperature difference per watt of heat flow.
    ThermalResistance, "K/W");
quantity!(/// Capacitance in farads.
    Farads, "F");
quantity!(/// Inductance in henries.
    Henries, "H");

/// A temperature in degrees Celsius.
#[derive(Clone, Copy, Debug, PartialEq, PartialOrd)]
pub struct Celsius(pub f64);

/// A temperature rise above the surroundings, in degrees Celsius.
#[derive(Clone, Copy, Debug, PartialEq, PartialOrd)]
pub struct Rise(pub f64);

/// A conductor cross-section, in square millimetres.
#[derive(Clone, Copy, Debug, PartialEq, PartialOrd)]
pub struct Area(pub f64);

impl Area {
    pub fn from_mil2(mil2: f64) -> Area {
        Area(mil2 * MM2_PER_MIL2)
    }
    pub fn mil2(self) -> f64 {
        self.0 / MM2_PER_MIL2
    }
    /// The area of a circle of one mil diameter is one circular mil.
    pub fn circular_mils(self) -> f64 {
        self.mil2() * 4.0 / std::f64::consts::PI
    }
}

/// The cross-section of a rectangular conductor.
pub fn cross_section(width: Nm, thickness: Nm) -> Area {
    Area(width as f64 * 1e-6 * (thickness as f64 * 1e-6))
}

/// Resistance of `length` of copper of cross-section `area` at `temperature`.
pub fn copper_resistance(length: Nm, area: Area, temperature: Celsius) -> Ohms {
    let rho = COPPER_RESISTIVITY_20C * (1.0 + COPPER_TEMP_COEFFICIENT * (temperature.0 - 20.0));
    Ohms(rho * (length as f64 * 1e-9) / (area.0 * 1e-6))
}

/// `value` when it is a finite number above zero, else an error naming the quantity.
pub fn positive(name: &str, value: f64) -> Result<f64, CalcError> {
    if value.is_finite() && value > 0.0 {
        Ok(value)
    } else {
        Err(CalcError(format!("{name} must be a number above zero")))
    }
}

/// `value` to four significant digits with a p, n, µ, m or k prefix and a space before the unit.
pub fn format_si(value: f64, unit: &str) -> String {
    let magnitude = value.abs();
    let (scale, prefix) = match magnitude {
        m if m == 0.0 || !m.is_finite() => (1.0, ""),
        m if m < 0.999_95e-9 => (1e12, "p"),
        m if m < 0.999_95e-6 => (1e9, "n"),
        m if m < 0.999_95e-3 => (1e6, "µ"),
        m if m < 0.999_95 => (1e3, "m"),
        m if m < 999.95 => (1.0, ""),
        _ => (1e-3, "k"),
    };
    let v = value * scale;
    let whole = if v == 0.0 || !v.is_finite() { 1 } else { v.abs().log10().floor() as i64 + 1 };
    let decimals = (4 - whole).clamp(0, 6) as usize;
    let mut text = format!("{v:.decimals$}");
    if text.contains('.') {
        text.truncate(text.trim_end_matches('0').trim_end_matches('.').len());
    }
    format!("{text} {prefix}{unit}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn si_prefixes_and_four_digits() {
        assert_eq!(format_si(10.106_2, "A"), "10.11 A");
        assert_eq!(format_si(1.0, "s"), "1 s");
        assert_eq!(format_si(0.250_04, "s"), "250 ms");
        assert_eq!(format_si(0.000_049_257, "Ω"), "49.26 µΩ");
        assert_eq!(format_si(0.999_999, "W"), "1 W");
        assert_eq!(format_si(12_345.6, "V"), "12.35 kV");
        assert_eq!(format_si(100.0, "A"), "100 A");
        assert_eq!(format_si(0.0, "A"), "0 A");
        assert_eq!(format_si(0.599_53e-12, "F"), "0.5995 pF");
        assert_eq!(format_si(1.299_29e-9, "H"), "1.299 nH");
        assert_eq!(format_si(999.99e-9, "H"), "1 µH");
    }
}
