//! Drill data KiCad has no node for: the drill tolerance and drill-chart symbol of pad and via
//! holes, and the plating state of a via. They are one board-level extension property,
//! `ticad:drill_info`, a map keyed by the pad or via uuid. An entry is written only where the
//! data differs from the default for its owner: a pad is plated unless its kind is
//! `np_thru_hole` (KiCad already records that), and a via is plated.

use std::collections::{BTreeMap, HashSet};

use crate::board::{Board, DrillInfo, PadKind};
use crate::ext::{self, ExtError, Value};
use ticad_sexpr::Sexpr;

pub const KEY: &str = "drill_info";

/// The plating a hole has when no entry says otherwise.
fn default_plated(kind: PadKind) -> bool {
    kind != PadKind::NpThruHole
}

/// The entry for `info`, or `None` when it is the default for an owner plated by `default_plated`.
fn encode(info: &DrillInfo, default_plated: bool) -> Option<Value> {
    let mut m = BTreeMap::new();
    if info.plated != default_plated {
        m.insert("plated".to_owned(), Value::Bool(info.plated));
    }
    if let Some((plus, minus)) = info.tolerance {
        m.insert("tol_plus".to_owned(), Value::Length(plus));
        m.insert("tol_minus".to_owned(), Value::Length(minus));
    }
    if !info.symbol.is_empty() {
        m.insert("symbol".to_owned(), Value::Str(info.symbol.clone()));
    }
    (!m.is_empty()).then_some(Value::Map(m))
}

fn decode(m: &BTreeMap<String, Value>, default_plated: bool) -> DrillInfo {
    let mut info = DrillInfo { plated: default_plated, ..Default::default() };
    if let Some(Value::Bool(p)) = m.get("plated") {
        info.plated = *p;
    }
    if let (Some(Value::Length(plus)), Some(Value::Length(minus))) = (m.get("tol_plus"), m.get("tol_minus")) {
        info.tolerance = Some((*plus, *minus));
    }
    if let Some(Value::Str(s)) = m.get("symbol") {
        info.symbol = s.clone();
    }
    info
}

/// The property's map for `b`. Vias with no existing via are left out, so a removed via does not
/// keep its entry.
fn entries(b: &Board) -> BTreeMap<String, Value> {
    let mut out = BTreeMap::new();
    for p in b.footprints.iter().flat_map(|f| f.pads.iter()) {
        let Some(d) = &p.drill else { continue };
        if let Some(v) = encode(&d.info, default_plated(p.kind)) {
            if !p.uuid.is_empty() {
                out.insert(p.uuid.clone(), v);
            }
        }
    }
    let via_uuids: HashSet<&str> = b.vias.iter().map(|v| v.uuid.as_str()).collect();
    for (uuid, info) in &b.via_drill_info {
        if via_uuids.contains(uuid.as_str()) {
            if let Some(v) = encode(info, true) {
                out.insert(uuid.clone(), v);
            }
        }
    }
    out
}

/// Does the drill data of `a` and `b` differ (the board node must be rewritten)?
pub fn changed(a: &Board, b: &Board) -> bool {
    entries(a) != entries(b)
}

/// Write the drill data into `root` (the `kicad_pcb` node) as one extension property; the
/// property is removed when there is none.
pub fn write(b: &Board, root: &mut Sexpr) -> Result<(), ExtError> {
    let e = entries(b);
    if e.is_empty() {
        ext::remove(root, KEY);
        return Ok(());
    }
    ext::set_value(root, KEY, &Value::Map(e))
}

/// Read the drill data of `root` into the pads and vias of `b`. Call after the items are read.
/// An entry for a uuid that is neither a pad with a drill nor a via is dropped.
pub fn read(b: &mut Board, root: &Sexpr) {
    let Some(Value::Map(m)) = ext::get_value(root, KEY) else { return };
    let via_uuids: HashSet<String> = b.vias.iter().map(|v| v.uuid.clone()).collect();
    for (uuid, v) in &m {
        let Value::Map(e) = v else { continue };
        if let Some(p) = b.footprints.iter_mut().flat_map(|f| f.pads.iter_mut()).find(|p| p.uuid == *uuid) {
            let plated = default_plated(p.kind);
            if let Some(d) = p.drill.as_mut() {
                d.info = decode(e, plated);
            }
        } else if via_uuids.contains(uuid) {
            b.via_drill_info.insert(uuid.clone(), decode(e, true));
        }
    }
}
