//! Board -> GPU-ready primitive lists, grouped by layer, in f32 millimetres.
//!
//! Two primitive kinds cover everything on a PCB:
//! * **capsules** (segment + radius, SDF-rendered): tracks, arcs (tessellated), outlines,
//!   round/oval pads, vias, holes;
//! * **triangles** (lyon-tessellated): polygon pads, zone fills, filled graphics.

use lyon_tessellation::geom::point;
use lyon_tessellation::path::Path;
use lyon_tessellation::{BuffersBuilder, FillOptions, FillRule, FillTessellator, FillVertex, VertexBuffers};
use std::collections::{BTreeMap, BTreeSet};
use ticad_model::annot::vars::{resolved_graphic, resolved_text};
use ticad_model::geom::{arc_points, pad_polygon};
use ticad_model::par::{par_items, NoCtx};
use ticad_model::store::ItemId;
use ticad_model::{Board, Graphic, GraphicGeom, LayerId, NetId, PadKind, PadShape, Point, Shape, TrackGeom};

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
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

#[derive(Default, Clone, Debug, PartialEq)]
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

#[derive(Default, Debug, PartialEq)]
pub struct Scene {
    pub layers: std::collections::BTreeMap<SceneLayer, LayerGeom>,
    pub bbox_mm: [f32; 4],
    pub last_rev: Option<u64>,
}

fn mm(p: Point) -> [f32; 2] {
    [(p.x as f64 / 1e6) as f32, (p.y as f64 / 1e6) as f32]
}

/// Chord error used for arc/circle tessellation, nm.
const ARC_ERR: f64 = 2_000.0;

/// Fixed tile size in board nanometres (50 mm) for deterministic per-tile tessellation (ARCH_CORE_009).
pub const SCENE_TILE_SIZE_NM: i64 = 50_000_000;

#[derive(Clone, Copy)]
enum DrawItem {
    Track(ItemId),
    ViaLayer(ItemId, LayerId),
    ViaHole(ItemId),
    FpGraphic(ItemId, usize),
    FpPadLayer(ItemId, usize, LayerId),
    FpPadHole(ItemId, usize),
    Graphic(ItemId),
    Text(ItemId),
    Table(ItemId),
    ZoneFill(ItemId, usize),
}

fn tile_of(p: Point) -> (i64, i64) {
    (p.y.div_euclid(SCENE_TILE_SIZE_NM), p.x.div_euclid(SCENE_TILE_SIZE_NM))
}

fn graphic_anchor(g: &Graphic) -> Point {
    match &g.geom {
        GraphicGeom::Simple(Shape::Segment { a, .. }) => *a,
        GraphicGeom::Simple(Shape::Arc { start, .. }) => *start,
        GraphicGeom::Simple(Shape::Circle { center, .. }) => *center,
        GraphicGeom::Simple(Shape::Rect { a, .. }) => *a,
        GraphicGeom::Poly(pts) => pts.first().copied().unwrap_or(Point::ZERO),
        GraphicGeom::Text { item, .. } => item.at,
    }
}

pub(crate) fn board_bbox_mm(b: &Board) -> [f32; 4] {
    let bb = b.bbox();
    let (lo, hi) = (mm(bb.min), mm(bb.max));
    [lo[0], lo[1], hi[0], hi[1]]
}

/// Build tessellated geometry per layer and tile on the worker pool (ARCH_CORE_009).
///
/// When `only` is `Some(layers)`, only those layers are built, and any layer in `only` that has no
/// geometry on `b` is still returned with an empty `LayerGeom` so callers can clear stale state.
pub fn build_layers(
    b: &Board,
    fonts: &ticad_model::font::FontDb,
    only: Option<&BTreeSet<SceneLayer>>,
) -> BTreeMap<SceneLayer, LayerGeom> {
    let want = |l: SceneLayer| only.is_none_or(|s| s.contains(&l));
    let mut buckets: BTreeMap<(SceneLayer, i64, i64), Vec<DrawItem>> = BTreeMap::new();
    let mut push = |l: SceneLayer, anchor: Point, item: DrawItem| {
        let (ty, tx) = tile_of(anchor);
        buckets.entry((l, ty, tx)).or_default().push(item);
    };

    for (id, t) in b.tracks.iter_ids() {
        let l = SceneLayer::Board(t.layer);
        if want(l) {
            let anchor = match t.geom {
                TrackGeom::Segment { a, .. } => a,
                TrackGeom::Arc { start, .. } => start,
            };
            push(l, anchor, DrawItem::Track(id));
        }
    }

    let copper = b.copper_stack();
    for (id, v) in b.vias.iter_ids() {
        let (top, bot) = v.layers;
        let ti = copper.iter().position(|l| *l == top).unwrap_or(0);
        let bi = copper.iter().position(|l| *l == bot).unwrap_or(copper.len().saturating_sub(1));
        let (ti, bi) = (ti.min(bi), ti.max(bi));
        for l in &copper[ti..=bi] {
            let sl = SceneLayer::Board(*l);
            if want(sl) {
                push(sl, v.pos, DrawItem::ViaLayer(id, *l));
            }
        }
        if want(SceneLayer::Holes) {
            push(SceneLayer::Holes, v.pos, DrawItem::ViaHole(id));
        }
    }

    for (fp_id, f) in b.footprints.iter_ids() {
        for (g_idx, g) in f.board_graphics() {
            let sl = SceneLayer::Board(g.layer);
            if want(sl) {
                push(sl, f.pos, DrawItem::FpGraphic(fp_id, g_idx));
            }
        }
        for (p_idx, p) in f.pads.iter().enumerate() {
            for l in p.layers.iter() {
                if (p.kind == PadKind::NpThruHole || p.kind.is_aperture_only()) && l.is_copper() {
                    continue;
                }
                let sl = SceneLayer::Board(l);
                if want(sl) {
                    push(sl, p.pos, DrawItem::FpPadLayer(fp_id, p_idx, l));
                }
            }
            if p.drill.is_some() && want(SceneLayer::Holes) {
                push(SceneLayer::Holes, p.pos, DrawItem::FpPadHole(fp_id, p_idx));
            }
        }
    }

    for (id, g) in b.graphics.iter_ids() {
        let sl = SceneLayer::Board(g.layer);
        if want(sl) {
            push(sl, graphic_anchor(g), DrawItem::Graphic(id));
        }
    }

    for (id, t) in b.texts.iter_ids() {
        let sl = SceneLayer::Board(t.layer);
        if want(sl) {
            push(sl, t.at, DrawItem::Text(id));
        }
    }

    for (id, tb) in b.tables.iter_ids() {
        let sl = SceneLayer::Board(tb.layer);
        if want(sl) {
            push(sl, tb.at, DrawItem::Table(id));
        }
    }

    for (id, z) in b.zones.iter_ids() {
        if z.keepout.is_some() {
            continue;
        }
        for (fill_idx, (l, pts)) in z.fills.iter().enumerate() {
            let sl = SceneLayer::ZoneFill(*l);
            if want(sl) {
                let anchor = pts.first().copied().unwrap_or(Point::ZERO);
                push(sl, anchor, DrawItem::ZoneFill(id, fill_idx));
            }
        }
    }

    let tasks: Vec<((SceneLayer, i64, i64), Vec<DrawItem>)> = buckets.into_iter().collect();
    let built = par_items(&tasks, &NoCtx, |_, (_, items), _| {
        let mut g = LayerGeom::default();
        for item in items {
            tessellate_item(b, fonts, *item, &mut g);
        }
        g
    })
    .expect("NoCtx never cancels");

    let mut out: BTreeMap<SceneLayer, LayerGeom> = BTreeMap::new();
    if let Some(dirty) = only {
        for &l in dirty {
            out.insert(l, LayerGeom::default());
        }
    }
    for (((layer, _, _), _), g) in tasks.into_iter().zip(built) {
        let dst = out.entry(layer).or_default();
        let cap_off = dst.caps.len();
        let tri_idx_off = dst.tris.len() / 3;
        dst.caps.extend(g.caps);
        dst.tris.extend(g.tris);
        dst.tri_nets.extend(g.tri_nets);
        for (r, h) in g.text_cap_ranges {
            dst.text_cap_ranges.push((r.start + cap_off..r.end + cap_off, h));
        }
        for (r, h) in g.text_tri_ranges {
            dst.text_tri_ranges.push((r.start + tri_idx_off..r.end + tri_idx_off, h));
        }
    }
    for g in out.values_mut() {
        if !g.caps.is_empty() || !g.tris.is_empty() {
            g.tiles = crate::cull::TileIndex::build(g);
        }
    }
    out
}

fn tessellate_item(b: &Board, fonts: &ticad_model::font::FontDb, item: DrawItem, g: &mut LayerGeom) {
    match item {
        DrawItem::Track(idx) => {
            let t = b.tracks.get(idx).expect("valid track index");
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
        DrawItem::ViaLayer(idx, l) => {
            let v = b.vias.get(idx).expect("valid via index");
            g.caps.push(cap(v.pos, v.pos, (v.size_on(l) as f64 / 2e6) as f32, v.net));
        }
        DrawItem::ViaHole(idx) => {
            let v = b.vias.get(idx).expect("valid via index");
            g.caps.push(cap(v.pos, v.pos, (v.drill as f64 / 2e6) as f32, NetId::NONE));
        }
        DrawItem::FpGraphic(fp_idx, g_idx) => {
            let f = b.footprints.get(fp_idx).expect("valid footprint index");
            let gr = &f.graphics[g_idx];
            add_graphic_to(g, &resolved_graphic(b, Some(f), gr), fonts);
        }
        DrawItem::FpPadLayer(fp_idx, p_idx, l) => {
            let f = b.footprints.get(fp_idx).expect("valid footprint index");
            let p = &f.pads[p_idx];
            add_pad_to(g, p, l, fonts);
        }
        DrawItem::FpPadHole(fp_idx, p_idx) => {
            let f = b.footprints.get(fp_idx).expect("valid footprint index");
            let p = &f.pads[p_idx];
            if let Some(d) = &p.drill {
                let c = p.pos + d.offset.rotated(p.angle);
                let (w, h) = d.size;
                let half = Point::new((w - w.min(h)) / 2, (h - h.min(w)) / 2).rotated(p.angle);
                g.caps.push(cap(c - half, c + half, (w.min(h) as f64 / 2e6) as f32, NetId::NONE));
            }
        }
        DrawItem::Graphic(idx) => {
            let gr = b.graphics.get(idx).expect("valid graphic index");
            add_graphic_to(g, &resolved_graphic(b, None, gr), fonts);
        }
        DrawItem::Text(idx) => {
            let t = b.texts.get(idx).expect("valid text index");
            let t = resolved_text(b, None, t);
            crate::text::text_item(fonts, g, &t, Point::ZERO, 0.0);
        }
        DrawItem::Table(idx) => {
            let tb = b.tables.get(idx).expect("valid table index");
            let lay = tb.layout(b);
            let r = (lay.line_width as f64 / 2e6) as f32;
            for (a, c) in &lay.lines {
                g.caps.push(cap(*a, *c, r, NetId::NONE));
            }
            for t in &lay.texts {
                crate::text::text_layout(g, t);
            }
        }
        DrawItem::ZoneFill(idx, fill_idx) => {
            let z = b.zones.get(idx).expect("valid zone index");
            let (_, pts) = &z.fills[fill_idx];
            fill_poly(g, &[pts.as_slice()], z.net);
        }
    }
}

impl Scene {
    pub fn build(b: &Board, fonts: &ticad_model::font::FontDb) -> Scene {
        let layers = build_layers(b, fonts, None)
            .into_iter()
            .filter(|(_, g)| !g.caps.is_empty() || !g.tris.is_empty())
            .collect();
        Scene { layers, bbox_mm: board_bbox_mm(b), last_rev: None }
    }
}

fn add_pad_to(g: &mut LayerGeom, p: &ticad_model::Pad, l: LayerId, fonts: &ticad_model::font::FontDb) {
    let owned;
    let p = if p.padstack.is_per_layer() {
        owned = p.on_layer(l);
        &owned
    } else {
        p
    };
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
                add_graphic_to(g, &prim, fonts);
            }
        }
        _ => fill_poly(g, &[pad_polygon(p, ARC_ERR).as_slice()], p.net),
    }
}

fn add_graphic_to(g: &mut LayerGeom, gr: &Graphic, fonts: &ticad_model::font::FontDb) {
    let r = (gr.width as f64 / 2e6) as f32;
    let net = gr.net;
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
