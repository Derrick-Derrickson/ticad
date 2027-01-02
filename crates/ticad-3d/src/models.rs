//! Component models on footprints (REQ_LIB_114, REQ_LIB_115, ARCH_3D_002).
//!
//! [`Models`] finds the file a footprint's model reference names and loads it: STEP, STPZ and
//! IGES through the solid-model kernel (the `occt` feature), VRML and X3D natively. Each file
//! content is loaded once. The scene gets one node per shown model, holding the shared mesh in the
//! model's own millimetres and the [`Transform`] that places it.
//!
//! Loading blocks; the scene does it on the worker pool, one task per file. An update loads only
//! for the models it places anew: a model file edited on disk is read again when its footprint or
//! settings change, or when the scene is built again. What cannot be shown is listed in
//! [`Scene3d::missing_models`](crate::Scene3d::missing_models).

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use rayon::prelude::*;
use sha2::{Digest, Sha256};
use ticad_lib::model_paths::{ModelPathResolver, Status};
use ticad_lib::table::Resolver;
use ticad_model::model_pose::{self, ModelPose};
use ticad_model::{Board, LayerId};

use crate::extrude::Mesh;
use crate::mesh::{self, Material};
use crate::scene::{Node, NodeKey};
use crate::solid;
use crate::vrml::{self, LoadOptions, KICAD_SCALE};
use crate::x3d;

/// Furthest a triangle of a meshed solid model lies from its surface, mm.
const TOLERANCE: f64 = 0.01;

/// An affine placement: `p' = M [x y z 1]`, rows first, in millimetres. One with a negative
/// determinant mirrors, which turns the winding of the triangles.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Transform(pub [[f64; 4]; 3]);

impl Transform {
    pub const IDENTITY: Transform = Transform([[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0]]);

    fn translate(by: [f64; 3]) -> Transform {
        let mut out = Transform::IDENTITY;
        for (row, v) in out.0.iter_mut().zip(by) {
            row[3] = v;
        }
        out
    }

    fn scale(by: [f64; 3]) -> Transform {
        let mut out = Transform::IDENTITY;
        for (i, v) in by.into_iter().enumerate() {
            out.0[i][i] = v;
        }
        out
    }

    /// A turn by `degrees` about axis 0 (x), 1 (y) or 2 (z), counter-clockwise seen from the
    /// positive end of the axis.
    fn rotate(axis: usize, degrees: f64) -> Transform {
        // Quarter turns are exact.
        let turn = degrees.rem_euclid(360.0);
        let quarters = turn / 90.0;
        let (s, c) = if quarters.fract() == 0.0 {
            [(0.0, 1.0), (1.0, 0.0), (0.0, -1.0), (-1.0, 0.0)][quarters as usize % 4]
        } else {
            turn.to_radians().sin_cos()
        };
        let (a, b) = ((axis + 1) % 3, (axis + 2) % 3);
        let mut out = Transform::IDENTITY;
        out.0[a][a] = c;
        out.0[b][b] = c;
        out.0[a][b] = -s;
        out.0[b][a] = s;
        out
    }

    /// `self` first, then `next`.
    fn then(self, next: Transform) -> Transform {
        let mut out = [[0.0; 4]; 3];
        for (r, row) in out.iter_mut().enumerate() {
            for (c, v) in row.iter_mut().enumerate() {
                *v = (0..3).map(|k| next.0[r][k] * self.0[k][c]).sum::<f64>() + if c == 3 { next.0[r][3] } else { 0.0 };
            }
        }
        Transform(out)
    }

    pub fn apply(&self, p: [f64; 3]) -> [f64; 3] {
        self.0.map(|r| r[0] * p[0] + r[1] * p[1] + r[2] * p[2] + r[3])
    }
}

/// The materials of a node's triangles.
#[derive(Debug, Default, PartialEq)]
pub struct Surface {
    pub materials: Vec<Material>,
    /// Index into `materials`, one per triangle.
    pub triangle_materials: Vec<u32>,
}

/// How a node that does not take its colour from its layer looks.
#[derive(Clone, Debug, PartialEq)]
pub struct Finish {
    pub surface: Arc<Surface>,
    /// 1 is opaque, 0 is not seen. It multiplies the opacity of the materials.
    pub opacity: f32,
}

/// One loaded model file, in millimetres.
#[derive(Debug)]
pub(crate) struct Model {
    mesh: Arc<Mesh>,
    surface: Arc<Surface>,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Format {
    Vrml,
    X3d,
    /// Read by the kernel, which tells its formats apart by the file name.
    Step,
    StepGz,
    Iges,
}

fn format_of(path: &Path) -> Option<Format> {
    const SUFFIXES: [(&str, Format); 9] = [
        (".wrl", Format::Vrml),
        (".x3d", Format::X3d),
        (".stpz", Format::StepGz),
        (".stp.gz", Format::StepGz),
        (".step.gz", Format::StepGz),
        (".step", Format::Step),
        (".stp", Format::Step),
        (".iges", Format::Iges),
        (".igs", Format::Iges),
    ];
    let name = path.file_name()?.to_string_lossy().to_ascii_lowercase();
    SUFFIXES.iter().find(|(suffix, _)| name.ends_with(suffix)).map(|(_, format)| *format)
}

type Loaded = Result<Arc<Model>, String>;

/// Loaded models by the hash of the file content, so that one model under two names is loaded
/// once and an edited file is loaded again. Share one between the boards of a session.
#[derive(Default)]
pub struct ModelCache {
    models: Mutex<HashMap<([u8; 32], Format), Loaded>>,
}

impl ModelCache {
    fn load(&self, path: &Path) -> Loaded {
        let format = format_of(path).ok_or_else(|| format!("{}: not a STEP, STPZ, IGES, VRML or X3D file name", path.display()))?;
        let solid_model = matches!(format, Format::Step | Format::StepGz | Format::Iges);
        if solid_model && !solid::available() {
            return Err(solid::SolidError::Unsupported.to_string());
        }
        let limit = if solid_model { solid::MAX_MODEL_BYTES } else { vrml::MAX_BYTES as u64 };
        let failed = |why: &dyn std::fmt::Display| format!("cannot read model {}: {why}", path.display());
        let mut bytes = Vec::new();
        std::fs::File::open(path).and_then(|f| f.take(limit + 1).read_to_end(&mut bytes)).map_err(|e| failed(&e))?;
        if bytes.len() as u64 > limit {
            return Err(failed(&"the file is too large"));
        }
        let key = (Sha256::digest(&bytes).into(), format);
        if let Some(found) = self.models.lock().unwrap().get(&key) {
            return found.clone();
        }
        // Mesh formats follow KiCad's library convention of 0.1 inch to the unit.
        let options = LoadOptions { scale: KICAD_SCALE };
        let made = match format {
            Format::Vrml => vrml::load(&bytes, &options).map_err(|e| failed(&e)),
            Format::X3d => x3d::load(&bytes, &options).map_err(|e| failed(&e)),
            _ => solid::load_model(path).and_then(|s| solid::mesh(&s, TOLERANCE)).map_err(|e| e.to_string()),
        };
        let made = made.map(|m| Arc::new(model(m)));
        self.models.lock().unwrap().entry(key).or_insert(made).clone()
    }
}

pub(crate) fn model(m: mesh::Mesh) -> Model {
    let mesh::Mesh { positions, triangles, mut materials, mut triangle_materials } = m;
    if materials.is_empty() {
        materials.push(Material::default());
    }
    triangle_materials.resize(triangles.len(), 0);
    let positions = positions.iter().map(|p| p.map(|v| v as f32)).collect();
    Model {
        mesh: Arc::new(Mesh { positions, indices: triangles.into_iter().flatten().collect() }),
        surface: Arc::new(Surface { materials, triangle_materials }),
    }
}

/// Finds and loads the models of one board's footprints.
pub struct Models {
    paths: ModelPathResolver,
    libraries: Resolver,
    cache: Arc<ModelCache>,
}

impl Models {
    /// The models of the board at `board`: its project's and the user's path variables and its
    /// library tables.
    pub fn for_board(board: Option<&Path>) -> Models {
        Models::with_cache(board, Arc::default())
    }

    /// As [`Models::for_board`], loading through a cache the caller keeps.
    pub fn with_cache(board: Option<&Path>, cache: Arc<ModelCache>) -> Models {
        Models { paths: ModelPathResolver::for_board(board), libraries: Resolver::for_board(board).0, cache }
    }

    /// The file a model reference names. A relative path is taken from the board's directory,
    /// then from the footprint's library, then from the 3D model directory.
    pub fn locate(&self, lib_id: &str, path: &str) -> Result<PathBuf, String> {
        match self.paths.status(path) {
            Status::Found(file) => Ok(file),
            Status::Embedded => Err(format!("{path}: embedded models are not read yet")),
            Status::Unresolved(why) => Err(why),
            Status::Missing(file) => {
                let relative = !path.contains("${") && !path.contains("$(") && Path::new(path).is_relative();
                let library = lib_id.split_once(':').and_then(|(nickname, _)| self.libraries.library_dir(nickname).ok());
                let shared = self.paths.expand("${KICAD10_3DMODEL_DIR}").ok();
                relative
                    .then(|| library.into_iter().chain(shared).map(|dir| dir.join(path)).find(|p| p.is_file()))
                    .flatten()
                    .ok_or_else(|| format!("no file {}", file.display()))
            }
        }
    }
}

/// A model reference that is not shown, and why.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MissingModel {
    /// The footprint's uuid.
    pub footprint: String,
    pub reference: String,
    /// Which of the footprint's models this is, from 0.
    pub index: usize,
    /// The path as the footprint writes it.
    pub path: String,
    pub reason: String,
}

/// What a model node was made from: the same again means the same node.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Placed {
    uuid: String,
    file: PathBuf,
    transform: Transform,
    opacity: f32,
}

/// Where the model of pose `pose` goes on a footprint at `(x, y)` in scene millimetres, turned by
/// `angle` degrees, on the face at height `z`. The order is KiCad's: scale, the turns about x, y
/// and z (clockwise), the offset, the turning over of a footprint on the back, then the footprint.
pub(crate) fn placement(pose: &ModelPose, at: [f64; 2], z: f64, angle: f64, back: bool) -> Transform {
    let mut t = Transform::scale(pose.scale);
    for (axis, degrees) in pose.rotation.into_iter().enumerate() {
        t = t.then(Transform::rotate(axis, -degrees));
    }
    t = t.then(Transform::translate(pose.offset.map(|v| v as f64 / 1e6)));
    if back {
        t = t.then(Transform::rotate(0, 180.0));
    }
    t.then(Transform::rotate(2, angle)).then(Transform::translate([at[0], at[1], z]))
}

/// The node of `model` placed for the footprint `uuid`.
pub(crate) fn node(uuid: &str, model: &Model, transform: Transform, opacity: f32) -> Node {
    let parts = BTreeMap::from([(uuid.to_owned(), model.mesh.clone())]);
    let mut node = Node {
        z: (0, 0),
        parts,
        sources: BTreeSet::from([uuid.to_owned()]),
        placement: Some(transform),
        finish: Some(Finish { surface: model.surface.clone(), opacity }),
    };
    if let Some((lo, hi)) = node.bounds() {
        node.z = ((lo[2] * 1e6).round() as i64, (hi[2] * 1e6).round() as i64);
    }
    node
}

/// The model nodes of `b`, taking from `old` those that would be made the same. `faces` are the
/// heights of the front and back faces the models stand on, mm.
pub(crate) fn nodes(
    models: &Models,
    b: &Board,
    faces: (f64, f64),
    old: &mut BTreeMap<NodeKey, Node>,
    before: &BTreeMap<NodeKey, Placed>,
) -> (BTreeMap<NodeKey, Node>, BTreeMap<NodeKey, Placed>, Vec<MissingModel>) {
    // Every reference to be shown, in footprint order, with its file or why there is none.
    let mut wanted = Vec::new();
    for (i, f) in b.footprints.iter().enumerate() {
        let Some(paths) = b.model_paths.get(&f.uuid) else { continue };
        let back = f.layer == LayerId::B_CU;
        let at = [f.pos.x as f64 / 1e6, -f.pos.y as f64 / 1e6];
        for (k, (path, pose)) in paths.iter().zip(model_pose::of_footprint(b, &f.uuid)).enumerate() {
            if path.is_empty() || !pose.visible {
                continue;
            }
            let reference = MissingModel {
                footprint: f.uuid.clone(),
                reference: f.reference.clone(),
                index: k,
                path: path.clone(),
                reason: String::new(),
            };
            let placed = models.locate(&f.lib_id, path).map(|file| Placed {
                uuid: f.uuid.clone(),
                file,
                transform: placement(&pose, at, if back { faces.1 } else { faces.0 }, f.angle, back),
                opacity: pose.opacity as f32,
            });
            wanted.push((NodeKey::Model(i as u32, k as u32), reference, placed));
        }
    }

    let kept: BTreeMap<NodeKey, Node> = wanted
        .iter()
        .filter_map(|(key, _, placed)| {
            let same = placed.as_ref().ok().is_some_and(|p| before.get(key) == Some(p));
            same.then(|| old.remove(key)).flatten().map(|n| (*key, n))
        })
        .collect();
    // One task per file, however many footprints use it.
    let files: BTreeSet<PathBuf> = wanted.iter().filter(|w| !kept.contains_key(&w.0)).filter_map(|w| w.2.as_ref().ok()).map(|p| p.file.clone()).collect();
    let loaded: BTreeMap<PathBuf, Loaded> = files
        .into_par_iter()
        .map(|file| {
            let model = models.cache.load(&file);
            (file, model)
        })
        .collect();
    let mut nodes: BTreeMap<NodeKey, Node> = wanted
        .par_iter()
        .filter(|w| !kept.contains_key(&w.0))
        .filter_map(|(key, _, placed)| {
            let placed = placed.as_ref().ok()?;
            let model = loaded.get(&placed.file)?.as_ref().ok()?;
            Some((*key, node(&placed.uuid, model, placed.transform, placed.opacity)))
        })
        .collect();
    nodes.extend(kept);

    let mut placements = BTreeMap::new();
    let mut missing = Vec::new();
    for (key, mut reference, placed) in wanted {
        match placed {
            Ok(p) if nodes.contains_key(&key) => {
                placements.insert(key, p);
            }
            Ok(p) => {
                reference.reason = loaded.get(&p.file).and_then(|l| l.as_ref().err()).cloned().unwrap_or_default();
                missing.push(reference);
            }
            Err(why) => {
                reference.reason = why;
                missing.push(reference);
            }
        }
    }
    (nodes, placements, missing)
}
