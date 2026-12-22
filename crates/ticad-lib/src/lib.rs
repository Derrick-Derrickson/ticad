//! Footprint, padstack, and design-block libraries and resolution.

pub mod library;
pub mod pretty;

pub use library::{FootprintLibs, LibError, LibId, Library};
pub use pretty::PrettyLibrary;
