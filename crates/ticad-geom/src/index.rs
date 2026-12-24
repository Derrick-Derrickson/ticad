//! Spatial index of every copper object on a board, per copper layer.

use crate::par::{one_task, par_items, Cancelled, NoCtx, TaskCtx};
use ticad_model::annot::vars::{resolved_graphic, resolved_text};
use crate::prim::*;
use crate::tiles::{build_layers, remap_tiles, Remap, tile_cells, tile_of, update_layer, LayerTiles, TileKey, TILE_NM};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;
use ticad_model::geom::pad_polygon;
use ticad_model::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ItemRef {
    Track(u32),
    Via(u32),
    Pad { fp: u32, pad: u32 },
    /// One filled polygon of a zone.
    ZoneFill { zone: u32, fill: u32 },
    /// Copper graphic (board-level or footprint-level).
    Graphic(u32),
    FpGraphic { fp: u32, idx: u32 },
    /// Board-level text or text box (`Board::texts`), on a copper layer.
    Text(u32),
    /// Board-level barcode or QR code (`Board::barcodes`), on a copper layer (REQ_OUT_126).
    Barcode(u32),
    /// Barcode of a footprint (footprint index, barcode index), on a copper layer.
    FpBarcode { fp: u32, idx: u32 },
    /// A footprint as a whole (for footprint-level rules and keep-outs).
    Footprint(u32),
}

/// Polygon with a y-slab edge index for fast containment and nearest-edge queries.
#[derive(Clone, Debug)]
pub struct FillPoly {
    pub pts: Vec<P>,
    slab_h: f64,
    y0: f64,
    slabs: Vec<Vec<u32>>,
}

impl FillPoly {
    pub fn new(pts: Vec<P>) -> FillPoly {
        let (mut y0, mut y1) = (f64::INFINITY, f64::NEG_INFINITY);
        for p in &pts {
            y0 = y0.min(p.y);
            y1 = y1.max(p.y);
        }
        let n = ((pts.len() as f64).sqrt().ceil() as usize).clamp(1, 4096);
        let slab_h = ((y1 - y0) / n as f64).max(1.0);
        let mut slabs = vec![Vec::new(); n + 1];
        let m = pts.len();
        for i in 0..m {
            let (a, b) = (pts[i], pts[(i + 1) % m]);
            let s0 = (((a.y.min(b.y)) - y0) / slab_h).floor().max(0.0) as usize;
            let s1 = ((((a.y.max(b.y)) - y0) / slab_h).floor() as usize).min(n);
            for s in &mut slabs[s0..=s1] {
                s.push(i as u32);
            }
        }
        FillPoly { pts, slab_h, y0, slabs }
    }
    pub fn edge(&self, i: u32) -> (P, P) {
        let m = self.pts.len();
        (self.pts[i as usize], self.pts[(i as usize + 1) % m])
    }
    pub fn contains(&self, p: P) -> bool {
        let s = ((p.y - self.y0) / self.slab_h).floor();
        if s < 0.0 || s as usize >= self.slabs.len() {
            return false;
        }
        let mut inside = false;
        for &i in &self.slabs[s as usize] {
            let (a, b) = self.edge(i);
            if (a.y > p.y) != (b.y > p.y) && p.x < (b.x - a.x) * (p.y - a.y) / (b.y - a.y) + a.x {
                inside = !inside;
            }
        }
        inside
    }
}

#[derive(Clone, Debug)]
pub struct CopperItem {
    pub item: ItemRef,
    pub net: NetId,
    pub layers: LayerSet,
    pub prims: Vec<Prim>,
    pub fill: Option<Arc<FillPoly>>,
    pub bbox: Rect,
    /// Only a drilled hole on these layers (via/pad not flashed there): no copper, never
    /// connects, checked with hole clearance.
    pub hole_only: bool,
    /// Extra nets this item legitimately joins (footprint copper graphics touching pads,
    /// net ties). Clearance/shorts against these nets are not violations.
    pub alt_nets: Vec<NetId>,
}

impl CopperItem {
    /// Does this item belong to (or legitimately join) net `n`?
    pub fn has_net(&self, n: NetId) -> bool {
        !n.is_none() && (self.net == n || self.alt_nets.contains(&n))
    }
    /// Representative points (used for containment tests against fills).
    fn probe_points(&self) -> Vec<P> {
        let mut v = Vec::new();
        for p in &self.prims {
            match p {
                Prim::Poly { pts } => v.extend(pts.iter().copied()),
                _ => {
                    let (a, b) = p.ends();
                    v.push(a);
                    v.push(b);
                }
            }
        }
        v
    }
}

/// Grid entry: item index + primitive (or fill edge) index.
type Entry = (u32, u32);

/// Multiply-rotate hasher (Fx-style) for small integer keys: the spatial grid is hashed
/// millions of times and the default SipHash dominated index build time.
#[derive(Default, Clone, Copy)]
pub struct FxHasher(u64);
impl std::hash::Hasher for FxHasher {
    fn finish(&self) -> u64 {
        self.0
    }
    fn write(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.write_u64(b as u64);
        }
    }
    fn write_u8(&mut self, n: u8) {
        self.write_u64(n as u64);
    }
    fn write_u32(&mut self, n: u32) {
        self.write_u64(n as u64);
    }
    fn write_i32(&mut self, n: i32) {
        self.write_u64(n as u32 as u64);
    }
    fn write_u64(&mut self, n: u64) {
        self.0 = (self.0.rotate_left(5) ^ n).wrapping_mul(0x51_7c_c1_b7_27_22_0a_95);
    }
    fn write_usize(&mut self, n: usize) {
        self.write_u64(n as u64);
    }
}
pub type FastHash = std::hash::BuildHasherDefault<FxHasher>;

const GRID_SHARDS: usize = 64;

fn grid_shard(l: u8, cx: i32, cy: i32) -> usize {
    let mut h = (l as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15);
    h = (h ^ cx as u32 as u64).wrapping_mul(0x517c_c1b7_2722_0a95);
    h = (h ^ cy as u32 as u64).wrapping_mul(0x517c_c1b7_2722_0a95);
    ((h >> 32) as usize) & (GRID_SHARDS - 1)
}

type GridKey = (u8, i32, i32);
type GridShard = HashMap<GridKey, Vec<Entry>, FastHash>;

/// Gap tolerance (nm) for considering two copper primitives electrically connected.
pub const CONNECTIVITY_EPS_NM: f64 = 0.5;

pub struct CopperIndex {
    /// Every item: tracks, vias, pads, graphics, then zone fills (from `fills`, at `fill_base`).
    pub items: Vec<CopperItem>,
    cell: i64,
    /// Sharded grid of the non-fill items.
    grid: Vec<GridShard>,
    /// Zone fills with their own grid (ids relative to `fill_base`). Fills change only when
    /// zones are refilled, so this part is shared between rebuilds after ordinary edits.
    fills: Arc<FillPart>,
    fill_base: u32,
}

/// The zone-fill part of an index.
struct FillPart {
    /// Fingerprint of the zone fills this was built from.
    key: u64,
    items: Vec<CopperItem>,
    grid: GridShard,
    /// Fill ids (relative) per layer, for containment queries.
    by_layer: HashMap<u8, Vec<u32>>,
}

/// Fingerprint of everything the fill part depends on.
fn fills_key(b: &Board) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = FxHasher::default();
    for (zi, z) in b.zones.iter().enumerate() {
        if z.keepout.is_some() {
            continue;
        }
        (zi, z.net.0, z.fills.len()).hash(&mut h);
        for (l, pts) in z.fills.iter() {
            (l.0, pts.len()).hash(&mut h);
            for p in pts {
                h.write_i64(p.x);
                h.write_i64(p.y);
            }
        }
    }
    h.finish()
}

impl FillPart {
    fn build(b: &Board, cell: i64) -> FillPart {
        use rayon::prelude::*;
        let fills: Vec<(usize, usize, &Zone, LayerId, &Vec<Point>)> = b
            .zones
            .iter()
            .enumerate()
            .filter(|(_, z)| z.keepout.is_none())
            .flat_map(|(zi, z)| z.fills.iter().enumerate().filter(|(_, (_, pts))| pts.len() >= 3).map(move |(k, (l, pts))| (zi, k, z, *l, pts)))
            .collect();
        let built: Vec<(CopperItem, Vec<(GridKey, u32)>)> = fills
            .par_iter()
            .map(|&(zi, k, z, l, pts)| {
                let fill = Arc::new(FillPoly::new(pts.iter().map(|p| P::from(*p)).collect()));
                let mut bb = Rect::EMPTY;
                let mut entries = Vec::new();
                for e in 0..fill.pts.len() as u32 {
                    let (a, b) = fill.edge(e);
                    let r = Prim::Cap { a, b, r: 0.0 }.bbox();
                    bb = bb.union(&r);
                    cells(cell, &r, |cx, cy| {
                        entries.push(((l.0, cx, cy), e));
                    });
                }
                let it = CopperItem {
                    item: ItemRef::ZoneFill { zone: zi as u32, fill: k as u32 },
                    net: z.net,
                    layers: LayerSet::single(l),
                    prims: Vec::new(),
                    fill: Some(fill),
                    bbox: bb,
                    hole_only: false,
                    alt_nets: Vec::new(),
                };
                (it, entries)
            })
            .collect();
        let mut part = FillPart { key: fills_key(b), items: Vec::with_capacity(built.len()), grid: HashMap::default(), by_layer: HashMap::new() };
        for (it, entries) in built {
            let id = part.items.len() as u32;
            for l in it.layers.iter() {
                part.by_layer.entry(l.0).or_default().push(id);
            }
            for (k, e) in entries {
                part.grid.entry(k).or_default().push((id, e));
            }
            part.items.push(it);
        }
        part
    }
}


/// Chord tolerance for arcs, nm.
pub const ARC_ERR: f64 = 1_000.0;

impl CopperIndex {
    pub fn build(b: &Board) -> CopperIndex {
        Self::build_reusing_in(b, None, &NoCtx).expect("no cancellation")
    }

    /// Build the index for `b`, running its chunked tasks through `ctx` (T1.158).
    pub fn build_in(b: &Board, ctx: &dyn TaskCtx) -> Result<CopperIndex, Cancelled> {
        Self::build_reusing_in(b, None, ctx)
    }

    /// Build the index for `b`, reusing the zone-fill part of `prev` when the fills are
    /// unchanged (the common case after an edit: only tracks, vias or footprints moved).
    pub fn rebuild(&self, b: &Board) -> CopperIndex {
        Self::build_reusing_in(b, Some(self), &NoCtx).expect("no cancellation")
    }

    /// Did the last build reuse `prev`'s fills? (For tests.)
    pub fn shares_fills_with(&self, other: &CopperIndex) -> bool {
        Arc::ptr_eq(&self.fills, &other.fills)
    }

    fn build_reusing_in(b: &Board, prev: Option<&CopperIndex>, ctx: &dyn TaskCtx) -> Result<CopperIndex, Cancelled> {
        const CELL: i64 = 1_000_000;
        const TRACK_CHUNK: usize = 1_000;
        const VIA_CHUNK: usize = 1_000;
        const FP_CHUNK: usize = 250;

        let copper = b.copper_layers();
        let stack = b.copper_stack();
        let has_unused_removal = b.vias.iter().any(|v| v.unused.remove)
            || b.footprints.iter().any(|f| f.pads.iter().any(|p| p.kind == PadKind::ThruHole && p.unused.remove));

        // 1. Tracks (chunked).
        let track_ranges: Vec<std::ops::Range<usize>> = (0..b.tracks.len()).step_by(TRACK_CHUNK).map(|s| s..(s + TRACK_CHUNK).min(b.tracks.len())).collect();
        let track_parts = par_items(&track_ranges, ctx, |_, r, _| {
            let mut its = Vec::with_capacity(r.len());
            for i in r.clone() {
                let t = &b.tracks[i];
                its.push(CopperItem {
                    item: ItemRef::Track(i as u32),
                    net: t.net,
                    layers: LayerSet::single(t.layer),
                    prims: track_prims(t),
                    fill: None,
                    bbox: Rect::EMPTY,
                    hole_only: false,
                    alt_nets: Vec::new(),
                });
            }
            its
        })?;

        // 2. Vias (chunked). When unused-layer removal is enabled, emit only unconditionally
        // kept layers first so the spatial index can evaluate full copper connectivity.
        let via_ranges: Vec<std::ops::Range<usize>> = (0..b.vias.len()).step_by(VIA_CHUNK).map(|s| s..(s + VIA_CHUNK).min(b.vias.len())).collect();
        let via_parts = par_items(&via_ranges, ctx, |_, r, _| {
            let mut out = Vec::with_capacity(r.len());
            for i in r.clone() {
                let v = &b.vias[i];
                let span = via_layers(&stack, v);
                let (flash, holes) = if v.unused.remove {
                    (split_flash(span, &v.unused, (v.layers.0, v.layers.1), |_| false).0, LayerSet::EMPTY)
                } else {
                    (span, LayerSet::EMPTY)
                };
                let before = out.len();
                push_via_items(v, i as u32, flash, holes, &mut out);
                if v.unused.remove && out.len() == before {
                    out.push(CopperItem {
                        item: ItemRef::Via(i as u32),
                        net: v.net,
                        layers: LayerSet::EMPTY,
                        prims: Vec::new(),
                        fill: None,
                        bbox: Rect::EMPTY,
                        hole_only: false,
                        alt_nets: Vec::new(),
                    });
                }
            }
            out
        })?;

        // 3. Footprints: pads and footprint graphics (chunked).
        let fp_ranges: Vec<std::ops::Range<usize>> = (0..b.footprints.len()).step_by(FP_CHUNK).map(|s| s..(s + FP_CHUNK).min(b.footprints.len())).collect();
        let fp_parts = par_items(&fp_ranges, ctx, |_, r, _| {
            let mut out = Vec::new();
            for fi in r.clone() {
                let f = &b.footprints[fi];
                for (pi, p) in f.pads.iter().enumerate() {
                    let layers = p.layers.intersect(copper);
                    if layers.is_empty() || p.kind == PadKind::NpThruHole || p.kind.is_aperture_only() {
                        continue;
                    }
                    let ends_pair = (stack[0], *stack.last().unwrap());
                    let (flash, holes) = if p.kind == PadKind::ThruHole && p.unused.remove {
                        (split_flash(layers, &p.unused, ends_pair, |_| false).0, LayerSet::EMPTY)
                    } else {
                        (layers, LayerSet::EMPTY)
                    };
                    let before = out.len();
                    push_pad_items(p, fi as u32, pi as u32, flash, holes, &mut out);
                    if p.kind == PadKind::ThruHole && p.unused.remove && out.len() == before {
                        out.push(CopperItem {
                            item: ItemRef::Pad { fp: fi as u32, pad: pi as u32 },
                            net: p.net,
                            layers: LayerSet::EMPTY,
                            prims: Vec::new(),
                            fill: None,
                            bbox: Rect::EMPTY,
                            hole_only: false,
                            alt_nets: Vec::new(),
                        });
                    }
                }
                for (gi, g) in f.board_graphics() {
                    if g.layer.is_copper() {
                        let prims = graphic_prims(&resolved_graphic(b, Some(f), g));
                        // Net-tie footprints: a copper graphic joins the nets of the pads it touches, but only
                        // when every pad it touches is a member of one net-tie group of the footprint.
                        let mut nets: Vec<NetId> = Vec::new();
                        let mut touched: Vec<&Pad> = Vec::new();
                        if !f.net_tie_groups.is_empty() {
                            for p in f.pads.iter().filter(|p| p.layers.contains(g.layer) && !p.net.is_none()) {
                                let pp = pad_prims(p);
                                if prims.iter().any(|a| pp.iter().any(|b| crate::prim::gap(a, b) <= 1.0)) {
                                    touched.push(p);
                                }
                            }
                            let one_group = f.net_tie_groups.iter().any(|grp| touched.iter().all(|p| grp.contains(&p.number)));
                            if one_group {
                                for p in &touched {
                                    if !nets.contains(&p.net) {
                                        nets.push(p.net);
                                    }
                                }
                            }
                        }
                        let net = if g.net.is_none() { nets.first().copied().unwrap_or(NetId::NONE) } else { g.net };
                        out.push(CopperItem {
                            item: ItemRef::FpGraphic { fp: fi as u32, idx: gi as u32 },
                            net,
                            alt_nets: nets,
                            layers: LayerSet::single(g.layer),
                            prims,
                            fill: None,
                            bbox: Rect::EMPTY,
                            hole_only: false,
                        });
                    }
                }
            }
            out
        })?;

        // 4. Texts, barcodes, board graphics, and fills.
        let (items, fills) = one_task(ctx, move || {
            let cap = track_parts.iter().map(|v| v.len()).sum::<usize>()
                + via_parts.iter().map(|v| v.len()).sum::<usize>()
                + fp_parts.iter().map(|v| v.len()).sum::<usize>();
            let mut items = Vec::with_capacity(cap);
            for its in track_parts {
                items.extend(its);
            }
            for part in via_parts {
                items.extend(part);
            }
            for part in fp_parts {
                items.extend(part);
            }
            for (ti, t) in b.texts.iter().enumerate() {
                if t.layer.is_copper() {
                    items.push(CopperItem {
                        item: ItemRef::Text(ti as u32),
                        net: NetId::NONE,
                        layers: LayerSet::single(t.layer),
                        prims: text_prims(&resolved_text(b, None, t)),
                        fill: None,
                        bbox: Rect::EMPTY,
                        hole_only: false,
                        alt_nets: Vec::new(),
                    });
                }
            }
            // Copper barcodes are drawn as their dark cells, with the net of text and graphics: none.
            for (bi, bc) in b.barcodes.iter().enumerate() {
                if bc.layer.is_copper()
                    && let Ok(l) = bc.layout_in(b, None) {
                        items.push(barcode_item(ItemRef::Barcode(bi as u32), &l));
                    }
            }
            for (fi, f) in b.footprints.iter().enumerate() {
                for (bi, bc) in f.barcodes.iter().enumerate() {
                    if bc.layer.is_copper()
                        && let Ok(l) = bc.layout_in(b, Some(f)) {
                            items.push(barcode_item(ItemRef::FpBarcode { fp: fi as u32, idx: bi as u32 }, &l));
                        }
                }
            }
            for (gi, g) in b.graphics.iter().enumerate() {
                if g.layer.is_copper() {
                    items.push(CopperItem {
                        item: ItemRef::Graphic(gi as u32),
                        net: g.net,
                        layers: LayerSet::single(g.layer),
                        prims: graphic_prims(&resolved_graphic(b, None, g)),
                        fill: None,
                        bbox: Rect::EMPTY,
                        hole_only: false,
                        alt_nets: Vec::new(),
                    });
                }
            }
            let fills = match prev {
                Some(p) if p.cell == CELL && p.fills.key == fills_key(b) => p.fills.clone(),
                _ => Arc::new(FillPart::build(b, CELL)),
            };
            (items, fills)
        })?;

        // 5. Build spatial index.
        let idx = build_grid(items, fills.clone(), CELL, ctx)?;
        if !has_unused_removal {
            return Ok(idx);
        }

        // 6. Unused-layer pad removal: evaluate full copper connectivity against the spatial index
        // so `split_flash` and `ticad_conn::copper_on` use the exact same predicate.
        let ends_pair = (stack[0], *stack.last().unwrap());
        let (vp_entries, vp_grid) = build_via_pad_grid(b, &stack, copper, CELL);

        let via_splits: Vec<(usize, LayerSet, LayerSet)> = par_items(
            &(0..b.vias.len()).filter(|&i| b.vias[i].unused.remove).collect::<Vec<_>>(),
            ctx,
            |_, &i, _| {
                let v = &b.vias[i];
                let item = ItemRef::Via(i as u32);
                let span = via_layers(&stack, v);
                let hole_prims = via_hole_prims(v);
                let full_bbox = via_full_bbox(v, span);
                let vp_hit_layers = has_via_pad_hit(b, ends_pair, &vp_entries, &vp_grid, CELL, item, v.net, span, full_bbox);
                let mut cand = Vec::new();
                let (flash, holes) = split_flash(span, &v.unused, (v.layers.0, v.layers.1), |l| {
                    vp_hit_layers.contains(l) || is_layer_connected(&idx, item, v.net, v.pos, l, &hole_prims, &mut cand)
                });
                (i, flash, holes)
            },
        )?;
        let via_map: HashMap<u32, (LayerSet, LayerSet)> = via_splits.into_iter().map(|(i, f, h)| (i as u32, (f, h))).collect();

        let pad_targets: Vec<(u32, u32)> = b
            .footprints
            .iter()
            .enumerate()
            .flat_map(|(fi, f)| {
                f.pads
                    .iter()
                    .enumerate()
                    .filter(|(_, p)| p.kind == PadKind::ThruHole && p.unused.remove)
                    .map(move |(pi, _)| (fi as u32, pi as u32))
            })
            .collect();
        let pad_splits: Vec<((u32, u32), LayerSet, LayerSet)> = par_items(&pad_targets, ctx, |_, &(fi, pi), _| {
            let p = &b.footprints[fi as usize].pads[pi as usize];
            let item = ItemRef::Pad { fp: fi, pad: pi };
            let layers = p.layers.intersect(copper);
            let hole_prims = pad_hole_prims(p);
            let full_bbox = pad_full_bbox(p, layers, &hole_prims);
            let vp_hit_layers = has_via_pad_hit(b, ends_pair, &vp_entries, &vp_grid, CELL, item, p.net, layers, full_bbox);
            let mut cand = Vec::new();
            let (flash, holes) = split_flash(layers, &p.unused, ends_pair, |l| {
                vp_hit_layers.contains(l) || is_layer_connected(&idx, item, p.net, p.pos, l, &hole_prims, &mut cand)
            });
            ((fi, pi), flash, holes)
        })?;
        let pad_map: HashMap<(u32, u32), (LayerSet, LayerSet)> = pad_splits.into_iter().map(|(k, f, h)| (k, (f, h))).collect();

        let mut new_items = Vec::with_capacity(idx.fill_base as usize);
        let mut seen_via: std::collections::HashSet<u32> = std::collections::HashSet::new();
        let mut seen_pad: std::collections::HashSet<(u32, u32)> = std::collections::HashSet::new();
        for it in idx.items.into_iter().take(idx.fill_base as usize) {
            match it.item {
                ItemRef::Via(i) if via_map.contains_key(&i) => {
                    if seen_via.insert(i) {
                        let (flash, holes) = via_map[&i];
                        push_via_items(&b.vias[i as usize], i, flash, holes, &mut new_items);
                    }
                }
                ItemRef::Pad { fp, pad } if pad_map.contains_key(&(fp, pad)) => {
                    if seen_pad.insert((fp, pad)) {
                        let (flash, holes) = pad_map[&(fp, pad)];
                        push_pad_items(&b.footprints[fp as usize].pads[pad as usize], fp, pad, flash, holes, &mut new_items);
                    }
                }
                _ => new_items.push(it),
            }
        }
        build_grid(new_items, fills, CELL, ctx)
    }

    fn for_cells(&self, r: &Rect, f: impl FnMut(i32, i32)) {
        cells(self.cell, r, f)
    }
}

/// The copper item of a barcode: one filled polygon per dark cell, on the barcode's layer, with
/// no net (a barcode joins nothing; a short with a track is a DRC matter).
fn barcode_item(item: ItemRef, l: &ticad_model::annot::BarcodeLayout) -> CopperItem {
    CopperItem {
        item,
        net: NetId::NONE,
        layers: LayerSet::single(l.layer),
        prims: l.cells.iter().map(|r| Prim::Poly { pts: r.iter().map(|p| P::from(*p)).collect() }).collect(),
        fill: None,
        bbox: Rect::EMPTY,
        hole_only: false,
        alt_nets: Vec::new(),
    }
}

fn push_via_items(v: &Via, i: u32, flash: LayerSet, holes: LayerSet, out: &mut Vec<CopperItem>) {
    let groups: Vec<(LayerSet, Nm)> = if v.padstack.is_per_layer() {
        flash.iter().map(|l| (LayerSet::single(l), v.size_on(l))).collect()
    } else if !flash.is_empty() {
        vec![(flash, v.size)]
    } else {
        Vec::new()
    };
    for (layers, size) in groups {
        out.push(CopperItem {
            item: ItemRef::Via(i),
            net: v.net,
            layers,
            prims: vec![Prim::cap(v.pos, v.pos, size / 2)],
            fill: None,
            bbox: Rect::EMPTY,
            hole_only: false,
            alt_nets: Vec::new(),
        });
    }
    if !holes.is_empty() {
        out.push(CopperItem {
            item: ItemRef::Via(i),
            net: v.net,
            layers: holes,
            prims: vec![Prim::cap(v.pos, v.pos, v.drill / 2)],
            fill: None,
            bbox: Rect::EMPTY,
            hole_only: true,
            alt_nets: Vec::new(),
        });
    }
}

fn push_pad_items(p: &Pad, fi: u32, pi: u32, flash: LayerSet, holes: LayerSet, out: &mut Vec<CopperItem>) {
    let groups: Vec<(LayerSet, Vec<Prim>)> = if p.padstack.is_per_layer() {
        flash.iter().map(|l| (LayerSet::single(l), pad_prims(&p.on_layer(l)))).collect()
    } else if !flash.is_empty() {
        vec![(flash, pad_prims(p))]
    } else {
        Vec::new()
    };
    for (layers, prims) in groups {
        out.push(CopperItem {
            item: ItemRef::Pad { fp: fi, pad: pi },
            net: p.net,
            layers,
            prims,
            fill: None,
            bbox: Rect::EMPTY,
            hole_only: false,
            alt_nets: Vec::new(),
        });
    }
    if !holes.is_empty()
        && let prims = pad_hole_prims(p)
        && !prims.is_empty()
    {
        out.push(CopperItem {
            item: ItemRef::Pad { fp: fi, pad: pi },
            net: p.net,
            layers: holes,
            prims,
            fill: None,
            bbox: Rect::EMPTY,
            hole_only: true,
            alt_nets: Vec::new(),
        });
    }
}

fn via_hole_prims(v: &Via) -> [Prim; 1] {
    [Prim::cap(v.pos, v.pos, v.drill / 2)]
}

fn pad_hole_prims(p: &Pad) -> Vec<Prim> {
    let Some(d) = &p.drill else {
        return Vec::new();
    };
    let c = p.pos + d.offset.rotated(p.angle);
    let (w, h) = d.size;
    let half = Point::new((w - w.min(h)) / 2, (h - h.min(w)) / 2).rotated(p.angle);
    vec![Prim::cap(c - half, c + half, w.min(h) / 2)]
}

fn via_full_bbox(v: &Via, span: LayerSet) -> Rect {
    let max_d = span.iter().map(|l| v.size_on(l)).fold(v.drill, Nm::max);
    Prim::cap(v.pos, v.pos, max_d / 2).bbox()
}

fn pad_full_bbox(p: &Pad, layers: LayerSet, hole_prims: &[Prim]) -> Rect {
    let mut bb = Rect::EMPTY;
    if p.padstack.is_per_layer() {
        for l in layers.iter() {
            for pr in pad_prims(&p.on_layer(l)) {
                bb = bb.union(&pr.bbox());
            }
        }
    } else {
        for pr in pad_prims(p) {
            bb = bb.union(&pr.bbox());
        }
    }
    for pr in hole_prims {
        bb = bb.union(&pr.bbox());
    }
    bb
}

struct ViaPadEntry {
    item: ItemRef,
    net: NetId,
    layers: LayerSet,
    bbox: Rect,
}

type ViaPadGrid = HashMap<(u32, i32, i32), Vec<u32>>;

fn build_via_pad_grid(b: &Board, stack: &[LayerId], copper: LayerSet, cell: i64) -> (Vec<ViaPadEntry>, ViaPadGrid) {
    let mut entries = Vec::new();
    let mut grid = ViaPadGrid::new();
    let mut push = |item: ItemRef, net: NetId, layers: LayerSet, bbox: Rect| {
        if net.is_none() || layers.is_empty() || bbox.is_empty() {
            return;
        }
        let id = entries.len() as u32;
        cells(cell, &bbox.inflate(1), |cx, cy| {
            grid.entry((net.0, cx, cy)).or_default().push(id);
        });
        entries.push(ViaPadEntry { item, net, layers, bbox });
    };
    for (i, v) in b.vias.iter().enumerate() {
        let span = via_layers(stack, v);
        push(ItemRef::Via(i as u32), v.net, span, via_full_bbox(v, span));
    }
    for (fi, f) in b.footprints.iter().enumerate() {
        for (pi, p) in f.pads.iter().enumerate() {
            let layers = p.layers.intersect(copper);
            if layers.is_empty() || p.kind == PadKind::NpThruHole || p.kind.is_aperture_only() {
                continue;
            }
            let hp = pad_hole_prims(p);
            push(ItemRef::Pad { fp: fi as u32, pad: pi as u32 }, p.net, layers, pad_full_bbox(p, layers, &hp));
        }
    }
    (entries, grid)
}

fn effective_via_pad_prims(b: &Board, ends_pair: (LayerId, LayerId), item: ItemRef, layer: LayerId) -> Vec<Prim> {
    match item {
        ItemRef::Via(i) => {
            let v = &b.vias[i as usize];
            let uncond = !v.unused.remove || (v.unused.keep_end_layers && (layer == v.layers.0 || layer == v.layers.1));
            if uncond {
                vec![Prim::cap(v.pos, v.pos, v.size_on(layer) / 2)]
            } else {
                via_hole_prims(v).to_vec()
            }
        }
        ItemRef::Pad { fp, pad } => {
            let p = &b.footprints[fp as usize].pads[pad as usize];
            let uncond = p.kind != PadKind::ThruHole
                || !p.unused.remove
                || (p.unused.keep_end_layers && (layer == ends_pair.0 || layer == ends_pair.1));
            if uncond {
                if p.padstack.is_per_layer() { pad_prims(&p.on_layer(layer)) } else { pad_prims(p) }
            } else {
                pad_hole_prims(p)
            }
        }
        _ => Vec::new(),
    }
}

#[allow(clippy::too_many_arguments)]
fn has_via_pad_hit(
    b: &Board,
    ends_pair: (LayerId, LayerId),
    vp_entries: &[ViaPadEntry],
    vp_grid: &ViaPadGrid,
    cell: i64,
    item: ItemRef,
    net: NetId,
    layers_a: LayerSet,
    bbox_a: Rect,
) -> LayerSet {
    if net.is_none() || layers_a.is_empty() || bbox_a.is_empty() {
        return LayerSet::EMPTY;
    }
    let query_bb = bbox_a.inflate(1);
    let mut cands: Vec<u32> = Vec::new();
    cells(cell, &query_bb, |cx, cy| {
        if let Some(list) = vp_grid.get(&(net.0, cx, cy)) {
            cands.extend_from_slice(list);
        }
    });
    if cands.is_empty() {
        return LayerSet::EMPTY;
    }
    cands.sort_unstable();
    cands.dedup();
    let mut hit_layers = LayerSet::EMPTY;
    for &ei in &cands {
        let eb = &vp_entries[ei as usize];
        if eb.item == item || eb.net != net || !eb.bbox.intersects(&query_bb) {
            continue;
        }
        let common = layers_a.intersect(eb.layers);
        for l in common.iter() {
            let pa = effective_via_pad_prims(b, ends_pair, item, l);
            let pb = effective_via_pad_prims(b, ends_pair, eb.item, l);
            if pa.iter().any(|a| pb.iter().any(|c| crate::prim::strictly_overlap(a, c))) {
                hit_layers = hit_layers.union(eb.layers);
                break;
            }
        }
    }
    hit_layers
}

fn is_layer_connected(
    idx: &CopperIndex,
    item: ItemRef,
    net: NetId,
    anchor: Point,
    layer: LayerId,
    hole_prims: &[Prim],
    cand: &mut Vec<(u32, u32)>,
) -> bool {
    if net.is_none() {
        return false;
    }
    let mut r = Rect::EMPTY;
    for p in hole_prims {
        r = r.union(&p.bbox());
    }
    if !r.is_empty() {
        r = r.inflate(1);
        cand.clear();
        idx.query_nonfill(layer, &r, cand);
        for &(j, _) in cand.iter() {
            let jt = &idx.items[j as usize];
            if jt.hole_only || jt.item == item || !(jt.net == net || jt.has_net(net)) || !jt.bbox.intersects(&r) {
                continue;
            }
            // KiCad 10's connectivity rule (CN_VISITOR in connectivity_algo.cpp, used by
            // PAD/VIA::FlashLayer via IsConnectedOnLayer): a conditionally flashed pad or via
            // collides using its HOLE shape (drill size, rotated drill offset, oval/slot drill
            // as a capsule) rather than its copper annulus. Tracks and arcs connect only when
            // their copper strictly overlaps the hole (touching at the drill radius does not
            // count); netted graphic shapes do not count.
            if matches!(jt.item, ItemRef::Track(_)) && idx.gap_prims_item(hole_prims, layer, j, 1.0) < crate::prim::STRICT_OVERLAP_GAP_NM {
                return true;
            }
        }
    }
    idx.net_fills_containing(layer, net, anchor.into()).next().is_some()
}

fn build_grid(mut items: Vec<CopperItem>, fills: Arc<FillPart>, cell: i64, ctx: &dyn TaskCtx) -> Result<CopperIndex, Cancelled> {
    const GRID_CHUNK: usize = 500;
    let item_ranges: Vec<std::ops::Range<usize>> = (0..items.len()).step_by(GRID_CHUNK).map(|s| s..(s + GRID_CHUNK).min(items.len())).collect();
    let grid_batches = par_items(&item_ranges, ctx, |_, r, _| {
        let mut bboxes = Vec::with_capacity(r.len());
        let mut entries: Vec<Vec<(GridKey, Entry)>> = vec![Vec::new(); GRID_SHARDS];
        for id in r.clone() {
            let it = &items[id];
            let mut bb = Rect::EMPTY;
            let mut boxes: Vec<(u32, Rect)> = Vec::with_capacity(it.prims.len());
            for (k, p) in it.prims.iter().enumerate() {
                let pr = p.bbox();
                bb = bb.union(&pr);
                boxes.push((k as u32, pr));
            }
            bboxes.push((id, bb));
            for l in it.layers.iter() {
                for &(k, ref pr) in &boxes {
                    cells(cell, pr, |cx, cy| {
                        entries[grid_shard(l.0, cx, cy)].push(((l.0, cx, cy), (id as u32, k)));
                    });
                }
            }
        }
        (bboxes, entries)
    })?;

    let shard_ids: Vec<usize> = (0..GRID_SHARDS).collect();
    let grid: Vec<GridShard> = par_items(&shard_ids, ctx, |_, &s, _| {
        let mut g: GridShard = HashMap::with_capacity_and_hasher(1024, FastHash::default());
        for (_, shards) in &grid_batches {
            for &(k, e) in &shards[s] {
                g.entry(k).or_default().push(e);
            }
        }
        g
    })?;
    for (bboxes, _) in grid_batches {
        for (id, bb) in bboxes {
            items[id].bbox = bb;
        }
    }

    let fill_base = items.len() as u32;
    items.extend(fills.items.iter().cloned());
    Ok(CopperIndex { items, cell, grid, fills, fill_base })
}

fn cells(c: i64, r: &Rect, mut f: impl FnMut(i32, i32)) {
    {
        let (x0, x1) = (r.min.x.div_euclid(c) as i32, r.max.x.div_euclid(c) as i32);
        let (y0, y1) = (r.min.y.div_euclid(c) as i32, r.max.y.div_euclid(c) as i32);
        for cy in y0..=y1 {
            for cx in x0..=x1 {
                f(cx, cy);
            }
        }
    }
}

impl CopperIndex {
    /// All (item, prim) entries on `layer` whose cells overlap `r`. May contain duplicates.
    pub fn query(&self, layer: LayerId, r: &Rect, out: &mut Vec<Entry>) {
        let fg = &self.fills.grid;
        let base = self.fill_base;
        self.for_cells(r, |cx, cy| {
            if let Some(v) = self.grid[grid_shard(layer.0, cx, cy)].get(&(layer.0, cx, cy)) {
                out.extend_from_slice(v);
            }
            if let Some(v) = fg.get(&(layer.0, cx, cy)) {
                out.extend(v.iter().map(|&(i, k)| (i + base, k)));
            }
        });
    }

    /// Like `query`, but only non-fill items.
    pub fn query_nonfill(&self, layer: LayerId, r: &Rect, out: &mut Vec<Entry>) {
        self.for_cells(r, |cx, cy| {
            if let Some(v) = self.grid[grid_shard(layer.0, cx, cy)].get(&(layer.0, cx, cy)) {
                out.extend_from_slice(v);
            }
        });
    }

    /// Like `query`, but only zone-fill edges.
    pub fn query_fills(&self, layer: LayerId, r: &Rect, out: &mut Vec<Entry>) {
        let (fg, base) = (&self.fills.grid, self.fill_base);
        if fg.is_empty() {
            return;
        }
        self.for_cells(r, |cx, cy| {
            if let Some(v) = fg.get(&(layer.0, cx, cy)) {
                out.extend(v.iter().map(|&(i, k)| (i + base, k)));
            }
        });
    }

    /// Distinct items on `layer` with geometry possibly within `r`.
    pub fn query_items(&self, layer: LayerId, r: &Rect) -> Vec<u32> {
        let mut v = Vec::new();
        self.query(layer, r, &mut v);
        let mut ids: Vec<u32> = v.into_iter().map(|e| e.0).collect();
        ids.sort_unstable();
        ids.dedup();
        ids.retain(|&i| self.items[i as usize].bbox.intersects(r));
        // Fills: interior cells have no edges, so also test fills whose bbox contains r.
        ids
    }

    /// Whether [`query_items`](Self::query_items) returns non-fill item `id` for `(layer, r)`:
    /// the item is on `layer`, one of its primitives shares a grid cell with `r`, and its box
    /// meets `r`. The exact integer test a stage that only found candidates confirms them with.
    pub fn item_in_query(&self, id: u32, layer: LayerId, r: &Rect) -> bool {
        let it = &self.items[id as usize];
        if it.fill.is_some() || !it.layers.contains(layer) || !it.bbox.intersects(r) {
            return false;
        }
        let c = self.cell;
        let span = |b: &Rect| ((b.min.x.div_euclid(c) as i32, b.max.x.div_euclid(c) as i32), (b.min.y.div_euclid(c) as i32, b.max.y.div_euclid(c) as i32));
        let ((rx0, rx1), (ry0, ry1)) = span(r);
        it.prims.iter().any(|p| {
            let ((x0, x1), (y0, y1)) = span(&p.bbox());
            x0 <= rx1 && rx0 <= x1 && y0 <= ry1 && ry0 <= y1
        })
    }

    /// Fill items of net `net` on `layer` that contain point p.
    pub fn net_fills_containing(&self, layer: LayerId, net: NetId, p: P) -> impl Iterator<Item = u32> + '_ {
        let pt = Point::new(p.x as i64, p.y as i64);
        self.fills_on(layer).filter(move |&i| {
            let it = &self.items[i as usize];
            it.net == net && it.bbox.contains(pt) && it.fill.as_ref().unwrap().contains(p)
        })
    }

    /// Every zone-fill item on `layer`.
    pub fn fills_on(&self, layer: LayerId) -> impl Iterator<Item = u32> + '_ {
        let base = self.fill_base;
        self.fills.by_layer.get(&layer.0).into_iter().flat_map(move |v| v.iter().map(move |&i| i + base))
    }

    /// Fill items on `layer` that contain point p.
    pub fn fills_containing(&self, layer: LayerId, p: P) -> Vec<u32> {
        let pt = Point::new(p.x as i64, p.y as i64);
        let base = self.fill_base;
        self.fills
            .by_layer
            .get(&layer.0)
            .map(|v| {
                v.iter()
                    .map(|&i| i + base)
                    .filter(|&i| {
                        let it = &self.items[i as usize];
                        it.bbox.contains(pt) && it.fill.as_ref().unwrap().contains(p)
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    /// Gap between a (non-fill) primitive set and an item, considering only geometry within
    /// `maxd` (returns `f64::INFINITY` if farther). `layer` restricts fill containment checks.
    pub fn gap_prims_item(&self, prims: &[Prim], layer: LayerId, j: u32, maxd: f64) -> f64 {
        let it = &self.items[j as usize];
        match &it.fill {
            None => {
                let mut best = f64::INFINITY;
                for p in prims {
                    for q in &it.prims {
                        best = best.min(gap(p, q));
                    }
                }
                best
            }
            Some(f) => {
                let _ = layer;
                // Inside the fill?
                for p in prims {
                    let probe = p.anchor();
                    if f.contains(probe) {
                        return 0.0;
                    }
                }
                // Nearest fill edges, found via the grid.
                let mut best = f64::INFINITY;
                let mut near = Vec::new();
                for p in prims {
                    let r = p.bbox().inflate(maxd.ceil() as i64 + 1);
                    near.clear();
                    for l in it.layers.iter() {
                        self.query_fills(l, &r, &mut near);
                    }
                    for &(id, e) in &near {
                        if id != j {
                            continue;
                        }
                        let (a, b) = f.edge(e);
                        best = best.min(gap(p, &Prim::Cap { a, b, r: 0.0 }));
                    }
                }
                best
            }
        }
    }

    /// Gap between two indexed items (fill-vs-fill compares edges near each other).
    pub fn gap_items(&self, i: u32, j: u32, layer: LayerId, maxd: f64) -> f64 {
        let (a, b) = (&self.items[i as usize], &self.items[j as usize]);
        match (&a.fill, &b.fill) {
            (None, _) => self.gap_prims_item(&a.prims, layer, j, maxd),
            (Some(_), None) => self.gap_prims_item(&b.prims, layer, i, maxd),
            (Some(fa), Some(fb)) => {
                if fb.contains(fa.pts[0]) || fa.contains(fb.pts[0]) {
                    return 0.0;
                }
                let mut best = f64::INFINITY;
                let mut near = Vec::new();
                for e in 0..fa.pts.len() as u32 {
                    let (p, q) = fa.edge(e);
                    let pe = Prim::Cap { a: p, b: q, r: 0.0 };
                    near.clear();
                    self.query_fills(layer, &pe.bbox().inflate(maxd.ceil() as i64 + 1), &mut near);
                    for &(id, k) in &near {
                        if id == j {
                            let (c, d) = fb.edge(k);
                            best = best.min(seg_seg(p, q, c, d));
                        }
                    }
                }
                best
            }
        }
    }

    pub fn item_probe_points(&self, i: u32) -> Vec<P> {
        self.items[i as usize].probe_points()
    }
}

/// Split a via/pad's copper span into (flashed layers, hole-only layers), KiCad-style.
pub fn split_flash(span: LayerSet, u: &UnusedLayers, ends: (LayerId, LayerId), mut connected: impl FnMut(LayerId) -> bool) -> (LayerSet, LayerSet) {
    if !u.remove {
        return (span, LayerSet::EMPTY);
    }
    let mut flash = LayerSet::EMPTY;
    let mut holes = LayerSet::EMPTY;
    for l in span.iter() {
        let keep = (u.keep_end_layers && (l == ends.0 || l == ends.1)) || u.zone_connections.contains(l) || connected(l);
        if keep {
            flash.insert(l);
        } else {
            holes.insert(l);
        }
    }
    (flash, holes)
}

pub fn via_layers(stack: &[LayerId], v: &Via) -> LayerSet {
    let ti = stack.iter().position(|l| *l == v.layers.0).unwrap_or(0);
    let bi = stack.iter().position(|l| *l == v.layers.1).unwrap_or(stack.len().saturating_sub(1));
    let mut s = LayerSet::EMPTY;
    for l in &stack[ti.min(bi)..=ti.max(bi)] {
        s.insert(*l);
    }
    s
}

pub fn track_prims(t: &Track) -> Vec<Prim> {
    match t.geom {
        TrackGeom::Segment { a, b } => vec![Prim::cap(a, b, t.width / 2)],
        TrackGeom::Arc { start, mid, end } => vec![Prim::arc(start, mid, end, t.width / 2)],
    }
}

pub fn pad_prims(p: &Pad) -> Vec<Prim> {
    match &p.shape {
        PadShape::Circle => vec![Prim::cap(p.pos, p.pos, p.size.0 / 2)],
        PadShape::Oval => {
            let (w, h) = p.size;
            let r = w.min(h) / 2;
            let half = Point::new(w / 2 - r, h / 2 - r).rotated(p.angle);
            vec![Prim::cap(p.pos - half, p.pos + half, r)]
        }
        PadShape::RoundRect { .. } | PadShape::RoundRectAbs { .. } => {
            // Exact: two overlapping rectangles plus a disc on each corner centre.
            let (w, h) = p.size;
            let r = p.shape.corner_radius(p.size);
            let l = |x: Nm, y: Nm| P::from(Point::new(x, y).rotated(p.angle) + p.pos);
            let (hw, hh) = (w / 2, h / 2);
            let mut v = vec![
                Prim::Poly { pts: vec![l(-hw, -hh + r), l(hw, -hh + r), l(hw, hh - r), l(-hw, hh - r)] },
                Prim::Poly { pts: vec![l(-hw + r, -hh), l(hw - r, -hh), l(hw - r, hh), l(-hw + r, hh)] },
            ];
            for (sx, sy) in [(-1, -1), (1, -1), (1, 1), (-1, 1)] {
                let c = Point::new(sx * (hw - r), sy * (hh - r)).rotated(p.angle) + p.pos;
                v.push(Prim::cap(c, c, r));
            }
            v
        }
        PadShape::Custom { prims, .. } => {
            let mut v = vec![Prim::Poly { pts: pad_polygon(p, ARC_ERR).into_iter().map(P::from).collect() }];
            for g in prims {
                v.extend(graphic_prims(g));
            }
            v
        }
        _ => vec![Prim::Poly { pts: pad_polygon(p, ARC_ERR).into_iter().map(P::from).collect() }],
    }
}

pub fn graphic_prims(g: &Graphic) -> Vec<Prim> {
    let r = g.width / 2;
    match &g.geom {
        GraphicGeom::Simple(Shape::Segment { a, b }) => vec![Prim::cap(*a, *b, r)],
        GraphicGeom::Simple(Shape::Arc { start, mid, end }) => vec![Prim::arc(*start, *mid, *end, r)],
        GraphicGeom::Simple(Shape::Circle { center, radius }) => {
            if g.filled {
                vec![Prim::cap(*center, *center, radius + r)]
            } else {
                let n = 64;
                let pts: Vec<Point> = (0..=n)
                    .map(|i| {
                        let t = std::f64::consts::TAU * i as f64 / n as f64;
                        Point::new(center.x + (*radius as f64 * t.cos()) as i64, center.y + (*radius as f64 * t.sin()) as i64)
                    })
                    .collect();
                pts.windows(2).map(|w| Prim::cap(w[0], w[1], r)).collect()
            }
        }
        GraphicGeom::Simple(Shape::Rect { a, b }) => {
            let c = [*a, Point::new(b.x, a.y), *b, Point::new(a.x, b.y)];
            let mut v: Vec<Prim> = (0..4).map(|i| Prim::cap(c[i], c[(i + 1) % 4], r)).collect();
            if g.filled {
                v.push(Prim::Poly { pts: c.iter().map(|p| P::from(*p)).collect() });
            }
            v
        }
        GraphicGeom::Poly(pts) => {
            let mut v: Vec<Prim> = (0..pts.len()).map(|i| Prim::cap(pts[i], pts[(i + 1) % pts.len()], r)).collect();
            if g.filled {
                v.push(Prim::Poly { pts: pts.iter().map(|p| P::from(*p)).collect() });
            }
            v
        }
        GraphicGeom::Text { item, .. } => text_prims(item),
    }
}

/// The strokes of a text as capsules of the pen radius, plus a text box's frame edges.
pub fn text_prims(t: &ticad_model::annot::TextItem) -> Vec<Prim> {
    let l = t.layout(Point::ZERO, 0.0);
    let r = l.pen / 2;
    if l.knockout {
        // l.bbox already includes half the pen width on each side; KiCad's knockout margin
        // (GetKnockoutTextMargin) is max(pen / 2, text_height / 9).
        let margin = (l.pen as f64 / 2.0).max(t.size.0 as f64 / 9.0);
        let ring: Vec<P> = l.bbox.iter().copied().map(P::from).collect();
        let bg = crate::poly::offset_ring(&ring, margin);
        let ko = crate::poly::difference(bg, crate::text::ink(&l), crate::poly::Rule::NonZero);
        return crate::poly::fracture(&ko)
            .into_iter()
            .filter(|pts| pts.len() >= 3)
            .map(|pts| Prim::Poly { pts })
            .collect();
    }
    // An outline font's text (with its render cache) is the filled outline, as KiCad draws it.
    if !l.outline.is_empty() {
        return l.outline.iter().filter(|pts| pts.len() >= 3).map(|pts| Prim::Poly { pts: pts.iter().map(|p| P::from(*p)).collect() }).collect();
    }
    let mut v = Vec::new();
    for pts in &l.strokes {
        if pts.len() == 1 {
            v.push(Prim::cap(pts[0], pts[0], r));
        }
        for w in pts.windows(2) {
            v.push(Prim::cap(w[0], w[1], r));
        }
    }
    for (a, b) in l.frame {
        v.push(Prim::cap(a, b, r));
    }
    v
}

/// What a non-copper indexed item is. Copper items are identified by their [`ItemRef`] in the copper index.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ItemKind {
    /// Board-level graphic on a non-copper layer (`Board::graphics`): silkscreen, courtyard, drawing.
    BoardGraphic(u32),
    /// Footprint graphic on a non-copper layer (footprint index, graphic index).
    FpGraphic { fp: u32, idx: u32 },
    /// Board-level text on a non-copper layer (`Board::texts`).
    Text(u32),
    /// Rule area, by its position in `Board::areas()`.
    Area(u32),
    /// The courtyard of footprint `fp` on `side` (`F.CrtYd` or `B.CrtYd`) as one item: its closed
    /// outline, drawn as wide as the side's widest courtyard line, or, when the outline does not
    /// close, its outline graphics. The courtyard graphics are indexed as `FpGraphic` items too.
    Courtyard { fp: u32, side: LayerId },
}

/// A non-copper item of the item index.
#[derive(Clone, Debug)]
pub struct ExtraItem {
    pub kind: ItemKind,
    pub net: NetId,
    pub layers: LayerSet,
    pub prims: Vec<Prim>,
    pub bbox: Rect,
}

fn extra_item(kind: ItemKind, net: NetId, layers: LayerSet, prims: Vec<Prim>) -> ExtraItem {
    let bbox = prims.iter().fold(Rect::EMPTY, |r, p| r.union(&p.bbox()));
    ExtraItem { kind, net, layers, prims, bbox }
}

/// The (box, layers) of every item: copper items, then the non-copper items.
fn meta_of(copper: &CopperIndex, extra: &[ExtraItem]) -> Vec<(Rect, LayerSet)> {
    copper.items.iter().map(|i| (i.bbox, i.layers)).chain(extra.iter().map(|e| (e.bbox, e.layers))).collect()
}

/// The two courtyard layers, in the order their items are indexed.
pub const COURTYARD_SIDES: [LayerId; 2] = [LayerId::F_CRTYD, LayerId::B_CRTYD];

/// Whether footprint `f` has courtyard outline graphics on `side` (its courtyard item exists).
fn has_courtyard(f: &Footprint, side: LayerId) -> bool {
    f.board_graphics().any(|(_, g)| g.layer == side && !matches!(g.geom, GraphicGeom::Text { .. }))
}

/// The courtyard item of footprint `fi` on `side`, when it has one (see [`ItemKind::Courtyard`]).
fn courtyard_item(f: &Footprint, fi: u32, side: LayerId) -> Option<ExtraItem> {
    if !has_courtyard(f, side) {
        return None;
    }
    let outline = || f.board_graphics().map(|(_, g)| g).filter(|g| g.layer == side && !matches!(g.geom, GraphicGeom::Text { .. }));
    let prims = match f.courtyard(side) {
        Some(poly) => {
            let r = outline().map(|g| g.width).max().unwrap_or(0) / 2;
            let mut prims = Vec::new();
            for ring in poly.rings.iter().filter(|r| !r.is_empty()) {
                for (i, p) in ring.iter().enumerate() {
                    prims.push(Prim::cap(*p, ring[(i + 1) % ring.len()], r));
                }
            }
            prims
        }
        None => outline().flat_map(graphic_prims).collect(),
    };
    Some(extra_item(ItemKind::Courtyard { fp: fi, side }, NetId::NONE, LayerSet::single(side), prims))
}

/// Every non-copper item of `b`, in a fixed order: board graphics, footprint graphics and the
/// footprint's courtyards (footprint order), board texts, rule areas.
fn extra_items(b: &Board) -> Vec<ExtraItem> {
    let mut v = Vec::new();
    for (gi, g) in b.graphics.iter().enumerate() {
        if !g.layer.is_copper() {
            let prims = graphic_prims(&resolved_graphic(b, None, g));
            v.push(extra_item(ItemKind::BoardGraphic(gi as u32), g.net, LayerSet::single(g.layer), prims));
        }
    }
    for (fi, f) in b.footprints.iter().enumerate() {
        for (gi, g) in f.board_graphics() {
            if !g.layer.is_copper() {
                let prims = graphic_prims(&resolved_graphic(b, Some(f), g));
                let kind = ItemKind::FpGraphic { fp: fi as u32, idx: gi as u32 };
                v.push(extra_item(kind, g.net, LayerSet::single(g.layer), prims));
            }
        }
        v.extend(COURTYARD_SIDES.iter().filter_map(|&side| courtyard_item(f, fi as u32, side)));
    }
    for (ti, t) in b.texts.iter().enumerate() {
        if !t.layer.is_copper() {
            let prims = text_prims(&resolved_text(b, None, t));
            v.push(extra_item(ItemKind::Text(ti as u32), NetId::NONE, LayerSet::single(t.layer), prims));
        }
    }
    for (ai, a) in b.areas().iter().enumerate() {
        v.push(extra_item(ItemKind::Area(ai as u32), NetId::NONE, a.layers, area_prims(a)));
    }
    v
}

/// The outline edges of a rule area, as zero-width capsules.
fn area_prims(a: &ticad_model::area::RuleArea) -> Vec<Prim> {
    let mut prims = Vec::new();
    for ring in a.outline.iter().filter(|r| !r.is_empty()) {
        for (i, p) in ring.iter().enumerate() {
            prims.push(Prim::cap(*p, ring[(i + 1) % ring.len()], 0));
        }
    }
    prims
}

/// The non-copper item of `kind` as [`extra_items`] builds it, resolved from `b` alone. `None`
/// when `b` has no such non-copper item any more. A commit re-resolves only its changed items
/// through this, so an edit does not revisit the other graphics and texts.
fn extra_of(b: &Board, kind: ItemKind) -> Option<ExtraItem> {
    match kind {
        ItemKind::BoardGraphic(gi) => {
            let (_, g) = b.graphics.iter().enumerate().find(|(i, _)| *i == gi as usize)?;
            if g.layer.is_copper() {
                return None;
            }
            let prims = graphic_prims(&resolved_graphic(b, None, g));
            Some(extra_item(kind, g.net, LayerSet::single(g.layer), prims))
        }
        ItemKind::FpGraphic { fp, idx } => {
            let (_, f) = b.footprints.iter().enumerate().find(|(i, _)| *i == fp as usize)?;
            let (_, g) = f.board_graphics().find(|(gi, _)| *gi == idx as usize)?;
            if g.layer.is_copper() {
                return None;
            }
            let prims = graphic_prims(&resolved_graphic(b, Some(f), g));
            Some(extra_item(kind, g.net, LayerSet::single(g.layer), prims))
        }
        ItemKind::Text(ti) => {
            let (_, t) = b.texts.iter().enumerate().find(|(i, _)| *i == ti as usize)?;
            if t.layer.is_copper() {
                return None;
            }
            let prims = text_prims(&resolved_text(b, None, t));
            Some(extra_item(kind, NetId::NONE, LayerSet::single(t.layer), prims))
        }
        ItemKind::Area(ai) => {
            let a = b.areas().into_iter().nth(ai as usize)?;
            Some(extra_item(kind, NetId::NONE, a.layers, area_prims(&a)))
        }
        ItemKind::Courtyard { fp, side } => courtyard_item(b.footprints.nth(fp as usize)?, fp, side),
    }
}

/// Number of non-copper items of `b`, as [`extra_items`] counts them, without resolving geometry.
fn extra_count(b: &Board) -> usize {
    b.graphics.iter().filter(|g| !g.layer.is_copper()).count()
        + b.footprints
            .iter()
            .map(|f| {
                f.board_graphics().filter(|(_, g)| !g.layer.is_copper()).count()
                    + COURTYARD_SIDES.iter().filter(|&&s| has_courtyard(f, s)).count()
            })
            .sum::<usize>()
        + b.texts.iter().filter(|t| !t.layer.is_copper()).count()
        + b.areas().len()
}

/// The item index over every layer and item kind (ARCH_GEOM_002).
///
/// Copper items are the [`CopperIndex`] items, with the same numbering; the non-copper items
/// (silkscreen, courtyards, graphics, texts, rule areas) follow them. Item ids are the positions
/// in that combined list, which depends only on the board. Per layer, the items are stored in
/// fixed-size tiles of [`TILE_NM`] board units, each behind an `Arc`.
pub struct ItemIndex {
    copper: Arc<CopperIndex>,
    extra: Vec<ExtraItem>,
    tile: Nm,
    layers: BTreeMap<u8, LayerTiles>,
}

impl ItemIndex {
    pub fn build(b: &Board) -> ItemIndex {
        Self::with_copper(b, Arc::new(CopperIndex::build(b)))
    }

    /// Build the index for `b` over an already built copper index of `b`.
    pub fn with_copper(b: &Board, copper: Arc<CopperIndex>) -> ItemIndex {
        let extra = extra_items(b);
        let layers = build_layers(&meta_of(&copper, &extra), TILE_NM);
        ItemIndex { copper, extra, tile: TILE_NM, layers }
    }

    /// The index of `b` after an edit, rebuilding only the tiles under the commit's dirty
    /// rectangles and sharing every other tile with `self` (ARCH_GEOM_002).
    ///
    /// `dirty` is the commit's area per layer (the `layer_areas` of its change set); `None` means
    /// the whole board. `changed` is the commit's changed item ids, in the numbering of the new
    /// index: every id whose box, layers or geometry differs from `self`. Those ids are the only
    /// items whose tile memberships are re-derived, so the update does not visit the rest of the
    /// board. `None` means the item count changed or the set is unknown: the result is a full build.
    ///
    /// The copper index is rebuilt with [`CopperIndex::rebuild`], so zone fills are shared when
    /// unchanged. Non-copper items keep their resolved geometry from `self` except the changed ones.
    ///
    /// Item ids are positions (see [`ItemIndex::copper`] and [`ItemIndex::extra`]). A commit that
    /// changes the item count renumbers the items after the change point; the update then keeps the
    /// items equal in box and layers before and after the changed range, shifts the ids in the
    /// tiles that hold items after it (those tiles are new allocations, the tiles that hold only
    /// items before it stay shared) and recomputes the tiles under the changed range. `changed`
    /// may be empty in that case: the changed range is found by comparison. A cache keyed by item
    /// id must be remapped across such a commit, as the ids after the change point move.
    pub fn update(&self, b: &Board, dirty: Option<&BTreeMap<LayerId, Rect>>, changed: Option<&[u32]>) -> ItemIndex {
        self.update_with_copper(b, Arc::new(self.copper.rebuild(b)), dirty, changed)
    }

    /// [`ItemIndex::update`] over a copper index of `b` that the caller has already rebuilt (the
    /// session rebuilds it once per commit). `copper` must be `self.copper().rebuild(b)` or an
    /// equal index. The contract on `changed` is that of [`ItemIndex::update`].
    pub fn update_with_copper(&self, b: &Board, copper: Arc<CopperIndex>, dirty: Option<&BTreeMap<LayerId, Rect>>, changed: Option<&[u32]>) -> ItemIndex {
        let (Some(dirty), Some(changed)) = (dirty, changed) else { return Self::with_copper(b, copper) };
        let tile = self.tile;
        let same_count = copper.items.len() == self.copper.items.len() && extra_count(b) == self.extra.len();
        let old_n = self.len();
        let (n, extra, changed, remap) = if same_count {
            let n = copper.items.len();
            // Non-copper items: keep the previous ones, re-resolve only the changed ones.
            let mut extra = self.extra.clone();
            for &id in changed {
                if (id as usize) < n {
                    continue;
                }
                let slot = id as usize - n;
                if slot >= extra.len() {
                    return Self::with_copper(b, copper);
                }
                match extra_of(b, self.extra[slot].kind) {
                    Some(e) => extra[slot] = e,
                    None => return Self::with_copper(b, copper),
                }
            }
            (n, extra, changed.to_vec(), None)
        } else {
            // The item count changed: ids after the change point shift. Non-copper items carry
            // their board positions in their kinds, so they are resolved again.
            let extra = extra_items(b);
            let n = copper.items.len();
            let new_n = n + extra.len();
            let new_meta = |id: usize| if id < n { (copper.items[id].bbox, copper.items[id].layers) } else { (extra[id - n].bbox, extra[id - n].layers) };
            // Items equal in box and layers at the start and at the end keep their tiles (shifted
            // at the end); everything between is removed or new.
            let max = old_n.min(new_n);
            let mut pre = 0;
            while pre < max && self.meta(pre as u32) == new_meta(pre) {
                pre += 1;
            }
            let mut suf = 0;
            while suf < max - pre && self.meta((old_n - 1 - suf) as u32) == new_meta(new_n - 1 - suf) {
                suf += 1;
            }
            let mut all: BTreeSet<u32> = changed.iter().copied().filter(|&id| (id as usize) < new_n).collect();
            all.extend(pre as u32..(new_n - suf) as u32);
            (n, extra, all.into_iter().collect(), Some(Remap { pre: pre as u32, old_end: (old_n - suf) as u32, delta: new_n as i64 - old_n as i64 }))
        };
        let new_meta = |id: u32| -> (Rect, LayerSet) {
            let i = id as usize;
            if i < n {
                (copper.items[i].bbox, copper.items[i].layers)
            } else {
                (extra[i - n].bbox, extra[i - n].layers)
            }
        };
        // The id an item of the new numbering had in `self`, if it had one.
        let old_id = |id: u32| -> Option<u32> {
            match &remap {
                None => Some(id),
                Some(r) if id < r.pre => Some(id),
                Some(r) if (id as i64 - r.delta) >= r.old_end as i64 => Some((id as i64 - r.delta) as u32),
                Some(_) => None,
            }
        };
        let mut keys: BTreeMap<u8, BTreeSet<TileKey>> = BTreeMap::new();
        for (l, r) in dirty {
            if !r.is_empty() {
                keys.entry(l.0).or_default().extend(tile_cells(r, tile));
            }
        }
        let mut add_keys = |bb: Rect, ls: LayerSet| {
            if !bb.is_empty() {
                for l in ls.iter() {
                    keys.entry(l.0).or_default().extend(tile_cells(&bb, tile));
                }
            }
        };
        for &id in &changed {
            if let Some(o) = old_id(id) {
                let (bb, ls) = self.meta(o);
                add_keys(bb, ls);
            }
            let (bb, ls) = new_meta(id);
            add_keys(bb, ls);
        }
        if let Some(r) = &remap {
            // Removed items leave their tiles.
            for o in r.pre..r.old_end {
                let (bb, ls) = self.meta(o);
                add_keys(bb, ls);
            }
        }
        let mut layers = self.layers.clone();
        if let Some(r) = &remap {
            for lt in layers.values_mut() {
                remap_tiles(lt, r);
            }
        }
        for (l, ks) in &keys {
            let mut lt = layers.remove(l).unwrap_or_default();
            update_layer(&mut lt, new_meta, LayerId(*l), ks, &changed, tile);
            if !lt.tiles.is_empty() {
                layers.insert(*l, lt);
            }
        }
        ItemIndex { copper, extra, tile, layers }
    }

    /// Number of tiles that are the same allocation as a tile of `other` (for tests of sharing).
    pub fn tiles_shared_with(&self, other: &ItemIndex) -> usize {
        let mut n = 0;
        for (l, lt) in &self.layers {
            let Some(olt) = other.layers.get(l) else { continue };
            for (k, v) in &lt.tiles {
                if olt.tiles.get(k).is_some_and(|o| Arc::ptr_eq(o, v)) {
                    n += 1;
                }
            }
        }
        n
    }

    /// The copper view: the copper index this item index was built over.
    pub fn copper(&self) -> &CopperIndex {
        &self.copper
    }

    /// Shared handle to the copper index this item index was built over.
    pub fn copper_arc(&self) -> Arc<CopperIndex> {
        Arc::clone(&self.copper)
    }

    /// Number of copper items; they have ids `0..copper_count()`.
    pub fn copper_count(&self) -> usize {
        self.copper.items.len()
    }

    /// The non-copper items, with ids `copper_count()..len()`.
    pub fn extra(&self) -> &[ExtraItem] {
        &self.extra
    }

    /// Total number of items.
    pub fn len(&self) -> usize {
        self.copper.items.len() + self.extra.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Tile edge length in board units.
    pub fn tile_size(&self) -> Nm {
        self.tile
    }

    fn meta(&self, id: u32) -> (Rect, LayerSet) {
        let (i, n) = (id as usize, self.copper.items.len());
        if i < n {
            (self.copper.items[i].bbox, self.copper.items[i].layers)
        } else {
            (self.extra[i - n].bbox, self.extra[i - n].layers)
        }
    }

    /// Bounding box of item `id` (empty when the item has no geometry).
    pub fn bbox(&self, id: u32) -> Rect {
        self.meta(id).0
    }

    /// Layers of item `id`.
    pub fn layers(&self, id: u32) -> LayerSet {
        self.meta(id).1
    }

    /// The kind of non-copper item `id`; `None` for a copper item (see [`ItemIndex::copper`]).
    pub fn kind(&self, id: u32) -> Option<ItemKind> {
        let n = self.copper.items.len();
        if (id as usize) < n {
            None
        } else {
            Some(self.extra[id as usize - n].kind)
        }
    }

    /// Ids of the items on `layer` whose bounding box meets `r`, ascending.
    pub fn query(&self, layer: LayerId, r: &Rect) -> Vec<u32> {
        let Some(lt) = self.layers.get(&layer.0) else { return Vec::new() };
        if r.is_empty() {
            return Vec::new();
        }
        let (c0, c1) = (tile_of(r.min, self.tile), tile_of(r.max, self.tile));
        if c1.0 < c0.0 || c1.1 < c0.1 {
            return Vec::new();
        }
        let mut ids = Vec::new();
        let cells = (c1.0 as i128 - c0.0 as i128 + 1) * (c1.1 as i128 - c0.1 as i128 + 1);
        if cells > lt.tiles.len() as i128 {
            // Wide window: visiting the occupied tiles is cheaper than visiting every cell.
            for (k, v) in &lt.tiles {
                if (c0.0..=c1.0).contains(&k.0) && (c0.1..=c1.1).contains(&k.1) {
                    ids.extend(v.iter().copied());
                }
            }
        } else {
            for cy in c0.1..=c1.1 {
                for cx in c0.0..=c1.0 {
                    if let Some(v) = lt.tiles.get(&(cx, cy)) {
                        ids.extend(v.iter().copied());
                    }
                }
            }
        }
        ids.sort_unstable();
        ids.dedup();
        ids.retain(|&id| {
            let (bb, ls) = self.meta(id);
            ls.contains(layer) && bb.intersects(r)
        });
        ids
    }

    /// Like [`ItemIndex::query`], but only copper items: the copper view.
    pub fn query_copper(&self, layer: LayerId, r: &Rect) -> Vec<u32> {
        let n = self.copper.items.len() as u32;
        let mut ids = self.query(layer, r);
        ids.retain(|&id| id < n);
        ids
    }

    /// Every tile as `(layer, tile x, tile y, item ids)`, sorted. Equal lists mean equal indexes.
    pub fn tile_contents(&self) -> Vec<(u8, i64, i64, Vec<u32>)> {
        let mut v = Vec::new();
        for (l, lt) in &self.layers {
            for (k, ids) in &lt.tiles {
                v.push((*l, k.0, k.1, ids.to_vec()));
            }
        }
        v.sort();
        v
    }
}
