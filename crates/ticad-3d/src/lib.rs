//! The board in three dimensions (ARCH_3D_001) and 3D models (ARCH_3D_002).
//!
//! [`scene`] builds a headless scene from a snapshot. The 2D shapes come from the 2D renderer's
//! tessellation (`ticad_render::scene`), so the two views draw the same objects; [`extrude`] gives
//! them the heights of the layer stack. [`models`] adds the footprints' component models,
//! [`primitive`] the bodies footprints define without a model file and [`wire_bond`] the wire
//! bonds. [`camera`] is the one camera of the 2D and 3D views and [`render`]
//! draws the scene from it.
//!
//! Solid models need OpenCASCADE and the `occt` feature; without it the crate has no C++
//! dependency and the solid-model calls say so. Mesh formats are read natively.

pub mod camera;
pub mod extrude;
pub mod mesh;
pub mod models;
#[cfg(feature = "occt")]
mod occt;
pub mod primitive;
pub mod render;
pub mod scene;
pub mod solid;
pub mod vrml;
pub mod wire_bond;
pub mod x3d;

pub use camera::{Camera, Preset, View2d};
pub use extrude::Mesh;
pub use models::{Finish, MissingModel, ModelCache, Models, Surface, Transform};
pub use render::{Palette, Renderer3d, SceneBuffers, Target3d};
pub use scene::{Failed, Node, NodeKey, PendingScene3d, Scene3d};
