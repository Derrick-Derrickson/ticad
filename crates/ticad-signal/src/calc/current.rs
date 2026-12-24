//! Track current capacity, resistance and fusing (REQ_RUL_209, REQ_RUL_214, ARCH_SIG_004).
//!
//! * IPC-2221: `I = k * dT^b * A^c`, `A` in square mils; `k` differs for inner and outer layers.
//! * IPC-2152: a curve fit of the standard's conservative chart, used for every layer.
//! * Fusing: the Onderdonk equation (I. M. Onderdonk, in E. R. Stauffacher, "Short-time current
//!   carrying capacity of copper wires", General Electric Review 31, 1928):
//!   `I = A * sqrt(log10((Tm - Ta) / (234 + Ta) + 1) / (33 * t))`, `A` in circular mils,
//!   temperatures in degC, `t` in seconds.
//!
//! The constants of both IPC methods are read from `data/ipc2152.toml`, not written here.

use ticad_model::Nm;

use super::{
    copper_resistance, cross_section, positive, Amps, Area, CalcError, Celsius, Ohms, Rise,
    Seconds, Volts, Watts,
};

/// The data file compiled into ticad.
const BUILTIN_DATA: &str = include_str!("../../data/ipc2152.toml");
const BUILTIN_NAME: &str = "ipc2152.toml";

/// Melting point of copper used by the Onderdonk equation, degC.
pub const COPPER_MELTING: Celsius = Celsius(1083.0);
/// The inferred zero-resistance temperature of copper in the Onderdonk equation, degC below zero.
const ONDERDONK_ZERO_RESISTANCE: f64 = 234.0;
/// The constant of the Onderdonk equation.
const ONDERDONK_CONSTANT: f64 = 33.0;
/// The equation ignores heat leaving the conductor, so it holds for short faults only.
pub const ONDERDONK_LONGEST: Seconds = Seconds(10.0);
/// Nanometres in one mil.
const NM_PER_MIL: f64 = 25_400.0;
/// The widest track a calculator will answer with: ten metres.
const WIDEST_NM: f64 = 1e10;

/// Where a track lies in the stack.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Conductor {
    /// An outer layer, cooled by air.
    External,
    /// An inner layer.
    Internal,
}

/// Which chart relates current to cross-section.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Method {
    Ipc2221,
    Ipc2152,
}

#[derive(Clone, Debug)]
struct Ipc2221 {
    k_external: f64,
    k_internal: f64,
    temp_exponent: f64,
    area_exponent: f64,
    rise_min: f64,
    rise_max: f64,
    width_max_mil: f64,
    current_max_external: f64,
    current_max_internal: f64,
}

#[derive(Clone, Debug)]
struct Ipc2152 {
    area_coefficient: f64,
    area_rise_exponent: f64,
    area_offset: f64,
    current_coefficient: f64,
    current_rise_exponent: f64,
    current_offset: f64,
    rise_min: f64,
    rise_max: f64,
}

/// The chart constants of both methods.
#[derive(Clone, Debug)]
pub struct ChartData {
    ipc2221: Ipc2221,
    ipc2152: Ipc2152,
}

impl ChartData {
    /// The data compiled into ticad.
    pub fn builtin() -> ChartData {
        ChartData::parse(BUILTIN_DATA, BUILTIN_NAME).expect("the built-in chart data is checked by its tests")
    }

    /// Read a data file of the shape of `data/ipc2152.toml`; `name` is named in every error.
    pub fn parse(text: &str, name: &str) -> Result<ChartData, CalcError> {
        let table: toml::Table = text.parse().map_err(|e: toml::de::Error| CalcError(format!("{name}: {}", e.message())))?;
        let number = |section: &str, key: &str| -> Result<f64, CalcError> {
            table
                .get(section)
                .and_then(|s| s.get(key))
                .and_then(|v| v.as_float().or_else(|| v.as_integer().map(|i| i as f64)))
                .filter(|v| v.is_finite())
                .ok_or_else(|| CalcError(format!("{name}: [{section}] needs a number '{key}'; add it to the file")))
        };
        let a = |key| number("ipc2221", key);
        let b = |key| number("ipc2152", key);
        Ok(ChartData {
            ipc2221: Ipc2221 {
                k_external: a("k_external")?,
                k_internal: a("k_internal")?,
                temp_exponent: a("temp_exponent")?,
                area_exponent: a("area_exponent")?,
                rise_min: a("rise_min")?,
                rise_max: a("rise_max")?,
                width_max_mil: a("width_max_mil")?,
                current_max_external: a("current_max_external")?,
                current_max_internal: a("current_max_internal")?,
            },
            ipc2152: Ipc2152 {
                area_coefficient: b("area_coefficient")?,
                area_rise_exponent: b("area_rise_exponent")?,
                area_offset: b("area_offset")?,
                current_coefficient: b("current_coefficient")?,
                current_rise_exponent: b("current_rise_exponent")?,
                current_offset: b("current_offset")?,
                rise_min: b("rise_min")?,
                rise_max: b("rise_max")?,
            },
        })
    }

    /// The cross-section that carries `current` with a temperature rise of `rise`.
    fn area_for(&self, method: Method, conductor: Conductor, current: Amps, rise: Rise) -> Area {
        match method {
            Method::Ipc2221 => {
                let c = &self.ipc2221;
                let k = self.k(conductor);
                Area::from_mil2((current.0 / (k * rise.0.powf(c.temp_exponent))).powf(1.0 / c.area_exponent))
            }
            Method::Ipc2152 => {
                let (scale, power) = self.ipc2152_terms(rise);
                Area::from_mil2(scale * current.0.powf(power))
            }
        }
    }

    /// The current a cross-section of `area` carries with a temperature rise of `rise`.
    fn current_for(&self, method: Method, conductor: Conductor, area: Area, rise: Rise) -> Amps {
        match method {
            Method::Ipc2221 => {
                let c = &self.ipc2221;
                Amps(self.k(conductor) * rise.0.powf(c.temp_exponent) * area.mil2().powf(c.area_exponent))
            }
            Method::Ipc2152 => {
                let (scale, power) = self.ipc2152_terms(rise);
                Amps((area.mil2() / scale).powf(1.0 / power))
            }
        }
    }

    fn k(&self, conductor: Conductor) -> f64 {
        match conductor {
            Conductor::External => self.ipc2221.k_external,
            Conductor::Internal => self.ipc2221.k_internal,
        }
    }

    /// The factor and the current exponent of the IPC-2152 fit at `rise`.
    fn ipc2152_terms(&self, rise: Rise) -> (f64, f64) {
        let c = &self.ipc2152;
        (
            c.area_coefficient * rise.0.powf(c.area_rise_exponent) + c.area_offset,
            c.current_coefficient * rise.0.powf(c.current_rise_exponent) + c.current_offset,
        )
    }

    /// What of an answer lies outside the chart the method was fitted to.
    fn notes(&self, method: Method, conductor: Conductor, current: Amps, width: Nm, rise: Rise) -> Vec<String> {
        let mut notes = Vec::new();
        let (low, high) = match method {
            Method::Ipc2221 => (self.ipc2221.rise_min, self.ipc2221.rise_max),
            Method::Ipc2152 => (self.ipc2152.rise_min, self.ipc2152.rise_max),
        };
        if rise.0 < low || rise.0 > high {
            notes.push(format!("the temperature rise is outside the chart's {low} to {high} °C"));
        }
        if method == Method::Ipc2221 {
            let c = &self.ipc2221;
            let most = match conductor {
                Conductor::External => c.current_max_external,
                Conductor::Internal => c.current_max_internal,
            };
            if current.0 > most {
                notes.push(format!("the current is above the chart's {}", Amps(most)));
            }
            if width as f64 / NM_PER_MIL > c.width_max_mil {
                notes.push(format!("the width is above the chart's {} mil", c.width_max_mil));
            }
        }
        notes
    }
}

/// A track that carries a current: one of the two is given and the other computed.
#[derive(Clone, Debug, PartialEq)]
pub struct TrackRating {
    pub width: Nm,
    pub current: Amps,
    pub area: Area,
    /// Where the answer leaves the range of the chart.
    pub notes: Vec<String>,
}

fn checked(rise: Rise, thickness: Nm) -> Result<(), CalcError> {
    positive("the temperature rise", rise.0)?;
    positive("the copper thickness", thickness as f64)?;
    Ok(())
}

/// The narrowest track of `thickness` copper that carries `current`, rounded up to a nanometre.
pub fn width_for_current(
    data: &ChartData,
    method: Method,
    conductor: Conductor,
    current: Amps,
    rise: Rise,
    thickness: Nm,
) -> Result<TrackRating, CalcError> {
    checked(rise, thickness)?;
    positive("the current", current.0)?;
    let area = data.area_for(method, conductor, current, rise);
    let width = (area.0 / (thickness as f64 * 1e-6) * 1e6).ceil();
    if !(width > 0.0 && width <= WIDEST_NM) {
        return Err(CalcError("no track of a sensible width carries this current; check the current, rise and thickness".into()));
    }
    let width = width as Nm;
    Ok(TrackRating { width, current, area, notes: data.notes(method, conductor, current, width, rise) })
}

/// The current a track of `width` carries.
pub fn current_for_width(
    data: &ChartData,
    method: Method,
    conductor: Conductor,
    width: Nm,
    rise: Rise,
    thickness: Nm,
) -> Result<TrackRating, CalcError> {
    checked(rise, thickness)?;
    positive("the width", width as f64)?;
    let area = cross_section(width, thickness);
    let current = data.current_for(method, conductor, area, rise);
    positive("the computed current", current.0)?;
    Ok(TrackRating { width, current, area, notes: data.notes(method, conductor, current, width, rise) })
}

/// What a length of track loses while carrying a current.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Losses {
    pub resistance: Ohms,
    pub drop: Volts,
    pub power: Watts,
}

/// Resistance, voltage drop and power loss of `length` of copper at `temperature`.
pub fn losses(length: Nm, area: Area, temperature: Celsius, current: Amps) -> Result<Losses, CalcError> {
    positive("the length", length as f64)?;
    positive("the cross-section", area.0)?;
    let resistance = copper_resistance(length, area, temperature);
    positive("the resistance", resistance.0)?;
    Ok(Losses {
        resistance,
        drop: Volts(current.0 * resistance.0),
        power: Watts(current.0 * current.0 * resistance.0),
    })
}

/// `log10(...) / 33` of the Onderdonk equation and the cross-section in circular mils.
fn onderdonk(width: Nm, thickness: Nm, ambient: Celsius) -> Result<(f64, f64), CalcError> {
    positive("the width", width as f64)?;
    positive("the copper thickness", thickness as f64)?;
    if !(ambient.0 > -ONDERDONK_ZERO_RESISTANCE && ambient.0 < COPPER_MELTING.0) {
        return Err(CalcError(format!(
            "the ambient temperature must lie between -{ONDERDONK_ZERO_RESISTANCE} °C and the melting point of copper, {} °C",
            COPPER_MELTING.0
        )));
    }
    let heating = (COPPER_MELTING.0 - ambient.0) / (ONDERDONK_ZERO_RESISTANCE + ambient.0);
    Ok(((heating + 1.0).log10() / ONDERDONK_CONSTANT, cross_section(width, thickness).circular_mils()))
}

/// The current that melts a track in `time`.
pub fn fusing_current(width: Nm, thickness: Nm, time: Seconds, ambient: Celsius) -> Result<Amps, CalcError> {
    let (heat, area) = onderdonk(width, thickness, ambient)?;
    positive("the time", time.0)?;
    Ok(Amps(area * (heat / time.0).sqrt()))
}

/// How long a track takes to melt while carrying `current`.
pub fn fusing_time(width: Nm, thickness: Nm, current: Amps, ambient: Celsius) -> Result<Seconds, CalcError> {
    let (heat, area) = onderdonk(width, thickness, ambient)?;
    positive("the current", current.0)?;
    Ok(Seconds(heat * (area / current.0).powi(2)))
}
