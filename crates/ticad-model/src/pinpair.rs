//! Pin pairs (REQ_RUL_039, REQ_RTE_075): two pads of one net, named as a pair so that a length or
//! delay rule can target the pair and not the whole net.
//!
//! A pad is named by its footprint reference and pad number for the user, and identified by the
//! pad's UUID, so the pair follows reannotation (a renamed reference) and keeps its meaning. The
//! reference and number stored here are a cache of the names on the board: [`refresh`] reads the
//! current names from the pad's UUID, and the writer always stores those.
//!
//! The limits of a pair are not stored here. They are rules in the rules file, with a condition
//! such as `A.inPinPair('near')`, like the rules that target net groups (see `netgroup`). The
//! pair and its pads are stored with the design as an extension property, like differential
//! pairs. The rules side (`ticad_rules::pinpair`) defines and resolves them.

use std::collections::BTreeMap;

use ticad_sexpr::Sexpr;

use crate::board::{Board, NetId};
use crate::ext::{self, ExtError, Value};

/// Extension property key on the board node.
const KEY: &str = "pin_pairs";

/// One end of a pin pair: the reference and number as the user named them, and the pad UUID that
/// identifies it. Only the UUID is authoritative; `reference` and `number` are refreshed from it
/// (see [`refresh`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PadKey {
    pub reference: String,
    pub number: String,
    pub uuid: String,
}

/// A named pair of pads of one net.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PinPair {
    pub name: String,
    pub net: String,
    pub from: PadKey,
    pub to: PadKey,
}

/// Do the pin pairs differ (the board node must be rewritten)?
pub fn changed(a: &Board, b: &Board) -> bool {
    a.pin_pairs != b.pin_pairs
}

/// The pad of the board with this UUID, as `(footprint index, pad index)`. An empty UUID never
/// matches.
pub fn locate(b: &Board, uuid: &str) -> Option<(usize, usize)> {
    if uuid.is_empty() {
        return None;
    }
    b.footprints.iter().enumerate().find_map(|(fi, f)| f.pads.iter().position(|p| p.uuid == uuid).map(|pi| (fi, pi)))
}

/// Is the pad named by `k` (found by its UUID) on net `net`?
pub fn pad_on_net(b: &Board, k: &PadKey, net: NetId) -> bool {
    locate(b, &k.uuid).is_some_and(|(fi, pi)| b.footprints[fi].pads[pi].net == net)
}

/// The key with the reference and number the pad carries now. A UUID that matches no pad leaves
/// the key as it is.
pub fn refresh(b: &Board, k: &PadKey) -> PadKey {
    match locate(b, &k.uuid) {
        Some((fi, pi)) => PadKey {
            reference: b.footprints[fi].reference.clone(),
            number: b.footprints[fi].pads[pi].number.clone(),
            uuid: k.uuid.clone(),
        },
        None => k.clone(),
    }
}

pub(crate) fn pad_value(k: &PadKey) -> Value {
    Value::Map(BTreeMap::from([
        ("reference".to_owned(), Value::Str(k.reference.clone())),
        ("number".to_owned(), Value::Str(k.number.clone())),
        ("uuid".to_owned(), Value::Str(k.uuid.clone())),
    ]))
}

pub(crate) fn read_pad(v: Option<&Value>) -> Option<PadKey> {
    let Value::Map(m) = v? else { return None };
    let (Some(Value::Str(reference)), Some(Value::Str(number)), Some(Value::Str(uuid))) = (m.get("reference"), m.get("number"), m.get("uuid")) else {
        return None;
    };
    Some(PadKey { reference: reference.clone(), number: number.clone(), uuid: uuid.clone() })
}

/// Write the pin pairs into `root` (the `kicad_pcb` node) as one extension property; the
/// property is removed when there are none. Pad names are written as the board has them now.
pub fn write(b: &Board, root: &mut Sexpr) -> Result<(), ExtError> {
    if b.pin_pairs.is_empty() {
        ext::remove(root, KEY);
        return Ok(());
    }
    let pairs = b
        .pin_pairs
        .iter()
        .map(|p| {
            Value::Map(BTreeMap::from([
                ("name".to_owned(), Value::Str(p.name.clone())),
                ("net".to_owned(), Value::Str(p.net.clone())),
                ("from".to_owned(), pad_value(&refresh(b, &p.from))),
                ("to".to_owned(), pad_value(&refresh(b, &p.to))),
            ]))
        })
        .collect();
    ext::set_value(root, KEY, &Value::List(pairs))
}

/// Read the pin pairs of `root` into `b`. An entry whose name is taken, that has a pad without a
/// UUID, or that names a net the board does not have, is skipped.
pub fn read(b: &mut Board, root: &Sexpr) {
    let Some(Value::List(items)) = ext::get_value(root, KEY) else { return };
    for item in items {
        let Value::Map(m) = item else { continue };
        let (Some(Value::Str(name)), Some(Value::Str(net)), Some(from), Some(to)) =
            (m.get("name"), m.get("net"), read_pad(m.get("from")), read_pad(m.get("to")))
        else {
            continue;
        };
        if from.uuid.is_empty() || to.uuid.is_empty() {
            continue;
        }
        if b.pin_pairs.iter().any(|p| &p.name == name) || b.net(net).is_none() {
            continue;
        }
        b.pin_pairs.push(PinPair { name: name.clone(), net: net.clone(), from, to });
    }
}
