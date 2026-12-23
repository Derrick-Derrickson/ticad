//! Touching-pair finding for a full connectivity rebuild as a candidate [`Stage`] (T3.075,
//! ARCH_REND_006, ARCH_CONN_001, REQ_UI_296, REQ_UI_297).
//!
//! The wide part of a rebuild is asking, for every netted copper item, which later items it may
//! touch. [`TouchPairs`] answers that for all items at once: the pairs `(i, j)`, `i < j`, of items
//! that share a copper layer and whose boxes meet at zero gap (the box of `i` grown by 1 nm, the
//! test `contacts_of` applies before it measures a gap). It reuses the GPU box kernel of the zone
//! cull ([`ticad_gpu::box_overlap_candidates`]) with the netted items as the queries.
//!
//! Why the GPU cannot change the result. The GPU works in f32 and widens every item box by more
//! than any f32 rounding error, so its pairs are a superset of the exact ones. [`TouchPairs::confirm`]
//! re-tests every pair with the same integer box test the CPU path uses, and the exact contact
//! test (`gap_items`) then runs on the CPU as before. The pairs only replace the grid query that
//! lists the candidates of an item: they are sorted, so each item sees its candidates in
//! ascending item order whichever path found them, and the unions, cluster roots, labels and
//! ratsnest come out equal, not merely equivalent. The incremental per-net path never uses them.

use ticad_geom::CopperIndex;
use ticad_gpu::{Candidates, ComputeQueue, Dispatch, LayerBox, Path, SizeClass, Stage, StageError, StageId};
use ticad_model::Rect;

/// The stage id in the dispatch table.
pub const TOUCH_STAGE: StageId = StageId::new("conn.touch");

/// Whether item `i` takes part: copper that is flashed (not a bare drilled hole) with a box.
fn live(idx: &CopperIndex, i: usize) -> bool {
    let it = &idx.items[i];
    !it.hole_only && it.bbox.min.x <= it.bbox.max.x && it.bbox.min.y <= it.bbox.max.y
}

fn layer_box(r: &Rect, layers: u128) -> LayerBox {
    LayerBox { min: [r.min.x as f64, r.min.y as f64], max: [r.max.x as f64, r.max.y as f64], layers }
}

/// The candidate pairs `(i, j)`, `i < j`, `i` netted, of items on a shared layer whose boxes meet
/// at zero gap.
pub struct TouchPairs<'a> {
    pub idx: &'a CopperIndex,
}

impl TouchPairs<'_> {
    /// The exact integer test every candidate must pass: the later item's box meets the earlier
    /// one's grown by 1 nm, on a shared layer. This is the filter `contacts_of` applies.
    fn touches(&self, i: u32, j: u32) -> bool {
        if i >= j || self.idx.items[i as usize].net.is_none() || !live(self.idx, i as usize) || !live(self.idx, j as usize) {
            return false;
        }
        let (a, b) = (&self.idx.items[i as usize], &self.idx.items[j as usize]);
        a.layers.0 & b.layers.0 != 0 && b.bbox.intersects(&a.bbox.inflate(1))
    }

    /// Confirm candidates on the CPU: the exact pairs, sorted and distinct, as a table.
    pub fn confirm(&self, mut pairs: Vec<(u32, u32)>) -> PairTable {
        pairs.retain(|&(i, j)| self.touches(i, j));
        pairs.sort_unstable();
        pairs.dedup();
        PairTable::from_sorted(self.idx.items.len(), &pairs)
    }
}

impl Stage for TouchPairs<'_> {
    type Input = ();
    /// `(earlier item, later item)`, both index ids.
    type Candidate = (u32, u32);

    fn id(&self) -> StageId {
        TOUCH_STAGE
    }

    fn size_class(&self, _input: &()) -> SizeClass {
        SizeClass::from_item_count(self.idx.items.len())
    }

    fn run_cpu(&self, _input: &()) -> Candidates<Self::Candidate> {
        // A sweep along x over the live items sorted by the left edge of their box.
        let items = &self.idx.items;
        let mut order: Vec<u32> = (0..items.len() as u32).filter(|&i| live(self.idx, i as usize)).collect();
        order.sort_unstable_by_key(|&i| (items[i as usize].bbox.min.x, i));
        let mut out = Vec::new();
        for (a, &p) in order.iter().enumerate() {
            let pb = items[p as usize].bbox.inflate(1);
            for &q in &order[a + 1..] {
                let qb = &items[q as usize].bbox;
                if qb.min.x > pb.max.x {
                    break;
                }
                if qb.min.y > pb.max.y || qb.max.y < pb.min.y || qb.max.x < pb.min.x || items[p as usize].layers.0 & items[q as usize].layers.0 == 0 {
                    continue;
                }
                // The pair is `(lower, higher)` by item id; only a netted lower item searches.
                let (i, j) = if p < q { (p, q) } else { (q, p) };
                if !items[i as usize].net.is_none() {
                    out.push((i, j));
                }
            }
        }
        out.sort_unstable();
        out.dedup();
        Candidates::new(out)
    }

    fn run_gpu(&self, device: &ComputeQueue, _input: &()) -> Result<Candidates<Self::Candidate>, StageError> {
        let items = &self.idx.items;
        let mut ids = Vec::new();
        let mut boxes = Vec::new();
        let mut query_ids = Vec::new();
        let mut queries = Vec::new();
        for (i, it) in items.iter().enumerate() {
            if !live(self.idx, i) {
                continue;
            }
            ids.push(i as u32);
            boxes.push(layer_box(&it.bbox, it.layers.0));
            if !it.net.is_none() {
                query_ids.push(i as u32);
                queries.push(layer_box(&it.bbox.inflate(1), it.layers.0));
            }
        }
        let pairs = ticad_gpu::box_overlap_candidates(device, &boxes, &queries)?;
        // `(query, item)` to `(earlier, later)`; the mirrored pair of two netted items and the
        // pair of an item with itself drop out here.
        Ok(Candidates::new(pairs.into_iter().map(|(q, k)| (query_ids[q as usize], ids[k as usize])).filter(|&(i, j)| i < j).collect()))
    }
}

/// The later items each item may touch, sorted ascending: the confirmed output of [`TouchPairs`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PairTable {
    /// `starts[i]..starts[i + 1]` indexes `later` for item `i`.
    starts: Vec<u32>,
    later: Vec<u32>,
}

impl PairTable {
    fn from_sorted(items: usize, pairs: &[(u32, u32)]) -> PairTable {
        let mut starts = vec![0u32; items + 1];
        for &(i, _) in pairs {
            starts[i as usize + 1] += 1;
        }
        for k in 1..=items {
            starts[k] += starts[k - 1];
        }
        PairTable { starts, later: pairs.iter().map(|p| p.1).collect() }
    }

    /// The later items that may touch item `i`, ascending.
    pub fn later(&self, i: u32) -> &[u32] {
        let (a, b) = (self.starts[i as usize] as usize, self.starts[i as usize + 1] as usize);
        &self.later[a..b]
    }

    /// Number of pairs.
    pub fn len(&self) -> usize {
        self.later.len()
    }

    pub fn is_empty(&self) -> bool {
        self.later.is_empty()
    }
}

/// The touching-pair table of `idx` when `dispatch` runs the stage on the GPU, or `None` when it
/// says CPU (small boards, `gpu.compute` off, no device): the rebuild then asks the item grid
/// itself, as it always did. A GPU failure falls back to the CPU sweep inside the dispatch, which
/// finds the same pairs.
pub fn touch_table(idx: &CopperIndex, dispatch: &Dispatch) -> Option<PairTable> {
    let stage = TouchPairs { idx };
    if dispatch.pool().is_none() || dispatch.get(&stage.id(), stage.size_class(&())) == Path::Cpu {
        return None;
    }
    Some(dispatch.run(&stage, &()).confirm(|pairs| stage.confirm(pairs)))
}
