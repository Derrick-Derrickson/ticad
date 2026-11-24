//! Pin pairs (REQ_RUL_039, REQ_RTE_075): a rule target that names two pads of one net, so that a
//! length or delay limit applies between those two pins and not to the whole net.
//!
//! A pad is named by its footprint reference and pad number for the user, and identified by the
//! pad's UUID, so the pair follows reannotation (a renamed reference) and keeps its meaning. The
//! pair and its limits are stored with the design as an extension property, like differential
//! pairs. The rules side (`ticad_rules::pinpair`) defines, resolves and checks them.

use std::collections::BTreeMap;

use ticad_sexpr::Sexpr;

use crate::board::Board;
use crate::ext::{self, ExtError, Value};
use crate::units::Nm;

/// Extension property key on the board node.
const KEY: &str = "pin_pairs";

/// One end of a pin pair: the reference and number as the user named them, and the pad UUID that
/// identifies it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PadKey {
    pub reference: String,
    pub number: String,
    pub uuid: String,
}

/// One limit of a pin pair (`kind` is `length` or `delay`), as min, preferred and max.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PinLimit {
    pub kind: String,
    pub min: Option<Nm>,
    pub opt: Option<Nm>,
    pub max: Option<Nm>,
}

/// A named pair of pads of one net, with the limits that apply between them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PinPair {
    pub name: String,
    pub net: String,
    pub from: PadKey,
    pub to: PadKey,
    pub limits: Vec<PinLimit>,
}

/// Do the pin pairs differ (the board node must be rewritten)?
pub fn changed(a: &Board, b: &Board) -> bool {
    a.pin_pairs != b.pin_pairs
}

fn pad_value(k: &PadKey) -> Value {
    Value::Map(BTreeMap::from([
        ("reference".to_owned(), Value::Str(k.reference.clone())),
        ("number".to_owned(), Value::Str(k.number.clone())),
        ("uuid".to_owned(), Value::Str(k.uuid.clone())),
    ]))
}

/// Write the pin pairs into `root` (the `kicad_pcb` node) as one extension property; the
/// property is removed when there are none.
pub fn write(b: &Board, root: &mut Sexpr) -> Result<(), ExtError> {
    if b.pin_pairs.is_empty() {
        ext::remove(root, KEY);
        return Ok(());
    }
    let pairs = b
        .pin_pairs
        .iter()
        .map(|p| {
            let limits = p
                .limits
                .iter()
                .map(|l| {
                    let mut m = BTreeMap::from([("kind".to_owned(), Value::Str(l.kind.clone()))]);
                    for (k, v) in [("min", l.min), ("opt", l.opt), ("max", l.max)] {
                        if let Some(v) = v {
                            m.insert(k.to_owned(), Value::Length(v));
                        }
                    }
                    Value::Map(m)
                })
                .collect();
            Value::Map(BTreeMap::from([
                ("name".to_owned(), Value::Str(p.name.clone())),
                ("net".to_owned(), Value::Str(p.net.clone())),
                ("from".to_owned(), pad_value(&p.from)),
                ("to".to_owned(), pad_value(&p.to)),
                ("limits".to_owned(), Value::List(limits)),
            ]))
        })
        .collect();
    ext::set_value(root, KEY, &Value::List(pairs))
}

fn read_pad(v: Option<&Value>) -> Option<PadKey> {
    let Value::Map(m) = v? else { return None };
    let (Some(Value::Str(reference)), Some(Value::Str(number)), Some(Value::Str(uuid))) = (m.get("reference"), m.get("number"), m.get("uuid")) else {
        return None;
    };
    Some(PadKey { reference: reference.clone(), number: number.clone(), uuid: uuid.clone() })
}

fn read_limit(v: &Value) -> Option<PinLimit> {
    let Value::Map(m) = v else { return None };
    let Some(Value::Str(kind)) = m.get("kind") else { return None };
    let len = |k: &str| match m.get(k) {
        Some(Value::Length(n)) => Some(*n),
        _ => None,
    };
    Some(PinLimit { kind: kind.clone(), min: len("min"), opt: len("opt"), max: len("max") })
}

/// Read the pin pairs of `root` into `b`. An entry whose name is taken, or that names a net the
/// board does not have, is skipped.
pub fn read(b: &mut Board, root: &Sexpr) {
    let Some(Value::List(items)) = ext::get_value(root, KEY) else { return };
    for item in items {
        let Value::Map(m) = item else { continue };
        let (Some(Value::Str(name)), Some(Value::Str(net)), Some(from), Some(to)) =
            (m.get("name"), m.get("net"), read_pad(m.get("from")), read_pad(m.get("to")))
        else {
            continue;
        };
        if b.pin_pairs.iter().any(|p| &p.name == name) || b.net(net).is_none() {
            continue;
        }
        let limits = match m.get("limits") {
            Some(Value::List(ls)) => ls.iter().filter_map(read_limit).collect(),
            _ => Vec::new(),
        };
        b.pin_pairs.push(PinPair { name: name.clone(), net: net.clone(), from, to, limits });
    }
}
