//! Editing commands: the command registry (stable IDs, specs as plain data, typed parameters).

pub mod params;
pub mod registry;

pub use params::{ParamSpec, ParamType};
pub use registry::{CommandSpec, Handler, Registry};
