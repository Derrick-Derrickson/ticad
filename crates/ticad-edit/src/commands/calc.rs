//! The calculator commands (ARCH_SIG_004): `calc.track_current` (REQ_RUL_209),
//! `calc.fusing_current` (REQ_RUL_214) and `calc.via` (REQ_RUL_210). The formulas are in
//! `ticad_signal::calc`; these commands take typed parameters and make no commit. Only `calc.via`
//! reads the board, to fill the parameters left out from a selected via.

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
use ticad_signal::calc::via::{
    from_via, properties, AntiPadSource, ViaGeometry, CAPACITANCE_SOURCE, CURRENT_SOURCE,
    INDUCTANCE_SOURCE, RESISTANCE_SOURCE, THERMAL_SOURCE,
};
use ticad_signal::calc::{Amps, CalcError, Celsius, Rise, Seconds};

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
    let selection = reg.selection();
    reg.register(
        via_spec,
        Box::new(move |e: &mut Engine, p: &Params| {
            answer("calc.via", via(&units.get(), e.board().ok(), &selection.items(), p))
        }),
    )?;
    Ok(())
}
