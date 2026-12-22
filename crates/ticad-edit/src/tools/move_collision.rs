//! Live placement collisions while components are being moved (T3.061, REQ_BRD_202,
//! ARCH_PLACE_001, ARCH_DRC_005, UIG-045, UIG-060).
//!
//! The move tool runs [`PlacementQueries::report`] on the interactive-class preview job, with a
//! trial position for every moved footprint. A [`CollisionReport`] contains the outlines and hatch
//! strokes, so the UI thread only copies the strokes into the tool preview.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use ticad_drc::courtyard::{courtyard_box, courtyard_hits_with, courtyard_shape, Trial};
use ticad_geom::{ItemIndex, COURTYARD_SIDES};
use ticad_model::units::{Nm, Point, Rect};
use ticad_model::{Board, Footprint};

use crate::tool::{Overlay, OverlayColor, OverlayPrimitive};

/// The colour of collision outlines and hatching: `canvas.error` of the dark theme. The canvas
/// overlay replaces this value with the `canvas.error` colour of the current theme.
pub const COLLISION_COLOR: OverlayColor = OverlayColor::rgba(0xF0, 0x66, 0x74, 0xFF);

/// Component names listed in the tool hint before the rest are counted.
const MAX_HINT_NAMES: usize = 3;
const HATCH_STEP_NM: f64 = 600_000.0;
const MIN_HATCH_LINES: f64 = 6.0;
const MAX_HATCH_LINES: f64 = 64.0;

/// One collision between a moved component and another component. Both fields are indices into
/// `Board::footprints`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PlacementHit {
    pub moved: usize,
    pub other: usize,
}

/// A bounded placement query on the trial positions of a move. The query runs on a worker for
/// every cursor position, so an implementation must visit only the neighbourhood of the moved
/// footprints.
pub trait PlacementQuery: Send + Sync {
    /// Returns the hits of each footprint in `moved`, a map from footprint index to trial
    /// transform. `board` and `index` describe the positions from before the move.
    fn hits(&self, board: &Board, index: &ItemIndex, moved: &BTreeMap<usize, Trial>) -> Vec<PlacementHit>;
}

/// Courtyard overlap (`courtyard_hits`, ARCH_DRC_005).
#[derive(Clone, Copy, Debug, Default)]
pub struct CourtyardQuery;

impl PlacementQuery for CourtyardQuery {
    fn hits(&self, board: &Board, index: &ItemIndex, moved: &BTreeMap<usize, Trial>) -> Vec<PlacementHit> {
        // The courtyard query tests every entry of the map given to it, so each subject gets only
        // the nearby moved footprints. A large selection would otherwise cost a quadratic number of
        // courtyard shapes. A moved footprint near the old or the new position is near.
        let boxes: Vec<(usize, Trial, Rect, Rect)> = moved
            .iter()
            .map(|(&i, &t)| {
                let f = &board.footprints[i];
                (i, t, courtyard_box(f), courtyard_shape(f, t).rect)
            })
            .collect();
        let mut out = Vec::new();
        for &(i, trial, _, new) in &boxes {
            let query = new.inflate(2);
            let near: BTreeMap<usize, Trial> = boxes
                .iter()
                .filter(|b| query.intersects(&b.2) || query.intersects(&b.3))
                .map(|b| (b.0, b.1))
                .collect();
            out.extend(
                courtyard_hits_with(board, index, i, trial, &near)
                    .into_iter()
                    .map(|h| PlacementHit { moved: i, other: h.footprint }),
            );
        }
        out
    }
}

/// A straight stroke: start point and end point.
pub type Segment = (Point, Point);

/// Holds the outlines and hatching for one colliding component.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Highlight {
    pub uuid: String,
    /// Courtyard outlines at the trial position.
    pub rings: Vec<Vec<Point>>,
    /// Diagonal hatch strokes inside `rings` (pattern, not colour alone: UIG-045).
    pub hatch: Vec<Segment>,
}

/// Holds the result of the placement queries for one cursor position.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CollisionReport {
    /// One entry for each component in a collision, whether moved or stationary.
    pub highlights: Vec<Highlight>,
    /// References of the other components, for the tool hint.
    pub names: Vec<String>,
    /// UUIDs of the colliding moved components.
    pub colliding_moved: BTreeSet<String>,
}

impl CollisionReport {
    pub fn is_empty(&self) -> bool {
        self.highlights.is_empty()
    }

    /// Returns the tool hint part with the names of the other components, or `None` without a
    /// collision.
    pub fn hint(&self) -> Option<String> {
        if self.names.is_empty() {
            return None;
        }
        let mut list = self.names.iter().take(MAX_HINT_NAMES).cloned().collect::<Vec<_>>().join(", ");
        if self.names.len() > MAX_HINT_NAMES {
            list.push_str(&format!(" +{}", self.names.len() - MAX_HINT_NAMES));
        }
        Some(format!("Courtyard overlaps {list}"))
    }

    /// Add the outlines and hatching to a tool preview.
    pub fn draw(&self, ov: &mut Overlay) {
        for h in &self.highlights {
            for ring in &h.rings {
                ov.push(OverlayPrimitive::Polyline {
                    points: ring.clone(),
                    closed: true,
                    width_nm: 0,
                    color: COLLISION_COLOR,
                });
            }
            for &(a, b) in &h.hatch {
                ov.push(OverlayPrimitive::Line { a, b, width_nm: 0, color: COLLISION_COLOR });
            }
        }
    }
}

/// The queries a move runs: courtyard overlap, plus any added by [`PlacementQueries::add`] (the
/// hook for other bounded queries, such as the assembly spacing matrix).
#[derive(Clone)]
pub struct PlacementQueries(Vec<Arc<dyn PlacementQuery>>);

impl Default for PlacementQueries {
    fn default() -> Self {
        Self(vec![Arc::new(CourtyardQuery)])
    }
}

impl PlacementQueries {
    pub fn add(&mut self, query: Arc<dyn PlacementQuery>) {
        self.0.push(query);
    }

    /// Run every query. Each entry of `moved` gives a footprint UUID and an offset from the
    /// position on `board`.
    pub fn report<'a>(
        &self,
        board: &Board,
        index: &ItemIndex,
        moved: impl IntoIterator<Item = (&'a str, Point)>,
    ) -> CollisionReport {
        let moved: BTreeMap<usize, Trial> = moved
            .into_iter()
            .filter_map(|(uuid, offset)| {
                let i = board.footprints.position_of(board.footprints.by_uuid(uuid)?)?;
                Some((i, Trial::moved(offset)))
            })
            .collect();

        let mut colliding = BTreeSet::new();
        let mut others = BTreeSet::new();
        let mut report = CollisionReport::default();
        for query in &self.0 {
            for hit in query.hits(board, index, &moved) {
                colliding.extend([hit.moved, hit.other]);
                others.insert(hit.other);
                report.colliding_moved.insert(board.footprints[hit.moved].uuid.clone());
            }
        }
        // When only moved components collide with each other, each is the other of some hit.
        if others.iter().any(|i| !moved.contains_key(i)) {
            others.retain(|i| !moved.contains_key(i));
        }
        report.names = others.iter().map(|&i| board.footprints[i].reference.clone()).collect();
        report.highlights = colliding
            .into_iter()
            .map(|i| {
                let f = &board.footprints[i];
                let offset = moved.get(&i).map_or(Point::ZERO, |t| t.offset);
                // Each side is hatched alone. The even-odd rule on the outlines of both sides
                // together would cancel the hatching where the two sides coincide.
                let sides = courtyard_rings(f, offset);
                let hatch = sides.iter().flat_map(|rings| hatch_segments(rings)).collect();
                let rings = sides.into_iter().flatten().collect();
                Highlight { uuid: f.uuid.clone(), rings, hatch }
            })
            .collect();
        report
    }
}

/// Returns the courtyard outlines of `f`, moved by `offset`, as one group of rings for each side.
/// A footprint without a closed courtyard gives the bounding box of the courtyard graphics.
fn courtyard_rings(f: &Footprint, offset: Point) -> Vec<Vec<Vec<Point>>> {
    let mut sides: Vec<Vec<Vec<Point>>> = COURTYARD_SIDES
        .iter()
        .filter_map(|&side| f.courtyard(side))
        .map(|outline| outline.rings)
        .collect();
    if sides.is_empty() {
        let r = ticad_engine::courtyard(f);
        if !r.is_empty() {
            sides.push(vec![vec![r.min, Point::new(r.max.x, r.min.y), r.max, Point::new(r.min.x, r.max.y)]]);
        }
    }
    for p in sides.iter_mut().flatten().flatten() {
        *p = *p + offset;
    }
    sides
}

/// Returns 45 degree strokes that fill `rings` by the even-odd rule.
fn hatch_segments(rings: &[Vec<Point>]) -> Vec<Segment> {
    // Each stroke lies on x + y = c.
    let sums = || rings.iter().flatten().map(|p| (p.x + p.y) as f64);
    let lo = sums().fold(f64::INFINITY, f64::min);
    let hi = sums().fold(f64::NEG_INFINITY, f64::max);
    let span = hi - lo;
    if !span.is_finite() || span <= 0.0 {
        return Vec::new();
    }
    let step = HATCH_STEP_NM.min(span / MIN_HATCH_LINES).max(span / MAX_HATCH_LINES);

    let mut out = Vec::new();
    let mut c = lo + step * 0.5;
    while c < hi {
        let mut xs = Vec::new();
        for ring in rings {
            for (i, a) in ring.iter().enumerate() {
                let b = ring[(i + 1) % ring.len()];
                let sa = (a.x + a.y) as f64 - c;
                let sb = (b.x + b.y) as f64 - c;
                if (sa < 0.0) != (sb < 0.0) {
                    xs.push(a.x as f64 + (b.x - a.x) as f64 * sa / (sa - sb));
                }
            }
        }
        xs.sort_by(f64::total_cmp);
        for pair in xs.as_chunks::<2>().0 {
            let at = |x: f64| Point::new(x.round() as Nm, (c - x).round() as Nm);
            out.push((at(pair[0]), at(pair[1])));
        }
        c += step;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hatch_stays_inside_a_concave_outline() {
        // An L shape: a square from (0,0) to (4,4) mm, minus the upper right quarter.
        let ring: Vec<Point> = [(0.0, 0.0), (4.0, 0.0), (4.0, 2.0), (2.0, 2.0), (2.0, 4.0), (0.0, 4.0)]
            .iter()
            .map(|&(x, y)| Point::mm(x, y))
            .collect();
        let hatch = hatch_segments(&[ring]);
        assert!(hatch.len() >= 6, "{}", hatch.len());
        for (a, b) in hatch {
            let mid = ((a.x + b.x) / 2, (a.y + b.y) / 2);
            assert!(!(mid.0 > 2_000_000 && mid.1 > 2_000_000), "stroke in the notch: {a:?} {b:?}");
        }
    }

    /// Returns a board with 0805-sized parts A and B, 10 mm apart.
    fn two_parts() -> Board {
        ticad_testkit::boards::BoardBuilder::new()
            .layers(2)
            .outline(0.0, 0.0, 50.0, 40.0)
            .smd2("A", 20.0, 20.0)
            .smd2("B", 30.0, 20.0)
            .build()
            .board()
            .unwrap()
            .clone()
    }

    fn uuid(board: &Board, reference: &str) -> String {
        board.footprints.iter().find(|f| f.reference == reference).unwrap().uuid.clone()
    }

    #[test]
    fn coincident_front_and_back_courtyards_are_still_hatched() {
        let mut board = two_parts();
        let id = board.footprints.by_uuid(&uuid(&board, "B")).unwrap();
        let mut both = board.footprints[id].clone();
        let back: Vec<_> = both
            .graphics
            .iter()
            .filter(|g| g.layer == COURTYARD_SIDES[0])
            .map(|g| {
                let mut g = g.clone();
                g.layer = COURTYARD_SIDES[1];
                g
            })
            .collect();
        assert!(!back.is_empty());
        both.graphics.extend(back);
        board.footprints.replace(id, both);
        let index = ItemIndex::build(&board);
        let a = uuid(&board, "A");
        let report = PlacementQueries::default().report(&board, &index, [(a.as_str(), Point::mm(9.0, 0.0))]);
        assert_eq!(report.names, ["B"]);
        let b = report.highlights.iter().find(|h| h.uuid == uuid(&board, "B")).unwrap();
        assert_eq!(b.rings.len(), 2, "one outline for each side");
        assert!(b.hatch.len() >= 8, "both sides are hatched: {}", b.hatch.len());
    }

    #[test]
    fn a_moved_part_is_not_tested_at_its_old_position() {
        let board = two_parts();
        let index = ItemIndex::build(&board);
        let (a, b) = (uuid(&board, "A"), uuid(&board, "B"));
        // A goes where B was, and B goes far away.
        let moved = [(a.as_str(), Point::mm(10.0, 0.0)), (b.as_str(), Point::mm(10.0, 10.0))];
        assert!(PlacementQueries::default().report(&board, &index, moved).is_empty());
        // Two moved parts that end on each other collide.
        let moved = [(a.as_str(), Point::mm(10.0, 10.0)), (b.as_str(), Point::mm(0.0, 10.0))];
        assert_eq!(PlacementQueries::default().report(&board, &index, moved).highlights.len(), 2);
    }

    /// Reports each moved footprint as colliding with footprint 1.
    struct SpacingStub;

    impl PlacementQuery for SpacingStub {
        fn hits(&self, _: &Board, _: &ItemIndex, moved: &BTreeMap<usize, Trial>) -> Vec<PlacementHit> {
            moved.keys().map(|&i| PlacementHit { moved: i, other: 1 }).collect()
        }
    }

    #[test]
    fn an_added_query_contributes_its_hits() {
        let board = two_parts();
        let index = ItemIndex::build(&board);
        let a = uuid(&board, "A");
        let moved = [(a.as_str(), Point::ZERO)];
        let mut queries = PlacementQueries::default();
        assert!(queries.report(&board, &index, moved).is_empty());
        queries.add(Arc::new(SpacingStub));
        let report = queries.report(&board, &index, moved);
        assert_eq!(report.names, [board.footprints[1].reference.clone()]);
        assert_eq!(report.highlights.len(), 2);
    }

    #[test]
    fn hint_names_three_then_counts() {
        let report = CollisionReport {
            names: ["R1", "R2", "R3", "R4", "R5"].map(String::from).to_vec(),
            ..Default::default()
        };
        assert_eq!(report.hint().unwrap(), "Courtyard overlaps R1, R2, R3 +2");
    }
}
