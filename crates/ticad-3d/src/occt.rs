//! The OpenCASCADE binding (feature `occt`). The C++ side is `occt_shim.cpp`; no kernel type
//! crosses it: shapes are opaque pointers and results are plain numbers.
//!
//! The kernel keeps global state while reading and writing, and meshing stores triangles inside
//! the shape, so every call runs under one lock.

use std::ffi::{CStr, CString, c_char, c_int};
use std::fs::OpenOptions;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::ptr::NonNull;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};

use crate::mesh::Material;
use crate::solid::{BooleanOp, BoundingBox, Face, Format, Mesh, SolidError};

const ERR_LEN: usize = 512;
const FACE_VALUES: usize = 10;

#[repr(C)]
struct RawShape {
    _private: [u8; 0],
}

#[repr(C)]
struct RawArrays {
    positions: *mut f64,
    n_positions: usize,
    triangles: *mut u32,
    n_triangles: usize,
}

unsafe extern "C" {
    fn tk_read(path: *const c_char, iges: c_int, err: *mut c_char) -> *mut RawShape;
    fn tk_free(shape: *mut RawShape);
    fn tk_extrude(
        points: *const f64,
        ring_lengths: *const usize,
        n_rings: usize,
        z0: f64,
        height: f64,
        err: *mut c_char,
    ) -> *mut RawShape;
    fn tk_boolean(
        a: *const RawShape,
        b: *const RawShape,
        op: c_int,
        err: *mut c_char,
    ) -> *mut RawShape;
    fn tk_mesh(
        shape: *const RawShape,
        tolerance: f64,
        out: *mut RawArrays,
        err: *mut c_char,
    ) -> c_int;
    fn tk_mesh_free(arrays: *mut RawArrays);
    fn tk_bounds(shape: *const RawShape, out: *mut f64, err: *mut c_char) -> c_int;
    fn tk_volume(shape: *const RawShape, out: *mut f64, err: *mut c_char) -> c_int;
    fn tk_face_count(shape: *const RawShape, out: *mut usize, err: *mut c_char) -> c_int;
    fn tk_faces(shape: *const RawShape, out: *mut f64, n: usize, err: *mut c_char) -> c_int;
    fn tk_write_step(shape: *const RawShape, path: *const c_char, err: *mut c_char) -> c_int;
}

static KERNEL: Mutex<()> = Mutex::new(());

fn lock() -> MutexGuard<'static, ()> {
    KERNEL.lock().unwrap_or_else(PoisonError::into_inner)
}

pub struct Shape(NonNull<RawShape>);

// SAFETY: the shape is owned by this value, and every call that reads or changes it holds
// `KERNEL`. Releasing it only drops atomically counted handles.
unsafe impl Send for Shape {}
// SAFETY: as above.
unsafe impl Sync for Shape {}

impl Drop for Shape {
    fn drop(&mut self) {
        let _kernel = lock();
        // SAFETY: the pointer came from the shim and is freed only here.
        unsafe { tk_free(self.0.as_ptr()) }
    }
}

struct ErrorBuffer([c_char; ERR_LEN]);

impl ErrorBuffer {
    fn new() -> Self {
        ErrorBuffer([0; ERR_LEN])
    }

    fn error(&self) -> SolidError {
        // SAFETY: the shim writes at most `ERR_LEN` bytes, NUL included, into a zeroed buffer.
        let text = unsafe { CStr::from_ptr(self.0.as_ptr()) };
        SolidError::Kernel(text.to_string_lossy().into_owned())
    }

    fn shape(&self, raw: *mut RawShape) -> Result<Shape, SolidError> {
        NonNull::new(raw).map(Shape).ok_or_else(|| self.error())
    }

    fn status(&self, ok: c_int) -> Result<(), SolidError> {
        if ok != 0 { Ok(()) } else { Err(self.error()) }
    }
}

fn c_path(path: &Path) -> Result<CString, SolidError> {
    path.to_str()
        .and_then(|p| CString::new(p).ok())
        .ok_or_else(|| SolidError::Invalid(format!("path {} is not UTF-8", path.display())))
}

/// A private copy of the model content for the kernel, which reads only from files. Removed on
/// drop.
struct Scratch(PathBuf);

impl Scratch {
    fn new(bytes: &[u8]) -> Result<Scratch, SolidError> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let failed = |e: std::io::Error| SolidError::Kernel(format!("temporary file: {e}"));
        loop {
            let n = NEXT.fetch_add(1, Ordering::Relaxed);
            let path =
                std::env::temp_dir().join(format!("ticad-model-{}-{n}", std::process::id()));
            match OpenOptions::new().write(true).create_new(true).open(&path) {
                Ok(mut file) => {
                    let scratch = Scratch(path);
                    file.write_all(bytes).map_err(failed)?;
                    return Ok(scratch);
                }
                // Left behind by an earlier process with this ID.
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(e) => return Err(failed(e)),
            }
        }
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

pub fn read(format: Format, bytes: &[u8]) -> Result<Shape, SolidError> {
    let scratch = Scratch::new(bytes)?;
    let path = c_path(&scratch.0)?;
    let mut err = ErrorBuffer::new();
    let raw = {
        let _kernel = lock();
        // SAFETY: `path` is NUL-terminated and `err` has `ERR_LEN` bytes.
        unsafe {
            tk_read(
                path.as_ptr(),
                c_int::from(format == Format::Iges),
                err.0.as_mut_ptr(),
            )
        }
    };
    err.shape(raw)
}

pub fn extrude(rings: &[Vec<[f64; 2]>], z0: f64, height: f64) -> Result<Shape, SolidError> {
    let points: Vec<f64> = rings.iter().flatten().flatten().copied().collect();
    let lengths: Vec<usize> = rings.iter().map(Vec::len).collect();
    let mut err = ErrorBuffer::new();
    let raw = {
        let _kernel = lock();
        // SAFETY: `points` holds two values for each point counted in `lengths`.
        unsafe {
            tk_extrude(
                points.as_ptr(),
                lengths.as_ptr(),
                lengths.len(),
                z0,
                height,
                err.0.as_mut_ptr(),
            )
        }
    };
    err.shape(raw)
}

pub fn boolean(a: &Shape, b: &Shape, op: BooleanOp) -> Result<Shape, SolidError> {
    let mut err = ErrorBuffer::new();
    let raw = {
        let _kernel = lock();
        // SAFETY: both shapes are live.
        unsafe { tk_boolean(a.0.as_ptr(), b.0.as_ptr(), op as c_int, err.0.as_mut_ptr()) }
    };
    err.shape(raw)
}

pub fn mesh(shape: &Shape, tolerance: f64) -> Result<Mesh, SolidError> {
    let mut err = ErrorBuffer::new();
    let mut raw = RawArrays {
        positions: std::ptr::null_mut(),
        n_positions: 0,
        triangles: std::ptr::null_mut(),
        n_triangles: 0,
    };
    let _kernel = lock();
    // SAFETY: the shape is live; on success the shim fills `raw` with arrays of the given counts.
    let ok = unsafe { tk_mesh(shape.0.as_ptr(), tolerance, &mut raw, err.0.as_mut_ptr()) };
    err.status(ok)?;
    // SAFETY: three values per vertex and per triangle, both arrays non-null on success.
    let (positions, triangles) = unsafe {
        (
            std::slice::from_raw_parts(raw.positions, raw.n_positions * 3),
            std::slice::from_raw_parts(raw.triangles, raw.n_triangles * 3),
        )
    };
    let mesh = Mesh {
        positions: positions.as_chunks::<3>().0.to_vec(),
        triangles: triangles.as_chunks::<3>().0.to_vec(),
        materials: vec![Material::default()],
        triangle_materials: vec![0; raw.n_triangles],
    };
    // SAFETY: filled by `tk_mesh` above and not used again.
    unsafe { tk_mesh_free(&mut raw) };
    Ok(mesh)
}

fn bounds_of(values: &[f64]) -> BoundingBox {
    BoundingBox {
        min: [values[0], values[1], values[2]],
        max: [values[3], values[4], values[5]],
    }
}

pub fn bounding_box(shape: &Shape) -> Result<BoundingBox, SolidError> {
    let mut err = ErrorBuffer::new();
    let mut out = [0.0; 6];
    let _kernel = lock();
    // SAFETY: `out` has room for the six values.
    let ok = unsafe { tk_bounds(shape.0.as_ptr(), out.as_mut_ptr(), err.0.as_mut_ptr()) };
    err.status(ok)?;
    Ok(bounds_of(&out))
}

pub fn volume(shape: &Shape) -> Result<f64, SolidError> {
    let mut err = ErrorBuffer::new();
    let mut out = 0.0;
    let _kernel = lock();
    // SAFETY: the shape is live and `out` is a valid destination.
    let ok = unsafe { tk_volume(shape.0.as_ptr(), &mut out, err.0.as_mut_ptr()) };
    err.status(ok)?;
    Ok(out)
}

pub fn faces(shape: &Shape) -> Result<Vec<Face>, SolidError> {
    let mut err = ErrorBuffer::new();
    let mut n = 0;
    let _kernel = lock();
    // SAFETY: the shape is live and `n` is a valid destination.
    let ok = unsafe { tk_face_count(shape.0.as_ptr(), &mut n, err.0.as_mut_ptr()) };
    err.status(ok)?;
    let mut out = vec![0.0; n * FACE_VALUES];
    // SAFETY: `out` has room for `n` faces.
    let ok = unsafe { tk_faces(shape.0.as_ptr(), out.as_mut_ptr(), n, err.0.as_mut_ptr()) };
    err.status(ok)?;
    Ok(out
        .as_chunks::<FACE_VALUES>()
        .0
        .iter()
        .map(|f| Face {
            area: f[0],
            centroid: [f[1], f[2], f[3]],
            bounds: bounds_of(&f[4..]),
        })
        .collect())
}

pub fn write_step(shape: &Shape, path: &Path) -> Result<(), SolidError> {
    let path = c_path(path)?;
    let mut err = ErrorBuffer::new();
    let _kernel = lock();
    // SAFETY: the shape is live and `path` is NUL-terminated.
    let ok = unsafe { tk_write_step(shape.0.as_ptr(), path.as_ptr(), err.0.as_mut_ptr()) };
    err.status(ok)
}
