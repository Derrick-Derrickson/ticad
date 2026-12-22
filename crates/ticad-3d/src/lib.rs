//! 3D models (ARCH_3D_002). Solid models need OpenCASCADE and the `occt` feature; without it the
//! crate has no C++ dependency and the solid-model calls say so. Mesh formats are read natively.

pub mod mesh;
#[cfg(feature = "occt")]
mod occt;
pub mod solid;
pub mod vrml;
pub mod x3d;
