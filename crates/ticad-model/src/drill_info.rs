//! Drill data KiCad has no node for: the drill tolerance and drill-chart symbol of pad and via
//! holes. They are one board-level extension property, `ticad:drill_info`, a map keyed by the
//! pad or via uuid. An entry is written only where the data differs from the default.
//!
//! Plating is not stored here. A pad is plated unless its kind is `np_thru_hole` (KiCad already
//! records that, see `Pad::is_plated`), and every via is plated.

use std::collections::BTreeMap;

use crate::board::{Board, DrillInfo};
use crate::ext::{self, ExtError, Value};
use ticad_sexpr::Sexpr;

pub const KEY: &str = "drill_info";

/// The entry for `info`, or `None` when it is the default.
fn encode(info: &DrillInfo) -> Option<Value> {
    let mut m = BTreeMap::new();
    if let Some((plus, minus)) = info.tolerance {
        m.insert("tol_plus".to_owned(), Value::Length(plus));
        m.insert("tol_minus".to_owned(), Value::Length(minus));
    }
    if !info.symbol.is_empty() {
        m.insert("symbol".to_owned(), Value::Str(info.symbol.clone()));
    }
    (!m.is_empty()).then_some(Value::Map(m))
}

/// The drill data of one entry. A tolerance is kept only when both halves are present and
/// non-negative; anything else reads as no tolerance.
fn decode(m: &BTreeMap<String, Value>) -> DrillInfo {
    let mut info = DrillInfo::default();
    if let (Some(Value::Length(plus)), Some(Value::Length(minus))) = (m.get("tol_plus"), m.get("tol_minus")) {
        if *plus >= 0 && *minus >= 0 {
            info.tolerance = Some((*plus, *minus));
        }
    }
    if let Some(Value::Str(s)) = m.get("symbol") {
        info.symbol = s.clone();
    }
    info
}

/// The property's map for `b`, keyed by the uuid of each pad or via that has drill data.
fn entries(b: &Board) -> BTreeMap<String, Value> {
    let mut out = BTreeMap::new();
    for p in b.footprints.iter().flat_map(|f| f.pads.iter()) {
        let Some(d) = &p.drill else { continue };
        if let Some(v) = encode(&d.info) {
            if !p.uuid.is_empty() {
                out.insert(p.uuid.clone(), v);
            }
        }
    }
    for v in &b.vias {
        if let Some(e) = encode(&v.drill_info) {
            if !v.uuid.is_empty() {
                out.insert(v.uuid.clone(), e);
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
/// An entry whose uuid is neither a pad with a drill nor a via is dropped. A pad's plating is
/// not read: it comes from the pad's kind, and a `plated` key in an entry is ignored.
pub fn read(b: &mut Board, root: &Sexpr) {
    let Some(Value::Map(m)) = ext::get_value(root, KEY) else { return };
    for (uuid, v) in &m {
        let Value::Map(e) = v else { continue };
        if let Some(p) = b.footprints.iter_mut().flat_map(|f| f.pads.iter_mut()).find(|p| p.uuid == *uuid) {
            if let Some(d) = p.drill.as_mut() {
                d.info = decode(e);
            }
        } else if let Some(via) = b.vias.iter_mut().find(|v| v.uuid == *uuid) {
            via.drill_info = decode(e);
        }
    }
}
