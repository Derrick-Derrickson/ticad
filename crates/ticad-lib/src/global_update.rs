//! Footprints updated, or changed for another, by a filter (T3.183, `ARCH_LIB_005`,
//! `REQ_UI_161`).
//!
//! The filter is the query language, which the caller evaluates: this takes the footprints it
//! matched. The update is [`crate::update`] and the change is [`crate::swap`].

use std::collections::BTreeSet;

use crate::library::FootprintLibs;
use crate::swap::{change, Swap, SwapError};
use crate::update::{update, Options, Scope};
use ticad_core::session::Session;

/// The update of the footprints `matched` (uuids) from their library items or, with `change_to`,
/// their change to that item. Nothing is changed: applying `update.ops` as one commit does it, and
/// without that the result is the preview. Only a `change_to` that cannot be had is an error.
pub fn update_matching(
    session: &Session,
    libs: &FootprintLibs,
    matched: BTreeSet<String>,
    change_to: Option<&str>,
    options: &Options,
) -> Result<Swap, SwapError> {
    match change_to {
        None => Ok(Swap { update: update(session, libs, &Scope::Selection(matched), options), new_pads: Vec::new() }),
        Some(new_id) => change(session, libs, &|f| matched.contains(&f.uuid), new_id, options),
    }
}
