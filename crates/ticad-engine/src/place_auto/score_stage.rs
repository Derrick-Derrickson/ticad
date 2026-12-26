//! Batch placement scoring as a [`Stage`] (T3.077, ARCH_REND_006, ARCH_PLACE_002, REQ_UI_296,
//! REQ_UI_297).
//!
//! Automatic placement tries many candidate placements and keeps the best. This module scores a
//! whole batch of them at once. A [`Placement`] is one candidate: where some footprints would go.
//! [`ScoreBatch`] holds the board and the batch as flat integer tables, and as a [`Stage`] it
//! produces, per candidate,
//!
//! * the *bounding length*: the sum over nets of the half perimeter of the box of the net's pad
//!   centres, in whole nanometres (a cheap stand-in for the ratsnest length), and
//! * the pairs of footprints on one side whose courtyard boxes meet, for the pairs that involve a
//!   footprint the candidate moved (the candidates of the courtyard overlap test).
//!
//! The GPU path (`ticad_gpu::place_score`) and the CPU path compute both with integer arithmetic
//! only, so they return the same rows, not merely rows that agree after rounding; no floating
//! point accumulates anywhere. [`ScoreBatch::confirm`] then decides every pair with the exact
//! courtyard outline test on the CPU and counts the courtyard overlaps of each candidate, and
//! [`rank`] orders the candidates by `(overlaps, bounding length, candidate index)`, a total
//! order whose last key is the candidate's position in the batch, so ties never depend on which
//! path ran or on the order the pairs came back in. The chosen candidates are finally re-scored
//! exactly on the CPU ([`exact_score`]): the airwire minimum spanning tree and the courtyard
//! overlaps of the board with the placement applied, the numbers `placement_score` reports.
//! The `placement_score` reply itself is not touched.

use crate::{airwire_edges, courtyard_overlaps, EngineError};
use rayon::prelude::*;
use std::collections::{BTreeMap, BTreeSet};
use ticad_core::ops::place_footprint_in_place;
use ticad_drc::courtyard::{courtyard_shape, shapes_overlap, CourtyardShape, Trial};
use ticad_drc::variant_filter::alternates;
use ticad_gpu::{Candidates, ComputeQueue, Dispatch, PlaceBox, PlaceMove, PlaceProblem, SizeClass, Stage, StageError, StageId};
use ticad_model::board::{Board, PadKind};
use ticad_model::footprint::Footprint;
use ticad_model::units::{Point, Rect};

/// The stage id in the dispatch table.
pub const SCORE_STAGE: StageId = StageId::new("place.score");

/// One candidate placement: footprints (by index into `Board::footprints`) at new positions and
/// angles. Every other footprint stays where it is.
#[derive(Clone, Debug, PartialEq)]
pub struct Placement {
    /// `(footprint index, position, angle in degrees)`, ascending by index, each index once.
    moves: Vec<(usize, Point, f64)>,
}

impl Placement {
    /// A placement of the footprints named by reference designator.
    pub fn new(board: &Board, moves: &[(&str, Point, f64)]) -> Result<Placement, EngineError> {
        let mut at = Vec::with_capacity(moves.len());
        for (reference, pos, angle) in moves {
            let i = board.footprints.iter().position(|f| f.reference == *reference).ok_or_else(|| EngineError(format!("no footprint {reference}")))?;
            at.push((i, *pos, *angle));
        }
        Placement::from_indices(&at)
    }

    /// A placement of the footprints at the given indices into `Board::footprints`.
    pub fn from_indices(moves: &[(usize, Point, f64)]) -> Result<Placement, EngineError> {
        let mut by_index = BTreeMap::new();
        for &(i, pos, angle) in moves {
            if by_index.insert(i, (pos, angle)).is_some() {
                return Err(EngineError(format!("footprint {i} is placed twice in one candidate")));
            }
        }
        Ok(Placement { moves: by_index.into_iter().map(|(i, (p, a))| (i, p, a)).collect() })
    }

    /// The footprints this candidate moves, as indices.
    pub fn moved(&self) -> impl Iterator<Item = usize> + '_ {
        self.moves.iter().map(|m| m.0)
    }
}

/// The scores of one candidate as both paths produce them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScoreRow {
    /// Position of the candidate in the batch.
    pub candidate: u32,
    /// Sum over nets of the half perimeter of the pad box, in nanometres.
    pub wire_nm: u64,
    /// Footprint pairs `(lower, higher)` on one side, involving a moved footprint, whose courtyard
    /// boxes meet; ascending.
    pub pairs: Vec<(u32, u32)>,
}

/// A candidate after the CPU has decided its pairs exactly.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Scored {
    pub candidate: usize,
    pub wire_nm: u64,
    /// Same-side courtyard overlaps of the board with the placement applied.
    pub overlaps: usize,
}

/// A batch of candidate placements of one board, as flat tables. Also the stage input.
pub struct ScoreBatch<'a> {
    board: &'a Board,
    footprints: Vec<&'a Footprint>,
    placements: Vec<Placement>,
    problem: PlaceProblem,
    /// The courtyard shape of every footprint where it is.
    base_shapes: Vec<CourtyardShape>,
    /// For each candidate, the shapes of its moved footprints, aligned with its moves.
    moved_shapes: Vec<Vec<CourtyardShape>>,
    /// The overlapping pairs of the board as it is, by footprint index.
    base_overlaps: Vec<(u32, u32)>,
}

/// Whether a pad takes part in the airwires (the rule of `airwire_edges`).
fn counts(p: &ticad_model::Pad) -> bool {
    p.net.0 != 0 && p.kind != PadKind::NpThruHole && !p.kind.is_aperture_only()
}

fn side_box(f: &Footprint, rect: &Rect) -> PlaceBox {
    PlaceBox { rect: (!rect.is_empty()).then_some(([rect.min.x, rect.min.y], [rect.max.x, rect.max.y])), side: f.layer.0 as u32 }
}

impl<'a> ScoreBatch<'a> {
    pub fn new(board: &'a Board, placements: &[Placement]) -> Result<ScoreBatch<'a>, EngineError> {
        let footprints: Vec<&Footprint> = board.footprints.iter().collect();
        if let Some(i) = placements.iter().flat_map(|p| p.moved()).find(|&i| i >= footprints.len()) {
            return Err(EngineError(format!("footprint index {i} is not on the board")));
        }
        // The nets that count: two or more pads, and not joined by a zone (planes are left out of
        // the airwire total, so they are left out here).
        let plane: BTreeSet<u32> = board.zones.iter().map(|z| z.net.0).collect();
        let mut pads_per_net: BTreeMap<u32, usize> = BTreeMap::new();
        for f in &footprints {
            for p in f.pads.iter().filter(|p| counts(p)) {
                *pads_per_net.entry(p.net.0).or_default() += 1;
            }
        }
        let mut problem = PlaceProblem::default();
        let mut slots_of_net: BTreeMap<u32, Vec<u32>> = BTreeMap::new();
        let mut fp_slots: Vec<Vec<(usize, u32)>> = vec![Vec::new(); footprints.len()];
        for (fi, f) in footprints.iter().enumerate() {
            for (pi, p) in f.pads.iter().enumerate().filter(|(_, p)| counts(p)) {
                if pads_per_net[&p.net.0] < 2 || plane.contains(&p.net.0) {
                    continue;
                }
                let slot = problem.base_pads.len() as u32;
                problem.base_pads.push([p.pos.x, p.pos.y]);
                slots_of_net.entry(p.net.0).or_default().push(slot);
                fp_slots[fi].push((pi, slot));
            }
        }
        problem.net_starts.push(0);
        for slots in slots_of_net.values() {
            problem.net_pads.extend_from_slice(slots);
            problem.net_starts.push(problem.net_pads.len() as u32);
        }
        let base_shapes: Vec<CourtyardShape> = footprints.iter().map(|f| courtyard_shape(f, Trial::NONE)).collect();
        problem.base_boxes = footprints.iter().zip(&base_shapes).map(|(f, s)| side_box(f, &s.rect)).collect();
        let mut base_overlaps = Vec::new();
        for i in 0..footprints.len() {
            for j in i + 1..footprints.len() {
                if footprints[i].layer == footprints[j].layer && shapes_overlap(&base_shapes[i], &base_shapes[j]) && !alternates(board, i, j) {
                    base_overlaps.push((i as u32, j as u32));
                }
            }
        }
        // Each candidate's moved footprints at their new places.
        let built: Vec<(Vec<PlaceMove>, Vec<CourtyardShape>)> = placements
            .par_iter()
            .map(|pl| {
                let mut moves = Vec::with_capacity(pl.moves.len());
                let mut shapes = Vec::with_capacity(pl.moves.len());
                for &(fi, pos, angle) in &pl.moves {
                    let mut f = footprints[fi].clone();
                    place_footprint_in_place(&mut f, pos, angle);
                    let shape = courtyard_shape(&f, Trial::NONE);
                    moves.push(PlaceMove {
                        footprint: fi as u32,
                        slots: fp_slots[fi].iter().map(|s| s.1).collect(),
                        pads: fp_slots[fi].iter().map(|s| [f.pads[s.0].pos.x, f.pads[s.0].pos.y]).collect(),
                        boxed: side_box(&f, &shape.rect),
                    });
                    shapes.push(shape);
                }
                (moves, shapes)
            })
            .collect();
        let (moves, moved_shapes): (Vec<_>, Vec<_>) = built.into_iter().unzip();
        problem.candidates = moves;
        Ok(ScoreBatch { board, footprints, placements: placements.to_vec(), problem, base_shapes, moved_shapes, base_overlaps })
    }

    /// Number of candidates.
    pub fn len(&self) -> usize {
        self.placements.len()
    }

    pub fn is_empty(&self) -> bool {
        self.placements.is_empty()
    }

    /// The GPU problem tables (what the stage uploads).
    pub fn problem(&self) -> &PlaceProblem {
        &self.problem
    }

    /// The candidate's pad positions: the board's, with its moved footprints' pads replaced.
    fn pad_positions(&self, c: usize) -> Vec<[i64; 2]> {
        let mut pads = self.problem.base_pads.clone();
        for m in &self.problem.candidates[c] {
            for (s, p) in m.slots.iter().zip(&m.pads) {
                pads[*s as usize] = *p;
            }
        }
        pads
    }

    /// One candidate's row, by the CPU path: integers throughout.
    fn cpu_row(&self, c: usize) -> ScoreRow {
        let pads = self.pad_positions(c);
        let nets = &self.problem;
        let mut wire = 0u64;
        for n in 0..nets.net_starts.len() - 1 {
            let slots = &nets.net_pads[nets.net_starts[n] as usize..nets.net_starts[n + 1] as usize];
            let (mut lo, mut hi) = ([i64::MAX; 2], [i64::MIN; 2]);
            for &s in slots {
                for k in 0..2 {
                    lo[k] = lo[k].min(pads[s as usize][k]);
                    hi[k] = hi[k].max(pads[s as usize][k]);
                }
            }
            wire += (hi[0] - lo[0]) as u64 + (hi[1] - lo[1]) as u64;
        }
        // The boxes with the candidate's moves in; a pair is found from its moved member (from the
        // lower one when both moved).
        let mut boxes = nets.base_boxes.clone();
        let moved = &nets.candidates[c];
        for m in moved {
            boxes[m.footprint as usize] = m.boxed;
        }
        let is_moved = |j: usize| moved.binary_search_by_key(&(j as u32), |m| m.footprint).is_ok();
        let mut pairs = Vec::new();
        for m in moved {
            let i = m.footprint as usize;
            let Some((alo, ahi)) = boxes[i].rect else { continue };
            for (j, b) in boxes.iter().enumerate() {
                let Some((blo, bhi)) = b.rect else { continue };
                if j == i || b.side != boxes[i].side || (j < i && is_moved(j)) {
                    continue;
                }
                if alo[0] <= bhi[0] && blo[0] <= ahi[0] && alo[1] <= bhi[1] && blo[1] <= ahi[1] {
                    pairs.push((i.min(j) as u32, i.max(j) as u32));
                }
            }
        }
        pairs.sort_unstable();
        pairs.dedup();
        ScoreRow { candidate: c as u32, wire_nm: wire, pairs }
    }

    /// Decide the candidates' courtyard overlaps exactly on the CPU, with the courtyard outlines,
    /// and return one [`Scored`] per candidate in batch order. A candidate with no row (a stage
    /// that returned fewer) is computed here, so a missing row cannot lower a score.
    pub fn confirm(&self, rows: Vec<ScoreRow>) -> Vec<Scored> {
        let mut by_candidate: Vec<Option<ScoreRow>> = vec![None; self.len()];
        for r in rows {
            if let Some(slot) = by_candidate.get_mut(r.candidate as usize) {
                *slot = Some(r);
            }
        }
        by_candidate
            .into_par_iter()
            .enumerate()
            .map(|(c, row)| {
                let row = row.unwrap_or_else(|| self.cpu_row(c));
                let moved = &self.problem.candidates[c];
                let is_moved = |i: u32| moved.binary_search_by_key(&i, |m| m.footprint).is_ok();
                // The overlaps among footprints the candidate leaves alone are the board's own.
                let kept = self.base_overlaps.iter().filter(|&&(i, j)| !is_moved(i) && !is_moved(j)).count();
                let shape = |i: u32| match moved.binary_search_by_key(&i, |m| m.footprint) {
                    Ok(k) => &self.moved_shapes[c][k],
                    Err(_) => &self.base_shapes[i as usize],
                };
                let hit = row
                    .pairs
                    .iter()
                    .filter(|&&(i, j)| self.footprints[i as usize].layer == self.footprints[j as usize].layer && shapes_overlap(shape(i), shape(j)) && !alternates(self.board, i as usize, j as usize))
                    .count();
                Scored { candidate: c, wire_nm: row.wire_nm, overlaps: kept + hit }
            })
            .collect()
    }
}

impl Stage for ScoreBatch<'_> {
    type Input = ();
    type Candidate = ScoreRow;

    fn id(&self) -> StageId {
        SCORE_STAGE
    }

    fn size_class(&self, _input: &()) -> SizeClass {
        SizeClass::from_item_count(self.len() * (self.problem.base_pads.len() + self.problem.base_boxes.len()))
    }

    fn run_cpu(&self, _input: &()) -> Candidates<ScoreRow> {
        Candidates::new((0..self.len()).into_par_iter().map(|c| self.cpu_row(c)).collect())
    }

    fn run_gpu(&self, device: &ComputeQueue, _input: &()) -> Result<Candidates<ScoreRow>, StageError> {
        let s = ticad_gpu::score_candidates(device, &self.problem)?;
        Ok(Candidates::new(s.wire.into_iter().zip(s.pairs).enumerate().map(|(c, (wire_nm, pairs))| ScoreRow { candidate: c as u32, wire_nm, pairs }).collect()))
    }
}

/// The candidate indices of the best `keep` candidates, best first: fewest courtyard overlaps,
/// then shortest bounding length, then the lowest candidate index. The index makes the order
/// total, so equal scores rank the same way on every run and every path.
pub fn rank(scored: &[Scored], keep: usize) -> Vec<usize> {
    let mut order: Vec<&Scored> = scored.iter().collect();
    order.sort_unstable_by_key(|s| (s.overlaps, s.wire_nm, s.candidate));
    order.into_iter().take(keep).map(|s| s.candidate).collect()
}

/// A candidate scored exactly on the CPU: the numbers `placement_score` reports for the board
/// with the placement applied.
#[derive(Clone, Debug, PartialEq)]
pub struct ExactScore {
    /// Airwire length in millimetres (pad-to-pad minimum spanning tree per net, planes left out).
    pub airwire_mm: f64,
    pub nets: usize,
    pub plane_nets: usize,
    /// The overlapping courtyard pairs, by reference designator.
    pub overlaps: Vec<(String, String)>,
    /// The bounding length, in nanometres, recomputed from the board with the placement applied.
    pub wire_nm: u64,
}

/// The board with `placement` applied.
pub fn apply_placement(board: &Board, placement: &Placement) -> Board {
    let mut b = board.clone();
    for &(i, pos, angle) in &placement.moves {
        let Some(id) = b.footprints.id_at(i) else { continue };
        let mut f = b.footprints[i].clone();
        place_footprint_in_place(&mut f, pos, angle);
        b.footprints.replace(id, f);
    }
    b
}

/// Score `placement` exactly on the CPU, from the board itself and not from the batch tables.
pub fn exact_score(board: &Board, placement: &Placement) -> ExactScore {
    let b = apply_placement(board, placement);
    // The airwire edges come out of a hash map in no fixed order and float addition depends on
    // order, so the lengths are added smallest first: the same board gives the same total.
    let (edges, nets, plane_nets) = airwire_edges(&b);
    let mut lengths: Vec<f64> = edges.iter().map(|(a, c, _, _)| a.dist(*c) / 1e6).collect();
    lengths.sort_by(f64::total_cmp);
    let airwire_mm = lengths.iter().sum();
    // Bounding length by the board's own pads.
    let plane: BTreeSet<u32> = b.zones.iter().map(|z| z.net.0).collect();
    let mut boxes: BTreeMap<u32, ([i64; 2], [i64; 2], usize)> = BTreeMap::new();
    for p in b.footprints.iter().flat_map(|f| f.pads.iter()).filter(|p| counts(p)) {
        let e = boxes.entry(p.net.0).or_insert(([i64::MAX; 2], [i64::MIN; 2], 0));
        e.0 = [e.0[0].min(p.pos.x), e.0[1].min(p.pos.y)];
        e.1 = [e.1[0].max(p.pos.x), e.1[1].max(p.pos.y)];
        e.2 += 1;
    }
    let wire_nm = boxes.iter().filter(|(n, e)| e.2 >= 2 && !plane.contains(n)).map(|(_, e)| (e.1[0] - e.0[0]) as u64 + (e.1[1] - e.0[1]) as u64).sum();
    ExactScore { airwire_mm, nets, plane_nets, overlaps: courtyard_overlaps(&b), wire_nm }
}

/// One of the best candidates, with its exact re-score.
#[derive(Clone, Debug, PartialEq)]
pub struct Ranked {
    pub candidate: usize,
    pub exact: ExactScore,
}

/// Score `placements` as one batch through `dispatch` (on the GPU where the table says so, on the
/// CPU otherwise or when the GPU fails), rank them and re-score the best `keep` exactly.
pub fn best_placements(board: &Board, placements: &[Placement], keep: usize, dispatch: &Dispatch) -> Result<Vec<Ranked>, EngineError> {
    let batch = ScoreBatch::new(board, placements)?;
    let scored = dispatch.run(&batch, &()).candidates.confirm(|rows| batch.confirm(rows));
    Ok(rank(&scored, keep).into_iter().map(|c| Ranked { candidate: c, exact: exact_score(board, &placements[c]) }).collect())
}
