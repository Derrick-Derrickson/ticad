//! Simulation setup commands, `sim.set_*` (ARCH_SIG_005). Each replaces the setup stored with
//! the design in one commit.

use super::reply;
use crate::{CommandSpec, ParamSpec, ParamType, Registry};
use ticad_core::ops::Op;
use ticad_engine::command::{Params, Value};
use ticad_engine::{Engine, EngineError};
use ticad_model::Board;
use ticad_signal::simsetup::{SETTING_PATH, SetupError, SimSetup};

/// The word that removes a record, in place of a pad or a model file.
const NONE: &str = "none";

type Edit = fn(&mut SimSetup, &Board, &Params) -> Result<(), SetupError>;
/// ID, title, description, example, parameters and the edit.
type Command = (&'static str, &'static str, &'static str, &'static str, Vec<ParamSpec>, Edit);

fn run(e: &mut Engine, id: &str, p: &Params, edit: Edit) -> Result<String, EngineError> {
    let fail = |x: SetupError| EngineError(format!("{id}: {x}"));
    let b = e.board()?;
    let mut setup = SimSetup::from_board(b).map_err(fail)?;
    edit(&mut setup, b, p).map_err(fail)?;
    e.apply(vec![Op::SetSetting { path: SETTING_PATH.into(), value: ticad_model::Value::Str(setup.to_text()) }])?;
    Ok(format!("{id}: simulation setup updated"))
}

fn arg<'a>(p: &'a Params, key: &str) -> &'a str {
    p.str(key).unwrap_or_default()
}

fn num(p: &Params, key: &str) -> f64 {
    p.num(key).unwrap_or_default()
}

/// A value that only removal may leave out; `what` names it in the error.
fn given(p: &Params, key: &str, what: &str) -> Result<f64, SetupError> {
    p.num(key).ok_or_else(|| SetupError(format!("{what} is required unless pad is none")))
}

fn return_arg(p: &Params) -> Option<&str> {
    Some(arg(p, "return")).filter(|t| !t.is_empty())
}

fn port(s: &mut SimSetup, b: &Board, p: &Params) -> Result<(), SetupError> {
    if arg(p, "pad") == NONE {
        return s.remove_port(arg(p, "name"));
    }
    s.set_port(b, arg(p, "name"), arg(p, "pad"), return_arg(p), num(p, "impedance"))
}

fn source(s: &mut SimSetup, b: &Board, p: &Params) -> Result<(), SetupError> {
    if arg(p, "pad") == NONE {
        return s.remove_source(arg(p, "name"));
    }
    let voltage = given(p, "voltage", "a voltage")?;
    s.set_source(b, arg(p, "name"), arg(p, "pad"), return_arg(p), voltage)
}

fn sink(s: &mut SimSetup, b: &Board, p: &Params) -> Result<(), SetupError> {
    if arg(p, "pad") == NONE {
        return s.remove_sink(arg(p, "name"));
    }
    let current = given(p, "current", "a current")?;
    s.set_sink(b, arg(p, "name"), arg(p, "pad"), return_arg(p), current)
}

fn model(s: &mut SimSetup, b: &Board, p: &Params) -> Result<(), SetupError> {
    if arg(p, "file") == NONE {
        return s.remove_model(b, arg(p, "ref"));
    }
    s.set_model(b, arg(p, "ref"), arg(p, "file"), arg(p, "model"))
}

fn power(s: &mut SimSetup, b: &Board, p: &Params) -> Result<(), SetupError> {
    s.set_power(b, arg(p, "ref"), num(p, "watts"))
}

fn current(s: &mut SimSetup, b: &Board, p: &Params) -> Result<(), SetupError> {
    s.set_current(b, arg(p, "net"), num(p, "amps"))
}

pub fn register(r: &mut Registry) -> Result<(), String> {
    let text = |name: &str| ParamSpec::required(name, ParamType::Text);
    let opt_text = |name: &str| ParamSpec::optional(name, ParamType::Text, Value::Text(String::new()));
    let pad = || text("pad").doc("Pad as REF.PAD, or none to remove the record.");
    let back = || opt_text("return").doc("Return pad as REF.PAD.");

    let commands: [Command; 6] = [
        (
            "sim.set_port",
            "Set Simulation Port",
            "Set or remove a named simulation port on a pad, stored with the design.",
            "sim.set_port P1 U1.1",
            vec![text("name"), pad(), ParamSpec::optional("impedance", ParamType::Num, Value::Num(50.0)).doc("Ohms."), back()],
            port,
        ),
        (
            "sim.set_source",
            "Set Simulation Source",
            "Set or remove a named DC source on a pad, stored with the design.",
            "sim.set_source VIN U1.1 5",
            vec![text("name"), pad(), ParamSpec::optional_keep("voltage", ParamType::Num).doc("Volts; required unless pad is none."), back()],
            source,
        ),
        (
            "sim.set_sink",
            "Set Simulation Sink",
            "Set or remove a named DC load on a pad, stored with the design.",
            "sim.set_sink LOAD U1.1 0.1",
            vec![text("name"), pad(), ParamSpec::optional_keep("current", ParamType::Num).doc("Amperes; required unless pad is none."), back()],
            sink,
        ),
        (
            "sim.set_model",
            "Assign IBIS Model",
            "Assign or remove the IBIS model of a component, stored with the design.",
            "sim.set_model U1 models/part.ibs",
            vec![text("ref"), text("file").doc("IBIS file, or none to remove the assignment."), opt_text("model").doc("Component inside the file.")],
            model,
        ),
        (
            "sim.set_power",
            "Set Component Power",
            "Set the power a component dissipates for thermal simulation, stored with the design.",
            "sim.set_power U1 0.5",
            vec![text("ref"), ParamSpec::required("watts", ParamType::Num).doc("Watts; 0 removes the record.")],
            power,
        ),
        (
            "sim.set_current",
            "Set Net Current",
            "Set the current a net carries for simulation, stored with the design.",
            "sim.set_current GND 1.5",
            vec![text("net"), ParamSpec::required("amps", ParamType::Num).doc("Amperes; 0 removes the record.")],
            current,
        ),
    ];
    for (id, title, description, example, params, edit) in commands {
        let mut s = CommandSpec::new(id, title);
        s.description = description.into();
        s.keywords = vec!["simulation".into(), "sim".into()];
        s.menu = Some("Tools/Simulation".into());
        s.mcp_name = Some(id.replace('.', "_"));
        s.example = Some(example.into());
        s.params = params;
        r.register(s, Box::new(move |e, p| reply(run(e, id, p, edit))))?;
    }
    Ok(())
}
