//! Footprint, padstack, and design-block libraries and resolution.

pub mod library;
pub mod pretty;
pub mod table;

pub use library::{FootprintLibs, LibError, LibId, Library};
pub use pretty::PrettyLibrary;
pub use table::{EntryEdit, LibTable, ResolvedEntry, Resolver, TableEntry, TableError, TableScope};
