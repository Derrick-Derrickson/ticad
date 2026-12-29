//! Replication records (REQ_BRD_170) as the board stores them: one encoded [`Value`] in the
//! `ticad:replications` extension property, each record keyed by the uuid of the group that is
//! the instance. KiCad's `(group ...)` node takes no property, so the record lives on the board
//! node. The records are read and made by `ticad_engine::reuse::update`.

use ticad_sexpr::Sexpr;

use crate::board::Board;
use crate::ext::{self, ExtError, Value};

const KEY: &str = "replications";

/// Do the stored records differ between two boards?
pub fn changed(a: &Board, b: &Board) -> bool {
    a.replications != b.replications
}

/// Write `b.replications` into `root`; removes the property when empty.
pub fn write(b: &Board, root: &mut Sexpr) -> Result<(), ExtError> {
    if b.replications.is_empty() {
        ext::remove(root, KEY);
        return Ok(());
    }
    ext::set(root, KEY, &b.replications)
}

/// Read `ticad:replications` from `root` into `b`; a value that does not decode is left alone.
pub fn read(b: &mut Board, root: &Sexpr) {
    if let Some(v) = ext::get(root, KEY).filter(|s| Value::decode(s).is_some()) {
        b.replications = v;
    }
}
