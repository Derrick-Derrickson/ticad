//! Board -> GPU-ready primitive lists, grouped by layer, in f32 millimetres.
//!
//! Two primitive kinds cover everything on a PCB:
//! * **capsules** (segment + radius, SDF-rendered): tracks, arcs (tessellated), outlines,
//!   round/oval pads, vias, holes;
//! * **triangles** (lyon-tessellated): polygon pads, zone fills, filled graphics.

use crate::classes::ObjectClass;
use lyon_tessellation::geom::point;
use lyon_tessellation::path::Path;
use lyon_tessellation::{BuffersBuilder, FillOptions, FillRule, FillTessellator, FillVertex, VertexBuffers};
use std::collections::{BTreeMap, BTreeSet};
use ticad_geom::{CopperIndex, ItemRef};
use ticad_model::annot::vars::{resolved_graphic, resolved_text};
use ticad_model::geom::{arc_points, pad_polygon};
use ticad_model::par::{par_items, NoCtx};
use ticad_model::store::ItemId;
use ticad_model::wire_bond::bond_ends;
use ticad_model::{Board, Graphic, GraphicGeom, LayerId, NetId, PadKind, PadShape, Point, Shape, TrackGeom};

pub const OUTLINE_ONLY_FLAG: u32 = 0x100;
pub const ZONE_BOUNDARY_FLAG: u32 = 0x200;
pub const ZONE_OUTLINE_TRI_FLAG: u32 = 0x100;

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct Capsule {
    pub a: [f32; 2],
    pub b: [f32; 2],
    pub radius: f32,
    /// Net id (for highlight) as f32-encoded bits; 0 = none.
    pub net: u32,
    /// Low 8 bits = [`ObjectClass`], bit 8 (`0x100`) = outline-only edge.
    pub class_flags: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum SceneLayer {
    Board(LayerId),
    /// Zone fills drawn under the copper of the same layer.
    ZoneFill(LayerId),
    /// Plated + non-plated holes.
    Holes,
    /// Wire bonds, which run above the board from die pad to bond finger.
    WireBonds,
}

#[derive(Default, Clone, Debug, PartialEq)]
pub struct LayerGeom {
    pub caps: Vec<Capsule>,
    /// Outline-only edges of filled polygons, drawn only when the class is in outline mode.
    pub outline_caps: Vec<Capsule>,
    /// Triangle list positions (mm) + net + object class per vertex.
    pub tris: Vec<[f32; 2]>,
    pub tri_nets: Vec<u32>,
    pub tri_classes: Vec<u32>,
    /// Bitmask of [`ObjectClass`] values present in this layer.
    pub classes_present: u32,
    /// Bitmask of [`ObjectClass`] values that have `outline_caps` in this layer.
    pub outline_classes_present: u32,
    /// `(range_in_caps, text_height_mm)` for text stroke/frame capsules.
    pub(crate) text_cap_ranges: Vec<(std::ops::Range<usize>, f32)>,
    /// `(tri_index_range, text_height_mm)` for text glyph/knockout triangles.
    pub(crate) text_tri_ranges: Vec<(std::ops::Range<usize>, f32)>,
    /// Per-tile bounds and LOD-bucket index built with the scene.
    pub tiles: crate::cull::TileIndex,
}

impl LayerGeom {
    pub(crate) fn push_cap(&mut self, a: Point, b: Point, r: f32, net: NetId, class: ObjectClass) {
        self.classes_present |= class.bit();
        self.caps.push(cap(a, b, r, net, class));
    }

    pub(crate) fn push_outline_cap(&mut self, a: Point, b: Point, net: NetId, class: ObjectClass) {
        self.classes_present |= class.bit();
        self.outline_classes_present |= class.bit();
        self.outline_caps.push(Capsule {
            a: mm(a),
            b: mm(b),
            radius: 0.0,
            net: net.0,
            class_flags: (class as u32) | OUTLINE_ONLY_FLAG,
        });
    }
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
    ZoneOutline(ItemId),
    /// A wire bond with its die and finger ends.
    WireBond(ItemId, Point, Point),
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

/// Calls `push` with every drawable item of the layers in `only` (all layers when `None`), its
/// layer and the point that places it in a tile.
fn for_each_item(b: &Board, only: Option<&BTreeSet<SceneLayer>>, mut push: impl FnMut(SceneLayer, Point, DrawItem)) {
    let want = |l: SceneLayer| only.is_none_or(|s| s.contains(&l));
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

    let need_conn = only.is_none_or(|s| s.iter().any(|sl| matches!(sl, SceneLayer::Board(l) if l.is_copper())))
        && ticad_conn::any_unused_pad_removal(b);
    let conn = need_conn.then(|| {
        let idx = CopperIndex::build(b);
        ticad_conn::compute(b, &idx)
    });

    let copper = b.copper_stack();
    for (v_idx, (id, v)) in b.vias.iter_ids().enumerate() {
        let item = ItemRef::Via(v_idx as u32);
        let (top, bot) = v.layers;
        let ti = copper.iter().position(|l| *l == top).unwrap_or(0);
        let bi = copper.iter().position(|l| *l == bot).unwrap_or(copper.len().saturating_sub(1));
        let (ti, bi) = (ti.min(bi), ti.max(bi));
        for l in &copper[ti..=bi] {
            let sl = SceneLayer::Board(*l);
            if want(sl) && ticad_conn::copper_on(b, item, *l, conn.as_ref()) {
                push(sl, v.pos, DrawItem::ViaLayer(id, *l));
            }
        }
        if want(SceneLayer::Holes) {
            push(SceneLayer::Holes, v.pos, DrawItem::ViaHole(id));
        }
    }

    for (fp_idx, (fp_id, f)) in b.footprints.iter_ids().enumerate() {
        for (g_idx, g) in f.board_graphics() {
            let sl = SceneLayer::Board(g.layer);
            if want(sl) {
                push(sl, f.pos, DrawItem::FpGraphic(fp_id, g_idx));
            }
        }
        for (p_idx, p) in f.pads.iter().enumerate() {
            let item = ItemRef::Pad { fp: fp_idx as u32, pad: p_idx as u32 };
            for l in p.layers.iter() {
                if l.is_copper() && !ticad_conn::copper_on(b, item, l, conn.as_ref()) {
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
        for l in z.layers.iter() {
            let sl = SceneLayer::ZoneFill(l);
            if want(sl)
                && let Some(anchor) = z.outline.first().and_then(|r| r.first()).copied()
            {
                push(sl, anchor, DrawItem::ZoneOutline(id));
            }
        }
        for (fill_idx, (l, pts)) in z.fills.iter().enumerate() {
            let sl = SceneLayer::ZoneFill(*l);
            if want(sl) {
                let anchor = pts.first().copied().unwrap_or(Point::ZERO);
                push(sl, anchor, DrawItem::ZoneFill(id, fill_idx));
            }
        }
    }

    if want(SceneLayer::WireBonds) {
        for ((id, _), ends) in b.wire_bonds.iter_ids().zip(bond_ends(b)) {
            if let Some(e) = ends {
                push(SceneLayer::WireBonds, e.die, DrawItem::WireBond(id, e.die, e.finger));
            }
        }
    }
}

/// The tessellation of one source object on one layer.
#[derive(Debug, PartialEq)]
pub struct ObjectGeom {
    pub layer: SceneLayer,
    /// The object's uuid; the footprint's for a pad or footprint graphic that has none.
    pub uuid: String,
    pub geom: LayerGeom,
}

/// The tessellation of [`build_layers`] kept apart per source object, ordered by layer and uuid,
/// for consumers that need to know which object drew what (the 3D scene, ARCH_3D_001). Zone
/// boundaries are not objects' material and are left out. No tile index is built.
pub fn build_objects(b: &Board, fonts: &ticad_model::font::FontDb, only: Option<&BTreeSet<SceneLayer>>) -> Vec<ObjectGeom> {
    let mut objects: BTreeMap<(SceneLayer, String), Vec<DrawItem>> = BTreeMap::new();
    for_each_item(b, only, |l, _, item| {
        if !matches!(item, DrawItem::ZoneOutline(_)) {
            objects.entry((l, item_uuid(b, item).to_owned())).or_default().push(item);
        }
    });
    let tasks: Vec<((SceneLayer, String), Vec<DrawItem>)> = objects.into_iter().collect();
    let built = par_items(&tasks, &NoCtx, |_, (_, items), _| {
        let mut g = LayerGeom::default();
        for item in items {
            tessellate_item(b, fonts, *item, &mut g);
        }
        g
    })
    .expect("NoCtx never cancels");
    tasks.into_iter().zip(built).map(|(((layer, uuid), _), geom)| ObjectGeom { layer, uuid, geom }).collect()
}

fn item_uuid(b: &Board, item: DrawItem) -> &str {
    fn or<'a>(own: &'a str, owner: &'a str) -> &'a str {
        if own.is_empty() { owner } else { own }
    }
    let fp = |i| b.footprints.get(i).expect("valid footprint index");
    match item {
        DrawItem::Track(i) => &b.tracks.get(i).expect("valid track index").uuid,
        DrawItem::ViaLayer(i, _) | DrawItem::ViaHole(i) => &b.vias.get(i).expect("valid via index").uuid,
        DrawItem::FpGraphic(i, g) => or(&fp(i).graphics[g].uuid, &fp(i).uuid),
        DrawItem::FpPadLayer(i, p, _) | DrawItem::FpPadHole(i, p) => or(&fp(i).pads[p].uuid, &fp(i).uuid),
        DrawItem::Graphic(i) => &b.graphics.get(i).expect("valid graphic index").uuid,
        DrawItem::Text(i) => &b.texts.get(i).expect("valid text index").uuid,
        DrawItem::Table(i) => &b.tables.get(i).expect("valid table index").uuid,
        DrawItem::ZoneFill(i, _) | DrawItem::ZoneOutline(i) => &b.zones.get(i).expect("valid zone index").uuid,
        DrawItem::WireBond(i, ..) => &b.wire_bonds.get(i).expect("valid wire bond index").uuid,
    }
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
    let mut buckets: BTreeMap<(SceneLayer, i64, i64), Vec<DrawItem>> = BTreeMap::new();
    for_each_item(b, only, |l, anchor, item| {
        let (ty, tx) = tile_of(anchor);
        buckets.entry((l, ty, tx)).or_default().push(item);
    });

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
        dst.outline_caps.extend(g.outline_caps);
        dst.tris.extend(g.tris);
        dst.tri_nets.extend(g.tri_nets);
        dst.tri_classes.extend(g.tri_classes);
        dst.classes_present |= g.classes_present;
        dst.outline_classes_present |= g.outline_classes_present;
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
                TrackGeom::Segment { a, b } => g.push_cap(a, b, r, t.net, ObjectClass::Track),
                TrackGeom::Arc { start, mid, end } => {
                    for w in arc_points(start, mid, end, ARC_ERR).windows(2) {
                        g.push_cap(w[0], w[1], r, t.net, ObjectClass::Track);
                    }
                }
            }
        }
        DrawItem::WireBond(idx, die, finger) => {
            let w = b.wire_bonds.get(idx).expect("valid wire bond index");
            add_wire_bond_to(g, die, finger, w.diameter, w.net);
        }
        DrawItem::ViaLayer(idx, l) => {
            let v = b.vias.get(idx).expect("valid via index");
            g.push_cap(v.pos, v.pos, (v.size_on(l) as f64 / 2e6) as f32, v.net, ObjectClass::Via);
        }
        DrawItem::ViaHole(idx) => {
            let v = b.vias.get(idx).expect("valid via index");
            g.push_cap(v.pos, v.pos, (v.drill as f64 / 2e6) as f32, NetId::NONE, ObjectClass::Via);
        }
        DrawItem::FpGraphic(fp_idx, g_idx) => {
            let f = b.footprints.get(fp_idx).expect("valid footprint index");
            let fp_class = if f.layer == LayerId::B_CU {
                ObjectClass::FootprintBack
            } else {
                ObjectClass::FootprintFront
            };
            let gr = &f.graphics[g_idx];
            let resolved = resolved_graphic(b, Some(f), gr);
            let cls = match &resolved.geom {
                GraphicGeom::Text { item, .. } => {
                    if !f.reference.is_empty() && (item.text == f.reference || item.text == "${REFERENCE}") {
                        ObjectClass::Reference
                    } else if !f.value.is_empty() && item.text == f.value {
                        ObjectClass::Value
                    } else {
                        ObjectClass::Text
                    }
                }
                _ => fp_class,
            };
            add_graphic_to(g, &resolved, fonts, cls);
        }
        DrawItem::FpPadLayer(fp_idx, p_idx, l) => {
            let f = b.footprints.get(fp_idx).expect("valid footprint index");
            let p = &f.pads[p_idx];
            add_pad_to(g, p, l, fonts, pad_class(p));
        }
        DrawItem::FpPadHole(fp_idx, p_idx) => {
            let f = b.footprints.get(fp_idx).expect("valid footprint index");
            let p = &f.pads[p_idx];
            if let Some(d) = &p.drill {
                let c = p.pos + d.offset.rotated(p.angle);
                let (w, h) = d.size;
                let half = Point::new((w - w.min(h)) / 2, (h - h.min(w)) / 2).rotated(p.angle);
                g.push_cap(c - half, c + half, (w.min(h) as f64 / 2e6) as f32, NetId::NONE, pad_class(p));
            }
        }
        DrawItem::Graphic(idx) => {
            let gr = b.graphics.get(idx).expect("valid graphic index");
            let resolved = resolved_graphic(b, None, gr);
            let cls = if matches!(resolved.geom, GraphicGeom::Text { .. }) {
                ObjectClass::Text
            } else {
                ObjectClass::Graphic
            };
            add_graphic_to(g, &resolved, fonts, cls);
        }
        DrawItem::Text(idx) => {
            let t = b.texts.get(idx).expect("valid text index");
            let t = resolved_text(b, None, t);
            crate::text::text_item(fonts, g, &t, Point::ZERO, 0.0, ObjectClass::Text);
        }
        DrawItem::Table(idx) => {
            let tb = b.tables.get(idx).expect("valid table index");
            let lay = tb.layout(b);
            let r = (lay.line_width as f64 / 2e6) as f32;
            for (a, c) in &lay.lines {
                g.push_cap(*a, *c, r, NetId::NONE, ObjectClass::Graphic);
            }
            for t in &lay.texts {
                crate::text::text_layout(g, t, ObjectClass::Text);
            }
        }
        DrawItem::ZoneFill(idx, fill_idx) => {
            let z = b.zones.get(idx).expect("valid zone index");
            let (_, pts) = &z.fills[fill_idx];
            if z.outline.is_empty() {
                fill_poly(g, &[pts.as_slice()], z.net, ObjectClass::Zone);
            } else {
                g.classes_present |= ObjectClass::Zone.bit();
                tessellate_rings(g, &[pts.as_slice()], z.net, ObjectClass::Zone as u32);
            }
        }
        DrawItem::ZoneOutline(idx) => {
            let z = b.zones.get(idx).expect("valid zone index");
            if z.outline.is_empty() {
                return;
            }
            g.classes_present |= ObjectClass::Zone.bit();
            g.outline_classes_present |= ObjectClass::Zone.bit();
            let mut normalized: Vec<Vec<Point>> = Vec::with_capacity(z.outline.len());
            for (ri, ring) in z.outline.iter().enumerate() {
                if ring.len() < 3 {
                    continue;
                }
                let mut r = ring.clone();
                let area = signed_area_2(&r);
                let want_pos = ri == 0;
                if (want_pos && area < 0.0) || (!want_pos && area > 0.0) {
                    r.reverse();
                }
                for i in 0..r.len() {
                    g.outline_caps.push(Capsule {
                        a: mm(r[i]),
                        b: mm(r[(i + 1) % r.len()]),
                        radius: 0.0,
                        net: z.net.0,
                        class_flags: (ObjectClass::Zone as u32)
                            | OUTLINE_ONLY_FLAG
                            | ZONE_BOUNDARY_FLAG,
                    });
                }
                normalized.push(r);
            }
            let refs: Vec<&[Point]> = normalized.iter().map(|r| r.as_slice()).collect();
            tessellate_rings(
                g,
                &refs,
                z.net,
                (ObjectClass::Zone as u32) | ZONE_OUTLINE_TRI_FLAG,
            );
        }
    }
}

impl Scene {
    pub fn build(b: &Board, fonts: &ticad_model::font::FontDb) -> Scene {
        let layers = build_layers(b, fonts, None)
            .into_iter()
            .filter(|(_, g)| !g.caps.is_empty() || !g.tris.is_empty() || !g.outline_caps.is_empty())
            .collect();
        Scene { layers, bbox_mm: board_bbox_mm(b), last_rev: None }
    }
}

/// Most dashes one wire bond is drawn with; longer bonds get longer dashes.
const BOND_MAX_DASHES: f64 = 64.0;

/// A wire bond: a dashed line of the wire's diameter with a round ball on the die pad and a
/// smaller stitch on the bond finger, so it differs from a track by pattern as well as colour
/// (UIG-045).
fn add_wire_bond_to(g: &mut LayerGeom, die: Point, finger: Point, diameter: i64, net: NetId) {
    let d = diameter.max(1) as f64;
    let (dx, dy) = ((finger.x - die.x) as f64, (finger.y - die.y) as f64);
    let len = dx.hypot(dy);
    let class = ObjectClass::WireBond;
    g.push_cap(die, die, (d * 1.5 / 1e6) as f32, net, class);
    g.push_cap(finger, finger, (d / 1e6) as f32, net, class);
    if len <= 0.0 {
        return;
    }
    let at = |s: f64| {
        let t = s / len;
        Point::new(die.x + (dx * t).round() as i64, die.y + (dy * t).round() as i64)
    };
    // The round caps add a diameter to each dash, so the visible gap is two diameters.
    let period = (9.0 * d).max(len / BOND_MAX_DASHES);
    let dash = period * 2.0 / 3.0;
    let mut s = 0.0;
    while s < len {
        g.push_cap(at(s), at((s + dash).min(len)), (d / 2e6) as f32, net, class);
        s += period;
    }
}

fn add_pad_to(g: &mut LayerGeom, p: &ticad_model::Pad, l: LayerId, fonts: &ticad_model::font::FontDb, class: ObjectClass) {
    let owned;
    let p = if p.padstack.is_per_layer() {
        owned = p.on_layer(l);
        &owned
    } else {
        p
    };
    match &p.shape {
        PadShape::Circle => g.push_cap(p.pos, p.pos, (p.size.0 as f64 / 2e6) as f32, p.net, class),
        PadShape::Oval => {
            let (w, h) = p.size;
            let r = w.min(h) / 2;
            let half = Point::new(w / 2 - r, h / 2 - r).rotated(p.angle);
            g.push_cap(p.pos - half, p.pos + half, (r as f64 / 1e6) as f32, p.net, class);
        }
        PadShape::Custom { prims, .. } => {
            fill_poly(g, &[pad_polygon(p, ARC_ERR).as_slice()], p.net, class);
            for prim in prims {
                let mut prim = prim.clone();
                prim.layer = l;
                prim.net = p.net;
                if matches!(prim.geom, GraphicGeom::Poly(_)) {
                    prim.filled = true;
                }
                add_graphic_to(g, &prim, fonts, class);
            }
        }
        _ => fill_poly(g, &[pad_polygon(p, ARC_ERR).as_slice()], p.net, class),
    }
}

fn add_graphic_to(g: &mut LayerGeom, gr: &Graphic, fonts: &ticad_model::font::FontDb, class: ObjectClass) {
    let r = (gr.width as f64 / 2e6) as f32;
    let net = gr.net;
    match &gr.geom {
        GraphicGeom::Simple(Shape::Segment { a, b }) => g.push_cap(*a, *b, r, net, class),
        GraphicGeom::Simple(Shape::Arc { start, mid, end }) => {
            for w in arc_points(*start, *mid, *end, ARC_ERR).windows(2) {
                g.push_cap(w[0], w[1], r, net, class);
            }
        }
        GraphicGeom::Simple(Shape::Circle { center, radius }) => {
            if gr.filled {
                g.push_cap(*center, *center, (*radius as f64 / 1e6) as f32 + r, net, class);
            } else {
                let pts = circle(*center, *radius);
                for i in 0..pts.len() {
                    g.push_cap(pts[i], pts[(i + 1) % pts.len()], r, net, class);
                }
            }
        }
        GraphicGeom::Simple(Shape::Rect { a, b }) => {
            let c = [*a, Point::new(b.x, a.y), *b, Point::new(a.x, b.y)];
            if gr.filled {
                fill_poly(g, &[&c], net, class);
            }
            if r > 0.0 || !gr.filled {
                for i in 0..4 {
                    g.push_cap(c[i], c[(i + 1) % 4], r, net, class);
                }
            }
        }
        GraphicGeom::Poly(pts) => {
            if gr.filled {
                fill_poly(g, &[pts.as_slice()], net, class);
            }
            if r > 0.0 {
                for i in 0..pts.len() {
                    g.push_cap(pts[i], pts[(i + 1) % pts.len()], r, net, class);
                }
            }
        }
        GraphicGeom::Text { item, .. } => crate::text::text_item(fonts, g, item, Point::ZERO, 0.0, class),
    }
}

fn pad_class(p: &ticad_model::Pad) -> ObjectClass {
    match p.kind {
        PadKind::ThruHole | PadKind::NpThruHole => ObjectClass::PadThru,
        _ if p.layers.contains(LayerId::B_CU) && !p.layers.contains(LayerId::F_CU) => {
            ObjectClass::PadBack
        }
        _ => ObjectClass::PadFront,
    }
}

pub(crate) fn cap(a: Point, b: Point, r: f32, net: NetId, class: ObjectClass) -> Capsule {
    Capsule { a: mm(a), b: mm(b), radius: r, net: net.0, class_flags: class as u32 }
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

fn signed_area_2(ring: &[Point]) -> f64 {
    let mut sum = 0.0f64;
    for i in 0..ring.len() {
        let a = ring[i];
        let b = ring[(i + 1) % ring.len()];
        sum += (a.x as f64) * (b.y as f64) - (b.x as f64) * (a.y as f64);
    }
    sum
}

pub(crate) fn fill_poly(g: &mut LayerGeom, rings: &[&[Point]], net: NetId, class: ObjectClass) {
    g.classes_present |= class.bit();
    for ring in rings {
        if ring.len() < 3 {
            continue;
        }
        for i in 0..ring.len() {
            g.push_outline_cap(ring[i], ring[(i + 1) % ring.len()], net, class);
        }
    }
    tessellate_rings(g, rings, net, class as u32);
}

fn tessellate_rings(g: &mut LayerGeom, rings: &[&[Point]], net: NetId, tri_class: u32) {
    let tris = triangulate(rings);
    let n = tris.len();
    g.tris.extend(tris);
    g.tri_nets.extend(std::iter::repeat_n(net.0, n));
    g.tri_classes.extend(std::iter::repeat_n(tri_class, n));
}

/// Triangle list (mm) filling `rings` by the non-zero rule; empty when lyon rejects them.
pub fn triangulate(rings: &[&[Point]]) -> Vec<[f32; 2]> {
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
        return Vec::new();
    }
    buf.indices.iter().map(|&i| buf.vertices[i as usize]).collect()
}
