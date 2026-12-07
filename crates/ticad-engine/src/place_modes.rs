//! Push and avoid placement resolver on a bounded courtyard-overlap query (T2.446,
//! REQ_BRD_102, REQ_BRD_103, ARCH_PLACE_001).

use std::collections::{BTreeMap, VecDeque};
use std::sync::Arc;
use ticad_core::lock::{describe_item, is_locked};
use ticad_core::{Op, Snapshot};
use ticad_geom::poly::{Join, Polys};
use ticad_geom::prim::P;
use ticad_geom::{ItemIndex, ItemKind as IndexItemKind};
use ticad_model::board::Board;
use ticad_model::footprint::Footprint;
use ticad_model::item::ItemKind;
use ticad_model::layer::LayerId;
use ticad_model::units::{Nm, Point, Rect};

use crate::transform::translate_footprint;
use crate::{courtyard, courtyard_polys, outlines_overlap, EngineError};

/// Extra gap (10 nm) beyond touching so `courtyard_overlaps` (which offsets by 1 nm) sees 0 overlaps.
const CLEARANCE_GAP: Nm = 10;

/// Maximum number of neighbour push steps before falling back to avoid mode.
const MAX_PUSH_STEPS: usize = 64;

/// Maximum number of distinct components that may be pushed in one move.
const MAX_PUSHED_COMPONENTS: usize = 32;

/// Placement obstacle-handling mode for component moves.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum PlaceMode {
    /// Ignore courtyard overlaps (default).
    #[default]
    Free,
    /// Push unlocked neighbours aside the least distance that restores clearance.
    Push,
    /// Stop the moved component at the nearest position to the target that meets clearance.
    Avoid,
}

/// Parse a placement mode string (`free`, `push`, `avoid`).
pub fn parse_place_mode(raw: &str) -> Result<PlaceMode, EngineError> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "" | "free" | "ignore" => Ok(PlaceMode::Free),
        "push" => Ok(PlaceMode::Push),
        "avoid" => Ok(PlaceMode::Avoid),
        other => Err(EngineError(format!(
            "mode must be 'free', 'push', or 'avoid', not '{other}'"
        ))),
    }
}

fn shift_rect(r: &Rect, d: Point) -> Rect {
    if r.is_empty() {
        *r
    } else {
        Rect {
            min: r.min + d,
            max: r.max + d,
        }
    }
}

fn courtyard_polys_shifted(f: &Footprint, delta: Point) -> Option<Vec<Polys>> {
    if delta == Point::ZERO {
        return courtyard_polys(f);
    }
    let mut out = Vec::new();
    for side in [LayerId::F_CRTYD, LayerId::B_CRTYD] {
        if f.courtyard_open(side) {
            return None;
        }
        let Some(outline) = f.courtyard(side) else {
            continue;
        };
        let mut p = Polys::new();
        for ring in &outline.rings {
            let pts: Vec<P> = ring
                .iter()
                .map(|q| P::new((q.x + delta.x) as f64, (q.y + delta.y) as f64))
                .collect();
            p.push_ring(&pts);
        }
        let w = f
            .graphics
            .iter()
            .filter(|g| g.layer == side)
            .map(|g| g.width)
            .max()
            .unwrap_or(0);
        out.push(if w > 0 {
            ticad_geom::poly::offset(p, w as f64 / 2.0, Join::Miter)
        } else {
            p
        });
    }
    Some(out)
}

fn overlaps_with_delta(
    a: &Footprint,
    a_delta: Point,
    b: &Footprint,
    b_delta: Point,
) -> bool {
    if a.layer != b.layer {
        return false;
    }
    let ra = shift_rect(&courtyard(a), a_delta);
    let rb = shift_rect(&courtyard(b), b_delta);
    if ra.is_empty() || rb.is_empty() || !ra.intersects(&rb) {
        return false;
    }
    let (Some(pa), Some(pb)) = (
        courtyard_polys_shifted(a, a_delta),
        courtyard_polys_shifted(b, b_delta),
    ) else {
        return false;
    };
    outlines_overlap(&pa, &pb)
}

/// Bounded courtyard-overlap query over `index`: returns the sorted indices into `board.footprints`
/// of same-side footprints whose closed courtyard outlines overlap `subject` when `subject` is
/// translated by `delta`.
pub fn courtyard_hits(
    board: &Board,
    index: &ItemIndex,
    subject: &Footprint,
    delta: Point,
) -> Vec<usize> {
    let subj_rect = shift_rect(&courtyard(subject), delta);
    if subj_rect.is_empty() {
        return Vec::new();
    }
    let query_rect = subj_rect.inflate(2);
    let mut candidates = Vec::new();
    for side in [LayerId::F_CRTYD, LayerId::B_CRTYD] {
        if subject.courtyard(side).is_none() {
            continue;
        }
        for id in index.query(side, &query_rect) {
            if let Some(IndexItemKind::FpGraphic { fp, .. }) = index.kind(id) {
                let idx = fp as usize;
                let other = &board.footprints[idx];
                if other.uuid != subject.uuid && other.layer == subject.layer {
                    candidates.push(idx);
                }
            }
        }
    }
    candidates.sort_unstable();
    candidates.dedup();
    candidates.retain(|&idx| overlaps_with_delta(subject, delta, &board.footprints[idx], Point::ZERO));
    candidates
}

/// Same as `courtyard_hits`, but accounts for footprints already moved in `deltas`.
fn hits_with_deltas(
    board: &Board,
    index: &ItemIndex,
    deltas: &BTreeMap<usize, Point>,
    subj_idx: usize,
    subj_delta: Point,
) -> Vec<usize> {
    let subject = &board.footprints[subj_idx];
    let subj_rect = shift_rect(&courtyard(subject), subj_delta);
    if subj_rect.is_empty() {
        return Vec::new();
    }
    let query_rect = subj_rect.inflate(2);
    let mut candidates = Vec::new();
    for side in [LayerId::F_CRTYD, LayerId::B_CRTYD] {
        if subject.courtyard(side).is_none() {
            continue;
        }
        for id in index.query(side, &query_rect) {
            if let Some(IndexItemKind::FpGraphic { fp, .. }) = index.kind(id) {
                let idx = fp as usize;
                if idx != subj_idx
                    && !deltas.contains_key(&idx)
                    && board.footprints[idx].layer == subject.layer
                {
                    candidates.push(idx);
                }
            }
        }
    }
    for (&idx, &other_delta) in deltas {
        if idx == subj_idx || board.footprints[idx].layer != subject.layer {
            continue;
        }
        let other_rect = shift_rect(&courtyard(&board.footprints[idx]), other_delta);
        if subj_rect.intersects(&other_rect) {
            candidates.push(idx);
        }
    }
    candidates.sort_unstable();
    candidates.dedup();
    candidates.retain(|&idx| {
        let other_delta = deltas.get(&idx).copied().unwrap_or(Point::ZERO);
        overlaps_with_delta(subject, subj_delta, &board.footprints[idx], other_delta)
    });
    candidates
}

fn dist_sq(a: Point, b: Point) -> i128 {
    let dx = (a.x - b.x) as i128;
    let dy = (a.y - b.y) as i128;
    dx * dx + dy * dy
}

fn lerp_point(a: Point, b: Point, t: f64) -> Point {
    Point::new(
        a.x + ((b.x - a.x) as f64 * t).round() as Nm,
        a.y + ((b.y - a.y) as f64 * t).round() as Nm,
    )
}

/// Least cardinal separation vector to move `mover` (at `mover_delta`) so it no longer overlaps
/// `fixed` (at `fixed_delta`).
fn least_separation(
    mover: &Footprint,
    mover_delta: Point,
    fixed: &Footprint,
    fixed_delta: Point,
    prefer_dir: Point,
) -> Point {
    let rm = shift_rect(&courtyard(mover), mover_delta);
    let rf = shift_rect(&courtyard(fixed), fixed_delta);

    let dirs = [
        (Point::new(1, 0), (rf.max.x - rm.min.x + CLEARANCE_GAP).max(CLEARANCE_GAP)),
        (Point::new(-1, 0), (rm.max.x - rf.min.x + CLEARANCE_GAP).max(CLEARANCE_GAP)),
        (Point::new(0, 1), (rf.max.y - rm.min.y + CLEARANCE_GAP).max(CLEARANCE_GAP)),
        (Point::new(0, -1), (rm.max.y - rf.min.y + CLEARANCE_GAP).max(CLEARANCE_GAP)),
    ];

    let mut best_vec = Point::new(dirs[0].1, 0);
    let mut best_dist = i64::MAX;
    let mut best_align = i128::MIN;

    for (dir, max_d) in dirs {
        let mut lo: Nm = 0;
        let mut hi: Nm = max_d;
        for _ in 0..28 {
            if lo + 1 >= hi {
                break;
            }
            let mid = lo + (hi - lo) / 2;
            let cand = mover_delta + Point::new(dir.x * mid, dir.y * mid);
            if overlaps_with_delta(mover, cand, fixed, fixed_delta) {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        let sep_d = (hi + CLEARANCE_GAP).min(max_d);
        let align = dir.x as i128 * prefer_dir.x as i128 + dir.y as i128 * prefer_dir.y as i128;
        if sep_d < best_dist || (sep_d == best_dist && align > best_align) {
            best_dist = sep_d;
            best_align = align;
            best_vec = Point::new(dir.x * sep_d, dir.y * sep_d);
        }
    }
    best_vec
}

/// Find the nearest clear delta to `target_delta` for `subj_idx`.
fn avoid_position(
    board: &Board,
    index: &ItemIndex,
    deltas: &BTreeMap<usize, Point>,
    subj_idx: usize,
    start_delta: Point,
    target_delta: Point,
) -> Option<Point> {
    if hits_with_deltas(board, index, deltas, subj_idx, target_delta).is_empty() {
        return Some(target_delta);
    }

    let mut candidates: Vec<Point> = Vec::new();

    // 1. Binary search along the move segment start_delta -> target_delta.
    if hits_with_deltas(board, index, deltas, subj_idx, start_delta).is_empty() {
        let mut lo = 0.0_f64;
        let mut hi = 1.0_f64;
        for _ in 0..32 {
            let mid = 0.5 * (lo + hi);
            let p = lerp_point(start_delta, target_delta, mid);
            if hits_with_deltas(board, index, deltas, subj_idx, p).is_empty() {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        let p = lerp_point(start_delta, target_delta, lo);
        if hits_with_deltas(board, index, deltas, subj_idx, p).is_empty() {
            candidates.push(p);
        }
    }

    // 2. Cardinal push-out from each overlapping neighbour at target_delta.
    let subject = &board.footprints[subj_idx];
    let rm = shift_rect(&courtyard(subject), target_delta);
    let hits = hits_with_deltas(board, index, deltas, subj_idx, target_delta);
    for nb_idx in hits {
        let nb = &board.footprints[nb_idx];
        let nb_delta = deltas.get(&nb_idx).copied().unwrap_or(Point::ZERO);
        let rf = shift_rect(&courtyard(nb), nb_delta);
        let push_candidates = [
            Point::new(rf.max.x - rm.min.x + CLEARANCE_GAP, 0),
            Point::new(rf.min.x - rm.max.x - CLEARANCE_GAP, 0),
            Point::new(0, rf.max.y - rm.min.y + CLEARANCE_GAP),
            Point::new(0, rf.min.y - rm.max.y - CLEARANCE_GAP),
        ];
        for sep in push_candidates {
            let cand = target_delta + sep;
            if hits_with_deltas(board, index, deltas, subj_idx, cand).is_empty() {
                candidates.push(cand);
            }
        }
    }

    candidates
        .into_iter()
        .min_by_key(|&c| (dist_sq(c, target_delta), c.x, c.y))
}

/// Resolve moving `component` (UUID or reference) to `target` under `mode`, returning the
/// operations for one commit.
pub fn resolve_move(
    snapshot: &Snapshot,
    component: &str,
    target: Point,
    mode: PlaceMode,
) -> Result<Vec<Op>, EngineError> {
    let board = &snapshot.board;
    let Some((subj_idx, subj)) = board
        .footprints
        .iter()
        .enumerate()
        .find(|(_, f)| f.uuid == component || f.reference == component)
    else {
        return Err(EngineError(format!("no component '{component}'")));
    };

    if is_locked(board, &subj.uuid) {
        return Err(EngineError(format!(
            "{} is locked",
            describe_item(board, Some(ItemKind::Footprint), &subj.uuid)
        )));
    }

    let target_delta = target - subj.pos;
    if mode == PlaceMode::Free || courtyard(subj).is_empty() {
        return Ok(vec![translate_footprint(subj, target_delta)]);
    }

    let index = snapshot
        .stage(crate::pipeline::index::KEY)
        .and_then(|v| v.clone().downcast::<ItemIndex>().ok())
        .unwrap_or_else(|| Arc::new(ItemIndex::build(board)));

    if mode == PlaceMode::Avoid {
        let best_delta = avoid_position(
            board,
            &index,
            &BTreeMap::new(),
            subj_idx,
            Point::ZERO,
            target_delta,
        )
        .unwrap_or(Point::ZERO);
        return Ok(if best_delta == Point::ZERO {
            Vec::new()
        } else {
            vec![translate_footprint(subj, best_delta)]
        });
    }

    // Push mode: push unlocked neighbours in turn, bounded, falling back to avoid if blocked.
    let mut deltas: BTreeMap<usize, Point> = BTreeMap::new();
    deltas.insert(subj_idx, target_delta);
    let mut queue: VecDeque<usize> = VecDeque::new();
    queue.push_back(subj_idx);
    let mut steps = 0usize;
    let mut fallback_to_avoid = false;

    while let Some(u) = queue.pop_front() {
        let u_delta = deltas[&u];
        let hits = hits_with_deltas(board, &index, &deltas, u, u_delta);
        for v in hits {
            if v == subj_idx
                || is_locked(board, &board.footprints[v].uuid)
                || steps >= MAX_PUSH_STEPS
                || (!deltas.contains_key(&v) && deltas.len() >= MAX_PUSHED_COMPONENTS)
            {
                fallback_to_avoid = true;
                break;
            }
            steps += 1;
            let v_delta = deltas.get(&v).copied().unwrap_or(Point::ZERO);
            let sep = least_separation(
                &board.footprints[v],
                v_delta,
                &board.footprints[u],
                u_delta,
                target_delta,
            );
            deltas.insert(v, v_delta + sep);
            queue.push_back(v);
        }
        if fallback_to_avoid {
            break;
        }
    }

    if fallback_to_avoid {
        let best_delta = avoid_position(
            board,
            &index,
            &BTreeMap::new(),
            subj_idx,
            Point::ZERO,
            target_delta,
        )
        .unwrap_or(Point::ZERO);
        return Ok(if best_delta == Point::ZERO {
            Vec::new()
        } else {
            vec![translate_footprint(subj, best_delta)]
        });
    }

    Ok(deltas
        .into_iter()
        .filter(|(_, d)| *d != Point::ZERO)
        .map(|(idx, d)| translate_footprint(&board.footprints[idx], d))
        .collect())
}
