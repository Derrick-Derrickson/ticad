//! Footprint, padstack, and design-block libraries and resolution.

pub mod identity;
pub mod library;
pub mod pretty;
pub mod table;

pub use identity::{identity_of, load_stamped, stamp_identity, RevisionSource};
pub use library::{FootprintLibs, LibError, LibId, Library};
pub use pretty::PrettyLibrary;
pub use table::{EntryEdit, LibTable, ResolvedEntry, Resolver, TableEntry, TableError, TableScope};
