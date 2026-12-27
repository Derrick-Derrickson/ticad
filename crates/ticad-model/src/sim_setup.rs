//! Simulation setup records (ARCH_SIG_005) as the board stores them: one JSON text stored with
//! the design as an extension property (`ticad:sim_setup`). The text is written and read by
//! `ticad_signal::simsetup::SimSetup`; the model keeps it opaque.

use ticad_sexpr::Sexpr;

use crate::board::Board;
use crate::ext::{self, ExtError, Value};

const KEY: &str = "sim_setup";

/// Does the stored setup differ (the board node must be rewritten)?
pub fn changed(a: &Board, b: &Board) -> bool {
    a.sim_setup != b.sim_setup
}

/// Write the text into `root`; the property is removed when empty.
pub fn write(b: &Board, root: &mut Sexpr) -> Result<(), ExtError> {
    if b.sim_setup.is_empty() {
        ext::remove(root, KEY);
        return Ok(());
    }
    ext::set_value(root, KEY, &Value::Str(b.sim_setup.clone()))
}

/// Read the text of `root` into `b`.
pub fn read(b: &mut Board, root: &Sexpr) {
    if let Some(Value::Str(s)) = ext::get_value(root, KEY) {
        b.sim_setup = s;
    }
}
