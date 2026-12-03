//! Per-check and per-rule DRC configuration (REQ_RUL_013, T2.494) as the board stores it:
//! one JSON text stored with the design as an extension property (`ticad:drc_config`). The text
//! is written and read by `ticad_drc::DrcConfig`; the model keeps it opaque.

use ticad_sexpr::Sexpr;

use crate::board::Board;
use crate::ext::{self, ExtError, Value};

const KEY: &str = "drc_config";

/// Does the stored DRC configuration text differ (the board node must be rewritten)?
pub fn changed(a: &Board, b: &Board) -> bool {
    a.drc_config != b.drc_config
}

/// Write the text into `root`; the property is removed when empty (default).
pub fn write(b: &Board, root: &mut Sexpr) -> Result<(), ExtError> {
    if b.drc_config.is_empty() {
        ext::remove(root, KEY);
        return Ok(());
    }
    ext::set_value(root, KEY, &Value::Str(b.drc_config.clone()))
}

/// Read the text of `root` into `b`.
pub fn read(b: &mut Board, root: &Sexpr) {
    if let Some(Value::Str(s)) = ext::get_value(root, KEY) {
        b.drc_config = s;
    }
}
