//! The calculator commands (ARCH_SIG_004): `calc.track_current` (REQ_RUL_209),
//! `calc.fusing_current` (REQ_RUL_214), `calc.via` (REQ_RUL_210), `calc.spacing_ipc2221`
//! (REQ_RUL_212) and `calc.creepage_iec60664` (REQ_RUL_213). The formulas are in
//! `ticad_signal::calc`; these commands take typed parameters and make no commit. Only `calc.via`
//! reads the board, to fill the parameters left out from a selected via.

use std::collections::BTreeSet;
use std::path::Path;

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
use ticad_signal::calc::spacing::{
    Iec60664, InsulationInput, Ipc2221Spacing, MaterialGroup, OvervoltageCategory,
    PollutionDegree, SpacingCase,
};
use ticad_signal::calc::via::{
    from_via, properties, AntiPadSource, ViaGeometry, CAPACITANCE_SOURCE, CURRENT_SOURCE,
    INDUCTANCE_SOURCE, RESISTANCE_SOURCE, THERMAL_SOURCE,
};
use ticad_signal::calc::{Amps, CalcError, Celsius, Rise, Seconds, Volts};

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

/// The user's table file named by `table=`, if any.
fn own_table(p: &Params) -> Option<&Path> {
    p.str("table").map(str::trim).filter(|s| !s.is_empty()).map(Path::new)
}

fn spacing_ipc2221(units: &DisplayUnits, p: &Params) -> Result<String, CalcError> {
    let voltage = Volts(p.num("voltage").unwrap_or_default());
    let cases = match p.str("case").map(str::trim).filter(|s| !s.is_empty()) {
        None => SpacingCase::ALL.to_vec(),
        Some(name) => {
            let case = SpacingCase::ALL.into_iter().find(|c| c.name() == name).ok_or_else(|| {
                let names = SpacingCase::ALL.map(SpacingCase::name).join(", ");
                CalcError(format!("case must be one of {names}; got '{name}'"))
            })?;
            vec![case]
        }
    };
    let data = match own_table(p) {
        Some(path) => Ipc2221Spacing::load(path)?,
        None => Ipc2221Spacing::builtin(),
    };
    let mut lines = vec![format!("IPC-2221 minimum spacing at {} V (DC or AC peak)", voltage.0)];
    let mut per_volt = false;
    for case in cases {
        let spacing = data.spacing(voltage, case)?;
        per_volt |= spacing.per_volt;
        lines.push(format!(
            "{}, {} ({}): {}",
            case.name(),
            case.label(),
            case.column(),
            units.format_readout(spacing.distance)
        ));
    }
    if per_volt {
        lines.push("note: the voltage is above the table: the per-volt rule is added to the last row".into());
    }
    if let Some(path) = own_table(p) {
        lines.push(format!("table: {}", path.display()));
    }
    Ok(lines.join("\n"))
}

fn creepage_iec60664(units: &DisplayUnits, p: &Params) -> Result<String, CalcError> {
    let working = Volts(p.num("voltage").unwrap_or_default());
    let input = InsulationInput {
        working,
        mains: p.num("mains").map(Volts).unwrap_or(working),
        pollution: PollutionDegree::new(p.int("pollution").unwrap_or_default())?,
        group: MaterialGroup::parse(p.str("material").unwrap_or_default())?,
        category: OvervoltageCategory::parse(p.str("category").unwrap_or_default())?,
        printed: p.bool("printed").unwrap_or_default(),
    };
    let data = match own_table(p) {
        Some(path) => Iec60664::load(path)?,
        None => Iec60664::builtin(),
    };
    let result = data.insulation(&input)?;
    let mut lines = vec![
        format!(
            "IEC 60664-1 basic insulation: clearance {}, creepage {}",
            units.format_readout(result.clearance),
            units.format_readout(result.creepage)
        ),
        format!(
            "working voltage {} V, pollution degree {}, material group {}, overvoltage category {}, rated impulse voltage {} (mains {} V)",
            input.working.0,
            input.pollution.number(),
            input.group.name(),
            input.category.name(),
            result.impulse,
            input.mains.0
        ),
        "up to 2000 m altitude, inhomogeneous field; reinforced insulation needs more".into(),
    ];
    if input.printed {
        lines.push("creepage for printed wiring material, where table F.4 has a column for it".into());
    }
    lines.extend(result.notes.iter().map(|n| format!("note: {n}")));
    if let Some(path) = own_table(p) {
        lines.push(format!("table: {}", path.display()));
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
    let via_units = units.clone();
    reg.register(
        via_spec,
        Box::new(move |e: &mut Engine, p: &Params| {
            answer("calc.via", via(&via_units.get(), e.board().ok(), &selection.items(), p))
        }),
    )?;

    let table = |file: &str| {
        ParamSpec::optional_keep("table", ParamType::Text)
            .doc(&format!("Path of your own table file, shaped like {file}; the built-in table when left out."))
    };
    let ipc = spec(
        "calc.spacing_ipc2221",
        "Calculate Electrical Spacing (IPC-2221)",
        "Find the minimum spacing between conductors for a voltage, on internal and external, coated and uncoated conductors, by IPC-2221.",
        vec![
            ParamSpec::required("voltage", ParamType::Num)
                .unit("V")
                .doc("Voltage between the conductors, DC or AC peak."),
            ParamSpec::optional_keep("case", ParamType::Text)
                .choices(SpacingCase::ALL.map(SpacingCase::name))
                .doc("Conductor case; every case when left out."),
            table("ipc2221_spacing.toml"),
        ],
        "calc.spacing_ipc2221 100",
    );
    let ipc_units = units.clone();
    reg.register(
        ipc,
        Box::new(move |_: &mut Engine, p: &Params| {
            answer("calc.spacing_ipc2221", spacing_ipc2221(&ipc_units.get(), p))
        }),
    )?;

    let iec = spec(
        "calc.creepage_iec60664",
        "Calculate Creepage and Clearance (IEC 60664)",
        "Find the clearance and creepage distance of a basic insulation by IEC 60664-1, from the working voltage, pollution degree, material group and overvoltage category.",
        vec![
            ParamSpec::required("voltage", ParamType::Num)
                .unit("V")
                .doc("Working voltage across the insulation, rms or DC."),
            ParamSpec::optional("pollution", ParamType::Int, Value::Int(2))
                .doc("Pollution degree: 1, 2 or 3."),
            ParamSpec::optional("material", ParamType::Text, Value::Text("iiia".into()))
                .choices(["i", "ii", "iiia", "iiib"])
                .doc("Material group by tracking index: i, ii, iiia (usual FR-4) or iiib."),
            ParamSpec::optional("category", ParamType::Text, Value::Text("ii".into()))
                .choices(["i", "ii", "iii", "iv"])
                .doc("Overvoltage category: i, ii, iii or iv."),
            ParamSpec::optional_keep("mains", ParamType::Num)
                .unit("V")
                .doc("Line-to-neutral voltage of the supply, for the impulse voltage; the working voltage when left out."),
            ParamSpec::optional("printed", ParamType::Bool, Value::Bool(false))
                .doc("Use the creepage columns for printed wiring material."),
            table("iec60664.toml"),
        ],
        "calc.creepage_iec60664 230",
    );
    reg.register(
        iec,
        Box::new(move |_: &mut Engine, p: &Params| {
            answer("calc.creepage_iec60664", creepage_iec60664(&units.get(), p))
        }),
    )?;
    Ok(())
}
