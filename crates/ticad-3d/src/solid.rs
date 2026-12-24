//! Solid (boundary representation) models: STEP and IGES loading, meshing, measuring,
//! extrusion, boolean operations and STEP writing (ARCH_3D_002). Lengths are millimetres.
//!
//! The kernel is OpenCASCADE, behind the `occt` Cargo feature. Without it no [`Solid`] can be
//! made and every call that would make one returns [`SolidError::Unsupported`].
//!
//! Every call here blocks, and reading a model can take seconds. Never call them on the UI
//! thread: use [`load_mesh_job`] or run them inside a job.

use std::collections::HashMap;
use std::fmt;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use flate2::read::GzDecoder;
use sha2::{Digest, Sha256};
use ticad_core::jobs::{JobClass, JobHandle, Jobs};

pub use crate::mesh::Mesh;

#[cfg(feature = "occt")]
use crate::occt as kernel;
#[cfg(not(feature = "occt"))]
use absent as kernel;

/// Largest model file read, before and after decompression.
pub const MAX_MODEL_BYTES: u64 = 256 << 20;

/// Smallest meshing tolerance accepted, in millimetres.
const MIN_TOLERANCE: f64 = 1e-6;

/// Whether this build has solid-model support.
pub const fn available() -> bool {
    cfg!(feature = "occt")
}

/// A solid model held by the kernel. It may hold several bodies.
pub struct Solid(kernel::Shape);

/// Axis-aligned bounds.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BoundingBox {
    pub min: [f64; 3],
    pub max: [f64; 3],
}

/// One face of a solid.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Face {
    pub area: f64,
    pub centroid: [f64; 3],
    pub bounds: BoundingBox,
}

/// The volume two solids share.
pub struct Overlap {
    /// Cubic millimetres.
    pub volume: f64,
    pub bounds: BoundingBox,
    pub solid: Solid,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SolidError {
    /// The crate was built without the `occt` feature.
    Unsupported,
    /// The file could not be read.
    Read { path: PathBuf, reason: String },
    /// The file name has none of the extensions of a supported format.
    UnknownFormat(PathBuf),
    /// An argument is out of range or a profile is not usable.
    Invalid(String),
    /// The kernel reported a failure.
    Kernel(String),
}

impl fmt::Display for SolidError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SolidError::Unsupported => f.write_str(
                "built without solid-model support (enable the `occt` Cargo feature of ticad-3d)",
            ),
            SolidError::Read { path, reason } => {
                write!(f, "cannot read model {}: {reason}", path.display())
            }
            SolidError::UnknownFormat(path) => write!(
                f,
                "{}: not a STEP (.step, .stp, .stpz) or IGES (.iges, .igs) file name",
                path.display()
            ),
            SolidError::Invalid(why) => write!(f, "invalid solid-model request: {why}"),
            SolidError::Kernel(why) => write!(f, "solid-model kernel: {why}"),
        }
    }
}

impl std::error::Error for SolidError {}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Format {
    Step,
    StepGz,
    Iges,
}

fn format_of(path: &Path) -> Result<Format, SolidError> {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    let ends = |suffixes: &[&str]| suffixes.iter().any(|s| name.ends_with(s));
    if ends(&[".stpz", ".stp.gz", ".step.gz"]) {
        Ok(Format::StepGz)
    } else if ends(&[".step", ".stp"]) {
        Ok(Format::Step)
    } else if ends(&[".iges", ".igs"]) {
        Ok(Format::Iges)
    } else {
        Err(SolidError::UnknownFormat(path.to_owned()))
    }
}

fn supported() -> Result<(), SolidError> {
    if available() {
        Ok(())
    } else {
        Err(SolidError::Unsupported)
    }
}

fn read_limited(source: impl Read, limit: u64) -> Result<Vec<u8>, String> {
    let mut bytes = Vec::new();
    source
        .take(limit + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.len() as u64 > limit {
        return Err(format!("larger than {limit} bytes"));
    }
    Ok(bytes)
}

fn read_file(path: &Path) -> Result<(Format, Vec<u8>), SolidError> {
    supported()?;
    let format = format_of(path)?;
    let bytes = std::fs::File::open(path)
        .map_err(|e| e.to_string())
        .and_then(|f| read_limited(f, MAX_MODEL_BYTES))
        .map_err(|reason| SolidError::Read {
            path: path.to_owned(),
            reason,
        })?;
    Ok((format, bytes))
}

/// Parse the file content `bytes`; `path` only names the file in errors.
fn parse(path: &Path, format: Format, bytes: &[u8]) -> Result<Solid, SolidError> {
    let named = |reason: String| SolidError::Read {
        path: path.to_owned(),
        reason,
    };
    let inflated;
    let (format, bytes) = if format == Format::StepGz {
        inflated = read_limited(GzDecoder::new(bytes), MAX_MODEL_BYTES).map_err(named)?;
        (Format::Step, inflated.as_slice())
    } else {
        (format, bytes)
    };
    kernel::read(format, bytes).map(Solid).map_err(|e| match e {
        SolidError::Kernel(reason) => named(reason),
        other => other,
    })
}

/// Load a STEP, STPZ (gzip-compressed STEP) or IGES model. The format follows the file name.
/// References to other files are not followed.
pub fn load_model(path: impl AsRef<Path>) -> Result<Solid, SolidError> {
    let path = path.as_ref();
    let (format, bytes) = read_file(path)?;
    parse(path, format, &bytes)
}

fn check_tolerance(tolerance: f64) -> Result<(), SolidError> {
    if tolerance.is_finite() && tolerance >= MIN_TOLERANCE {
        Ok(())
    } else {
        Err(SolidError::Invalid(format!(
            "meshing tolerance {tolerance} mm is below {MIN_TOLERANCE} mm or not a number"
        )))
    }
}

/// Triangulate the faces so that no triangle is further than `tolerance` mm from the surface.
/// Triangles are counter-clockwise seen from outside. Faces do not share vertices.
pub fn mesh(solid: &Solid, tolerance: f64) -> Result<Mesh, SolidError> {
    check_tolerance(tolerance)?;
    kernel::mesh(&solid.0, tolerance)
}

pub fn bounding_box(solid: &Solid) -> Result<BoundingBox, SolidError> {
    kernel::bounding_box(&solid.0)
}

/// Enclosed volume in cubic millimetres; zero for a model with no closed body.
pub fn volume(solid: &Solid) -> Result<f64, SolidError> {
    kernel::volume(&solid.0)
}

/// The faces, in the kernel's order, which is the same each time a file is loaded.
pub fn faces(solid: &Solid) -> Result<Vec<Face>, SolidError> {
    kernel::faces(&solid.0)
}

/// Overlaps smaller than this (mm³) are contact, not intersection.
const MIN_OVERLAP: f64 = 1e-9;

/// The volume shared by `a` and `b`, or `None` if they are apart or only touch.
pub fn intersect(a: &Solid, b: &Solid) -> Result<Option<Overlap>, SolidError> {
    let solid = Solid(kernel::boolean(&a.0, &b.0, BooleanOp::Common)?);
    let volume = volume(&solid)?;
    if volume <= MIN_OVERLAP {
        return Ok(None);
    }
    let bounds = bounding_box(&solid)?;
    Ok(Some(Overlap {
        volume,
        bounds,
        solid,
    }))
}

#[derive(Clone, Copy)]
pub(crate) enum BooleanOp {
    Fuse = 0,
    Cut = 1,
    Common = 2,
}

/// Everything in `a` or `b`.
pub fn union(a: &Solid, b: &Solid) -> Result<Solid, SolidError> {
    kernel::boolean(&a.0, &b.0, BooleanOp::Fuse).map(Solid)
}

/// `a` with `b` removed.
pub fn subtract(a: &Solid, b: &Solid) -> Result<Solid, SolidError> {
    kernel::boolean(&a.0, &b.0, BooleanOp::Cut).map(Solid)
}

/// Twice the signed area of a ring.
fn ring_area(ring: &[[f64; 2]]) -> f64 {
    let next = ring.iter().cycle().skip(1);
    ring.iter()
        .zip(next)
        .map(|(a, b)| a[0] * b[1] - b[0] * a[1])
        .sum()
}

/// Extrude a polygon with holes from height `z0` up by `height`. Rings are given without a
/// repeated closing point, in either direction.
pub fn extrude(
    outline: &[[f64; 2]],
    holes: &[Vec<[f64; 2]>],
    z0: f64,
    height: f64,
) -> Result<Solid, SolidError> {
    supported()?;
    let invalid = |why: &str| Err(SolidError::Invalid(why.to_owned()));
    if !z0.is_finite() || !height.is_finite() || height <= 0.0 {
        return invalid("extrusion height must be positive and finite");
    }
    let mut rings = Vec::with_capacity(holes.len() + 1);
    for (i, ring) in std::iter::once(outline)
        .chain(holes.iter().map(Vec::as_slice))
        .enumerate()
    {
        if ring.len() < 3 || ring.iter().flatten().any(|v| !v.is_finite()) {
            return invalid("each ring needs at least three finite points");
        }
        let mut ring = ring.to_vec();
        // The outline runs counter-clockwise and the holes clockwise.
        if (ring_area(&ring) < 0.0) == (i == 0) {
            ring.reverse();
        }
        rings.push(ring);
    }
    kernel::extrude(&rings, z0, height).map(Solid)
}

/// Write the solid as a STEP file in millimetres. The header time stamp is fixed.
pub fn write_step(solid: &Solid, path: impl AsRef<Path>) -> Result<(), SolidError> {
    kernel::write_step(&solid.0, path.as_ref())
}

type CacheKey = ([u8; 32], Format, u64);

/// Meshes of model files, cached by the hash of the file content, so that the same model under
/// two names is meshed once and an edited file is meshed again.
#[derive(Default)]
pub struct MeshCache {
    meshes: Mutex<HashMap<CacheKey, Arc<Mesh>>>,
}

impl MeshCache {
    pub fn new() -> MeshCache {
        MeshCache::default()
    }

    /// The mesh of the model file at `path`. Blocks; see [`load_mesh_job`].
    pub fn load(&self, path: impl AsRef<Path>, tolerance: f64) -> Result<Arc<Mesh>, SolidError> {
        let path = path.as_ref();
        let (format, bytes) = read_file(path)?;
        check_tolerance(tolerance)?;
        let key = (Sha256::digest(&bytes).into(), format, tolerance.to_bits());
        if let Some(found) = self.meshes.lock().unwrap().get(&key) {
            return Ok(found.clone());
        }
        let made = Arc::new(mesh(&parse(path, format, &bytes)?, tolerance)?);
        Ok(self.meshes.lock().unwrap().entry(key).or_insert(made).clone())
    }
}

/// Load and mesh a model file on a background job.
pub fn load_mesh_job(
    jobs: &Jobs,
    cache: Arc<MeshCache>,
    path: PathBuf,
    tolerance: f64,
) -> JobHandle<Result<Arc<Mesh>, SolidError>> {
    let key = format!("load-model:{}", path.display());
    jobs.spawn(JobClass::Background, key, move |_| {
        cache.load(&path, tolerance)
    })
}

/// The kernel of a build without the `occt` feature. No shape exists, so calls that take one
/// cannot be reached.
#[cfg(not(feature = "occt"))]
mod absent {
    use std::path::Path;

    use super::{BooleanOp, BoundingBox, Face, Format, Mesh, SolidError};

    pub enum Shape {}

    pub fn read(_: Format, _: &[u8]) -> Result<Shape, SolidError> {
        Err(SolidError::Unsupported)
    }
    pub fn extrude(_: &[Vec<[f64; 2]>], _: f64, _: f64) -> Result<Shape, SolidError> {
        Err(SolidError::Unsupported)
    }
    pub fn mesh(shape: &Shape, _: f64) -> Result<Mesh, SolidError> {
        match *shape {}
    }
    pub fn bounding_box(shape: &Shape) -> Result<BoundingBox, SolidError> {
        match *shape {}
    }
    pub fn volume(shape: &Shape) -> Result<f64, SolidError> {
        match *shape {}
    }
    pub fn faces(shape: &Shape) -> Result<Vec<Face>, SolidError> {
        match *shape {}
    }
    pub fn boolean(shape: &Shape, _: &Shape, _: BooleanOp) -> Result<Shape, SolidError> {
        match *shape {}
    }
    pub fn write_step(shape: &Shape, _: &Path) -> Result<(), SolidError> {
        match *shape {}
    }
}
