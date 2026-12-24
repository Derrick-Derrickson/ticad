//! Delay and wavelength in a medium of a given effective dielectric constant (REQ_RUL_216,
//! ARCH_SIG_004).
//!
//! The speed is `c / sqrt(er_eff)`, taken from [`Velocity`] so that a delay read here is the delay
//! the net metrics give the same length of track.

use std::fmt;

use ticad_model::Nm;

use super::{format_si, positive, CalcError, Seconds};
use crate::delay::Velocity;

/// The longest length answered with, nanometres (a million kilometres).
const LONGEST_NM: f64 = 1e18;

/// Frequency in hertz.
#[derive(Clone, Copy, Debug, PartialEq, PartialOrd)]
pub struct Hertz(pub f64);

impl fmt::Display for Hertz {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (scale, unit) = match self.0.abs() {
            v if v >= 0.999_95e12 => (1e12, "THz"),
            v if v >= 0.999_95e9 => (1e9, "GHz"),
            v if v >= 0.999_95e6 => (1e6, "MHz"),
            _ => (1.0, "Hz"),
        };
        f.write_str(&format_si(self.0 / scale, unit))
    }
}

/// A piece of the line, given by its length or by the time a signal takes along it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SpanInput {
    Length(Nm),
    Delay(Seconds),
}

/// A sine wave, given by its frequency or by its wavelength in the medium.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum WaveInput {
    Frequency(Hertz),
    Wavelength(Nm),
}

/// A length of line and its delay.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Span {
    pub length: Nm,
    pub delay: Seconds,
}

/// A wave in the medium.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Wave {
    pub frequency: Hertz,
    pub wavelength: Nm,
    pub period: Seconds,
}

/// The answer of the calculator.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DelayWavelength {
    /// Speed of the signal in millimetres per nanosecond.
    pub mm_per_ns: f64,
    pub span: Option<Span>,
    pub wave: Option<Wave>,
    /// The electrical length, when both a span and a wave are given.
    pub wavelengths: Option<f64>,
}

fn length_nm(name: &str, nm: f64) -> Result<Nm, CalcError> {
    if (0.5..=LONGEST_NM).contains(&nm) {
        Ok(nm.round() as Nm)
    } else {
        Err(CalcError(format!("the {name} is below a nanometre or too long to hold; check the values")))
    }
}

/// Convert between length and delay, and between frequency and wavelength, for `er_eff`. At least
/// one of `span` and `wave` must be given.
pub fn delay_wavelength(er_eff: f64, span: Option<SpanInput>, wave: Option<WaveInput>) -> Result<DelayWavelength, CalcError> {
    if !(er_eff.is_finite() && er_eff >= 1.0) {
        return Err(CalcError("the effective dielectric constant must be a number of at least 1".into()));
    }
    if span.is_none() && wave.is_none() {
        return Err(CalcError("give a length, delay, frequency or wavelength".into()));
    }
    let velocity = Velocity::from_er_eff(er_eff);
    // Metres per second.
    let v = 1e15 / velocity.fs_per_m as f64;

    let span = match span {
        None => None,
        Some(SpanInput::Length(length)) => {
            positive("the length", length as f64)?;
            Some(Span { length, delay: Seconds(length as f64 * 1e-9 / v) })
        }
        Some(SpanInput::Delay(delay)) => {
            positive("the delay", delay.0)?;
            Some(Span { length: length_nm("length", delay.0 * v * 1e9)?, delay })
        }
    };
    let wave = match wave {
        None => None,
        Some(WaveInput::Frequency(frequency)) => {
            positive("the frequency", frequency.0)?;
            let wavelength = length_nm("wavelength", v / frequency.0 * 1e9)?;
            Some(Wave { frequency, wavelength, period: Seconds(1.0 / frequency.0) })
        }
        Some(WaveInput::Wavelength(wavelength)) => {
            positive("the wavelength", wavelength as f64)?;
            let frequency = Hertz(v / (wavelength as f64 * 1e-9));
            Some(Wave { frequency, wavelength, period: Seconds(1.0 / frequency.0) })
        }
    };
    let wavelengths = span.zip(wave).map(|(s, w)| s.delay.0 * w.frequency.0);
    Ok(DelayWavelength { mm_per_ns: v * 1e-6, span, wave, wavelengths })
}
