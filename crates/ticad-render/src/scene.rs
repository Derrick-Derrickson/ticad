//! Board -> GPU-ready primitive lists, grouped by layer, in f32 millimetres.
//!
//! Two primitive kinds cover everything on a PCB:
//! * **capsules** (segment + radius, SDF-rendered): tracks, arcs (tessellated), outlines,
//!   round/oval pads, vias, holes;
//! * **triangles** (lyon-tessellated): polygon pads, zone fills, filled graphics.

use lyon_tessellation::geom::point;
use lyon_tessellation::path::Path;
use lyon_tessellation::{BuffersBuilder, FillOptions, FillRule, FillTessellator, FillVertex, VertexBuffers};
use ticad_model::geom::{arc_points, pad_polygon};
use ticad_model::annot::vars::{resolved_graphic, resolved_text};
use ticad_model::{Board, Graphic, GraphicGeom, LayerId, NetId, PadKind, PadShape, Point, Shape, TrackGeom};

#[repr(C)]
#[derive(Clone, Copy, Debug, bytemuck::Pod, bytemuck::Zeroable)]
pub struct Capsule {
    pub a: [f32; 2],
    pub b: [f32; 2],
    pub radius: f32,
    /// Net id (for highlight) as f32-encoded bits; 0 = none.
    pub net: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum SceneLayer {
    Board(LayerId),
    /// Zone fills drawn under the copper of the same layer.
    ZoneFill(LayerId),
    /// Plated + non-plated holes, drawn last.
    Holes,
}

#[derive(Default, Clone)]
pub struct LayerGeom {
    pub caps: Vec<Capsule>,
    /// Triangle list positions (mm) + net per vertex.
    pub tris: Vec<[f32; 2]>,
    pub tri_nets: Vec<u32>,
    /// `(range_in_caps, text_height_mm)` for text stroke/frame capsules.
    pub(crate) text_cap_ranges: Vec<(std::ops::Range<usize>, f32)>,
    /// `(tri_index_range, text_height_mm)` for text glyph/knockout triangles.
    pub(crate) text_tri_ranges: Vec<(std::ops::Range<usize>, f32)>,
    /// Per-tile bounds and LOD-bucket index built with the scene.
    pub tiles: crate::cull::TileIndex,
}

#[derive(Default)]
pub struct Scene {
    pub layers: std::collections::BTreeMap<SceneLayer, LayerGeom>,
    pub bbox_mm: [f32; 4],
}

fn mm(p: Point) -> [f32; 2] {
    [(p.x as f64 / 1e6) as f32, (p.y as f64 / 1e6) as f32]
}

/// Chord error used for arc/circle tessellation, nm.
const ARC_ERR: f64 = 2_000.0;

impl Scene {
    pub fn build(b: &Board, fonts: &ticad_model::font::FontDb) -> Scene {
        let mut s = Scene::default();
        let bb = b.bbox();
        let (lo, hi) = (mm(bb.min), mm(bb.max));
        s.bbox_mm = [lo[0], lo[1], hi[0], hi[1]];

        for t in &b.tracks {
            let g = s.layer(SceneLayer::Board(t.layer));
            let r = (t.width as f64 / 2e6) as f32;
            match t.geom {
                TrackGeom::Segment { a, b } => g.caps.push(cap(a, b, r, t.net)),
                TrackGeom::Arc { start, mid, end } => {
                    for w in arc_points(start, mid, end, ARC_ERR).windows(2) {
                        g.caps.push(cap(w[0], w[1], r, t.net));
                    }
                }
            }
        }
        let copper = b.copper_stack();
        for v in &b.vias {
            let (top, bot) = v.layers;
            let ti = copper.iter().position(|l| *l == top).unwrap_or(0);
            let bi = copper.iter().position(|l| *l == bot).unwrap_or(copper.len().saturating_sub(1));
            let (ti, bi) = (ti.min(bi), ti.max(bi));
            for l in &copper[ti..=bi] {
                s.layer(SceneLayer::Board(*l)).caps.push(cap(v.pos, v.pos, (v.size_on(*l) as f64 / 2e6) as f32, v.net));
            }
            s.layer(SceneLayer::Holes).caps.push(cap(v.pos, v.pos, (v.drill as f64 / 2e6) as f32, NetId::NONE));
        }
        for f in &b.footprints {
            for (_, g) in f.board_graphics() {
                s.add_graphic(&resolved_graphic(b, Some(f), g), fonts);
            }
            for p in &f.pads {
                for l in p.layers.iter() {
                    if (p.kind == PadKind::NpThruHole || p.kind.is_aperture_only()) && l.is_copper() {
                        continue;
                    }
                    s.add_pad(p, l, fonts);
                }
                if let Some(d) = &p.drill {
                    let c = p.pos + d.offset.rotated(p.angle);
                    let (w, h) = d.size;
                    let half = Point::new((w - w.min(h)) / 2, (h - h.min(w)) / 2).rotated(p.angle);
                    s.layer(SceneLayer::Holes).caps.push(cap(c - half, c + half, (w.min(h) as f64 / 2e6) as f32, NetId::NONE));
                }
            }
        }
        for g in &b.graphics {
            s.add_graphic(&resolved_graphic(b, None, g), fonts);
        }
        for t in &b.texts {
            let t = resolved_text(b, None, t);
            let g = s.layer(SceneLayer::Board(t.layer));
            crate::text::text_item(fonts, g, &t, Point::ZERO, 0.0);
        }
        // A table is its rules (one capsule each) and the laid-out text of its cells.
        for tb in &b.tables {
            let lay = tb.layout(b);
            let r = (lay.line_width as f64 / 2e6) as f32;
            let g = s.layer(SceneLayer::Board(tb.layer));
            for (a, c) in &lay.lines {
                g.caps.push(cap(*a, *c, r, NetId::NONE));
            }
            for t in &lay.texts {
                crate::text::text_layout(g, t);
            }
        }
        for z in &b.zones {
            if z.keepout.is_some() {
                continue;
            }
            for (l, pts) in z.fills.iter() {
                let g = s.layer(SceneLayer::ZoneFill(*l));
                fill_poly(g, &[pts.as_slice()], z.net);
            }
        }
        for g in s.layers.values_mut() {
            g.tiles = crate::cull::TileIndex::build(g);
        }
        s
    }

    fn layer(&mut self, l: SceneLayer) -> &mut LayerGeom {
        self.layers.entry(l).or_default()
    }

    fn add_pad(&mut self, p: &ticad_model::Pad, l: LayerId, fonts: &ticad_model::font::FontDb) {
        let owned;
        let p = if p.padstack.is_per_layer() {
            owned = p.on_layer(l);
            &owned
        } else {
            p
        };
        let g = self.layer(SceneLayer::Board(l));
        match &p.shape {
            PadShape::Circle => g.caps.push(cap(p.pos, p.pos, (p.size.0 as f64 / 2e6) as f32, p.net)),
            PadShape::Oval => {
                let (w, h) = p.size;
                let r = w.min(h) / 2;
                let half = Point::new(w / 2 - r, h / 2 - r).rotated(p.angle);
                g.caps.push(cap(p.pos - half, p.pos + half, (r as f64 / 1e6) as f32, p.net));
            }
            PadShape::Custom { prims, .. } => {
                fill_poly(g, &[pad_polygon(p, ARC_ERR).as_slice()], p.net);
                for prim in prims {
                    let mut prim = prim.clone();
                    prim.layer = l;
                    prim.net = p.net;
                    if matches!(prim.geom, GraphicGeom::Poly(_)) {
                        prim.filled = true;
                    }
                    self.add_graphic(&prim, fonts);
                }
            }
            _ => fill_poly(g, &[pad_polygon(p, ARC_ERR).as_slice()], p.net),
        }
    }

    fn add_graphic(&mut self, gr: &Graphic, fonts: &ticad_model::font::FontDb) {
        let r = (gr.width as f64 / 2e6) as f32;
        let net = gr.net;
        let g = self.layer(SceneLayer::Board(gr.layer));
        match &gr.geom {
            GraphicGeom::Simple(Shape::Segment { a, b }) => g.caps.push(cap(*a, *b, r, net)),
            GraphicGeom::Simple(Shape::Arc { start, mid, end }) => {
                for w in arc_points(*start, *mid, *end, ARC_ERR).windows(2) {
                    g.caps.push(cap(w[0], w[1], r, net));
                }
            }
            GraphicGeom::Simple(Shape::Circle { center, radius }) => {
                if gr.filled {
                    g.caps.push(cap(*center, *center, (*radius as f64 / 1e6) as f32 + r, net));
                } else {
                    let pts = circle(*center, *radius);
                    for i in 0..pts.len() {
                        g.caps.push(cap(pts[i], pts[(i + 1) % pts.len()], r, net));
                    }
                }
            }
            GraphicGeom::Simple(Shape::Rect { a, b }) => {
                let c = [*a, Point::new(b.x, a.y), *b, Point::new(a.x, b.y)];
                if gr.filled {
                    fill_poly(g, &[&c], net);
                }
                if r > 0.0 || !gr.filled {
                    for i in 0..4 {
                        g.caps.push(cap(c[i], c[(i + 1) % 4], r, net));
                    }
                }
            }
            GraphicGeom::Poly(pts) => {
                if gr.filled {
                    fill_poly(g, &[pts.as_slice()], net);
                }
                if r > 0.0 {
                    for i in 0..pts.len() {
                        g.caps.push(cap(pts[i], pts[(i + 1) % pts.len()], r, net));
                    }
                }
            }
            GraphicGeom::Text { item, .. } => crate::text::text_item(fonts, g, item, Point::ZERO, 0.0),
        }
    }
}

pub(crate) fn cap(a: Point, b: Point, r: f32, net: NetId) -> Capsule {
    Capsule { a: mm(a), b: mm(b), radius: r, net: net.0 }
}

fn circle(c: Point, r: i64) -> Vec<Point> {
    let n = 64;
    (0..n)
        .map(|i| {
            let t = std::f64::consts::TAU * i as f64 / n as f64;
            Point::new(c.x + (r as f64 * t.cos()).round() as i64, c.y + (r as f64 * t.sin()).round() as i64)
        })
        .collect()
}

pub(crate) fn fill_poly(g: &mut LayerGeom, rings: &[&[Point]], net: NetId) {
    let mut pb = Path::builder();
    for ring in rings {
        if ring.len() < 3 {
            continue;
        }
        let p0 = mm(ring[0]);
        pb.begin(point(p0[0], p0[1]));
        for p in &ring[1..] {
            let q = mm(*p);
            pb.line_to(point(q[0], q[1]));
        }
        pb.end(true);
    }
    let path = pb.build();
    let mut buf: VertexBuffers<[f32; 2], u32> = VertexBuffers::new();
    let mut tess = FillTessellator::new();
    let opts = FillOptions::default().with_fill_rule(FillRule::NonZero).with_tolerance(0.001);
    if tess
        .tessellate_path(&path, &opts, &mut BuffersBuilder::new(&mut buf, |v: FillVertex| v.position().to_array()))
        .is_err()
    {
        return;
    }
    for i in buf.indices {
        g.tris.push(buf.vertices[i as usize]);
        g.tri_nets.push(net.0);
    }
}
