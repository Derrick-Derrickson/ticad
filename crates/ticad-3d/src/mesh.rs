//! Triangle meshes with per-triangle materials.

/// Surface appearance. Colour channels and transparency are in `0.0..=1.0`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Material {
    pub diffuse: [f32; 3],
    /// 0 is opaque, 1 is invisible.
    pub transparency: f32,
}

impl Default for Material {
    fn default() -> Self {
        Material { diffuse: [0.8; 3], transparency: 0.0 }
    }
}

/// An indexed triangle mesh, counter-clockwise seen from outside.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Mesh {
    pub positions: Vec<[f64; 3]>,
    pub triangles: Vec<[u32; 3]>,
    pub materials: Vec<Material>,
    /// Index into `materials`, one per triangle.
    pub triangle_materials: Vec<u32>,
}
