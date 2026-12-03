//! Back-annotation swap log stored on [`Board`] so pin and gate swaps are recorded in the
//! same commit as the copper/pad changes and removed automatically on undo.

use std::collections::BTreeMap;
use ticad_sexpr::Sexpr;

use crate::board::Board;
use crate::ext::{self, ExtError, Value};

const KEY: &str = "swap_log";

/// Kind of logged swap for back-annotation to the schematic.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SwapKind {
    Pin {
        pin_a: String,
        pin_b: String,
        net_a: String,
        net_b: String,
    },
    Gate {
        gate_a: String,
        gate_b: String,
        /// `(pad_a, pad_b)` pairs exchanged between the two gates.
        pins: Vec<(String, String)>,
    },
}

/// One pin or gate swap recorded on the board for schematic back-annotation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SwapLogEntry {
    pub symbol_path: String,
    pub reference: String,
    pub kind: SwapKind,
}

/// Does the swap log differ between two boards?
pub fn changed(a: &Board, b: &Board) -> bool {
    a.swap_log != b.swap_log
}

fn entry_to_value(e: &SwapLogEntry) -> Value {
    let mut m = BTreeMap::new();
    m.insert("symbol_path".into(), Value::Str(e.symbol_path.clone()));
    m.insert("reference".into(), Value::Str(e.reference.clone()));
    match &e.kind {
        SwapKind::Pin {
            pin_a,
            pin_b,
            net_a,
            net_b,
        } => {
            m.insert("kind".into(), Value::Str("pin".into()));
            m.insert("pin_a".into(), Value::Str(pin_a.clone()));
            m.insert("pin_b".into(), Value::Str(pin_b.clone()));
            m.insert("net_a".into(), Value::Str(net_a.clone()));
            m.insert("net_b".into(), Value::Str(net_b.clone()));
        }
        SwapKind::Gate {
            gate_a,
            gate_b,
            pins,
        } => {
            m.insert("kind".into(), Value::Str("gate".into()));
            m.insert("gate_a".into(), Value::Str(gate_a.clone()));
            m.insert("gate_b".into(), Value::Str(gate_b.clone()));
            let pairs = pins
                .iter()
                .map(|(a, b)| Value::List(vec![Value::Str(a.clone()), Value::Str(b.clone())]))
                .collect();
            m.insert("pins".into(), Value::List(pairs));
        }
    }
    Value::Map(m)
}

fn value_to_entry(v: &Value) -> Option<SwapLogEntry> {
    let Value::Map(m) = v else { return None };
    let symbol_path = match m.get("symbol_path") {
        Some(Value::Str(s)) => s.clone(),
        _ => return None,
    };
    let reference = match m.get("reference") {
        Some(Value::Str(s)) => s.clone(),
        _ => return None,
    };
    let kind_str = match m.get("kind") {
        Some(Value::Str(s)) => s.as_str(),
        _ => return None,
    };
    let get_str = |k: &str| match m.get(k) {
        Some(Value::Str(s)) => Some(s.clone()),
        _ => None,
    };
    let kind = match kind_str {
        "pin" => SwapKind::Pin {
            pin_a: get_str("pin_a")?,
            pin_b: get_str("pin_b")?,
            net_a: get_str("net_a")?,
            net_b: get_str("net_b")?,
        },
        "gate" => {
            let pins = match m.get("pins") {
                Some(Value::List(list)) => list
                    .iter()
                    .filter_map(|item| match item {
                        Value::List(pair) if pair.len() == 2 => match (&pair[0], &pair[1]) {
                            (Value::Str(a), Value::Str(b)) => Some((a.clone(), b.clone())),
                            _ => None,
                        },
                        _ => None,
                    })
                    .collect(),
                _ => Vec::new(),
            };
            SwapKind::Gate {
                gate_a: get_str("gate_a")?,
                gate_b: get_str("gate_b")?,
                pins,
            }
        }
        _ => return None,
    };
    Some(SwapLogEntry {
        symbol_path,
        reference,
        kind,
    })
}

/// Write `b.swap_log` into `root`; removes the property when empty.
pub fn write(b: &Board, root: &mut Sexpr) -> Result<(), ExtError> {
    if b.swap_log.is_empty() {
        ext::remove(root, KEY);
        return Ok(());
    }
    let val = Value::List(b.swap_log.iter().map(entry_to_value).collect());
    ext::set_value(root, KEY, &val)
}

/// Read `swap_log` from `root` into `b`.
pub fn read(b: &mut Board, root: &Sexpr) {
    if let Some(Value::List(list)) = ext::get_value(root, KEY) {
        b.swap_log = list.iter().filter_map(value_to_entry).collect();
    }
}
