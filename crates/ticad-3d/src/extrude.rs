//! 2D shapes to prisms.
//!
//! Meshes are right-handed, in millimetres: `x` is the board's `x`, `y` is the board's `y`
//! negated (board `y` points down the screen), and `z` points from the back of the board to the
//! front.

use std::collections::HashMap;

use ticad_geom::poly::{self, End, Join, Polys};
use ticad_geom::prim::P;
use ticad_model::{Point, Rect};
use ticad_render::scene::{triangulate, LayerGeom};

/// Rings in board nanometres: outer rings have positive area and holes negative.
pub type Rings = Vec<Vec<Point>>;

/// A triangle mesh; each triangle winds counter-clockwise seen from outside.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Mesh {
    pub positions: Vec<[f32; 3]>,
    pub indices: Vec<u32>,
}

impl Mesh {
    pub fn is_empty(&self) -> bool {
        self.indices.is_empty()
    }
}

/// A mesh being made, each position held once. Faces that meet share vertices, so flat shading
/// takes its normals from the triangles.
#[derive(Default)]
struct Builder {
    mesh: Mesh,
    seen: HashMap<[u32; 3], u32>,
}

impl Builder {
    fn triangle(&mut self, corners: [[f32; 3]; 3]) {
        for p in corners {
            let next = self.mesh.positions.len() as u32;
            let index = *self.seen.entry(p.map(f32::to_bits)).or_insert(next);
            if index == next {
                self.mesh.positions.push(p);
            }
            self.mesh.indices.push(index);
        }
    }
}

pub(crate) fn polys(rings: &[Vec<Point>]) -> Polys {
    let mut out = Polys::new();
    for ring in rings {
        out.push_ring(&ring.iter().map(|p| P::new(p.x as f64, p.y as f64)).collect::<Vec<_>>());
    }
    out
}

pub(crate) fn rings(p: &Polys) -> Rings {
    p.rings().iter().map(|r| r.iter().map(|q| Point::new(q.x.round() as i64, q.y.round() as i64)).collect()).collect()
}

pub(crate) fn bbox(rings: &[Vec<Point>]) -> Rect {
    let mut r = Rect::EMPTY;
    for p in rings.iter().flatten() {
        r.add_point(*p);
    }
    r
}

/// The area a tessellation covers: its capsules (which the 2D renderer draws as distance fields,
/// so they are polygonised here) and its triangles, as one union.
pub(crate) fn footprint(g: &LayerGeom) -> Rings {
    let nm = |p: [f32; 2]| P::new((f64::from(p[0]) * 1e6).round(), (f64::from(p[1]) * 1e6).round());
    let mut all = Polys::new();
    for c in g.caps.iter().filter(|c| c.radius > 0.0) {
        let (a, b) = (nm(c.a), nm(c.b));
        let ends = if c.a == c.b { vec![a] } else { vec![a, b] };
        all.extend(poly::stroke(&ends, (f64::from(c.radius) * 1e6).round(), Join::Round, End::Round));
    }
    for t in g.tris.as_chunks::<3>().0 {
        let mut ring = [nm(t[0]), nm(t[1]), nm(t[2])];
        if poly::ring_area(&ring) < 0.0 {
            ring.reverse();
        }
        all.push_ring(&ring);
    }
    rings(&poly::union_all(all))
}

/// The prism of `rings` (as a polygon boolean returns them) between the heights `z` (nm).
pub fn extrude(rings: &[Vec<Point>], z: (i64, i64)) -> Mesh {
    let mut out = Builder::default();
    let (lo, hi) = ((z.0 as f64 / 1e6) as f32, (z.1 as f64 / 1e6) as f32);
    // Negating y mirrors the rings, so reversing them keeps outer rings counter-clockwise.
    let mirrored: Rings = rings.iter().map(|r| r.iter().rev().map(|p| Point::new(p.x, -p.y)).collect()).collect();
    let refs: Vec<&[Point]> = mirrored.iter().map(Vec::as_slice).collect();
    for t in triangulate(&refs).as_chunks::<3>().0 {
        let [a, mut b, mut c] = *t;
        if (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]) < 0.0 {
            std::mem::swap(&mut b, &mut c);
        }
        out.triangle([a, b, c].map(|p| [p[0], p[1], hi]));
        out.triangle([a, c, b].map(|p| [p[0], p[1], lo]));
    }
    let mm = |p: Point| [(p.x as f64 / 1e6) as f32, (p.y as f64 / 1e6) as f32];
    for ring in &mirrored {
        for (i, &p) in ring.iter().enumerate() {
            let (a, b) = (mm(p), mm(ring[(i + 1) % ring.len()]));
            out.triangle([[a[0], a[1], lo], [b[0], b[1], lo], [b[0], b[1], hi]]);
            out.triangle([[a[0], a[1], lo], [b[0], b[1], hi], [a[0], a[1], hi]]);
        }
    }
    out.mesh
}
