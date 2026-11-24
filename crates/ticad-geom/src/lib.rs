//! Geometry kernel: copper primitives, distance kernels and a per-layer spatial index.

pub mod index;
pub mod par;
pub mod poly;
pub mod prim;
pub mod text;

pub use index::{CopperIndex, CopperItem, FillPoly, ItemRef};
pub use prim::{gap, Prim, P};
