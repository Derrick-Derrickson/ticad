//! The primitive bodies of footprints as meshes (REQ_LIB_118, ARCH_3D_002). No solid-model
//! kernel is needed.
//!
//! The bodies themselves, and how a footprint holds them, are in [`ticad_model::body3d`].
//! [`mesh`] gives a watertight mesh in the footprint's 3D frame, in millimetres: `x` is the
//! footprint's `x`, `y` its `y` negated and `z` the height above the face of the board. The scene
//! places it as it places a component model: a footprint on the back turns it over.

use std::collections::BTreeMap;
use std::f64::consts::{PI, TAU};

use rayon::prelude::*;
use ticad_model::body3d::{area2, cross, of_footprint, OPAQUE};
use ticad_model::model_pose::ModelPose;
use ticad_model::{Board, LayerId, Point};

pub use ticad_model::body3d::{PrimitiveBody, PrimitiveShape};

use crate::mesh::{Material, Mesh};
use crate::models;
use crate::scene::{Node, NodeKey};

/// Furthest a facet lies from a curved surface, mm, within the limits on the number of sides.
const TOLERANCE: f64 = 0.005;
/// The fewest and most sides of a circle of a cylinder, and of a sphere.
const SIDES: (usize, usize) = (48, 256);
const SPHERE_SIDES: (usize, usize) = (48, 128);

/// The mesh of `body`, which is as [`PrimitiveBody::check`] accepts it.
pub fn mesh(body: &PrimitiveBody) -> Mesh {
    let mm = |v: i64| v as f64 / 1e6;
    let low = mm(body.standoff);
    let (positions, triangles) = match &body.shape {
        PrimitiveShape::Extrusion { points, height } => {
            // Negating y mirrors the ring, so it is put counter-clockwise afterwards.
            let mut ring: Vec<Point> = points.iter().map(|p| Point::new(p.x, -p.y)).collect();
            if area2(&ring) < 0 {
                ring.reverse();
            }
            let caps = ears(&ring);
            let ring: Vec<[f64; 2]> = ring.iter().map(|p| [mm(p.x), mm(p.y)]).collect();
            prism(&ring, &caps, (low, mm(body.standoff + height)))
        }
        PrimitiveShape::Cylinder { centre, radius, height } => {
            let n = sides(mm(*radius), SIDES);
            let ring: Vec<[f64; 2]> = circle(mm(*radius), n).map(|[x, y]| [mm(centre.x) + x, -mm(centre.y) + y]).collect();
            let caps: Vec<[u32; 3]> = (1..n as u32 - 1).map(|i| [0, i, i + 1]).collect();
            prism(&ring, &caps, (low, mm(body.standoff + height)))
        }
        PrimitiveShape::Sphere { centre, radius } => {
            let r = mm(*radius);
            sphere([mm(centre.x), -mm(centre.y), low + r], r, sides(r, SPHERE_SIDES))
        }
    };
    let diffuse = body.colour.map(|c| f32::from(c) / 255.0);
    let material = Material { diffuse, transparency: 1.0 - f32::from(body.opacity) / f32::from(OPAQUE) };
    let triangle_materials = vec![0; triangles.len()];
    Mesh { positions, triangles, materials: vec![material], triangle_materials }
}

type Shell = (Vec<[f64; 3]>, Vec<[u32; 3]>);

/// Sides of a circle of radius `r`, a multiple of 4 so that the extremes are vertices.
fn sides(r: f64, (least, most): (usize, usize)) -> usize {
    let n = (PI / (1.0 - TOLERANCE / r).max(-1.0).acos()).ceil() as usize;
    n.clamp(least, most).next_multiple_of(4)
}

/// `n` points round the origin, counter-clockwise.
fn circle(r: f64, n: usize) -> impl Iterator<Item = [f64; 2]> {
    (0..n).map(move |i| {
        let (s, c) = (TAU * i as f64 / n as f64).sin_cos();
        [r * c, r * s]
    })
}

/// The solid over a counter-clockwise ring between the heights `z`; `caps` triangulates it,
/// counter-clockwise.
fn prism(ring: &[[f64; 2]], caps: &[[u32; 3]], z: (f64, f64)) -> Shell {
    let n = ring.len() as u32;
    let positions = [z.0, z.1].into_iter().flat_map(|h| ring.iter().map(move |p| [p[0], p[1], h])).collect();
    let mut triangles = Vec::with_capacity(2 * caps.len() + 2 * ring.len());
    for &[a, b, c] in caps {
        triangles.push([a + n, b + n, c + n]);
        triangles.push([a, c, b]);
    }
    for i in 0..n {
        let j = (i + 1) % n;
        triangles.push([i, j, j + n]);
        triangles.push([i, j + n, i + n]);
    }
    (positions, triangles)
}

/// A sphere of `n` meridians and `n / 2` bands.
fn sphere(centre: [f64; 3], r: f64, n: usize) -> Shell {
    let bands = n / 2;
    let around: Vec<[f64; 2]> = circle(1.0, n).collect();
    let at = |p: [f64; 3]| std::array::from_fn(|i| centre[i] + p[i]);
    // The south pole, the rings from south to north, the north pole.
    let mut positions = vec![at([0.0, 0.0, -r])];
    for band in 1..bands {
        let (s, c) = (PI * band as f64 / bands as f64).sin_cos();
        positions.extend(around.iter().map(|p| at([r * s * p[0], r * s * p[1], -r * c])));
    }
    positions.push(at([0.0, 0.0, r]));
    let north = positions.len() as u32 - 1;
    let n = n as u32;
    let index = |band: u32, i: u32| 1 + (band - 1) * n + i % n;
    let mut triangles = Vec::new();
    for i in 0..n {
        triangles.push([0, index(1, i + 1), index(1, i)]);
        for band in 1..bands as u32 - 1 {
            let (a, b, c, d) = (index(band, i), index(band, i + 1), index(band + 1, i + 1), index(band + 1, i));
            triangles.extend([[a, b, c], [a, c, d]]);
        }
        let top = bands as u32 - 1;
        triangles.push([index(top, i), index(top, i + 1), north]);
    }
    (positions, triangles)
}

/// Triangulates a simple counter-clockwise polygon by cutting off ears. Every point is a corner
/// of some triangle, those along a straight edge too, so that the walls meet the caps.
fn ears(ring: &[Point]) -> Vec<[u32; 3]> {
    let mut left: Vec<u32> = (0..ring.len() as u32).collect();
    let mut out = Vec::with_capacity(ring.len().saturating_sub(2));
    let at = |i: u32| ring[i as usize];
    let mut from = 0;
    while left.len() > 3 {
        let n = left.len();
        let ear = (from..from + n).map(|k| k % n).find(|&k| {
            let [a, b, c] = [left[(k + n - 1) % n], left[k], left[(k + 1) % n]];
            let (pa, pb, pc) = (at(a), at(b), at(c));
            cross(pa, pb, pc) > 0
                && !left.iter().any(|&v| {
                    let p = at(v);
                    v != a && v != b && v != c && cross(pa, pb, p) >= 0 && cross(pb, pc, p) >= 0 && cross(pc, pa, p) >= 0
                })
        });
        // A simple polygon has an ear; a ring that is not one is left partly open.
        let Some(k) = ear else { return out };
        out.push([left[(k + n - 1) % n], left[k], left[(k + 1) % n]]);
        left.remove(k);
        from = k;
    }
    if let [a, b, c] = left[..] {
        out.push([a, b, c]);
    }
    out
}

/// What a body node was made from: the same again means the same node.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Made {
    uuid: String,
    body: PrimitiveBody,
    transform: models::Transform,
}

/// The body nodes of `b`, taking from `old` those that would be made the same. `faces` are the
/// heights of the front and back faces the bodies stand on, mm.
pub(crate) fn nodes(
    b: &Board,
    faces: (f64, f64),
    old: &mut BTreeMap<NodeKey, Node>,
    before: &BTreeMap<NodeKey, Made>,
) -> (BTreeMap<NodeKey, Node>, BTreeMap<NodeKey, Made>) {
    let mut wanted = BTreeMap::new();
    for (i, f) in b.footprints.iter().enumerate() {
        let back = f.layer == LayerId::B_CU;
        let at = [f.pos.x as f64 / 1e6, -f.pos.y as f64 / 1e6];
        let transform = models::placement(&ModelPose::default(), at, if back { faces.1 } else { faces.0 }, f.angle, back);
        for (k, body) in of_footprint(f).into_iter().enumerate() {
            wanted.insert(NodeKey::Primitive(i as u32, k as u32), Made { uuid: f.uuid.clone(), body, transform });
        }
    }
    let mut nodes: BTreeMap<NodeKey, Node> = wanted
        .iter()
        .filter_map(|(key, made)| (before.get(key) == Some(made)).then(|| old.remove(key)).flatten().map(|n| (*key, n)))
        .collect();
    let new: Vec<(NodeKey, Node)> = wanted
        .par_iter()
        .filter(|(key, _)| !nodes.contains_key(key))
        .map(|(key, made)| (*key, models::node(&made.uuid, &models::model(mesh(&made.body)), made.transform, 1.0)))
        .collect();
    nodes.extend(new);
    (nodes, wanted)
}
