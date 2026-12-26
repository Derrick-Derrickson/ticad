//! The board in three dimensions (ARCH_3D_001) and 3D models (ARCH_3D_002).
//!
//! [`scene`] builds a headless scene from a snapshot. The 2D shapes come from the 2D renderer's
//! tessellation (`ticad_render::scene`), so the two views draw the same objects; [`extrude`] gives
//! them the heights of the layer stack.
//!
//! Solid models need OpenCASCADE and the `occt` feature; without it the crate has no C++
//! dependency and the solid-model calls say so. Mesh formats are read natively.

pub mod extrude;
pub mod mesh;
#[cfg(feature = "occt")]
mod occt;
pub mod scene;
pub mod solid;
pub mod vrml;
pub mod x3d;

pub use extrude::Mesh;
pub use scene::{Failed, Node, NodeKey, PendingScene3d, Scene3d};
