//! Simulation setup records stored with the design (ARCH_SIG_005): ports, sources, sinks, IBIS
//! model assignments, component power and net currents.
//!
//! The board holds them as one JSON text (`ticad:sim_setup`, see `ticad_model::sim_setup`); an
//! edit replaces the whole text through the setting [`SETTING_PATH`]. Pads and components are
//! identified by UUID, so records follow reannotation: [`SimSetup::from_board`] reads the
//! current references and pad numbers. A record whose item was deleted is kept as written.

use serde::{Deserialize, Serialize};
use ticad_model::Board;

/// The design setting that replaces the stored text.
pub const SETTING_PATH: &str = "sim.setup";

/// A pad: `reference` and `number` name it for the user, `uuid` identifies it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pad {
    pub reference: String,
    pub number: String,
    pub uuid: String,
}

/// A footprint: `reference` names it for the user, `uuid` identifies it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Component {
    pub reference: String,
    pub uuid: String,
}

/// A signal or plane-impedance port.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Port {
    pub name: String,
    pub pad: Pad,
    /// The return pad, when the port has one.
    pub reference: Option<Pad>,
    /// Ohms.
    pub impedance: f64,
}

/// A DC source.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Source {
    pub name: String,
    pub pad: Pad,
    pub reference: Option<Pad>,
    /// Volts.
    pub voltage: f64,
}

/// A DC load.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Sink {
    pub name: String,
    pub pad: Pad,
    pub reference: Option<Pad>,
    /// Amperes.
    pub current: f64,
}

/// The IBIS model of a component.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelAssignment {
    pub component: Component,
    /// The IBIS file, as the user wrote it.
    pub file: String,
    /// The component inside the file; empty when the file holds only one.
    pub model: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ComponentPower {
    pub component: Component,
    pub watts: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct NetCurrent {
    pub net: String,
    pub amps: f64,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SimSetup {
    pub ports: Vec<Port>,
    pub sources: Vec<Source>,
    pub sinks: Vec<Sink>,
    pub models: Vec<ModelAssignment>,
    pub power: Vec<ComponentPower>,
    pub currents: Vec<NetCurrent>,
}

#[derive(Debug, PartialEq, Eq)]
pub struct SetupError(pub String);

impl std::fmt::Display for SetupError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for SetupError {}

fn err<T>(what: impl Into<String>) -> Result<T, SetupError> {
    Err(SetupError(what.into()))
}

fn named(name: &str) -> Result<String, SetupError> {
    let name = name.trim();
    if name.is_empty() {
        return err("the name is empty");
    }
    Ok(name.to_owned())
}

fn positive(value: f64, what: &str) -> Result<f64, SetupError> {
    if !value.is_finite() || value <= 0.0 {
        return err(format!("the {what} must be a positive number"));
    }
    Ok(value)
}

/// The pad written `REF.PAD`, for example `U1.7`; `U1.7/2` is the second pad with that number.
fn pad(b: &Board, text: &str) -> Result<Pad, SetupError> {
    let Some((fi, pi)) = b.find_pad(text) else {
        return err(format!("no pad {text}"));
    };
    // `find_pad` checked both indices.
    let f = &b.footprints[fi];
    let p = &f.pads[pi];
    Ok(Pad { reference: f.reference.clone(), number: p.number.clone(), uuid: p.uuid.clone() })
}

fn return_pad(b: &Board, text: Option<&str>) -> Result<Option<Pad>, SetupError> {
    text.map(|t| pad(b, t)).transpose()
}

fn component(b: &Board, reference: &str) -> Result<Component, SetupError> {
    match b.footprint(reference) {
        Some(f) => Ok(Component { reference: reference.to_owned(), uuid: f.uuid.clone() }),
        None => err(format!("no component {reference}")),
    }
}

/// Is `c` the record of the component `reference`? The footprint on the board decides by UUID.
/// A record whose footprint was deleted still answers to its stored reference, so that a
/// replacement with that reference takes it over instead of adding a second record.
fn is_component(b: &Board, c: &Component, reference: &str) -> bool {
    match b.footprint(reference) {
        Some(f) if !f.uuid.is_empty() => {
            c.uuid == f.uuid || (c.reference == reference && !b.footprints.iter().any(|g| g.uuid == c.uuid))
        }
        _ => c.reference == reference,
    }
}

/// Replace every entry `same` finds with `value`, at the place of the first, or append.
fn upsert<T>(list: &mut Vec<T>, same: impl Fn(&T) -> bool, value: T) {
    let at = list.iter().position(&same);
    list.retain(|x| !same(x));
    list.insert(at.unwrap_or(list.len()), value);
}

fn remove<T>(list: &mut Vec<T>, same: impl Fn(&T) -> bool, what: &str) -> Result<(), SetupError> {
    let n = list.len();
    list.retain(|x| !same(x));
    if list.len() == n {
        return err(format!("there is no {what}"));
    }
    Ok(())
}

impl SimSetup {
    /// The setup of `b`, with the references and pad numbers the board has now.
    pub fn from_board(b: &Board) -> Result<SimSetup, SetupError> {
        if b.sim_setup.is_empty() {
            return Ok(SimSetup::default());
        }
        let mut s: SimSetup = serde_json::from_str(&b.sim_setup)
            .map_err(|e| SetupError(format!("the stored simulation setup cannot be read: {e}")))?;
        s.refresh(b);
        Ok(s)
    }

    /// The text to store: empty for an empty setup, so the design carries no property.
    pub fn to_text(&self) -> String {
        if *self == SimSetup::default() {
            return String::new();
        }
        // Serialising plain structs with string keys cannot fail.
        serde_json::to_string(self).unwrap_or_default()
    }

    fn refresh(&mut self, b: &Board) {
        let pads = self
            .ports
            .iter_mut()
            .flat_map(|p| std::iter::once(&mut p.pad).chain(p.reference.as_mut()))
            .chain(self.sources.iter_mut().flat_map(|p| std::iter::once(&mut p.pad).chain(p.reference.as_mut())))
            .chain(self.sinks.iter_mut().flat_map(|p| std::iter::once(&mut p.pad).chain(p.reference.as_mut())));
        for k in pads.filter(|k| !k.uuid.is_empty()) {
            let found = b.footprints.iter().find_map(|f| f.pads.iter().find(|p| p.uuid == k.uuid).map(|p| (f, p)));
            if let Some((f, p)) = found {
                k.reference = f.reference.clone();
                k.number = p.number.clone();
            }
        }
        let components = self.models.iter_mut().map(|m| &mut m.component).chain(self.power.iter_mut().map(|p| &mut p.component));
        for c in components.filter(|c| !c.uuid.is_empty()) {
            if let Some(f) = b.footprints.iter().find(|f| f.uuid == c.uuid) {
                c.reference = f.reference.clone();
            }
        }
    }

    pub fn set_port(&mut self, b: &Board, name: &str, at: &str, reference: Option<&str>, ohms: f64) -> Result<(), SetupError> {
        let port = Port { name: named(name)?, pad: pad(b, at)?, reference: return_pad(b, reference)?, impedance: positive(ohms, "impedance")? };
        let name = port.name.clone();
        upsert(&mut self.ports, |x| x.name == name, port);
        Ok(())
    }

    /// A source may have a negative voltage (a negative rail), but not zero.
    pub fn set_source(&mut self, b: &Board, name: &str, at: &str, reference: Option<&str>, volts: f64) -> Result<(), SetupError> {
        if !volts.is_finite() || volts == 0.0 {
            return err("the voltage must be a number other than zero");
        }
        let source = Source { name: named(name)?, pad: pad(b, at)?, reference: return_pad(b, reference)?, voltage: volts };
        let name = source.name.clone();
        upsert(&mut self.sources, |x| x.name == name, source);
        Ok(())
    }

    pub fn set_sink(&mut self, b: &Board, name: &str, at: &str, reference: Option<&str>, amps: f64) -> Result<(), SetupError> {
        let sink = Sink { name: named(name)?, pad: pad(b, at)?, reference: return_pad(b, reference)?, current: positive(amps, "current")? };
        let name = sink.name.clone();
        upsert(&mut self.sinks, |x| x.name == name, sink);
        Ok(())
    }

    pub fn set_model(&mut self, b: &Board, reference: &str, file: &str, model: &str) -> Result<(), SetupError> {
        if file.trim().is_empty() {
            return err("the model file is empty");
        }
        let value = ModelAssignment { component: component(b, reference)?, file: file.to_owned(), model: model.to_owned() };
        upsert(&mut self.models, |x| is_component(b, &x.component, reference), value);
        Ok(())
    }

    /// Set the power of a component; zero removes the record.
    pub fn set_power(&mut self, b: &Board, reference: &str, watts: f64) -> Result<(), SetupError> {
        let same = |x: &ComponentPower| is_component(b, &x.component, reference);
        if watts == 0.0 {
            return remove(&mut self.power, same, &format!("power for {reference}"));
        }
        let value = ComponentPower { component: component(b, reference)?, watts: positive(watts, "power")? };
        upsert(&mut self.power, same, value);
        Ok(())
    }

    /// Set the current of a net; zero removes the record.
    pub fn set_current(&mut self, b: &Board, net: &str, amps: f64) -> Result<(), SetupError> {
        let same = |x: &NetCurrent| x.net == net;
        if amps == 0.0 {
            return remove(&mut self.currents, same, &format!("current for {net}"));
        }
        if net.is_empty() || b.net(net).is_none() {
            return err(format!("no net {net}"));
        }
        let value = NetCurrent { net: net.to_owned(), amps: positive(amps, "current")? };
        upsert(&mut self.currents, same, value);
        Ok(())
    }

    pub fn remove_port(&mut self, name: &str) -> Result<(), SetupError> {
        remove(&mut self.ports, |x| x.name == name.trim(), &format!("port {name}"))
    }

    pub fn remove_source(&mut self, name: &str) -> Result<(), SetupError> {
        remove(&mut self.sources, |x| x.name == name.trim(), &format!("source {name}"))
    }

    pub fn remove_sink(&mut self, name: &str) -> Result<(), SetupError> {
        remove(&mut self.sinks, |x| x.name == name.trim(), &format!("sink {name}"))
    }

    pub fn remove_model(&mut self, b: &Board, reference: &str) -> Result<(), SetupError> {
        remove(&mut self.models, |x| is_component(b, &x.component, reference), &format!("model for {reference}"))
    }
}
