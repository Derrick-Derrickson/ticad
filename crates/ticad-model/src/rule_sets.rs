//! Named rule sets (REQ_RUL_010) as the board stores them: one JSON text, stored with the design
//! as an extension property like the pin pairs. The text is written and read by
//! `ticad_rules::sets::RuleSets`; the model keeps it opaque so it does not depend on the rules.

use ticad_sexpr::Sexpr;

use crate::board::Board;
use crate::ext::{self, ExtError, Value};

const KEY: &str = "rule_sets";

/// Does the stored rule-set text differ (the board node must be rewritten)?
pub fn changed(a: &Board, b: &Board) -> bool {
    a.rule_sets != b.rule_sets
}

/// Write the text into `root`; the property is removed when there is none.
pub fn write(b: &Board, root: &mut Sexpr) -> Result<(), ExtError> {
    if b.rule_sets.is_empty() {
        ext::remove(root, KEY);
        return Ok(());
    }
    ext::set_value(root, KEY, &Value::Str(b.rule_sets.clone()))
}

/// Read the text of `root` into `b`.
pub fn read(b: &mut Board, root: &Sexpr) {
    if let Some(Value::Str(s)) = ext::get_value(root, KEY) {
        b.rule_sets = s;
    }
}
