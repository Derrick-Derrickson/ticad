//! The calculator commands (T3.049, ARCH_SIG_004): `calc.track_current` (REQ_RUL_209) and
//! `calc.fusing_current` (REQ_RUL_214). The formulas are in `ticad_signal::calc`; these commands
//! take typed parameters, read no board and make no commit.

use crate::params::{ParamSpec, ParamType};
use crate::registry::{CommandSpec, Registry};
use crate::units::DisplayUnits;
use ticad_engine::command::{Params, Value};
use ticad_engine::{Engine, Reply};
use ticad_signal::calc::current::{
    current_for_width, fusing_current, fusing_time, losses, width_for_current, ChartData, Conductor,
    Method, ONDERDONK_LONGEST,
};
use ticad_signal::calc::{Amps, CalcError, Celsius, Rise, Seconds};

/// 1 oz copper, nanometres.
const ONE_OZ: i64 = 35_000;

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

fn spec(id: &str, title: &str, description: &str, params: Vec<ParamSpec>, example: &str) -> CommandSpec {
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
    reg.register(
        fuse,
        Box::new(move |_: &mut Engine, p: &Params| answer("calc.fusing_current", fusing(&units.get(), p))),
    )?;
    Ok(())
}
