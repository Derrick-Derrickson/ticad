//! The wide, branch-light parts of zone fill as candidate [`Stage`]s (T3.074, ARCH_REND_006,
//! REQ_UI_296, REQ_UI_297).
//!
//! Three stages find candidates; none of them decides anything:
//!
//! * [`ObstacleCull`]: per (zone, layer), the copper items that can affect the zone (item box
//!   meets the zone box grown by the largest clearance);
//! * [`SpokeCrop`]: per pad, the rings of the region, the fill and the knockouts that meet the
//!   box of the pad's thermal spokes (the cropping before the spokes are clipped);
//! * [`IslandProbe`]: per fill island, the same-net items that may touch it.
//!
//! Why the GPU cannot change the fill. A GPU box test works in f32, so its boxes are widened by
//! more than any f32 rounding error ([`ticad_gpu::box_overlap_candidates`]): it can only return
//! extra candidates. Every candidate is then confirmed on the CPU with the exact predicate the
//! CPU path uses (integer grid-and-box test for items, f64 closed intervals for rings), so the
//! confirmed list equals the CPU path's list. Lists are sorted by item or ring index before use,
//! so the order of GPU output never reaches a polygon boolean: the Clipper2 calls see the same
//! inputs in the same order and the fill has the same vertices either way. No boolean runs on
//! the GPU.

use ticad_geom::CopperIndex;
use ticad_gpu::{Candidates, ComputeQueue, Dispatch, LayerBox, SizeClass, Stage, StageError, StageId};
use ticad_model::{LayerId, NetId, Rect};

/// Stage ids in the dispatch table.
pub const CULL_STAGE: StageId = StageId::new("zone.cull");
pub const SPOKE_STAGE: StageId = StageId::new("zone.spoke");
pub const ISLAND_STAGE: StageId = StageId::new("zone.island");

/// Run `stage` through `dispatch` (or on the CPU when there is none) and return its confirmed
/// candidates. `confirm` is the exact CPU test applied to every candidate.
pub(crate) fn run<S: Stage>(dispatch: Option<&Dispatch>, stage: &S, input: &S::Input, confirm: impl FnOnce(Vec<S::Candidate>) -> Vec<S::Candidate>) -> Vec<S::Candidate> {
    match dispatch {
        Some(d) => d.run(stage, input).confirm(confirm),
        None => stage.run_cpu(input).confirm(confirm),
    }
}

/// Group sorted `(query, id)` pairs into one sorted list per query.
fn group(pairs: Vec<(u32, u32)>, queries: usize) -> Vec<Vec<u32>> {
    let mut out = vec![Vec::new(); queries];
    for (q, i) in pairs {
        out[q as usize].push(i);
    }
    out
}

fn rect_box(r: &Rect, layers: u128) -> LayerBox {
    LayerBox { min: [r.min.x as f64, r.min.y as f64], max: [r.max.x as f64, r.max.y as f64], layers }
}

fn layer_bit(l: LayerId) -> u128 {
    1u128 << l.0
}

/// One obstacle query: the layer and the box of a zone grown by the largest clearance.
#[derive(Clone, Copy, Debug)]
pub struct CullQuery {
    pub layer: LayerId,
    pub rect: Rect,
}

/// The copper items on a layer whose box meets a query box and that the item grid reports for it:
/// exactly the ids `CopperIndex::query_items` gives, minus zone-fill items (which the fill skips).
pub struct ObstacleCull<'a> {
    pub idx: &'a CopperIndex,
}

impl Stage for ObstacleCull<'_> {
    type Input = Vec<CullQuery>;
    /// `(query index, item id)`.
    type Candidate = (u32, u32);

    fn id(&self) -> StageId {
        CULL_STAGE
    }

    fn size_class(&self, _input: &Self::Input) -> SizeClass {
        SizeClass::from_item_count(self.idx.items.len())
    }

    fn run_cpu(&self, input: &Self::Input) -> Candidates<Self::Candidate> {
        let mut out = Vec::new();
        for (q, c) in input.iter().enumerate() {
            for i in self.idx.query_items(c.layer, &c.rect) {
                if self.idx.items[i as usize].fill.is_none() {
                    out.push((q as u32, i));
                }
            }
        }
        Candidates::new(out)
    }

    fn run_gpu(&self, device: &ComputeQueue, input: &Self::Input) -> Result<Candidates<Self::Candidate>, StageError> {
        let mut ids = Vec::new();
        let mut boxes = Vec::new();
        for (i, it) in self.idx.items.iter().enumerate() {
            // An empty box meets nothing; a fill item is never an obstacle here.
            if it.fill.is_some() || it.bbox.min.x > it.bbox.max.x || it.bbox.min.y > it.bbox.max.y {
                continue;
            }
            ids.push(i as u32);
            boxes.push(rect_box(&it.bbox, it.layers.0));
        }
        let queries: Vec<LayerBox> = input.iter().map(|c| rect_box(&c.rect, layer_bit(c.layer))).collect();
        let pairs = ticad_gpu::box_overlap_candidates(device, &boxes, &queries)?;
        Ok(Candidates::new(pairs.into_iter().map(|(q, k)| (q, ids[k as usize])).collect()))
    }
}

impl ObstacleCull<'_> {
    /// The confirmed obstacle ids of every query, sorted ascending, with `dispatch` choosing the
    /// path (`None`: the CPU path).
    pub fn obstacles(&self, dispatch: Option<&Dispatch>, queries: &[CullQuery]) -> Vec<Vec<u32>> {
        let input = queries.to_vec();
        let pairs = run(dispatch, self, &input, |mut c| {
            c.retain(|&(q, i)| self.idx.item_in_query(i, queries[q as usize].layer, &queries[q as usize].rect));
            c
        });
        group(pairs, queries.len())
    }
}

/// A ring's box as `[min_x, max_x, min_y, max_y]`.
pub type RingBox = [f64; 4];

/// Input of [`SpokeCrop`]: the box of each pad's spokes and every ring that may be cropped to one.
#[derive(Clone, Debug, Default)]
pub struct SpokeInput {
    pub pads: Vec<RingBox>,
    pub rings: Vec<RingBox>,
}

/// The rings whose box meets a pad's spoke box (closed intervals, as the cropping tests it).
pub struct SpokeCrop;

fn ring_meets(r: &RingBox, p: &RingBox) -> bool {
    r[1] >= p[0] && r[0] <= p[1] && r[3] >= p[2] && r[2] <= p[3]
}

impl Stage for SpokeCrop {
    type Input = SpokeInput;
    /// `(pad index, ring index)`.
    type Candidate = (u32, u32);

    fn id(&self) -> StageId {
        SPOKE_STAGE
    }

    fn size_class(&self, input: &Self::Input) -> SizeClass {
        SizeClass::from_item_count(input.rings.len())
    }

    fn run_cpu(&self, input: &Self::Input) -> Candidates<Self::Candidate> {
        let mut out = Vec::new();
        for (q, p) in input.pads.iter().enumerate() {
            for (i, r) in input.rings.iter().enumerate() {
                if ring_meets(r, p) {
                    out.push((q as u32, i as u32));
                }
            }
        }
        Candidates::new(out)
    }

    fn run_gpu(&self, device: &ComputeQueue, input: &Self::Input) -> Result<Candidates<Self::Candidate>, StageError> {
        let bx = |b: &RingBox| LayerBox { min: [b[0], b[2]], max: [b[1], b[3]], layers: 1 };
        let items: Vec<LayerBox> = input.rings.iter().map(bx).collect();
        let queries: Vec<LayerBox> = input.pads.iter().map(bx).collect();
        Ok(Candidates::new(ticad_gpu::box_overlap_candidates(device, &items, &queries)?))
    }
}

impl SpokeCrop {
    /// The confirmed ring indices of every pad, sorted ascending.
    pub fn rings(dispatch: Option<&Dispatch>, input: &SpokeInput) -> Vec<Vec<u32>> {
        let pairs = run(dispatch, &SpokeCrop, input, |mut c| {
            c.retain(|&(q, i)| ring_meets(&input.rings[i as usize], &input.pads[q as usize]));
            c
        });
        group(pairs, input.pads.len())
    }
}

/// The same-net, non-fill items on a layer that the item grid reports for each island box.
pub struct IslandProbe<'a> {
    pub idx: &'a CopperIndex,
    pub net: NetId,
    pub layer: LayerId,
}

impl IslandProbe<'_> {
    fn same_net(&self, i: u32) -> bool {
        let it = &self.idx.items[i as usize];
        it.fill.is_none() && (it.net == self.net || it.has_net(self.net))
    }

    /// The confirmed item ids of every island box, sorted ascending.
    pub fn items(&self, dispatch: Option<&Dispatch>, boxes: &[Rect]) -> Vec<Vec<u32>> {
        let input = boxes.to_vec();
        let pairs = run(dispatch, self, &input, |mut c| {
            c.retain(|&(q, i)| self.idx.item_in_query(i, self.layer, &boxes[q as usize]));
            c
        });
        group(pairs, boxes.len())
    }
}

impl Stage for IslandProbe<'_> {
    type Input = Vec<Rect>;
    /// `(island index, item id)`.
    type Candidate = (u32, u32);

    fn id(&self) -> StageId {
        ISLAND_STAGE
    }

    fn size_class(&self, input: &Self::Input) -> SizeClass {
        // Building the item boxes costs a pass over the index: only worth it for many islands.
        if input.len() < 8 {
            SizeClass::Small
        } else {
            SizeClass::from_item_count(self.idx.items.len())
        }
    }

    fn run_cpu(&self, input: &Self::Input) -> Candidates<Self::Candidate> {
        let mut out = Vec::new();
        for (q, r) in input.iter().enumerate() {
            for i in self.idx.query_items(self.layer, r) {
                if self.same_net(i) {
                    out.push((q as u32, i));
                }
            }
        }
        Candidates::new(out)
    }

    fn run_gpu(&self, device: &ComputeQueue, input: &Self::Input) -> Result<Candidates<Self::Candidate>, StageError> {
        let mut ids = Vec::new();
        let mut boxes = Vec::new();
        for (i, it) in self.idx.items.iter().enumerate() {
            if !it.layers.contains(self.layer) || it.bbox.min.x > it.bbox.max.x || it.bbox.min.y > it.bbox.max.y || !self.same_net(i as u32) {
                continue;
            }
            ids.push(i as u32);
            boxes.push(rect_box(&it.bbox, layer_bit(self.layer)));
        }
        let queries: Vec<LayerBox> = input.iter().map(|r| rect_box(r, layer_bit(self.layer))).collect();
        let pairs = ticad_gpu::box_overlap_candidates(device, &boxes, &queries)?;
        Ok(Candidates::new(pairs.into_iter().map(|(q, k)| (q, ids[k as usize])).collect()))
    }
}
