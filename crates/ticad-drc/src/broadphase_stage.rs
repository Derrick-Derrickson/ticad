//! The copper clearance broad phase as an offloadable stage (T3.073, ARCH_REND_006,
//! ARCH_DRC_001, REQ_UI_296, REQ_UI_297).
//!
//! [`CopperPairs`] only finds candidates: item pairs that may be closer than they are allowed to
//! be. Every candidate is then confirmed by the exact check of the tiled CPU path (f64 geometry,
//! full rule resolution), in the same order whichever path found it.
//!
//! # Why the GPU cannot change the result
//!
//! Each pair has a threshold `t`: the larger of the two items' clearance bounds and the minima of
//! the custom rules the two could be the sides of. No violation of the pair needs a gap above `t`.
//!
//! * The CPU candidates ([`Stage::run_cpu`]) are the pairs of the index sweep that the check
//!   does not exclude and whose exact gap is at most `t`.
//! * The GPU reports a pair when its f32 gap is below `t + m`, where `m` is the margin of
//!   [`gpu_margin_mm`] (on top of the kernel's own). f32 coordinates relative to the board's
//!   corner, and the distances computed from them, are off by a few ulps of the board's size,
//!   which `m` exceeds, so a pair with an exact gap of at most `t` is always reported.
//! * Every primitive is uploaded as capsules covering its outline (arcs as chords padded by their
//!   sagitta), so two shapes whose outlines are near give near capsules. The one other way to be
//!   near is for one shape to lie inside the area of another, with no edge close; a CPU
//!   containment pass adds those pairs.
//!
//! So the GPU candidates are a superset of the CPU candidates. The extra ones fail the exact
//! check. Candidates are sorted before use, so GPU order cannot leak into the result, and no
//! value computed by the GPU is read other than the item numbers of a pair.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::OnceLock;

use ticad_geom::par::{one_task, Cancelled, TaskCtx};
use ticad_geom::prim::{gap, P};
use ticad_geom::{CopperIndex, FillPoly, Prim};
use ticad_gpu::{
    Candidates, CapsuleBroadphase, ComputeQueue, Dispatch, GpuCap, PassError, SizeClass, Stage,
    StageError, StageId,
};
use ticad_model::*;

use crate::checks::clearance::{check_pair, pair_excluded, per_owner, prime, subj, sweep_item};
use crate::{fan, fan_vecs, par_chunks, DrcOptions, Resolver, Violation, DRC_TILE};

/// The stage id in the dispatch table.
pub const BROADPHASE_STAGE: StageId = StageId::new("drc.broadphase");

/// The fixed part of the GPU margin, mm.
const MARGIN_MM: f32 = 0.002;

/// Candidate pairs confirmed by one CPU task.
const CONFIRM_CHUNK: usize = 64;

/// The margin by which the GPU candidate distance is widened on a board `span_mm` across: 2 um,
/// plus 16 f32 ulps of the largest coordinate the GPU sees.
pub fn gpu_margin_mm(span_mm: f32) -> f32 {
    MARGIN_MM + 16.0 * f32::EPSILON * span_mm
}

/// One copper clearance run: finds the candidate pairs on either path and confirms them.
///
/// A candidate is `(i, j)` of index item numbers, in the order the exact check takes them.
pub struct CopperPairs<'a> {
    b: &'a Board,
    idx: &'a CopperIndex,
    opt: DrcOptions,
    res: Resolver,
    max_clear: Nm,
    /// Minimum clearance (mm) of custom rule k, for the rule masks.
    rule_mins: Vec<f32>,
    /// Per item: clearance bound (mm) and the rules it could be side A and side B of.
    masks: Vec<OnceLock<(f32, u32, u32)>>,
    conn: Option<ticad_conn::Connectivity>,
    task: &'a dyn TaskCtx,
    cancelled: AtomicBool,
}

impl<'a> CopperPairs<'a> {
    /// Resolves the rules of a run over `idx` (the region of `opt`, or the whole board). The
    /// run's CPU tasks go through `task`.
    pub fn new(
        b: &'a Board,
        idx: &'a CopperIndex,
        opt: &DrcOptions,
        task: &'a dyn TaskCtx,
    ) -> Result<Self, Cancelled> {
        // The resolver and its priming are one serial stretch (priming uses the pool inside it).
        let (res, max_clear, rule_mins, conn) = one_task(task, || {
            let mut res = Resolver::new_for_mode(b, opt.mode == crate::DrcMode::Online);
            let max_clear = res.max_clearance(b);
            prime(&mut res, b, idx, opt, max_clear);
            let rule_mins = res.gpu_rule_mins();
            let conn = ticad_conn::any_unused_pad_removal(b).then(|| ticad_conn::compute(b, idx));
            (res, max_clear, rule_mins, conn)
        })?;
        Ok(Self {
            b,
            idx,
            opt: opt.clone(),
            res,
            max_clear,
            rule_mins,
            masks: std::iter::repeat_with(OnceLock::new).take(idx.items.len()).collect(),
            conn,
            task,
            cancelled: AtomicBool::new(false),
        })
    }

    fn mask(&self, i: u32) -> (f32, u32, u32) {
        *self.masks[i as usize].get_or_init(|| self.res.gpu_masks(self.b, subj(&self.idx.items[i as usize])))
    }

    /// The pair's threshold `t` in mm: the formula the GPU kernel applies.
    fn threshold_mm(&self, i: u32, j: u32) -> f32 {
        let ((ri, ai, bi), (rj, aj, bj)) = (self.mask(i), self.mask(j));
        let mut t = ri.max(rj);
        let mut m = (ai & bj) | (aj & bi);
        while m != 0 {
            t = t.max(self.rule_mins.get(m.trailing_zeros() as usize).copied().unwrap_or(0.0));
            m &= m - 1;
        }
        t.max(0.0)
    }

    /// Whether the two items can be a clearance pair at all: different nets (or none) and a
    /// shared layer. The GPU kernel applies the same two tests.
    fn may_pair(&self, i: u32, j: u32) -> bool {
        let (a, c) = (&self.idx.items[i as usize], &self.idx.items[j as usize]);
        (a.net != c.net || a.net.is_none()) && a.layers.0 & c.layers.0 != 0
    }

    /// Whether the exact gap of the pair is at most its threshold.
    fn near(&self, i: u32, j: u32) -> bool {
        let (a, c) = (&self.idx.items[i as usize], &self.idx.items[j as usize]);
        // Nanometres, with 1 nm of slack for the f32 the bounds are held in.
        let t = f64::from(self.threshold_mm(i, j)) * 1e6 + 1.0;
        if !a.bbox.inflate(t.ceil() as Nm).intersects(&c.bbox) {
            return false;
        }
        let Some(layer) = a.layers.intersect(c.layers).iter().next() else { return false };
        match (&a.fill, &c.fill) {
            (Some(fa), Some(fc)) => self.fills_near(fa, fc, j, layer, t),
            _ => self.idx.gap_items(i, j, layer, t) <= t,
        }
    }

    /// `gap_items <= t` for two fills, stopping at the first edge that is near enough.
    fn fills_near(&self, fa: &FillPoly, fc: &FillPoly, j: u32, layer: LayerId, t: f64) -> bool {
        if fc.contains(fa.pts[0]) || fa.contains(fc.pts[0]) {
            return true;
        }
        let mut found = Vec::new();
        (0..fa.pts.len() as u32).any(|e| {
            let (a, b) = fa.edge(e);
            let edge = Prim::Cap { a, b, r: 0.0 };
            found.clear();
            self.idx.query_fills(layer, &edge.bbox().inflate(t.ceil() as Nm + 1), &mut found);
            found.iter().any(|&(id, k)| {
                if id != j {
                    return false;
                }
                let (c, d) = fc.edge(k);
                gap(&edge, &Prim::Cap { a: c, b: d, r: 0.0 }) <= t
            })
        })
    }

    /// The pair in the order it is checked: from the lower item, or in a region run from the
    /// higher one when the lower is not an item of the region. `None` when neither is.
    fn ordered(&self, i: u32, j: u32) -> Option<(u32, u32)> {
        let (lo, hi) = (i.min(j), i.max(j));
        let Some(r) = self.opt.region else { return Some((lo, hi)) };
        let owns = |k: u32| {
            let it = &self.idx.items[k as usize];
            it.fill.is_none() && r.intersects(&it.bbox)
        };
        if owns(lo) {
            Some((lo, hi))
        } else {
            owns(hi).then_some((hi, lo))
        }
    }

    /// The area the GPU must see: everything, or in a region run every item of the region with
    /// what is within clearance of it. `Rect::EMPTY` when the region holds no item.
    fn gpu_scope(&self) -> Option<Rect> {
        let r = self.opt.region?;
        let owners = self
            .idx
            .items
            .iter()
            .filter(|it| it.fill.is_none() && r.intersects(&it.bbox))
            .fold(Rect::EMPTY, |acc, it| acc.union(&it.bbox));
        Some(if owners.is_empty() { owners } else { owners.inflate(self.max_clear + 1) })
    }

    /// The candidate pairs from the capsule broad phase of `bp`, sorted and without duplicates.
    pub(crate) fn gpu_pairs(&self, bp: &CapsuleBroadphase) -> Result<Vec<(u32, u32)>, PassError> {
        let (b, idx) = (self.b, self.idx);
        let scope = self.gpu_scope();
        if scope.is_some_and(|s| s.is_empty()) {
            return Ok(Vec::new());
        }
        let uploaded: Vec<u32> = (0..idx.items.len() as u32)
            .filter(|&i| scope.is_none_or(|s| s.intersects(&idx.items[i as usize].bbox)))
            .collect();
        let bb = b.bbox().union(&idx.items.iter().fold(Rect::EMPTY, |r, it| r.union(&it.bbox)));
        let (ox, oy) = (bb.min.x as f64, bb.min.y as f64);
        let to = |p: P| [((p.x - ox) / 1e6) as f32, ((p.y - oy) / 1e6) as f32];
        let margin = gpu_margin_mm((bb.width().max(bb.height()) as f64 / 1e6) as f32);
        let masks = fan(&uploaded, |&i| self.mask(i));
        let mut caps = Vec::new();
        let mut owner = Vec::new();
        // The largest threshold: how far the kernel's grid search must reach.
        let mut reach = (self.max_clear as f64 / 1e6) as f32;
        for (&i, &(base, mask_a, mask_b)) in uploaded.iter().zip(&masks) {
            let it = &idx.items[i as usize];
            let lm = it.layers.0;
            reach = reach.max(base);
            let mut push = |a: P, e: P, r: f64| {
                caps.push(GpuCap {
                    a: to(a),
                    b: to(e),
                    r: (r / 1e6) as f32,
                    net: it.net.0,
                    layers_lo: lm as u32,
                    layers_hi: (lm >> 32) as u32,
                    reach: base + margin,
                    mask_a,
                    mask_b,
                    _pad: 0,
                });
                owner.push(i);
            };
            if let Some(f) = &it.fill {
                for k in 0..f.pts.len() as u32 {
                    let (a, e) = f.edge(k);
                    push(a, e, 0.0);
                }
                continue;
            }
            for p in &it.prims {
                match p {
                    Prim::Cap { a, b: e, r } => push(*a, *e, *r),
                    Prim::Poly { pts } => {
                        for k in 0..pts.len() {
                            push(pts[k], pts[(k + 1) % pts.len()], 0.0);
                        }
                    }
                    Prim::Arc { w, .. } => {
                        let a = p.arc_c().expect("an arc");
                        // Chords with the sagitta added to the radius: a conservative cover.
                        let n = ((a.sweep.abs() * a.r / 50_000.0).ceil() as usize).clamp(2, 256);
                        let sag = a.r * (1.0 - (a.sweep.abs() / n as f64 / 2.0).cos());
                        for k in 0..n {
                            push(a.point(k as f64 / n as f64), a.point((k + 1) as f64 / n as f64), *w + sag);
                        }
                    }
                }
            }
        }
        let mins: Vec<f32> = self.rule_mins.iter().map(|m| m + margin).collect();
        let max_gap = self.rule_mins.iter().fold(reach, |a, &m| a.max(m)) + margin;
        bp.set_rules(&mins);
        let cap_pairs = bp.pairs_submit(&caps, max_gap).try_join()?;
        let keep = |i: u32, j: u32| (i != j && self.may_pair(i, j)).then(|| self.ordered(i, j)).flatten();
        let mut pairs: Vec<(u32, u32)> = cap_pairs
            .iter()
            .filter_map(|&(a, c)| keep(owner[a as usize], owner[c as usize]))
            .collect();
        // Containment: copper wholly inside another item's fill or polygon has no nearby edge.
        pairs.extend(fan_vecs(&uploaded, |&i| {
            let it = &idx.items[i as usize];
            let probes: Vec<P> = match &it.fill {
                Some(f) => f.pts.first().copied().into_iter().collect(),
                None => it.prims.iter().map(Prim::anchor).collect(),
            };
            let mut found = Vec::new();
            for probe in probes {
                let pt = Point::new(probe.x as i64, probe.y as i64);
                for l in it.layers.iter() {
                    found.extend(idx.fills_containing(l, probe).into_iter().filter_map(|f| keep(i, f)));
                    for j in idx.query_items(l, &Rect::from_points(pt, pt)) {
                        let inside = idx.items[j as usize]
                            .prims
                            .iter()
                            .any(|q| matches!(q, Prim::Poly { pts } if ticad_geom::prim::pt_in_poly(probe, pts)));
                        if inside {
                            found.extend(keep(i, j));
                        }
                    }
                }
            }
            found.sort_unstable();
            found.dedup();
            found
        }));
        pairs.sort_unstable();
        pairs.dedup();
        Ok(pairs)
    }

    /// Checks every candidate exactly, in the order of the sorted candidates.
    pub(crate) fn confirm(&self, mut pairs: Vec<(u32, u32)>) -> Result<Vec<Violation>, Cancelled> {
        one_task(self.task, || {
            pairs.sort_unstable();
            pairs.dedup();
        })?;
        par_chunks(pairs.len(), CONFIRM_CHUNK, self.task, |range| {
            let mut out = Vec::new();
            for &(i, j) in &pairs[range] {
                check_pair(self.b, self.idx, &self.res, self.conn.as_ref(), i, j, &mut out);
            }
            out
        })
    }
}

impl Stage for CopperPairs<'_> {
    type Input = ();
    type Candidate = (u32, u32);

    fn id(&self) -> StageId {
        BROADPHASE_STAGE
    }

    /// By the items the run covers, so the small region of an incremental run stays on the CPU.
    fn size_class(&self, _input: &()) -> SizeClass {
        let count = match self.opt.region {
            None => self.idx.items.len(),
            Some(r) => self.idx.items.iter().filter(|it| r.intersects(&it.bbox)).count(),
        };
        SizeClass::from_item_count(count)
    }

    /// The tiled index sweep, keeping the pairs within their threshold. A cancelled run returns
    /// no candidates and is marked so.
    fn run_cpu(&self, _input: &()) -> Candidates<Self::Candidate> {
        let swept = per_owner(self.idx, &self.opt, DRC_TILE, self.task, |i, out| {
            sweep_item(self.idx, self.max_clear, &self.opt, i, |j| {
                // The exclusions first: the gap of an excluded pair of pours is costly and unused.
                let (a, c) = (&self.idx.items[i as usize], &self.idx.items[j as usize]);
                if self.may_pair(i, j) && !pair_excluded(self.b, a, c) && self.near(i, j) {
                    out.push((i, j));
                }
            });
        });
        Candidates::new(swept.unwrap_or_else(|Cancelled| {
            self.cancelled.store(true, Ordering::Release);
            Vec::new()
        }))
    }

    fn run_gpu(&self, device: &ComputeQueue, _input: &()) -> Result<Candidates<Self::Candidate>, StageError> {
        let bp = CapsuleBroadphase::with_queue(device.handle());
        Ok(Candidates::new(self.gpu_pairs(&bp)?))
    }
}

/// The copper clearance, shorts, crossing tracks and hole clearance violations of `b` (unsorted),
/// with the broad phase where `dispatch` says.
pub fn copper_clearance_dispatch(
    b: &Board,
    idx: &CopperIndex,
    dispatch: &Dispatch,
    opt: &DrcOptions,
    task: &dyn TaskCtx,
) -> Result<Vec<Violation>, Cancelled> {
    let stage = CopperPairs::new(b, idx, opt, task)?;
    let found = dispatch.run(&stage, &());
    if stage.cancelled.load(Ordering::Acquire) {
        return Err(Cancelled);
    }
    found.confirm(|pairs| stage.confirm(pairs))
}
