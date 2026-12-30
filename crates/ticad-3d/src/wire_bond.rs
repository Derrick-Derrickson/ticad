//! Wire bonds as swept round wires (ARCH_3D_002): from the top of the die, over the loop, down to
//! the bond finger.
//!
//! In plan a wire runs from the die pad through the loop profile's points to the finger pad. Its
//! height rises from the die to the apex, the profile's height above the die, [`APEX`] of the way
//! along, and falls from there to the finger. The die pad stands at the die body's height: the
//! footprint's component height, or else the top of its 3D models.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::f64::consts::{FRAC_PI_2, TAU};
use std::sync::Arc;

use rayon::prelude::*;
use ticad_model::{Board, Footprint, LayerId};

use crate::extrude::Mesh;
use crate::mesh::Material;
use crate::models::{Finish, Surface};
use crate::scene::{Node, NodeKey};

/// Where along the wire, from the die, the loop is highest.
const APEX: f64 = 0.3;
/// Steps of the path up to the apex, and down from it.
const STEPS: (usize, usize) = (8, 16);
/// Sides of the wire's section.
const SIDES: usize = 8;

/// The colour of a wire material; grey for one that is not known.
pub fn material(name: &str) -> Material {
    let diffuse = match name.trim().to_ascii_lowercase().as_str() {
        "gold" | "au" => [1.0, 0.766, 0.336],
        "copper" | "cu" => [0.955, 0.638, 0.538],
        "aluminium" | "aluminum" | "al" => [0.913, 0.922, 0.924],
        "silver" | "ag" => [0.972, 0.96, 0.915],
        _ => [0.75, 0.75, 0.75],
    };
    Material { diffuse, transparency: 0.0 }
}

/// What a wire node was made from, in scene millimetres: the same again means the same node.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Run {
    uuid: String,
    plan: Vec<[f64; 2]>,
    /// The heights of the two ends.
    die: f64,
    finger: f64,
    /// Of the apex above the die end; negative on the back.
    height: f64,
    radius: f64,
    material: String,
}

/// The die body's height above the face of the board, mm.
fn die_height(f: &Footprint, index: usize, back: bool, face: f64, models: &BTreeMap<NodeKey, Node>) -> f64 {
    let stated = f.heights.footprint.map(|h| h.max).into_iter().chain(f.heights.regions.values().map(|h| h.max)).find(|h| *h > 0);
    if let Some(h) = stated {
        return h as f64 / 1e6;
    }
    let index = index as u32;
    models
        .range(NodeKey::Model(index, 0)..=NodeKey::Model(index, u32::MAX))
        .map(|(_, n)| if back { face - n.z.0 as f64 / 1e6 } else { n.z.1 as f64 / 1e6 - face })
        .fold(0.0, f64::max)
}

/// Every wire bond whose two pads are on the board, by node key. `faces` are the heights of the
/// front and back faces, mm; `models` the model nodes, for dies with no stated height.
fn runs(b: &Board, faces: (f64, f64), models: &BTreeMap<NodeKey, Node>) -> Vec<(NodeKey, Run)> {
    if b.wire_bonds.is_empty() {
        return Vec::new();
    }
    // The pads are read once, so this stays linear in pads and bonds.
    let wanted: BTreeSet<&str> = b.wire_bonds.iter().flat_map(|w| [w.die_pad.as_str(), w.finger_pad.as_str()]).collect();
    let mut pads = HashMap::new();
    for (i, f) in b.footprints.iter().enumerate() {
        for pad in f.pads.iter().filter(|p| wanted.contains(p.uuid.as_str())) {
            let back = !pad.layers.contains(LayerId::F_CU) && pad.layers.contains(LayerId::B_CU);
            pads.insert(pad.uuid.as_str(), (i, f, pad.pos, back));
        }
    }
    let scene = |p: ticad_model::Point| [p.x as f64 / 1e6, -p.y as f64 / 1e6];
    let face = |back: bool| if back { faces.1 } else { faces.0 };
    b.wire_bonds
        .iter()
        .enumerate()
        .filter_map(|(n, w)| {
            let &(index, die, from, back) = pads.get(w.die_pad.as_str())?;
            let &(_, _, to, finger_back) = pads.get(w.finger_pad.as_str())?;
            let up = if back { -1.0 } else { 1.0 };
            let plan = std::iter::once(from).chain(w.loop_profile.points.iter().copied()).chain([to]).map(scene).collect();
            let run = Run {
                uuid: w.uuid.clone(),
                plan,
                die: face(back) + up * die_height(die, index, back, face(back), models),
                finger: face(finger_back),
                height: up * w.loop_profile.height as f64 / 1e6,
                radius: w.diameter as f64 / 2e6,
                material: w.material.clone(),
            };
            Some((NodeKey::WireBond(n as u32), run))
        })
        .collect()
}

/// The centre line of the wire; empty when its ends are at one place.
fn centre_line(run: &Run) -> Vec<[f64; 3]> {
    let mut along = vec![0.0];
    for pair in run.plan.windows(2) {
        along.push(along[along.len() - 1] + (pair[1][0] - pair[0][0]).hypot(pair[1][1] - pair[0][1]));
    }
    let length = along[along.len() - 1];
    if length < 1e-6 {
        return Vec::new();
    }
    let rise = (0..=STEPS.0).map(|k| APEX * k as f64 / STEPS.0 as f64);
    let fall = (1..=STEPS.1).map(|k| APEX + (1.0 - APEX) * k as f64 / STEPS.1 as f64);
    // The loop's own points are kept, so that the wire turns at them.
    let mut at: Vec<f64> = rise.chain(fall).chain(along.iter().map(|s| s / length)).collect();
    at.sort_by(f64::total_cmp);
    at.dedup_by(|a, b| (*a - *b).abs() < 1e-6);
    let apex = run.die + run.height;
    at.into_iter()
        .map(|t| {
            let s = t * length;
            let i = along.partition_point(|a| *a < s).clamp(1, along.len() - 1);
            let span = along[i] - along[i - 1];
            let u = if span > 0.0 { ((s - along[i - 1]) / span).clamp(0.0, 1.0) } else { 0.0 };
            let (a, b) = (run.plan[i - 1], run.plan[i]);
            let z = if t <= APEX {
                run.die + run.height * (t / APEX * FRAC_PI_2).sin()
            } else {
                apex + (run.finger - apex) * (1.0 - ((t - APEX) / (1.0 - APEX) * FRAC_PI_2).cos())
            };
            [a[0] + (b[0] - a[0]) * u, a[1] + (b[1] - a[1]) * u, z]
        })
        .collect()
}

fn unit(v: [f64; 3]) -> [f64; 3] {
    let n = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    if n > 0.0 { v.map(|x| x / n) } else { v }
}

fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

/// A closed tube of radius `radius` along `path`, its triangles facing outwards.
fn tube(path: &[[f64; 3]], radius: f64) -> Mesh {
    let mut out = Mesh::default();
    if path.len() < 2 {
        return out;
    }
    let point = |p: [f64; 3]| p.map(|v| v as f32);
    for (i, &p) in path.iter().enumerate() {
        let (a, b) = (path[i.saturating_sub(1)], path[(i + 1).min(path.len() - 1)]);
        let tangent = unit([b[0] - a[0], b[1] - a[1], b[2] - a[2]]);
        // One side of the section is kept upwards, so the wire does not twist. A vertical step
        // takes x instead.
        let up = if tangent[2].abs() < 0.999 { [0.0, 0.0, 1.0] } else { [1.0, 0.0, 0.0] };
        let dot = up[0] * tangent[0] + up[1] * tangent[1] + up[2] * tangent[2];
        let normal = unit([up[0] - dot * tangent[0], up[1] - dot * tangent[1], up[2] - dot * tangent[2]]);
        let side = cross(tangent, normal);
        for j in 0..SIDES {
            let (s, c) = (TAU * j as f64 / SIDES as f64).sin_cos();
            out.positions.push(point(std::array::from_fn(|k| p[k] + radius * (c * normal[k] + s * side[k]))));
        }
    }
    let sides = SIDES as u32;
    let rings = path.len() as u32;
    for i in 0..rings - 1 {
        for j in 0..sides {
            let (a, b) = (i * sides + j, i * sides + (j + 1) % sides);
            out.indices.extend([a, b, b + sides, a, b + sides, a + sides]);
        }
    }
    // The two ends are closed by fans about their centres.
    let (start, end) = (rings * sides, rings * sides + 1);
    out.positions.extend([point(path[0]), point(path[path.len() - 1])]);
    let last = (rings - 1) * sides;
    for j in 0..sides {
        let k = (j + 1) % sides;
        out.indices.extend([start, k, j, end, last + j, last + k]);
    }
    out
}

fn node(run: &Run) -> Option<Node> {
    let mesh = tube(&centre_line(run), run.radius);
    if mesh.is_empty() {
        return None;
    }
    let z = mesh.positions.iter().map(|p| (f64::from(p[2]) * 1e6).round() as i64);
    let z = (z.clone().min()?, z.max()?);
    let surface = Surface { materials: vec![material(&run.material)], triangle_materials: vec![0; mesh.indices.len() / 3] };
    Some(Node {
        z,
        parts: BTreeMap::from([(run.uuid.clone(), Arc::new(mesh))]),
        sources: BTreeSet::from([run.uuid.clone()]),
        placement: None,
        finish: Some(Finish { surface: Arc::new(surface), opacity: 1.0 }),
    })
}

/// The wire bond nodes of `b`, taking from `old` those that would be made the same.
pub(crate) fn nodes(
    b: &Board,
    faces: (f64, f64),
    models: &BTreeMap<NodeKey, Node>,
    old: &mut BTreeMap<NodeKey, Node>,
    before: &BTreeMap<NodeKey, Run>,
) -> (BTreeMap<NodeKey, Node>, BTreeMap<NodeKey, Run>) {
    let runs: BTreeMap<NodeKey, Run> = runs(b, faces, models).into_iter().collect();
    let mut nodes: BTreeMap<NodeKey, Node> =
        runs.iter().filter_map(|(k, r)| (before.get(k) == Some(r)).then(|| old.remove(k)).flatten().map(|n| (*k, n))).collect();
    let made: Vec<(NodeKey, Node)> =
        runs.par_iter().filter(|(k, _)| !nodes.contains_key(k)).filter_map(|(k, r)| Some((*k, node(r)?))).collect();
    nodes.extend(made);
    (nodes, runs)
}
