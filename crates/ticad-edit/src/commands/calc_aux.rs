//! The delay and wavelength calculator (REQ_RUL_216) and the auxiliary calculators (REQ_RUL_217)
//! as commands: `calc.delay_wavelength`, `calc.attenuator`, `calc.regulator`, `calc.e_series`,
//! `calc.colour_code`, `calc.cable_size` and `calc.galvanic`. The formulas are in
//! `ticad_signal::calc`; these commands take typed parameters, read no board and make no commit.

use crate::params::{ParamSpec, ParamType};
use crate::registry::{CommandSpec, Registry};
use crate::units::DisplayUnits;
use ticad_engine::command::{Params, Value};
use ticad_engine::{Engine, Reply};
use ticad_signal::calc::auxiliary::{
    attenuator, cable, decode_colours, design_divider, encode_colours, ohms_text,
    regulator_output, Attenuator, AttenuatorKind, Awg, CableSpec, Colour, Decibels, ESeries,
    Environment, GalvanicData, Regulator,
};
use ticad_signal::calc::current::losses;
use ticad_signal::calc::wave::{delay_wavelength, Hertz, SpanInput, WaveInput};
use ticad_signal::calc::{Amps, Area, CalcError, Celsius, Ohms, Seconds, Volts};

/// Adjust pin current of a three-terminal regulator when none is given, microamps (LM317 typical).
const DEFAULT_IADJ_UA: f64 = 50.0;

fn text<'a>(p: &'a Params, name: &str) -> Option<&'a str> {
    p.str(name).map(str::trim).filter(|s| !s.is_empty())
}

fn fail<T>(message: &str) -> Result<T, CalcError> {
    Err(CalcError(message.into()))
}

fn delay(units: &DisplayUnits, p: &Params) -> Result<String, CalcError> {
    let span = match (p.length("length"), p.num("delay")) {
        (Some(_), Some(_)) => return fail("give length= or delay=, not both"),
        (Some(length), None) => Some(SpanInput::Length(length)),
        (None, delay) => delay.map(|ps| SpanInput::Delay(Seconds(ps * 1e-12))),
    };
    let wave = match (p.num("frequency"), p.length("wavelength")) {
        (Some(_), Some(_)) => return fail("give frequency= or wavelength=, not both"),
        (Some(mhz), None) => Some(WaveInput::Frequency(Hertz(mhz * 1e6))),
        (None, wavelength) => wavelength.map(WaveInput::Wavelength),
    };
    let er = p.num("er").unwrap_or_default();
    let r = delay_wavelength(er, span, wave)?;
    let mut lines = vec![format!("effective dielectric constant {er}: {:.2} mm/ns", r.mm_per_ns)];
    if let Some(s) = r.span {
        lines.push(format!("length {}, delay {}", units.format_readout(s.length), s.delay));
    }
    if let Some(w) = r.wave {
        lines.push(format!(
            "frequency {}, wavelength {}, period {}",
            w.frequency,
            units.format_readout(w.wavelength),
            w.period
        ));
    }
    if let Some(n) = r.wavelengths {
        lines.push(format!("electrical length {n:.4} wavelengths ({:.1}°)", n * 360.0));
    }
    Ok(lines.join("\n"))
}

fn attenuate(p: &Params) -> Result<String, CalcError> {
    let kind = match text(p, "type").unwrap_or_default() {
        "pi" => AttenuatorKind::Pi,
        "tee" => AttenuatorKind::Tee,
        "bridged_tee" => AttenuatorKind::BridgedTee,
        other => return fail(&format!("type must be pi, tee or bridged_tee, got '{other}'")),
    };
    let db = p.num("attenuation").unwrap_or_default();
    let z_in = p.num("zin").unwrap_or_default();
    let z_out = p.num("zout").unwrap_or(z_in);
    let o = ohms_text;
    let network = match attenuator(kind, Decibels(db), Ohms(z_in), Ohms(z_out))? {
        Attenuator::Pi { shunt_in, series, shunt_out } => {
            format!("pi: input shunt {}, series {}, output shunt {}", o(shunt_in), o(series), o(shunt_out))
        }
        Attenuator::Tee { series_in, shunt, series_out } => {
            format!("tee: input series {}, shunt {}, output series {}", o(series_in), o(shunt), o(series_out))
        }
        Attenuator::BridgedTee { arm, bridge, shunt } => {
            format!("bridged tee: two series arms {}, bridge {}, shunt {}", o(arm), o(bridge), o(shunt))
        }
    };
    Ok(format!("{db} dB from {z_in} Ω to {z_out} Ω\n{network}"))
}

fn regulate(p: &Params) -> Result<String, CalcError> {
    let iadj = p.num("iadj");
    let regulator = match text(p, "type").unwrap_or_default() {
        "feedback" if iadj.is_some() => return fail("iadj= applies to type=three_terminal only"),
        "feedback" => Regulator::Feedback,
        "three_terminal" => Regulator::ThreeTerminal { adjust_current: Amps(iadj.unwrap_or(DEFAULT_IADJ_UA) * 1e-6) },
        other => return fail(&format!("type must be feedback or three_terminal, got '{other}'")),
    };
    let vref = Volts(p.num("vref").unwrap_or_default());
    let (top, bottom) = (p.num("top").map(Ohms), p.num("bottom").map(Ohms));
    let mut lines = vec![match regulator {
        Regulator::Feedback => "feedback regulator: Vout = Vref (1 + top / bottom)".to_owned(),
        Regulator::ThreeTerminal { adjust_current } => format!(
            "three-terminal regulator: Vout = Vref (1 + bottom / top) + Iadj bottom, Iadj {adjust_current}"
        ),
    }];
    match (p.num("vout"), top, bottom) {
        (None, Some(top), Some(bottom)) => lines.push(format!(
            "top {}, bottom {}: output {}",
            ohms_text(top),
            ohms_text(bottom),
            regulator_output(regulator, vref, top, bottom)?
        )),
        (Some(_), Some(_), Some(_)) => return fail("top= and bottom= give the output; leave vout= out"),
        (Some(vout), top, bottom) => {
            let series = ESeries::parse(text(p, "series").unwrap_or_default())?;
            let d = design_divider(regulator, vref, Volts(vout), series, top, bottom)?;
            lines.push(format!(
                "top {}, bottom {} ({}): output {}, {:+.3} % from {}",
                ohms_text(d.top),
                ohms_text(d.bottom),
                series.name(),
                d.output,
                d.error_percent,
                Volts(vout)
            ));
        }
        (None, _, _) => return fail("give vout= to choose the resistors, or both top= and bottom= to get the output"),
    }
    Ok(lines.join("\n"))
}

fn e_series(p: &Params) -> Result<String, CalcError> {
    let series = ESeries::parse(text(p, "series").unwrap_or_default())?;
    let value = p.num("value").unwrap_or_default();
    let n = series.nearest(value)?;
    // The values are unitless: they serve resistors, capacitors and inductors alike.
    Ok(format!(
        "{}: nearest to {value} is {} ({:+.3} %); below {}, above {}",
        series.name(),
        n.nearest,
        n.error_percent,
        n.below,
        n.above
    ))
}

fn colour_code(p: &Params) -> Result<String, CalcError> {
    let count = p.int("count").map(|n| usize::try_from(n).unwrap_or(0));
    let tempco = p.int("tempco").map(|n| u32::try_from(n).unwrap_or(0));
    let tolerance = p.num("tolerance");
    let bands = match (text(p, "bands"), p.num("value")) {
        (Some(names), None) => {
            if count.is_some() || tempco.is_some() || tolerance.is_some() {
                return fail("tolerance=, count= and tempco= go with value=, not with bands=");
            }
            names
                .split(',')
                .map(|name| Colour::parse(name).ok_or_else(|| CalcError(format!("'{}' is not a band colour", name.trim()))))
                .collect::<Result<Vec<_>, _>>()?
        }
        (None, Some(value)) => encode_colours(Ohms(value), tolerance, tempco, count)?,
        _ => return fail("give bands= to read a resistor, or value= to get its bands"),
    };
    let code = decode_colours(&bands)?;
    let names: Vec<&str> = bands.iter().map(|c| c.name()).collect();
    let mut line = format!("{}: {} ± {} %", names.join(", "), ohms_text(code.ohms), code.tolerance_percent);
    if let Some(ppm) = code.tempco_ppm {
        line.push_str(&format!(", {ppm} ppm/K"));
    }
    Ok(line)
}

fn cable_size(units: &DisplayUnits, p: &Params) -> Result<String, CalcError> {
    let gauge = match text(p, "gauge") {
        Some(t) => Some(Awg::parse(t).ok_or_else(|| CalcError(format!("gauge must be 0 to 40 or 1/0 to 4/0, got '{t}'")))?),
        None => None,
    };
    let specs: Vec<CableSpec> = [
        gauge.map(CableSpec::Gauge),
        p.num("area").map(|a| CableSpec::Area(Area(a))),
        p.num("resistance").map(|r| CableSpec::ResistancePerMetre(Ohms(r * 1e-3))),
        p.num("current").map(|i| CableSpec::Current(Amps(i))),
    ]
    .into_iter()
    .flatten()
    .collect();
    let [spec] = specs[..] else {
        return fail("give one of gauge=, area=, resistance= or current=");
    };
    let density = p.num("density").unwrap_or_default();
    let temperature = Celsius(p.num("temperature").unwrap_or_default());
    let c = cable(spec, density, temperature)?;
    let subject = match spec {
        CableSpec::Gauge(g) => g.to_string(),
        _ => "copper conductor".to_owned(),
    };
    let mut lines = vec![
        format!(
            "{subject}: diameter {}, area {:.4} mm², resistance {}/m at {} °C",
            units.format_readout(c.diameter),
            c.area.0,
            c.resistance_per_metre,
            temperature.0
        ),
        format!("current {} at {density} A/mm²", c.current),
    ];
    if !matches!(spec, CableSpec::Gauge(_)) {
        lines.push(match c.gauge {
            Some(g) => {
                let real = cable(CableSpec::Gauge(g), density, temperature)?;
                format!(
                    "thinnest gauge of at least this area: {g} ({:.4} mm², {}/m, {})",
                    real.area.0, real.resistance_per_metre, real.current
                )
            }
            None => "this area is above AWG 4/0".to_owned(),
        });
    }
    if let Some(length) = p.length("length") {
        let at = match spec {
            CableSpec::Current(i) => i,
            _ => c.current,
        };
        let l = losses(length, c.area, temperature, at)?;
        lines.push(format!(
            "one conductor {} long at {at}: resistance {}, voltage drop {}, power loss {}",
            units.format_readout(length),
            l.resistance,
            l.drop,
            l.power
        ));
    }
    Ok(lines.join("\n"))
}

fn galvanic(p: &Params) -> Result<String, CalcError> {
    let wanted = match text(p, "environment") {
        None => Environment::ALL.to_vec(),
        Some(name) => match Environment::ALL.into_iter().find(|e| e.name() == name) {
            Some(e) => vec![e],
            None => return fail(&format!("environment must be harsh, normal or controlled, got '{name}'")),
        },
    };
    let pair = GalvanicData::builtin()
        .pair(text(p, "metal").unwrap_or_default(), text(p, "other").unwrap_or_default())?;
    let millivolts = |v: Volts| (v.0 * 1000.0).round();
    let mut lines = vec![
        format!("anode: {} ({}), {} mV", pair.anode.id, pair.anode.name, pair.anode.anodic_mv),
        format!("cathode: {} ({}), {} mV", pair.cathode.id, pair.cathode.name, pair.cathode.anodic_mv),
        if pair.difference.0 > 0.0 {
            format!("difference {} mV: the anode corrodes", millivolts(pair.difference))
        } else {
            "difference 0 mV: neither metal attacks the other".to_owned()
        },
    ];
    lines.extend(wanted.into_iter().map(|e| {
        let verdict = if pair.acceptable(e) { "acceptable" } else { "not acceptable" };
        format!("{} environment: {verdict} (limit {} mV)", e.name(), millivolts(pair.limit(e)))
    }));
    Ok(lines.join("\n"))
}

fn register_one(
    reg: &mut Registry,
    spec: CommandSpec,
    run: impl Fn(&DisplayUnits, &Params) -> Result<String, CalcError> + Send + Sync + 'static,
) -> Result<(), String> {
    let units = reg.units();
    let id = spec.id.clone();
    reg.register(
        spec,
        Box::new(move |_: &mut Engine, p: &Params| match run(&units.get(), p) {
            Ok(text) => Reply::text(text),
            Err(e) => Reply::error(format!("{id}: {e}")),
        }),
    )
}

pub fn register(reg: &mut Registry) -> Result<(), String> {
    let spec = super::calc::spec;
    let num = |name: &str, unit: &str, doc: &str| ParamSpec::optional_keep(name, ParamType::Num).unit(unit).doc(doc);
    let length = |name: &str, doc: &str| ParamSpec::optional_keep(name, ParamType::Length).unit("mm").doc(doc);
    let choice = |name: &str, default: &str, choices: &[&str], doc: &str| {
        ParamSpec::optional(name, ParamType::Text, Value::Text(default.into())).choices(choices.iter().copied()).doc(doc)
    };
    let series_names = ESeries::ALL.map(ESeries::name);

    register_one(
        reg,
        spec(
            "calc.delay_wavelength",
            "Calculate Delay and Wavelength",
            "Convert between length and delay, and between frequency and wavelength, for an effective dielectric constant.",
            vec![
                ParamSpec::required("er", ParamType::Num).doc("Effective dielectric constant, at least 1."),
                length("length", "Length of line; gives its delay. Give this or the delay."),
                num("delay", "ps", "Delay; gives the length of line. Give this or the length."),
                num("frequency", "MHz", "Frequency; gives the wavelength. Give this or the wavelength."),
                length("wavelength", "Wavelength in the medium; gives the frequency. Give this or the frequency."),
            ],
            "calc.delay_wavelength 4.5 length=100mm",
        ),
        delay,
    )?;

    register_one(
        reg,
        spec(
            "calc.attenuator",
            "Calculate RF Attenuator",
            "Give the resistors of a pi, tee or bridged tee RF attenuator.",
            vec![
                ParamSpec::required("attenuation", ParamType::Num).unit("dB").doc("Attenuation."),
                choice("type", "pi", &["pi", "tee", "bridged_tee"], "Network: pi, tee or bridged_tee."),
                ParamSpec::optional("zin", ParamType::Num, Value::Num(50.0)).unit("Ω").doc("Input impedance."),
                num("zout", "Ω", "Output impedance; the input impedance when left out."),
            ],
            "calc.attenuator 10",
        ),
        |_, p| attenuate(p),
    )?;

    register_one(
        reg,
        spec(
            "calc.regulator",
            "Calculate Regulator Divider",
            "Choose the feedback resistors of a voltage regulator from an E-series, or give the output voltage of a divider.",
            vec![
                ParamSpec::required("vref", ParamType::Num).unit("V").doc("Reference voltage of the regulator."),
                num("vout", "V", "Output voltage wanted; leave out when giving both resistors."),
                num("top", "Ω", "Resistor on the output side, when already chosen."),
                num("bottom", "Ω", "Resistor to ground, when already chosen."),
                choice(
                    "type",
                    "feedback",
                    &["feedback", "three_terminal"],
                    "feedback (reference across the bottom resistor) or three_terminal (LM317 style, across the top one).",
                ),
                num("iadj", "µA", "Adjust pin current of a three_terminal regulator; 50 when left out."),
                choice("series", "e96", &series_names, "Resistor series: e3, e6, e12, e24, e48, e96 or e192."),
            ],
            "calc.regulator 0.8 vout=3.3",
        ),
        |_, p| regulate(p),
    )?;

    register_one(
        reg,
        spec(
            "calc.e_series",
            "Find Nearest E-series Value",
            "Find the values of an E-series nearest to a value.",
            vec![
                ParamSpec::required("value", ParamType::Num).doc("Value to look up, in any unit."),
                choice("series", "e24", &series_names, "Series: e3, e6, e12, e24, e48, e96 or e192."),
            ],
            "calc.e_series 5000",
        ),
        |_, p| e_series(p),
    )?;

    let mut colour_spec = spec(
        "calc.colour_code",
        "Convert Resistor Colour Code",
        "Read the colour bands of a resistor, or give the bands for a resistance.",
        vec![
            ParamSpec::optional_keep("bands", ParamType::TextList)
                .doc("3 to 6 band colours in order, e.g. yellow,violet,red,gold; gives the value."),
            num("value", "Ω", "Resistance; gives the bands. Give this or the bands."),
            num("tolerance", "%", "Tolerance for the bands; 20 with three bands, 5 with four, 1 with five or six."),
            ParamSpec::optional_keep("count", ParamType::Int)
                .doc("Number of bands, 3 to 6; chosen from the value when left out."),
            ParamSpec::optional_keep("tempco", ParamType::Int)
                .unit("ppm/K")
                .doc("Temperature coefficient; makes a six-band code."),
        ],
        "calc.colour_code yellow,violet,red,gold",
    );
    colour_spec.keywords.push("color".into());
    register_one(reg, colour_spec, |_, p| colour_code(p))?;

    register_one(
        reg,
        spec(
            "calc.cable_size",
            "Calculate Cable Size",
            "Convert between wire gauge, area, resistance and current of a copper conductor.",
            vec![
                ParamSpec::optional_keep("gauge", ParamType::Text)
                    .doc("American wire gauge, 0 to 40 or 1/0 to 4/0. Give one of gauge, area, resistance or current."),
                num("area", "mm²", "Conductor cross-section."),
                num("resistance", "mΩ/m", "Resistance per metre of one conductor."),
                num("current", "A", "Current to carry at the current density."),
                ParamSpec::optional("density", ParamType::Num, Value::Num(3.0)).unit("A/mm²").doc("Current density allowed."),
                ParamSpec::optional("temperature", ParamType::Num, Value::Num(20.0))
                    .unit("°C")
                    .doc("Temperature of the conductor."),
                length("length", "Length of one conductor; when given, resistance, voltage drop and power loss are reported."),
            ],
            "calc.cable_size 14",
        ),
        cable_size,
    )?;

    let metals: Vec<String> = GalvanicData::builtin().metals().iter().map(|m| m.id.clone()).collect();
    let metal = |name: &str, doc: &str| ParamSpec::required(name, ParamType::Text).choices(metals.clone()).doc(doc);
    let metal_doc = format!("One of {}.", metals.join(", "));
    register_one(
        reg,
        spec(
            "calc.galvanic",
            "Check Galvanic Corrosion",
            "Compare the anodic indices of two metals in contact and say in which environments the pair is acceptable.",
            vec![
                metal("metal", &metal_doc),
                metal("other", &metal_doc),
                ParamSpec::optional_keep("environment", ParamType::Text)
                    .choices(Environment::ALL.map(Environment::name))
                    .doc("harsh, normal or controlled; every environment when left out."),
            ],
            "calc.galvanic copper aluminium",
        ),
        |_, p| galvanic(p),
    )?;
    Ok(())
}
