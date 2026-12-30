//! Courtyards: one query for courtyard overlap at a trial position, and where an outline fails to
//! close (ARCH_DRC_005, ARCH_GEOM_002).
//!
//! The courtyard outlines are `Footprint::courtyard(side)`, the exact polygons of the courtyard
//! graphics; the item index holds each footprint's courtyard per side as an
//! [`IndexKind::Courtyard`] item. [`courtyard_hits`] answers for one footprint at a trial
//! transform without changing the board, and visits only the index items near it. The placement
//! resolver (push and avoid) and the board-wide overlap report both use it.

use std::collections::BTreeMap;

use ticad_geom::poly::{intersection, offset, Join, Polys, Rule};
use ticad_geom::prim::P;
use ticad_geom::{ItemIndex, ItemKind as IndexKind, COURTYARD_SIDES};
use ticad_model::footprint::Footprint;
use ticad_model::{Board, GraphicGeom, LayerId, Point, Rect, Shape};

/// A trial placement of a footprint: rotated by `rotation` degrees about its position, then moved
/// by `offset`. The identity leaves it where it is.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Trial {
    pub offset: Point,
    pub rotation: f64,
}

impl Trial {
    /// The footprint where it is.
    pub const NONE: Trial = Trial { offset: Point::ZERO, rotation: 0.0 };

    /// A move by `offset`, with no rotation.
    pub fn moved(offset: Point) -> Trial {
        Trial { offset, rotation: 0.0 }
    }

    fn apply(&self, f: &Footprint, p: Point) -> Point {
        if self.rotation == 0.0 {
            p + self.offset
        } else {
            (p - f.pos).rotated(self.rotation) + f.pos + self.offset
        }
    }
}

/// A footprint's courtyard at a trial transform.
#[derive(Clone)]
pub struct CourtyardShape {
    /// Bounding box of the closed outlines on both sides, grown by half the widest courtyard line
    /// of the side; for an open side, the box of its graphics. Empty with no courtyard.
    pub rect: Rect,
    /// One area per closed side, grown by half that side's widest courtyard line. None when a
    /// side's outline is open (the shape cannot be checked); empty with no courtyard.
    pub areas: Option<Vec<Polys>>,
}

fn side_graphics(f: &Footprint, side: LayerId) -> impl Iterator<Item = &ticad_model::Graphic> {
    f.graphics.iter().filter(move |g| g.layer == side)
}

fn widest(f: &Footprint, side: LayerId) -> i64 {
    side_graphics(f, side).map(|g| g.width).max().unwrap_or(0)
}

/// The courtyard of `f` at `trial`.
pub fn courtyard_shape(f: &Footprint, trial: Trial) -> CourtyardShape {
    let mut rect = Rect::EMPTY;
    let mut areas = Some(Vec::new());
    for side in COURTYARD_SIDES {
        let w = widest(f, side);
        match f.courtyard(side) {
            Some(outline) => {
                let rings: Vec<Vec<Point>> = outline.rings.iter().map(|r| r.iter().map(|&p| trial.apply(f, p)).collect()).collect();
                let mut bb = Rect::EMPTY;
                for pt in rings.iter().flatten() {
                    bb.add_point(*pt);
                }
                rect = rect.union(&bb.inflate(w / 2));
                if f.courtyard_open(side) {
                    areas = None;
                }
                if let Some(a) = areas.as_mut() {
                    let mut p = Polys::new();
                    for ring in &rings {
                        let pts: Vec<P> = ring.iter().map(|q| P::new(q.x as f64, q.y as f64)).collect();
                        p.push_ring(&pts);
                    }
                    a.push(if w > 0 { offset(p, w as f64 / 2.0, Join::Miter) } else { p });
                }
            }
            None => {
                for g in side_graphics(f, side) {
                    let bb = ticad_model::geom::graphic_bbox(g);
                    let bb = if trial == Trial::NONE || bb.is_empty() {
                        bb
                    } else {
                        let mut t = Rect::EMPTY;
                        for c in [bb.min, Point::new(bb.max.x, bb.min.y), bb.max, Point::new(bb.min.x, bb.max.y)] {
                            t.add_point(trial.apply(f, c));
                        }
                        t
                    };
                    rect = rect.union(&bb);
                }
                if f.courtyard_open(side) {
                    areas = None;
                }
            }
        }
    }
    CourtyardShape { rect, areas }
}

/// Bounding box of `f`'s courtyard where it is (see [`CourtyardShape::rect`]).
pub fn courtyard_box(f: &Footprint) -> Rect {
    courtyard_shape(f, Trial::NONE).rect
}

/// Whether two closed courtyards overlap: some pair of their side areas meets. Touching outlines
/// count.
pub fn areas_overlap(a: &[Polys], b: &[Polys]) -> bool {
    a.iter().any(|p| {
        let grown = offset(p.clone(), 1.0, Join::Miter);
        b.iter().any(|q| !intersection(grown.clone(), q.clone(), Rule::NonZero).is_empty())
    })
}

/// Whether two courtyards overlap. Needs both outlines closed.
pub fn shapes_overlap(a: &CourtyardShape, b: &CourtyardShape) -> bool {
    !a.rect.is_empty()
        && !b.rect.is_empty()
        && a.rect.intersects(&b.rect)
        && matches!((&a.areas, &b.areas), (Some(p), Some(q)) if areas_overlap(p, q))
}

/// A footprint whose courtyard the queried one overlaps.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hit {
    /// Index into `Board::footprints`.
    pub footprint: usize,
    pub uuid: String,
}

/// The footprints on the side of footprint `subject` whose closed courtyards overlap its courtyard
/// when it is placed at `trial`, by footprint index. The board is not changed; only the index
/// items near the trial courtyard are visited.
pub fn courtyard_hits(board: &Board, index: &ItemIndex, subject: usize, trial: Trial) -> Vec<Hit> {
    courtyard_hits_with(board, index, subject, trial, &BTreeMap::new())
}

/// [`courtyard_hits`] with other footprints also at trial transforms (`moved`, by footprint index),
/// as a push placement moves several footprints at once.
pub fn courtyard_hits_with(
    board: &Board,
    index: &ItemIndex,
    subject: usize,
    trial: Trial,
    moved: &BTreeMap<usize, Trial>,
) -> Vec<Hit> {
    let Some(subj) = board.footprints.nth(subject) else { return Vec::new() };
    let shape = courtyard_shape(subj, trial);
    if shape.rect.is_empty() {
        return Vec::new();
    }
    let query = shape.rect.inflate(2);
    let same_side = |i: usize| i != subject && board.footprints[i].layer == subj.layer;
    let mut candidates = Vec::new();
    for side in COURTYARD_SIDES {
        if subj.courtyard(side).is_none() {
            continue;
        }
        for id in index.query(side, &query) {
            if let Some(IndexKind::Courtyard { fp, .. }) = index.kind(id) {
                let i = fp as usize;
                if same_side(i) && !moved.contains_key(&i) {
                    candidates.push(i);
                }
            }
        }
    }
    for (&i, &t) in moved {
        if same_side(i) && query.intersects(&courtyard_shape(&board.footprints[i], t).rect) {
            candidates.push(i);
        }
    }
    candidates.sort_unstable();
    candidates.dedup();
    candidates
        .into_iter()
        .filter(|&i| {
            let t = moved.get(&i).copied().unwrap_or(Trial::NONE);
            shapes_overlap(&shape, &courtyard_shape(&board.footprints[i], t))
                && !crate::variant_filter::alternates(board, subject, i)
        })
        .map(|i| Hit { footprint: i, uuid: board.footprints[i].uuid.clone() })
        .collect()
}

/// Where a courtyard outline fails to close: its two open ends nearest each other.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CourtyardGap {
    /// Index into `Board::footprints`.
    pub footprint: usize,
    pub side: LayerId,
    /// The open ends either side of the gap (equal when an end has no partner).
    pub from: Point,
    pub to: Point,
}

/// The open ends of `f`'s courtyard outline on `side`: the end points of its lines and arcs that
/// no other line or arc ends at (each end point that occurs an odd number of times), sorted.
fn open_ends(f: &Footprint, side: LayerId) -> Vec<Point> {
    let mut count: BTreeMap<Point, usize> = BTreeMap::new();
    for g in side_graphics(f, side) {
        let (a, b) = match g.geom {
            GraphicGeom::Simple(Shape::Segment { a, b }) => (a, b),
            GraphicGeom::Simple(Shape::Arc { start, end, .. }) => (start, end),
            _ => continue,
        };
        if a != b {
            *count.entry(a).or_default() += 1;
            *count.entry(b).or_default() += 1;
        }
    }
    count.into_iter().filter(|(_, n)| n % 2 == 1).map(|(p, _)| p).collect()
}

/// Every gap of every open courtyard outline of `b`, in footprint then side order. The open ends
/// of one outline are paired nearest first.
pub fn courtyard_gaps(b: &Board) -> Vec<CourtyardGap> {
    let mut out = Vec::new();
    for (fi, f) in b.footprints.iter().enumerate() {
        for side in COURTYARD_SIDES {
            if !f.courtyard_open(side) {
                continue;
            }
            let mut ends = open_ends(f, side);
            if ends.is_empty() {
                // The pieces meet end to end but do not form rings (e.g. a branch): report the
                // outline's first point.
                if let Some(p) = side_graphics(f, side).map(ticad_model::geom::graphic_bbox).find(|bb| !bb.is_empty()).map(|bb| bb.min) {
                    out.push(CourtyardGap { footprint: fi, side, from: p, to: p });
                }
                continue;
            }
            while let Some(a) = ends.first().copied() {
                ends.remove(0);
                let d = |p: &Point| ((p.x - a.x) as i128).pow(2) + ((p.y - a.y) as i128).pow(2);
                let nearest = ends.iter().enumerate().min_by_key(|(_, p)| (d(p), **p)).map(|(i, _)| i);
                let to = match nearest {
                    Some(i) => ends.remove(i),
                    None => a,
                };
                out.push(CourtyardGap { footprint: fi, side, from: a, to });
            }
        }
    }
    out
}
