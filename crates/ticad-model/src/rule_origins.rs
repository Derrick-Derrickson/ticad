//! Schematic-originated rule tracking (REQ_RUL_025, REQ_RUL_026): one JSON text stored
//! with the design as an extension property so netlist updates know which rules came from the
//! schematic and can replace them without touching board-originated rules.

use ticad_sexpr::Sexpr;

use crate::board::Board;
use crate::ext::{self, ExtError, Value};

const KEY: &str = "schematic_rule_origins";

/// Does the stored schematic-rule-origins text differ (the board node must be rewritten)?
pub fn changed(a: &Board, b: &Board) -> bool {
    a.schematic_rule_origins != b.schematic_rule_origins
}

/// Write the text into `root`; the property is removed when empty.
pub fn write(b: &Board, root: &mut Sexpr) -> Result<(), ExtError> {
    if b.schematic_rule_origins.is_empty() {
        ext::remove(root, KEY);
        return Ok(());
    }
    ext::set_value(root, KEY, &Value::Str(b.schematic_rule_origins.clone()))
}

/// Read the text of `root` into `b`.
pub fn read(b: &mut Board, root: &Sexpr) {
    if let Some(Value::Str(s)) = ext::get_value(root, KEY) {
        b.schematic_rule_origins = s;
    }
}
