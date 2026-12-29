//! The calculator commands (ARCH_SIG_004): `calc.track_current` (REQ_RUL_209),
//! `calc.fusing_current` (REQ_RUL_214), `calc.via` (REQ_RUL_210) and `calc.tline` (REQ_RUL_211).
//! The formulas are in `ticad_signal::calc`; these commands take typed parameters and make no
//! commit. Only `calc.via` and `calc.tline` read the board, to fill the parameters left out from a
//! selected via or from a layer of the stack.

use std::collections::BTreeSet;

use crate::params::{ParamSpec, ParamType};
use crate::registry::{CommandSpec, Registry};
use crate::units::DisplayUnits;
use ticad_engine::command::{Params, Value};
use ticad_engine::{Engine, Reply};
use ticad_model::Board;
use ticad_signal::calc::current::{
    current_for_width, fusing_current, fusing_time, losses, width_for_current, ChartData, Conductor,
    Method, ONDERDONK_LONGEST,
};
use ticad_signal::calc::tline::{analyse, from_stack, synthesise, Inputs, Line, Unknown};
use ticad_signal::calc::via::{
    from_via, properties, AntiPadSource, ViaGeometry, CAPACITANCE_SOURCE, CURRENT_SOURCE,
    INDUCTANCE_SOURCE, RESISTANCE_SOURCE, THERMAL_SOURCE,
};
use ticad_signal::calc::wave::Hertz;
use ticad_signal::calc::{Amps, CalcError, Celsius, Rise, Seconds};
use ticad_signal::impedance::RangeFlags;

/// 1 oz copper, nanometres.
const ONE_OZ: i64 = 35_000;
/// Via plating when neither a parameter nor a via gives it, nanometres.
const DEFAULT_PLATING: i64 = 25_000;
/// Dielectric constant (FR4) when neither a parameter nor a via gives it.
const DEFAULT_ER: f64 = 4.5;

fn thickness_param() -> ParamSpec {
    ParamSpec::optional("thickness", ParamType::Length, Value::Length(ONE_OZ))
        .unit("mm")
        .doc("Copper thickness; 0.035 mm is 1 oz copper.")
}

fn ambient_param() -> ParamSpec {
    ParamSpec::optional("ambient", ParamType::Num, Value::Num(25.0))
        .unit("°C")
        .doc("Temperature of the surroundings.")
}

/// A read-only command of the calculator menu.
pub(super) fn spec(id: &str, title: &str, description: &str, params: Vec<ParamSpec>, example: &str) -> CommandSpec {
    let mut s = CommandSpec::new(id, title);
    s.description = description.into();
    s.menu = Some("Tools/Calculators".into());
    s.keywords = id
        .split(['.', '_'])
        .chain(title.split_whitespace())
        .map(|k| k.to_lowercase())
        .collect();
    s.params = params;
    s.example = Some(example.into());
    s.read_only = true;
    s
}

fn track_current(units: &DisplayUnits, p: &Params) -> Result<String, CalcError> {
    let (method, method_name) = match p.str("method").unwrap_or_default() {
        "ipc2221" => (Method::Ipc2221, "IPC-2221"),
        "ipc2152" => (Method::Ipc2152, "IPC-2152"),
        other => return Err(CalcError(format!("method must be ipc2221 or ipc2152, got '{other}'"))),
    };
    let conductor = match p.str("conductor").unwrap_or_default() {
        "external" => Conductor::External,
        "internal" => Conductor::Internal,
        other => return Err(CalcError(format!("conductor must be external or internal, got '{other}'"))),
    };
    let rise = Rise(p.num("rise").unwrap_or_default());
    let thickness = p.length("thickness").unwrap_or(ONE_OZ);
    let data = ChartData::builtin();
    let rating = match (p.num("current"), p.length("width")) {
        (Some(current), None) => width_for_current(&data, method, conductor, Amps(current), rise, thickness)?,
        (None, Some(width)) => current_for_width(&data, method, conductor, width, rise, thickness)?,
        (None, None) => return Err(CalcError("give current= to get a width, or width= to get a current".into())),
        (Some(_), Some(_)) => return Err(CalcError("give current= or width=, not both".into())),
    };
    let side = match conductor {
        Conductor::External => "external",
        Conductor::Internal => "internal",
    };
    let mut lines = vec![
        format!(
            "width {} carries current {} ({method_name}, {side} conductor)",
            units.format_readout(rating.width),
            rating.current
        ),
        format!(
            "temperature rise {} °C, copper thickness {}, cross-section {:.5} mm²",
            rise.0,
            units.format_readout(thickness),
            rating.area.0
        ),
    ];
    if let Some(length) = p.length("length") {
        // The track is at its working temperature: the surroundings plus the rise.
        let temperature = Celsius(p.num("ambient").unwrap_or_default() + rise.0);
        let l = losses(length, rating.area, temperature, rating.current)?;
        lines.push(format!(
            "length {} at {} °C: resistance {}, voltage drop {}, power loss {}",
            units.format_readout(length),
            temperature.0,
            l.resistance,
            l.drop,
            l.power
        ));
    }
    if method == Method::Ipc2152 {
        lines.push("conservative chart: the same for inner and outer layers, without board, plane or copper-weight modifiers".into());
    }
    lines.extend(rating.notes.iter().map(|n| format!("note: {n}")));
    Ok(lines.join("\n"))
}

fn fusing(units: &DisplayUnits, p: &Params) -> Result<String, CalcError> {
    let width = p.length("width").unwrap_or_default();
    let thickness = p.length("thickness").unwrap_or(ONE_OZ);
    let ambient = Celsius(p.num("ambient").unwrap_or_default());
    let (current, time) = match (p.num("time"), p.num("current")) {
        (Some(_), Some(_)) => return Err(CalcError("give time= or current=, not both".into())),
        (None, Some(current)) => (Amps(current), fusing_time(width, thickness, Amps(current), ambient)?),
        (time, None) => {
            let time = Seconds(time.unwrap_or(1.0));
            (fusing_current(width, thickness, time, ambient)?, time)
        }
    };
    let mut lines = vec![format!(
        "a track {} wide of {} copper starting at {} °C fuses at {current} in {time} (Onderdonk)",
        units.format_readout(width),
        units.format_readout(thickness),
        ambient.0
    )];
    if time > ONDERDONK_LONGEST {
        lines.push(format!("note: the equation ignores cooling and holds up to about {ONDERDONK_LONGEST}; a real track lasts longer"));
    }
    Ok(lines.join("\n"))
}

/// The via whose values fill the parameters left out: the one named by `via=`, else the single
/// selected via.
fn via_to_read(board: Option<&Board>, selected: &[String], p: &Params) -> Result<Option<String>, CalcError> {
    if let Some(named) = p.str("via").map(str::trim).filter(|s| !s.is_empty()) {
        return Ok(Some(named.to_owned()));
    }
    let given = |name| p.get(name).is_some();
    if ["drill", "plating", "pad", "antipad", "length", "er"].into_iter().all(given) {
        return Ok(None);
    }
    let vias: BTreeSet<&String> =
        selected.iter().filter(|u| board.is_some_and(|b| b.vias.by_uuid(u).is_some())).collect();
    match vias.len() {
        0 => Ok(None),
        1 => Ok(vias.first().map(|u| (*u).clone())),
        // With all the sizes given nothing has to come from a via.
        _ if ["drill", "pad", "antipad", "length"].into_iter().all(given) => Ok(None),
        n => Err(CalcError(format!("{n} vias are selected; select one, or name it with via="))),
    }
}

fn via(units: &DisplayUnits, board: Option<&Board>, selected: &[String], p: &Params) -> Result<String, CalcError> {
    let source = via_to_read(board, selected, p)?;
    let preset = match &source {
        Some(uuid) => Some(
            board
                .and_then(|b| from_via(b, uuid))
                .ok_or_else(|| CalcError(format!("there is no via '{uuid}' on the open board")))?,
        ),
        None => None,
    };
    let filled = preset.map(|v| v.geometry);
    let drill = p.length("drill").or(filled.map(|g| g.drill));
    let pad = p.length("pad").or(filled.map(|g| g.pad));
    let anti_pad = p.length("antipad").or(filled.map(|g| g.anti_pad));
    let length = p.length("length").or(filled.map(|g| g.length));
    let (Some(drill), Some(pad), Some(anti_pad), Some(length)) = (drill, pad, anti_pad, length) else {
        let missing: Vec<&str> = [("drill=", drill), ("pad=", pad), ("antipad=", anti_pad), ("length=", length)]
            .into_iter()
            .filter(|(_, v)| v.is_none())
            .map(|(name, _)| name)
            .collect();
        return Err(CalcError(format!("give {}, or select a via", missing.join(", "))));
    };
    let geometry = ViaGeometry {
        drill,
        pad,
        anti_pad,
        length,
        plating: p.length("plating").or(filled.map(|g| g.plating)).unwrap_or(DEFAULT_PLATING),
        er: p.num("er").or(filled.map(|g| g.er)).unwrap_or(DEFAULT_ER),
    };
    let rise = Rise(p.num("rise").unwrap_or_default());
    // The via is at its working temperature: the surroundings plus the rise.
    let temperature = Celsius(p.num("ambient").unwrap_or_default() + rise.0);
    let result = properties(&ChartData::builtin(), &geometry, rise, temperature)?;

    let length_text = |nm| units.format_readout(nm);
    let mut lines = vec![format!(
        "via: drill {}, plating {}, pad {}, anti-pad {}, barrel length {}, er {}",
        length_text(geometry.drill),
        length_text(geometry.plating),
        length_text(geometry.pad),
        length_text(geometry.anti_pad),
        length_text(geometry.length),
        (geometry.er * 100.0).round() / 100.0
    )];
    if let (Some(uuid), Some(preset)) = (source, preset) {
        let mut origin = format!("values not given are from via {uuid}");
        if p.length("antipad").is_none() {
            origin.push_str(&match preset.anti_pad_from {
                AntiPadSource::Padstack => "; anti-pad as set on the via".to_owned(),
                AntiPadSource::Clearance(c) => format!("; anti-pad is the pad plus twice the {} clearance", length_text(c)),
            });
        }
        lines.push(origin);
    }
    lines.extend([
        format!("resistance {} at {} °C ({RESISTANCE_SOURCE})", result.resistance, temperature.0),
        format!("current {} for a {} °C rise ({CURRENT_SOURCE})", result.current, rise.0),
        format!("thermal resistance {} ({THERMAL_SOURCE})", result.thermal_resistance),
        format!("capacitance {} ({CAPACITANCE_SOURCE})", result.capacitance),
        format!("inductance {} ({INDUCTANCE_SOURCE})", result.inductance),
    ]);
    lines.extend(result.notes.iter().map(|n| format!("note: {n}")));
    Ok(lines.join("\n"))
}

/// The structure and every input but width and gap: those of the `from_stack=` layer if one is
/// named, else the defaults, each replaced by the parameter that gives it.
fn tline_inputs(board: Option<&Board>, p: &Params) -> Result<(Inputs, Option<String>), CalcError> {
    let name = p.str("structure").unwrap_or_default();
    let line = Line::from_name(name).ok_or_else(|| {
        let names = Line::ALL.map(Line::name).join(", ");
        CalcError(format!("structure must be one of {names}, got '{name}'"))
    })?;
    let given = |name: &str| p.get(name).is_some();
    let stripline = line.is_stripline();
    for (param, applies, to) in [
        ("height2", stripline, "stripline"),
        ("er2", stripline, "stripline"),
        ("cover", !stripline, "microstrip and cpwg"),
        ("cover_er", !stripline, "microstrip and cpwg"),
        ("mask", !stripline, "microstrip and cpwg"),
        ("mask_er", !stripline, "microstrip and cpwg"),
    ] {
        if given(param) && !applies {
            return Err(CalcError(format!("{param}= applies to {to} only")));
        }
    }

    let layer = p.str("from_stack").map(str::trim).filter(|s| !s.is_empty());
    let (mut inputs, layer) = match layer {
        Some(text) => {
            let board = board.ok_or_else(|| CalcError("open a board to use from_stack=".into()))?;
            let layer = match board.layer_by_name(text) {
                Some(layer) => layer,
                None => ticad_engine::resolve_layer(board, text).map_err(|e| CalcError(e.to_string()))?,
            };
            (from_stack(line, &board.stack, &board.layers, layer)?, Some(layer.name()))
        }
        None => {
            let height = p.length("height").ok_or_else(|| CalcError("give height=, or from_stack=".into()))?;
            let mut inputs = Inputs::new(line);
            inputs.height2 = height;
            if let Some(er) = p.num("er") {
                (inputs.er2, inputs.cover_er) = (er, er);
            }
            (inputs, None)
        }
    };
    let length = |name: &str, field: &mut i64| {
        if let Some(v) = p.length(name) {
            *field = v;
        }
    };
    length("height", &mut inputs.height);
    length("height2", &mut inputs.height2);
    length("thickness", &mut inputs.thickness);
    length("cover", &mut inputs.cover);
    length("mask", &mut inputs.mask);
    let number = |name: &str, field: &mut f64| {
        if let Some(v) = p.num(name) {
            *field = v;
        }
    };
    number("er", &mut inputs.er);
    number("er2", &mut inputs.er2);
    number("tand", &mut inputs.tand);
    number("cover_er", &mut inputs.cover_er);
    number("mask_er", &mut inputs.mask_er);
    inputs.frequency = p.num("frequency").unwrap_or_default() * 1e6;
    Ok((inputs, layer))
}

fn tline(units: &DisplayUnits, board: Option<&Board>, p: &Params) -> Result<String, CalcError> {
    let (inputs, layer) = tline_inputs(board, p)?;
    let line = inputs.line;
    let (width, gap) = (p.length("width"), p.length("gap"));
    let no_gap = || CalcError(format!("a {} has no gap", line.name()));
    if gap.is_some() && !line.has_gap() {
        return Err(no_gap());
    }
    let need = |name: &str, value: Option<i64>| value.ok_or_else(|| CalcError(format!("give {name}=")));
    let (width, gap, result, solved) = match p.num("target") {
        None => {
            let width = width.ok_or_else(|| CalcError("give width=, or target= to solve for it".into()))?;
            let gap = if line.has_gap() { need("gap", gap)? } else { 0 };
            (width, gap, analyse(&inputs, width, gap)?, None)
        }
        Some(target) => {
            let (unknown, name, sought, fixed) = match p.str("solve").unwrap_or_default() {
                "width" => {
                    let fixed = if line.has_gap() { need("gap", gap)? } else { 0 };
                    (Unknown::Width, "width", width, fixed)
                }
                "gap" if !line.has_gap() => return Err(no_gap()),
                "gap" => (Unknown::Gap, "gap", gap, need("width", width)?),
                other => return Err(CalcError(format!("solve must be width or gap, got '{other}'"))),
            };
            if sought.is_some() {
                return Err(CalcError(format!("give {name}= or target=, not both, when solving for the {name}")));
            }
            let s = synthesise(&inputs, target, unknown, fixed)?;
            (s.width, s.gap, s.analysis, Some((name, target)))
        }
    };

    let length = |nm| units.format_readout(nm);
    let short = |v: f64| (v * 1000.0).round() / 1000.0;
    let mut geometry = format!("{}: width {}", line.name(), length(width));
    if line.has_gap() {
        geometry.push_str(&format!(", gap {}", length(gap)));
    }
    geometry.push_str(&format!(", height {}, er {}", length(inputs.height), short(inputs.er)));
    if line.is_stripline() {
        geometry.push_str(&format!(", height above {}, er above {}", length(inputs.height2), short(inputs.er2)));
    }
    geometry.push_str(&format!(", copper {}", length(inputs.thickness)));
    if inputs.cover > 0 {
        geometry.push_str(&format!(", cover {} of er {}", length(inputs.cover), short(inputs.cover_er)));
    }
    if inputs.mask > 0 {
        geometry.push_str(&format!(", mask {} of er {}", length(inputs.mask), short(inputs.mask_er)));
    }
    geometry.push_str(&format!(", tan δ {}", (inputs.tand * 1e5).round() / 1e5));

    let mut lines = vec![geometry];
    if let Some(layer) = layer {
        lines.push(format!("inputs not given are from layer {layer} of the stack"));
    }
    if let Some((name, target)) = solved {
        let value = if name == "gap" { gap } else { width };
        lines.push(format!("solved {name} {} for a target of {target} Ω", length(value)));
    }
    let z = result.impedance;
    let kind = if line.is_coupled() { "differential impedance" } else { "impedance" };
    lines.push(format!("{kind} {} Ω", (z.z0 * 100.0).round() / 100.0));
    lines.push(format!(
        "effective dielectric constant {}, delay {:.3} ps/mm",
        short(z.er_eff),
        result.delay_ps_per_mm
    ));
    let conductor = result.conductor_db_per_m.map_or_else(
        || "not estimated (no copper thickness)".to_owned(),
        |c| format!("{c:.3} dB/m"),
    );
    lines.push(format!(
        "loss estimate at {}: conductor {conductor}, dielectric {:.3} dB/m, total {:.3} dB/m (smooth copper)",
        Hertz(inputs.frequency),
        result.dielectric_db_per_m,
        result.loss_db_per_m()
    ));
    let outside: Vec<&str> = [
        (RangeFlags::WIDTH, "width"),
        (RangeFlags::GAP, "gap"),
        (RangeFlags::THICKNESS, "copper thickness"),
        (RangeFlags::PERMITTIVITY, "dielectric constant"),
        (RangeFlags::OFFSET, "distance off centre"),
    ]
    .into_iter()
    .filter(|(flag, _)| z.out_of_range.has(*flag))
    .map(|(_, name)| name)
    .collect();
    if !outside.is_empty() {
        lines.push(format!("note: outside the model's validity range in {}", outside.join(", ")));
    }
    Ok(lines.join("\n"))
}

fn tline_spec() -> CommandSpec {
    let size = |name: &str, doc: &str| ParamSpec::optional_keep(name, ParamType::Length).unit("mm").doc(doc);
    let number = |name: &str, doc: &str| ParamSpec::optional_keep(name, ParamType::Num).doc(doc);
    let mut s = spec(
        "calc.tline",
        "Calculate Transmission Line",
        "Find the impedance, effective dielectric constant, delay and loss of a microstrip, stripline, coplanar waveguide with ground or coupled pair, or the width or gap for a target impedance, from given inputs or from a layer of the stack.",
        vec![
            ParamSpec::optional("structure", ParamType::Text, Value::Text("microstrip".into()))
                .choices(Line::ALL.map(Line::name))
                .doc("The kind of line: microstrip, stripline, cpwg, coupled_microstrip or coupled_stripline."),
            size("width", "Trace width. Needed unless it is solved for."),
            size("gap", "Coplanar side-ground gap, or the spacing of a coupled pair."),
            size("height", "Dielectric from the trace to the reference plane; stripline: to the plane below."),
            size("height2", "Stripline: dielectric to the plane above; the same as height when left out."),
            number("er", "Dielectric constant; 4.5 when left out."),
            number("er2", "Stripline: dielectric constant above the trace; er when left out."),
            size("thickness", "Copper thickness; 0.035 mm when left out."),
            number("tand", "Loss tangent of the dielectric; 0.02 when left out."),
            size("cover", "Microstrip and cpwg: laminate over the trace."),
            number("cover_er", "Dielectric constant of the cover; er when left out."),
            size("mask", "Microstrip and cpwg: solder mask over the trace."),
            number("mask_er", "Dielectric constant of the solder mask; 3.3 when left out."),
            ParamSpec::optional("frequency", ParamType::Num, Value::Num(1000.0))
                .unit("MHz")
                .doc("Frequency of the loss estimate."),
            number("target", "Target impedance, differential for a pair; solves for the width or gap.").unit("Ω"),
            ParamSpec::optional("solve", ParamType::Text, Value::Text("width".into()))
                .choices(["width", "gap"])
                .doc("What target= finds: width, or gap with the width given."),
            ParamSpec::optional_keep("from_stack", ParamType::Text)
                .doc("Copper layer whose stack inputs fill those left out."),
        ],
        "calc.tline width=0.3mm height=0.2mm",
    );
    s.keywords.extend(["impedance", "microstrip", "stripline", "coplanar", "differential"].map(String::from));
    s
}

fn answer(id: &str, result: Result<String, CalcError>) -> Reply {
    match result {
        Ok(text) => Reply::text(text),
        Err(e) => Reply::error(format!("{id}: {e}")),
    }
}

pub fn register(reg: &mut Registry) -> Result<(), String> {
    let units = reg.units();
    let track = spec(
        "calc.track_current",
        "Calculate Track Current",
        "Find the track width for a current, or the current for a width, by IPC-2221 or IPC-2152, with resistance, voltage drop and power loss for a given length.",
        vec![
            ParamSpec::optional_keep("current", ParamType::Num)
                .unit("A")
                .doc("Current to carry; gives the width. Give this or the width."),
            ParamSpec::optional_keep("width", ParamType::Length)
                .unit("mm")
                .doc("Track width; gives the current. Give this or the current."),
            ParamSpec::optional("rise", ParamType::Num, Value::Num(10.0))
                .unit("°C")
                .doc("Allowed temperature rise of the track."),
            ParamSpec::optional("method", ParamType::Text, Value::Text("ipc2221".into()))
                .choices(["ipc2221", "ipc2152"])
                .doc("Chart to use: ipc2221 or ipc2152."),
            ParamSpec::optional("conductor", ParamType::Text, Value::Text("external".into()))
                .choices(["external", "internal"])
                .doc("external for an outer layer, internal for an inner one."),
            thickness_param(),
            ParamSpec::optional_keep("length", ParamType::Length)
                .unit("mm")
                .doc("Track length; when given, resistance, voltage drop and power loss are reported."),
            ambient_param(),
        ],
        "calc.track_current current=1 length=100mm",
    );
    let track_units = units.clone();
    reg.register(
        track,
        Box::new(move |_: &mut Engine, p: &Params| answer("calc.track_current", track_current(&track_units.get(), p))),
    )?;

    let fuse = spec(
        "calc.fusing_current",
        "Calculate Fusing Current",
        "Find the current that melts a track in a given time, or the time a given current takes, by the Onderdonk equation.",
        vec![
            ParamSpec::required("width", ParamType::Length).unit("mm").doc("Track width."),
            ParamSpec::optional_keep("time", ParamType::Num)
                .unit("s")
                .doc("Fault duration; gives the current. 1 s when neither time nor current is given."),
            ParamSpec::optional_keep("current", ParamType::Num)
                .unit("A")
                .doc("Fault current; gives the time. Give this or the time."),
            thickness_param(),
            ambient_param(),
        ],
        "calc.fusing_current 1mm",
    );
    let fuse_units = units.clone();
    reg.register(
        fuse,
        Box::new(move |_: &mut Engine, p: &Params| answer("calc.fusing_current", fusing(&fuse_units.get(), p))),
    )?;

    let size = |name: &str, doc: &str| ParamSpec::optional_keep(name, ParamType::Length).unit("mm").doc(doc);
    let via_spec = spec(
        "calc.via",
        "Calculate Via Properties",
        "Give the resistance, current capacity, thermal resistance, capacitance and inductance of a plated via, naming the formula of each and filling the parameters left out from the selected via.",
        vec![
            size("drill", "Finished hole diameter."),
            size("pad", "Pad diameter."),
            size("antipad", "Diameter of the clearance hole in the planes."),
            size("length", "Barrel length."),
            size("plating", "Barrel plating thickness; the board's, else 0.025 mm."),
            ParamSpec::optional_keep("er", ParamType::Num)
                .doc("Dielectric constant; from the via's layer stack, else 4.5."),
            ParamSpec::optional("rise", ParamType::Num, Value::Num(10.0))
                .unit("°C")
                .doc("Temperature rise for the current capacity."),
            ambient_param(),
            ParamSpec::optional_keep("via", ParamType::Text)
                .doc("UUID of the via to take values from; defaults to the selected via."),
        ],
        "calc.via drill=0.3mm pad=0.6mm antipad=1mm length=1.6mm",
    );
    let tline_units = units.clone();
    reg.register(
        tline_spec(),
        Box::new(move |e: &mut Engine, p: &Params| {
            answer("calc.tline", tline(&tline_units.get(), e.board().ok(), p))
        }),
    )?;
    let selection = reg.selection();
    reg.register(
        via_spec,
        Box::new(move |e: &mut Engine, p: &Params| {
            answer("calc.via", via(&units.get(), e.board().ok(), &selection.items(), p))
        }),
    )?;
    Ok(())
}
