//! The mechanically owned objects of a board (REQ_LIB_151), stored in the board file as the
//! `ticad:mechanical_owner` property: the list of their UUIDs. The lock itself is enforced by the
//! commit layer (`ticad_core::mech_owner`).

use crate::board::Board;
use crate::ext::{self, ExtError, Value};
use ticad_sexpr::Sexpr;

/// Extension property holding the UUIDs.
pub const MECHANICAL_OWNER_KEY: &str = "mechanical_owner";

/// Read `ticad:mechanical_owner` from `root` into `b.mechanical_owner`.
pub fn read(b: &mut Board, root: &Sexpr) {
    b.mechanical_owner.clear();
    let Some(Value::List(items)) = ext::get_value(root, MECHANICAL_OWNER_KEY) else {
        return;
    };
    for v in items {
        if let Value::Str(uuid) = v {
            b.mechanical_owner.insert(uuid);
        }
    }
}

/// Write `b.mechanical_owner` to `root` (or remove the property when empty).
pub fn write(b: &Board, root: &mut Sexpr) -> Result<(), ExtError> {
    if b.mechanical_owner.is_empty() {
        ext::remove(root, MECHANICAL_OWNER_KEY);
        return Ok(());
    }
    let list = b.mechanical_owner.iter().cloned().map(Value::Str).collect();
    ext::set_value(root, MECHANICAL_OWNER_KEY, &Value::List(list))
}

/// True if `b.mechanical_owner` differs from `a.mechanical_owner`.
pub fn changed(a: &Board, b: &Board) -> bool {
    a.mechanical_owner != b.mechanical_owner
}
