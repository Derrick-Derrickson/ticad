//! The auxiliary calculators (REQ_RUL_217, ARCH_SIG_004): RF attenuators, regulator feedback
//! dividers, E-series values, resistor colour codes, cable size and galvanic corrosion. Each is a
//! pure function; only the galvanic table is data (`data/galvanic.toml`).
//!
//! The file is not called `aux.rs` because Windows cannot hold a file of that name (REQ_UI_258).

use std::sync::OnceLock;

use ticad_model::Nm;

use super::{copper_resistance, format_si, positive, Amps, Area, CalcError, Celsius, Ohms, Volts};

/// A ratio of powers in decibels.
#[derive(Clone, Copy, Debug, PartialEq, PartialOrd)]
pub struct Decibels(pub f64);

/// A resistance with the M and G prefixes that resistors need.
pub fn ohms_text(r: Ohms) -> String {
    match r.0.abs() {
        v if v >= 0.999_95e9 => format_si(r.0 / 1e9, "GΩ"),
        v if v >= 0.999_95e6 => format_si(r.0 / 1e6, "MΩ"),
        _ => r.to_string(),
    }
}

// --- RF attenuators --------------------------------------------------------------------------

/// The attenuation above which the networks are no longer buildable resistors.
const MOST_DB: f64 = 200.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AttenuatorKind {
    Pi,
    Tee,
    BridgedTee,
}

/// The resistors of an attenuator, from the input side to the output side.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Attenuator {
    Pi { shunt_in: Ohms, series: Ohms, shunt_out: Ohms },
    Tee { series_in: Ohms, shunt: Ohms, series_out: Ohms },
    /// Two equal series arms, `bridge` across both and `shunt` from their middle to ground.
    BridgedTee { arm: Ohms, bridge: Ohms, shunt: Ohms },
}

/// The resistors that lose `attenuation` while presenting `z_in` and `z_out` when terminated.
pub fn attenuator(kind: AttenuatorKind, attenuation: Decibels, z_in: Ohms, z_out: Ohms) -> Result<Attenuator, CalcError> {
    let db = positive("the attenuation", attenuation.0)?;
    let z1 = positive("the input impedance", z_in.0)?;
    let z2 = positive("the output impedance", z_out.0)?;
    if db > MOST_DB {
        return Err(CalcError(format!("the attenuation must be at most {MOST_DB} dB")));
    }
    // Voltage and power ratios.
    let k = 10f64.powf(db / 20.0);
    let n = k * k;
    if kind == AttenuatorKind::BridgedTee {
        if z1 != z2 {
            return Err(CalcError("a bridged tee has one impedance; give the same input and output impedance".into()));
        }
        return Ok(Attenuator::BridgedTee { arm: z_in, bridge: Ohms(z1 * (k - 1.0)), shunt: Ohms(z1 / (k - 1.0)) });
    }
    let ratio = z1.max(z2) / z1.min(z2);
    let least = 20.0 * (ratio.sqrt() + (ratio - 1.0).sqrt()).log10();
    if z1 != z2 && db <= least {
        return Err(CalcError(format!("matching {z1} Ω to {z2} Ω takes more than {least:.2} dB")));
    }
    let sum = (n + 1.0) / (n - 1.0);
    Ok(match kind {
        AttenuatorKind::Tee => {
            let shunt = 2.0 * (n * z1 * z2).sqrt() / (n - 1.0);
            Attenuator::Tee { series_in: Ohms(z1 * sum - shunt), shunt: Ohms(shunt), series_out: Ohms(z2 * sum - shunt) }
        }
        _ => {
            let series = (n - 1.0) / 2.0 * (z1 * z2 / n).sqrt();
            let shunt = |z: f64| Ohms(1.0 / (sum / z - 1.0 / series));
            Attenuator::Pi { shunt_in: shunt(z1), series: Ohms(series), shunt_out: shunt(z2) }
        }
    })
}

// --- E-series --------------------------------------------------------------------------------

/// The preferred-value series of IEC 60063.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ESeries {
    E3,
    E6,
    E12,
    E24,
    E48,
    E96,
    E192,
}

/// E24, which is not the rounded geometric series. E3, E6 and E12 are every 8th, 4th and 2nd.
const E24: [u16; 24] = [
    100, 110, 120, 130, 150, 160, 180, 200, 220, 240, 270, 300, 330, 360, 390, 430, 470, 510, 560, 620, 680, 750, 820, 910,
];
/// The values outside this range are refused, so that decades stay exact enough.
const SMALLEST_VALUE: f64 = 1e-15;
const LARGEST_VALUE: f64 = 1e15;

/// A value against its neighbours in a series.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Nearest {
    pub below: f64,
    pub nearest: f64,
    pub above: f64,
    /// How far `nearest` is from the value asked for.
    pub error_percent: f64,
}

/// `mantissa * 10^exponent`, dividing for negative exponents so that decimals round correctly.
fn scaled(mantissa: u16, exponent: i32) -> f64 {
    if exponent >= 0 {
        f64::from(mantissa) * 10f64.powi(exponent)
    } else {
        f64::from(mantissa) / 10f64.powi(-exponent)
    }
}

impl ESeries {
    pub const ALL: [ESeries; 7] =
        [ESeries::E3, ESeries::E6, ESeries::E12, ESeries::E24, ESeries::E48, ESeries::E96, ESeries::E192];

    pub fn name(self) -> &'static str {
        match self {
            ESeries::E3 => "e3",
            ESeries::E6 => "e6",
            ESeries::E12 => "e12",
            ESeries::E24 => "e24",
            ESeries::E48 => "e48",
            ESeries::E96 => "e96",
            ESeries::E192 => "e192",
        }
    }

    pub fn parse(name: &str) -> Result<ESeries, CalcError> {
        ESeries::ALL.into_iter().find(|s| s.name().eq_ignore_ascii_case(name.trim())).ok_or_else(|| {
            CalcError(format!("the series must be one of {}; got '{name}'", ESeries::ALL.map(ESeries::name).join(", ")))
        })
    }

    /// One decade, as three significant digits.
    fn mantissas(self) -> Vec<u16> {
        // E192 is the rounded geometric series but for 920, which rounds to 919.
        static E192: OnceLock<Vec<u16>> = OnceLock::new();
        let e192 = || {
            E192.get_or_init(|| {
                (0..192)
                    .map(|i| if i == 185 { 920 } else { (100.0 * 10f64.powf(f64::from(i) / 192.0)).round() as u16 })
                    .collect()
            })
            .iter()
            .copied()
        };
        match self {
            ESeries::E3 => E24.iter().copied().step_by(8).collect(),
            ESeries::E6 => E24.iter().copied().step_by(4).collect(),
            ESeries::E12 => E24.iter().copied().step_by(2).collect(),
            ESeries::E24 => E24.to_vec(),
            ESeries::E48 => e192().step_by(4).collect(),
            ESeries::E96 => e192().step_by(2).collect(),
            ESeries::E192 => e192().collect(),
        }
    }

    /// Every value of the series from `low` to `high`, ascending; none unless `0 < low <= high`.
    pub fn values_between(self, low: f64, high: f64) -> Vec<f64> {
        if !(low >= SMALLEST_VALUE / 100.0 && high <= LARGEST_VALUE * 100.0 && low <= high) {
            return Vec::new();
        }
        let decade = |v: f64| v.log10().floor() as i32 - 2;
        let (first, last) = (decade(low) - 1, decade(high) + 1);
        let mantissas = self.mantissas();
        (first..=last)
            .flat_map(|e| mantissas.iter().map(move |&m| scaled(m, e)))
            .filter(|&v| v >= low * (1.0 - 1e-9) && v <= high * (1.0 + 1e-9))
            .collect()
    }

    /// The series values at and around `value`.
    pub fn nearest(self, value: f64) -> Result<Nearest, CalcError> {
        positive("the value", value)?;
        if !(SMALLEST_VALUE..=LARGEST_VALUE).contains(&value) {
            return Err(CalcError(format!("the value must lie between {SMALLEST_VALUE:e} and {LARGEST_VALUE:e}")));
        }
        // The decade of the value and one either side hold both neighbours.
        let decade = value.log10().floor() as i32 - 2;
        let mantissas = self.mantissas();
        let around = || (decade - 1..=decade + 1).flat_map(|e| mantissas.iter().map(move |&m| scaled(m, e)));
        let below = around().take_while(|&v| v <= value * (1.0 + 1e-9)).last();
        let above = around().find(|&v| v >= value * (1.0 - 1e-9));
        let (Some(below), Some(above)) = (below, above) else {
            return Err(CalcError("no series value lies near this one".into()));
        };
        let nearest = if value - below <= above - value { below } else { above };
        Ok(Nearest { below, nearest, above, error_percent: (nearest / value - 1.0) * 100.0 })
    }
}

// --- Regulator feedback dividers -------------------------------------------------------------

/// How a regulator's output follows from its divider. `top` is the resistor on the output side and
/// `bottom` the one to ground.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Regulator {
    /// The reference is across `bottom`: `Vout = Vref (1 + top / bottom)`.
    Feedback,
    /// A three-terminal regulator such as the LM317: the reference is across `top` and the adjust
    /// pin current flows in `bottom`: `Vout = Vref (1 + bottom / top) + Iadj bottom`.
    ThreeTerminal { adjust_current: Amps },
}

impl Regulator {
    /// The range searched for the resistor across the reference, and the value preferred in it.
    pub fn reference_range(self) -> (Ohms, Ohms, Ohms) {
        match self {
            Regulator::Feedback => (Ohms(1e3), Ohms(100e3), Ohms(10e3)),
            Regulator::ThreeTerminal { .. } => (Ohms(100.0), Ohms(1e3), Ohms(240.0)),
        }
    }

    fn adjust_current(self) -> Result<f64, CalcError> {
        match self {
            Regulator::Feedback => Ok(0.0),
            Regulator::ThreeTerminal { adjust_current: Amps(i) } if i.is_finite() && i >= 0.0 => Ok(i),
            Regulator::ThreeTerminal { .. } => Err(CalcError("the adjust pin current must be zero or more".into())),
        }
    }
}

/// A divider and the voltage it gives.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Divider {
    pub top: Ohms,
    pub bottom: Ohms,
    pub output: Volts,
    /// How far the output is from the voltage asked for.
    pub error_percent: f64,
}

/// The output voltage of a regulator with this divider.
pub fn regulator_output(regulator: Regulator, vref: Volts, top: Ohms, bottom: Ohms) -> Result<Volts, CalcError> {
    let vref = positive("the reference voltage", vref.0)?;
    let top = positive("the top resistor", top.0)?;
    let bottom = positive("the bottom resistor", bottom.0)?;
    let adjust = regulator.adjust_current()?;
    Ok(Volts(match regulator {
        Regulator::Feedback => vref * (1.0 + top / bottom),
        Regulator::ThreeTerminal { .. } => vref * (1.0 + bottom / top) + adjust * bottom,
    }))
}

/// The divider of `series` resistors whose output is closest to `target`. A resistor that is given
/// is kept as it is and the other chosen for it; with neither given the resistor across the
/// reference is searched over [`Regulator::reference_range`].
pub fn design_divider(
    regulator: Regulator,
    vref: Volts,
    target: Volts,
    series: ESeries,
    top: Option<Ohms>,
    bottom: Option<Ohms>,
) -> Result<Divider, CalcError> {
    let v = positive("the reference voltage", vref.0)?;
    let out = positive("the output voltage", target.0)?;
    let adjust = regulator.adjust_current()?;
    if out <= v {
        return Err(CalcError("the output voltage must be above the reference voltage".into()));
    }
    for (name, r) in [("the top resistor", top), ("the bottom resistor", bottom)] {
        if let Some(r) = r {
            positive(name, r.0)?;
        }
    }
    let ideal_top = |b: f64| match regulator {
        Regulator::Feedback => b * (out / v - 1.0),
        Regulator::ThreeTerminal { .. } => v * b / (out - v - adjust * b),
    };
    let ideal_bottom = |t: f64| match regulator {
        Regulator::Feedback => t / (out / v - 1.0),
        Regulator::ThreeTerminal { .. } => (out - v) / (v / t + adjust),
    };
    // The series values either side of the ideal one; none where no resistor would do.
    let around = |ideal: f64| match series.nearest(ideal) {
        Ok(n) => vec![n.below, n.above],
        Err(_) => Vec::new(),
    };
    let (low, high, preferred) = regulator.reference_range();
    let references = || series.values_between(low.0, high.0);
    let pairs: Vec<(f64, f64)> = match (top, bottom) {
        (Some(_), Some(_)) => return Err(CalcError("give the top or the bottom resistor to design for, not both".into())),
        (Some(t), None) => around(ideal_bottom(t.0)).into_iter().map(|b| (t.0, b)).collect(),
        (None, Some(b)) => around(ideal_top(b.0)).into_iter().map(|t| (t, b.0)).collect(),
        (None, None) => match regulator {
            Regulator::Feedback => {
                references().into_iter().flat_map(|b| around(ideal_top(b)).into_iter().map(move |t| (t, b))).collect()
            }
            Regulator::ThreeTerminal { .. } => {
                references().into_iter().flat_map(|t| around(ideal_bottom(t)).into_iter().map(move |b| (t, b))).collect()
            }
        },
    };
    // Least error first; equal errors (the same ratio) by the reference resistor nearest the
    // preferred value. Errors are compared to a part in 10^9, so that rounding does not decide.
    let rank = |&(t, b): &(f64, f64)| -> Option<((i64, f64), Divider)> {
        let output = regulator_output(regulator, vref, Ohms(t), Ohms(b)).ok()?;
        let error = output.0 / out - 1.0;
        let reference = if regulator == Regulator::Feedback { b } else { t };
        let key = ((error.abs() * 1e9).round() as i64, (reference / preferred.0).ln().abs());
        Some((key, Divider { top: Ohms(t), bottom: Ohms(b), output, error_percent: error * 100.0 }))
    };
    pairs
        .iter()
        .filter_map(rank)
        .min_by(|(a, _), (b, _)| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)))
        .map(|(_, divider)| divider)
        .ok_or_else(|| CalcError("no divider of this series gives that voltage; check the values".into()))
}

// --- Resistor colour codes -------------------------------------------------------------------

/// A band colour of IEC 60062.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Colour {
    Black,
    Brown,
    Red,
    Orange,
    Yellow,
    Green,
    Blue,
    Violet,
    Grey,
    White,
    Gold,
    Silver,
    Pink,
}

/// Name, digit, power of ten as a multiplier, tolerance in percent, temperature coefficient in
/// ppm/K. The order is that of [`Colour`].
type BandRow = (Colour, &'static str, Option<u8>, i32, Option<f64>, Option<u32>);

#[rustfmt::skip]
const BANDS: [BandRow; 13] = [
    (Colour::Black,  "black",  Some(0), 0,  None,       Some(250)),
    (Colour::Brown,  "brown",  Some(1), 1,  Some(1.0),  Some(100)),
    (Colour::Red,    "red",    Some(2), 2,  Some(2.0),  Some(50)),
    (Colour::Orange, "orange", Some(3), 3,  Some(0.05), Some(15)),
    (Colour::Yellow, "yellow", Some(4), 4,  Some(0.02), Some(25)),
    (Colour::Green,  "green",  Some(5), 5,  Some(0.5),  Some(20)),
    (Colour::Blue,   "blue",   Some(6), 6,  Some(0.25), Some(10)),
    (Colour::Violet, "violet", Some(7), 7,  Some(0.1),  Some(5)),
    (Colour::Grey,   "grey",   Some(8), 8,  Some(0.01), Some(1)),
    (Colour::White,  "white",  Some(9), 9,  None,       None),
    (Colour::Gold,   "gold",   None,    -1, Some(5.0),  None),
    (Colour::Silver, "silver", None,    -2, Some(10.0), None),
    (Colour::Pink,   "pink",   None,    -3, None,       None),
];
/// The tolerance of a resistor without a tolerance band.
const NO_BAND_TOLERANCE: f64 = 20.0;
/// The temperature coefficient of a six-band code when none is asked for.
const DEFAULT_TEMPCO: u32 = 100;

impl Colour {
    fn row(self) -> &'static BandRow {
        &BANDS[self as usize]
    }

    pub fn name(self) -> &'static str {
        self.row().1
    }

    /// The colour of this name, ignoring case; `gray` and `purple` are accepted.
    pub fn parse(name: &str) -> Option<Colour> {
        let name = name.trim().to_ascii_lowercase();
        let name = match name.as_str() {
            "gray" => "grey",
            "purple" => "violet",
            other => other,
        };
        BANDS.iter().find(|r| r.1 == name).map(|r| r.0)
    }
}

/// What a colour code says.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ResistorCode {
    pub ohms: Ohms,
    pub tolerance_percent: f64,
    pub tempco_ppm: Option<u32>,
}

/// Read 3 to 6 bands.
pub fn decode_colours(bands: &[Colour]) -> Result<ResistorCode, CalcError> {
    let digits = match bands.len() {
        3 | 4 => 2,
        5 | 6 => 3,
        n => return Err(CalcError(format!("a resistor has 3 to 6 colour bands, not {n}"))),
    };
    let wrong = |colour: Colour, what: &str| CalcError(format!("{} is not a {what} colour", colour.name()));
    let mut value = 0u32;
    for &c in &bands[..digits] {
        value = value * 10 + u32::from(c.row().2.ok_or_else(|| wrong(c, "digit"))?);
    }
    let exponent = bands[digits].row().3;
    let ohms = if exponent >= 0 {
        f64::from(value) * 10f64.powi(exponent)
    } else {
        f64::from(value) / 10f64.powi(-exponent)
    };
    let tolerance_percent = match bands.get(digits + 1) {
        Some(&c) => c.row().4.ok_or_else(|| wrong(c, "tolerance"))?,
        None => NO_BAND_TOLERANCE,
    };
    let tempco_ppm = match bands.get(digits + 2) {
        Some(&c) => Some(c.row().5.ok_or_else(|| wrong(c, "temperature coefficient"))?),
        None => None,
    };
    Ok(ResistorCode { ohms: Ohms(ohms), tolerance_percent, tempco_ppm })
}

/// `value` rounded to `digits` significant digits, as the integer and its power of ten.
fn significant(value: f64, digits: i32) -> (u32, i32) {
    let mut exponent = value.log10().floor() as i32 - (digits - 1);
    let mut mantissa = (value / 10f64.powi(exponent)).round() as u32;
    if mantissa >= 10u32.pow(digits as u32) {
        mantissa /= 10;
        exponent += 1;
    }
    (mantissa, exponent)
}

fn fits(value: f64, digits: i32) -> bool {
    let (m, e) = significant(value, digits);
    (f64::from(m) * 10f64.powi(e) / value - 1.0).abs() < 1e-9
}

/// The bands of a resistor. What is left out is chosen: six bands with a temperature coefficient,
/// else three for 20 %, four for two-digit values of 2 % and looser, else five; the tolerance is
/// 20 % with three bands, 5 % with four and 1 % with five or six.
pub fn encode_colours(
    ohms: Ohms,
    tolerance_percent: Option<f64>,
    tempco_ppm: Option<u32>,
    bands: Option<usize>,
) -> Result<Vec<Colour>, CalcError> {
    let value = positive("the resistance", ohms.0)?;
    if !(1e-2..=999e9).contains(&value) {
        return Err(CalcError("a colour code holds 10 mΩ to 999 GΩ".into()));
    }
    let count = bands.unwrap_or(match (tempco_ppm, tolerance_percent) {
        (Some(_), _) => 6,
        (None, Some(t)) if t == NO_BAND_TOLERANCE && fits(value, 2) => 3,
        (None, t) if t.is_none_or(|t| t >= 2.0) && fits(value, 2) => 4,
        _ => 5,
    });
    let digits = match count {
        3 | 4 => 2,
        5 | 6 => 3,
        n => return Err(CalcError(format!("a resistor has 3 to 6 colour bands, not {n}"))),
    };
    if tempco_ppm.is_some() && count != 6 {
        return Err(CalcError("only a six-band code has a temperature coefficient".into()));
    }
    let (mantissa, exponent) = significant(value, digits);
    if !fits(value, digits) {
        let nearest = Ohms(f64::from(mantissa) * 10f64.powi(exponent));
        return Err(CalcError(format!(
            "{} cannot be written with {count} bands; the nearest is {}",
            ohms_text(ohms),
            ohms_text(nearest)
        )));
    }
    let multiplier = BANDS
        .iter()
        .find(|r| r.3 == exponent)
        .map(|r| r.0)
        .ok_or_else(|| CalcError(format!("{} has no multiplier colour with {count} bands", ohms_text(ohms))))?;
    let mut out: Vec<Colour> = (0..digits)
        .rev()
        .map(|i| BANDS[(mantissa / 10u32.pow(i as u32) % 10) as usize].0)
        .collect();
    out.push(multiplier);
    let tolerance = tolerance_percent.unwrap_or(match count {
        3 => NO_BAND_TOLERANCE,
        4 => 5.0,
        _ => 1.0,
    });
    if count == 3 {
        if tolerance != NO_BAND_TOLERANCE {
            return Err(CalcError("a three-band code is 20 % only".into()));
        }
    } else {
        let band = BANDS.iter().find(|r| r.4 == Some(tolerance));
        out.push(band.ok_or_else(|| CalcError(format!("there is no tolerance band for {tolerance} %")))?.0);
    }
    if count == 6 {
        let tempco = tempco_ppm.unwrap_or(DEFAULT_TEMPCO);
        let band = BANDS.iter().find(|r| r.5 == Some(tempco));
        out.push(band.ok_or_else(|| CalcError(format!("there is no band for {tempco} ppm/K")))?.0);
    }
    Ok(out)
}

// --- Cable size ------------------------------------------------------------------------------

/// An American wire gauge: 40 (thinnest) to 0, then -1, -2 and -3 for 2/0, 3/0 and 4/0.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Awg(pub i8);

const THINNEST_AWG: i8 = 40;
const THICKEST_AWG: i8 = -3;

impl Awg {
    /// `14`, `AWG 14`, `4/0` or `0000`.
    pub fn parse(text: &str) -> Option<Awg> {
        let lower = text.trim().to_ascii_lowercase();
        let t = lower.strip_prefix("awg").unwrap_or(&lower).trim();
        let n = if let Some(count) = t.strip_suffix("/0") {
            1 - count.parse::<i8>().ok().filter(|c| (1..=4).contains(c))?
        } else if t.len() > 1 && t.bytes().all(|b| b == b'0') {
            1 - i8::try_from(t.len()).ok()?
        } else {
            t.parse::<i8>().ok().filter(|n| *n >= 0)?
        };
        (THICKEST_AWG..=THINNEST_AWG).contains(&n).then_some(Awg(n))
    }

    /// Diameter of the solid conductor in millimetres (ASTM B258).
    fn diameter_mm(self) -> f64 {
        0.127 * 92f64.powf((36.0 - f64::from(self.0)) / 39.0)
    }

    pub fn area(self) -> Area {
        Area(std::f64::consts::PI / 4.0 * self.diameter_mm().powi(2))
    }

    /// The thinnest gauge of at least `area`; none above 4/0.
    fn covering(area: Area) -> Option<Awg> {
        (THICKEST_AWG..=THINNEST_AWG).rev().map(Awg).find(|g| g.area().0 >= area.0 * (1.0 - 1e-9))
    }
}

impl std::fmt::Display for Awg {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.0 >= 0 {
            write!(f, "AWG {}", self.0)
        } else {
            write!(f, "AWG {}/0", 1 - self.0)
        }
    }
}

/// What a copper conductor is chosen by.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum CableSpec {
    Gauge(Awg),
    Area(Area),
    ResistancePerMetre(Ohms),
    /// The current to carry at the current density.
    Current(Amps),
}

/// One copper conductor.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cable {
    pub area: Area,
    /// Diameter of a solid round conductor of this area.
    pub diameter: Nm,
    pub resistance_per_metre: Ohms,
    /// The current at the current density asked for.
    pub current: Amps,
    /// The thinnest gauge of at least this area; none above 4/0.
    pub gauge: Option<Awg>,
}

/// The conductor described by `spec`, rated at `density` amperes per square millimetre.
pub fn cable(spec: CableSpec, density: f64, temperature: Celsius) -> Result<Cable, CalcError> {
    positive("the current density", density)?;
    let metre: Nm = 1_000_000_000;
    // Resistance of a metre of one square millimetre.
    let unit = positive("the resistance of copper at this temperature", copper_resistance(metre, Area(1.0), temperature).0)?;
    let area = match spec {
        CableSpec::Gauge(g) => {
            if !(THICKEST_AWG..=THINNEST_AWG).contains(&g.0) {
                return Err(CalcError("the gauge must lie between AWG 40 and AWG 4/0".into()));
            }
            g.area()
        }
        CableSpec::Area(a) => Area(positive("the area", a.0)?),
        CableSpec::ResistancePerMetre(r) => Area(unit / positive("the resistance", r.0)?),
        CableSpec::Current(i) => Area(positive("the current", i.0)? / density),
    };
    let diameter = (4.0 * area.0 / std::f64::consts::PI).sqrt() * 1e6;
    if !(1.0..=1e10).contains(&diameter) {
        return Err(CalcError("no conductor of a sensible size answers this; check the values".into()));
    }
    Ok(Cable {
        area,
        diameter: diameter.round() as Nm,
        resistance_per_metre: Ohms(unit / area.0),
        current: Amps(area.0 * density),
        gauge: match spec {
            CableSpec::Gauge(g) => Some(g),
            _ => Awg::covering(area),
        },
    })
}

// --- Galvanic corrosion ----------------------------------------------------------------------

/// The data file compiled into ticad.
const BUILTIN_GALVANIC: &str = include_str!("../../data/galvanic.toml");
const BUILTIN_GALVANIC_NAME: &str = "galvanic.toml";

/// Where a joint is used.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Environment {
    Harsh,
    Normal,
    Controlled,
}

impl Environment {
    pub const ALL: [Environment; 3] = [Environment::Harsh, Environment::Normal, Environment::Controlled];

    pub fn name(self) -> &'static str {
        match self {
            Environment::Harsh => "harsh",
            Environment::Normal => "normal",
            Environment::Controlled => "controlled",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Metal {
    pub id: String,
    pub name: String,
    /// Potential against gold, millivolts.
    pub anodic_mv: i64,
}

/// Two metals in contact.
#[derive(Clone, Debug, PartialEq)]
pub struct GalvanicPair {
    /// The metal that corrodes.
    pub anode: Metal,
    pub cathode: Metal,
    pub difference: Volts,
    /// The limits in the order of [`Environment::ALL`], millivolts.
    limits_mv: [i64; 3],
}

impl GalvanicPair {
    /// The largest difference acceptable in `environment`.
    pub fn limit(&self, environment: Environment) -> Volts {
        Volts(self.limits_mv[environment as usize] as f64 / 1000.0)
    }

    pub fn acceptable(&self, environment: Environment) -> bool {
        self.anode.anodic_mv - self.cathode.anodic_mv <= self.limits_mv[environment as usize]
    }
}

/// The table of metals and limits.
#[derive(Clone, Debug)]
pub struct GalvanicData {
    metals: Vec<Metal>,
    limits_mv: [i64; 3],
}

impl GalvanicData {
    /// The data compiled into ticad.
    pub fn builtin() -> GalvanicData {
        GalvanicData::parse(BUILTIN_GALVANIC, BUILTIN_GALVANIC_NAME).expect("the built-in galvanic data is checked by its tests")
    }

    /// Read a data file of the shape of `data/galvanic.toml`; `name` is named in every error.
    pub fn parse(text: &str, name: &str) -> Result<GalvanicData, CalcError> {
        let table: toml::Table = text.parse().map_err(|e: toml::de::Error| CalcError(format!("{name}: {}", e.message())))?;
        let number = |value: Option<&toml::Value>, what: &str| {
            value.and_then(toml::Value::as_integer).ok_or_else(|| CalcError(format!("{name}: {what} must be a whole number")))
        };
        let mut limits_mv = [0; 3];
        for (limit, environment) in limits_mv.iter_mut().zip(Environment::ALL) {
            let key = environment.name();
            *limit = number(table.get("limits_mv").and_then(|l| l.get(key)), &format!("[limits_mv] {key}"))?;
        }
        let entries = table
            .get("metals")
            .and_then(toml::Value::as_table)
            .ok_or_else(|| CalcError(format!("{name}: the [metals] tables are missing")))?;
        let mut metals = Vec::new();
        for (id, entry) in entries {
            let text = entry
                .get("name")
                .and_then(toml::Value::as_str)
                .ok_or_else(|| CalcError(format!("{name}: [metals.{id}] needs a name")))?;
            let anodic_mv = number(entry.get("anodic_mv"), &format!("[metals.{id}] anodic_mv"))?;
            metals.push(Metal { id: id.clone(), name: text.to_owned(), anodic_mv });
        }
        metals.sort_by(|a, b| (a.anodic_mv, &a.id).cmp(&(b.anodic_mv, &b.id)));
        Ok(GalvanicData { metals, limits_mv })
    }

    /// The metals, most noble first.
    pub fn metals(&self) -> &[Metal] {
        &self.metals
    }

    fn metal(&self, id: &str) -> Result<&Metal, CalcError> {
        let wanted = id.trim().to_ascii_lowercase();
        self.metals.iter().find(|m| m.id == wanted).ok_or_else(|| {
            let known: Vec<&str> = self.metals.iter().map(|m| m.id.as_str()).collect();
            CalcError(format!("unknown metal '{id}'; the table has {}", known.join(", ")))
        })
    }

    /// The pair of the two metals with these IDs, in either order.
    pub fn pair(&self, first: &str, second: &str) -> Result<GalvanicPair, CalcError> {
        let (a, b) = (self.metal(first)?, self.metal(second)?);
        let (anode, cathode) = if (a.anodic_mv, &a.id) >= (b.anodic_mv, &b.id) { (a, b) } else { (b, a) };
        Ok(GalvanicPair {
            anode: anode.clone(),
            cathode: cathode.clone(),
            difference: Volts((anode.anodic_mv - cathode.anodic_mv) as f64 / 1000.0),
            limits_mv: self.limits_mv,
        })
    }
}
