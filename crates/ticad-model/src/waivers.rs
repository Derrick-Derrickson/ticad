//! DRC waivers (T2.525: REQ_RUL_158, REQ_RUL_159, REQ_RUL_160) as the board stores them:
//! one JSON text stored with the design as an extension property (`ticad:waivers`), plus
//! conversion to KiCad's `board.design_settings.drc_exclusions` string list.

use ticad_sexpr::Sexpr;

use crate::board::Board;
use crate::ext::{self, ExtError, Value};

const KEY: &str = "waivers";

/// Does the stored waiver text differ between two boards?
pub fn changed(a: &Board, b: &Board) -> bool {
    a.waivers != b.waivers
}

/// Write `b.waivers` into `root`; removes the property when empty.
pub fn write(b: &Board, root: &mut Sexpr) -> Result<(), ExtError> {
    if b.waivers.is_empty() {
        ext::remove(root, KEY);
        return Ok(());
    }
    ext::set_value(root, KEY, &Value::Str(b.waivers.clone()))
}

/// Read `ticad:waivers` from `root` into `b`.
pub fn read(b: &mut Board, root: &Sexpr) {
    if let Some(Value::Str(s)) = ext::get_value(root, KEY) {
        b.waivers = s;
    }
}

/// Format stored waivers as KiCad `drc_exclusions` strings
/// (`<check>|<x_nm>|<y_nm>|<uuid1>|...|[comment]`).
pub fn kicad_exclusions(waivers_json: &str) -> Vec<String> {
    let trimmed = waivers_json.trim();
    if trimmed.is_empty() {
        return Vec::new();
    }
    let Ok(serde_json::Value::Array(items)) = serde_json::from_str::<serde_json::Value>(trimmed) else {
        return Vec::new();
    };
    let mut out = Vec::with_capacity(items.len());
    for item in items {
        let Some(check) = item.get("check").and_then(|v| v.as_str()) else { continue };
        let pos = item.get("kicad_pos").or_else(|| item.get("pos"));
        let x = pos.and_then(|p| p.get(0)).and_then(|v| v.as_i64()).unwrap_or(0);
        let y = pos.and_then(|p| p.get(1)).and_then(|v| v.as_i64()).unwrap_or(0);
        let uuids: Vec<&str> = item
            .get("item_uuids")
            .and_then(|u| u.as_array())
            .map(|arr| arr.iter().filter_map(|v| v.as_str()).collect())
            .unwrap_or_default();
        let comment = item.get("comment").and_then(|v| v.as_str()).unwrap_or("");
        let mut s = format!("{check}|{x}|{y}");
        for u in uuids {
            s.push('|');
            s.push_str(u);
        }
        if !comment.is_empty() {
            s.push_str("|[");
            s.push_str(comment);
            s.push(']');
        }
        out.push(s);
    }
    out
}
