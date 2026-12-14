//! Geometry kernel: copper primitives, distance kernels and a per-layer spatial index.

pub mod contour;
pub mod corner;
pub mod index;
pub mod net_tie;
pub mod par;
pub mod poly;
pub mod prim;
pub mod text;
pub mod tiles;

pub use index::{CopperIndex, CopperItem, ExtraItem, FillPoly, ItemIndex, ItemKind, ItemRef, COURTYARD_SIDES};
pub use prim::{gap, Prim, P};
