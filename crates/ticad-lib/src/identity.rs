//! Library-qualified footprint identity (T3.087): the library a placed footprint came from.
//!
//! The identity is the footprint's `LibId` (nickname and item name, which a board read from KiCad
//! already holds in the footprint name) and an optional revision that a library may supply.
//! [`stamp_identity`] is the one function that sets it; every path that places a footprint from
//! a library calls it, so no library footprint is placed without an identity.

use crate::library::{LibError, LibId, Library};
use ticad_model::Footprint;

/// A library that can say which revision of an item it holds. Libraries without managed
/// revisions do not implement it; managed libraries arrive in stage 4.
pub trait RevisionSource {
    /// The revision of item `name`, or None when the library keeps none for it.
    fn revision(&self, name: &str) -> Option<String>;
}

/// Record on `fp` the library item it was placed from, and the library's revision of it when one
/// is given (None clears any earlier revision). The only writer of the identity.
pub fn stamp_identity(fp: &mut Footprint, id: &LibId, revision: Option<&str>) {
    fp.lib_id = id.to_string();
    fp.set_revision(revision.filter(|r| !r.is_empty()));
}

/// Load footprint `id.name` from `lib` and stamp its identity, with the library's revision of it
/// when the library supplies one. The footprint is returned unplaced (its reference and position
/// are the caller's to set).
pub fn load_stamped<L>(lib: &L, id: &LibId) -> Result<Footprint, LibError>
where
    L: Library<Footprint> + RevisionSource,
{
    let mut fp = lib.load(&id.name)?;
    stamp_identity(&mut fp, id, lib.revision(&id.name).as_deref());
    Ok(fp)
}

/// The library item a footprint was placed from, and its revision. None when the footprint has no
/// library-qualified name (a footprint drawn on the board, or one read from a bare name).
pub fn identity_of(fp: &Footprint) -> Option<(LibId, Option<String>)> {
    let id = LibId::parse(&fp.lib_id).ok().filter(|id| !id.nickname.is_empty())?;
    Some((id, fp.revision().map(str::to_owned)))
}
