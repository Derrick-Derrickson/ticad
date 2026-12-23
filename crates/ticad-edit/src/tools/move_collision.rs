//! Live courtyard collision of the move tool (T3.061, REQ_BRD_202, ARCH_PLACE_001,
//! ARCH_DRC_005): the bounded placement queries asked for each moved footprint at its trial
//! position, and the error hatching and tool hint built from their hits.
//!
//! [`find`] runs inside the move tool's interactive-class job. The UI thread only copies the
//! finished primitives into the preview (UIG-107).

use crate::tool::{Overlay, OverlayColor, OverlayPrimitive};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use ticad_drc::courtyard::{courtyard_hits_with, Hit, Trial};
use ticad_geom::{ItemIndex, COURTYARD_SIDES};
use ticad_model::units::{Nm, Point};
use ticad_model::{Board, Footprint};

/// Smallest distance between hatch lines.
const HATCH_STEP_NM: Nm = 600_000;
/// Most hatch lines across one courtyard side.
const MAX_HATCH_LINES: i64 = 64;
/// Most preview primitives of the whole highlight, well inside the overlay provider's budget.
const MAX_PRIMITIVES: usize = 1024;
/// Most references the tool hint names before it counts the rest.
const MAX_NAMED: usize = 3;

/// A bounded placement query asked for each moved footprint. [`CourtyardQuery`] is the courtyard
/// overlap; other queries (the assembly spacing matrix) add their hits through
/// [`default_queries`] or [`crate::tools::MoveTool::with_placement_query`].
pub trait PlacementQuery: Send + Sync {
    /// The footprints footprint `subject` of `board` conflicts with when placed at `trial`.
    /// `moved` holds other footprints that are already at a new position, by footprint index.
    fn hits(
        &self,
        board: &Board,
        index: &ItemIndex,
        subject: usize,
        trial: Trial,
        moved: &BTreeMap<usize, Trial>,
    ) -> Vec<Hit>;
}

/// The one courtyard query, [`courtyard_hits_with`].
pub struct CourtyardQuery;

impl PlacementQuery for CourtyardQuery {
    fn hits(
        &self,
        board: &Board,
        index: &ItemIndex,
        subject: usize,
        trial: Trial,
        moved: &BTreeMap<usize, Trial>,
    ) -> Vec<Hit> {
        courtyard_hits_with(board, index, subject, trial, moved)
    }
}

/// The queries the move tool starts with.
pub fn default_queries() -> Vec<Arc<dyn PlacementQuery>> {
    vec![Arc::new(CourtyardQuery)]
}

#[derive(Clone, Debug)]
struct Shape {
    /// Drawn on a dragged footprint, so it follows the cursor until the next result.
    dragged: bool,
    primitives: Vec<OverlayPrimitive>,
}

/// The overlaps of one cursor position.
#[derive(Clone, Debug, Default)]
pub struct Collisions {
    /// The drag offset the queries were asked for.
    delta: Point,
    /// UUIDs of every footprint in an overlap.
    involved: BTreeSet<String>,
    /// References of the components overlapped, sorted.
    others: Vec<String>,
    shapes: Vec<Shape>,
}

impl Collisions {
    /// Whether the footprint `uuid` is in an overlap.
    pub fn involves(&self, uuid: &str) -> bool {
        self.involved.contains(uuid)
    }

    /// Append the hatched courtyards for the drag offset `delta`.
    pub fn draw(&self, overlay: &mut Overlay, delta: Point) {
        let shift = delta - self.delta;
        for shape in &self.shapes {
            for prim in &shape.primitives {
                let mut prim = prim.clone();
                if shape.dragged && shift != Point::ZERO {
                    match &mut prim {
                        OverlayPrimitive::Line { a, b, .. } => {
                            *a = *a + shift;
                            *b = *b + shift;
                        }
                        OverlayPrimitive::Polyline { points, .. } => {
                            points.iter_mut().for_each(|p| *p = *p + shift);
                        }
                        _ => {}
                    }
                }
                overlay.push(prim);
            }
        }
    }

    /// The tool hint part naming the other components, if there is an overlap.
    pub fn hint(&self) -> Option<String> {
        if self.others.is_empty() {
            return None;
        }
        let named = self.others[..self.others.len().min(MAX_NAMED)].join(", ");
        Some(match self.others.len().saturating_sub(MAX_NAMED) {
            0 => format!("Collides with {named}"),
            more => format!("Collides with {named} +{more}"),
        })
    }
}

/// Ask `queries` about every footprint of `at_trial` (moved copies of footprints of `board`, at
/// their trial positions; rotation is not changed). The footprints named in `dragged` move
/// together and are never reported as each other's obstacles. `delta` is the drag offset.
/// Returns early, with nothing, once `cancelled` is true.
#[allow(clippy::too_many_arguments)]
pub fn find(
    board: &Board,
    index: &ItemIndex,
    at_trial: &[&Footprint],
    dragged: &[String],
    queries: &[Arc<dyn PlacementQuery>],
    delta: Point,
    cancelled: &dyn Fn() -> bool,
) -> Collisions {
    // Queries and the item index number footprints by their position on the board.
    let position = |uuid: &str| board.footprints.position_of(board.footprints.by_uuid(uuid)?);
    let trials: BTreeMap<usize, &Footprint> = at_trial
        .iter()
        .filter_map(|&f| Some((position(&f.uuid)?, f)))
        .collect();
    let dragged: BTreeSet<usize> = dragged.iter().filter_map(|u| position(u)).collect();
    let trial_of = |i: usize, f: &Footprint| Trial::moved(f.pos - board.footprints[i].pos);
    // Footprints already at a new position that stand still: placed earlier or pushed aside.
    let standing: BTreeMap<usize, Trial> = trials
        .iter()
        .filter(|(i, _)| !dragged.contains(i))
        .map(|(&i, &f)| (i, trial_of(i, f)))
        .collect();

    let mut involved = BTreeSet::new();
    let mut others = BTreeSet::new();
    for (&subject, &f) in &trials {
        if cancelled() {
            return Collisions::default();
        }
        let mut without_subject;
        let moved = if standing.contains_key(&subject) {
            without_subject = standing.clone();
            without_subject.remove(&subject);
            &without_subject
        } else {
            &standing
        };
        for query in queries {
            for hit in query.hits(board, index, subject, trial_of(subject, f), moved) {
                if hit.footprint != subject && !dragged.contains(&hit.footprint) {
                    involved.insert(subject);
                    involved.insert(hit.footprint);
                    others.insert(hit.footprint);
                }
            }
        }
    }

    let mut left = MAX_PRIMITIVES;
    let mut shapes = Vec::with_capacity(involved.len());
    for &i in &involved {
        let footprint = trials.get(&i).copied().unwrap_or(&board.footprints[i]);
        let mut primitives = hatched_courtyard(footprint);
        primitives.truncate(left);
        left -= primitives.len();
        shapes.push(Shape { dragged: dragged.contains(&i), primitives });
    }
    let mut others: Vec<String> = others.iter().map(|&i| board.footprints[i].reference.clone()).collect();
    others.sort();
    others.dedup();
    Collisions {
        delta,
        involved: involved.iter().map(|&i| board.footprints[i].uuid.clone()).collect(),
        others,
        shapes,
    }
}

/// The courtyard outlines of `f` and diagonal hatching inside them, in `canvas.error`: a pattern,
/// so the overlap is not marked by colour alone (UIG-045, UIG-060).
fn hatched_courtyard(f: &Footprint) -> Vec<OverlayPrimitive> {
    let mut out = Vec::new();
    for side in COURTYARD_SIDES {
        let Some(outline) = f.courtyard(side) else { continue };
        for ring in &outline.rings {
            out.push(OverlayPrimitive::Polyline {
                points: ring.clone(),
                closed: true,
                width_nm: 0,
                color: OverlayColor::CANVAS_ERROR,
            });
        }
        out.extend(hatch_lines(&outline.rings).into_iter().map(|(a, b)| OverlayPrimitive::Line {
            a,
            b,
            width_nm: 0,
            color: OverlayColor::CANVAS_ERROR,
        }));
    }
    out
}

/// The parts of the diagonals `x + y = c` inside `rings` (even-odd rule).
fn hatch_lines(rings: &[Vec<Point>]) -> Vec<(Point, Point)> {
    let points = || rings.iter().flatten();
    let (Some(x0), Some(x1), Some(y0), Some(y1)) = (
        points().map(|p| p.x).min(),
        points().map(|p| p.x).max(),
        points().map(|p| p.y).min(),
        points().map(|p| p.y).max(),
    ) else {
        return Vec::new();
    };
    let step = (((x1 - x0) + (y1 - y0)) / MAX_HATCH_LINES).max(HATCH_STEP_NM);
    let mut out = Vec::new();
    let mut c = x0 + y0 + step;
    let mut xs: Vec<Nm> = Vec::new();
    while c < x1 + y1 {
        xs.clear();
        for ring in rings {
            for (i, &p) in ring.iter().enumerate() {
                let q = ring[(i + 1) % ring.len()];
                let (sp, sq) = (p.x + p.y - c, q.x + q.y - c);
                if (sp > 0) != (sq > 0) {
                    let t = sp as f64 / (sp - sq) as f64;
                    xs.push(p.x + (t * (q.x - p.x) as f64).round() as Nm);
                }
            }
        }
        xs.sort_unstable();
        for &[a, b] in xs.as_chunks::<2>().0 {
            if b > a {
                out.push((Point::new(a, c - a), Point::new(b, c - b)));
            }
        }
        c += step;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use ticad_testkit::boards::BoardBuilder;

    fn board() -> Board {
        let engine = BoardBuilder::new()
            .layers(2)
            .outline(0.0, 0.0, 60.0, 60.0)
            .smd2("U1", 10.0, 10.0)
            .smd2("U2", 13.0, 10.0)
            .smd2("R1", 30.0, 10.0)
            .smd2("R2", 40.0, 40.0)
            .build();
        (*engine.snapshot().unwrap().board).clone()
    }

    fn moved(board: &Board, reference: &str, offset: Point) -> Footprint {
        let mut f = board.footprints.iter().find(|f| f.reference == reference).unwrap().clone();
        f.pos = f.pos + offset;
        for g in &mut f.graphics {
            ticad_model::read::translate_graphic(g, offset);
        }
        f
    }

    fn run(board: &Board, fps: &[&Footprint], queries: &[Arc<dyn PlacementQuery>]) -> Collisions {
        let dragged: Vec<String> = fps.iter().map(|f| f.uuid.clone()).collect();
        let index = ItemIndex::build(board);
        find(board, &index, fps, &dragged, queries, Point::ZERO, &|| false)
    }

    #[test]
    fn co_dragged_footprints_are_not_each_others_obstacles() {
        let b = board();
        // Both move 2 mm right: U1 now covers U2's old place, which U2 has left.
        let u1 = moved(&b, "U1", Point::mm(2.0, 0.0));
        let u2 = moved(&b, "U2", Point::mm(2.0, 0.0));
        let got = run(&b, &[&u1, &u2], &default_queries());
        assert!(got.hint().is_none(), "{:?}", got.hint());
        let alone = run(&b, &[&u1], &default_queries());
        assert_eq!(alone.hint().as_deref(), Some("Collides with U2"));
        assert!(alone.involves(&u1.uuid) && alone.involves(&u2.uuid));
    }

    struct Always(usize);
    impl PlacementQuery for Always {
        fn hits(
            &self,
            board: &Board,
            _: &ItemIndex,
            _: usize,
            _: Trial,
            _: &BTreeMap<usize, Trial>,
        ) -> Vec<Hit> {
            vec![Hit { footprint: self.0, uuid: board.footprints[self.0].uuid.clone() }]
        }
    }

    #[test]
    fn another_placement_query_adds_its_hits() {
        let b = board();
        let u1 = moved(&b, "U1", Point::mm(20.0, 0.0));
        let far = b.footprints.iter().position(|f| f.reference == "R2").unwrap();
        let mut queries = default_queries();
        queries.push(Arc::new(Always(far)));
        let got = run(&b, &[&u1], &queries);
        assert_eq!(got.hint().as_deref(), Some("Collides with R1, R2"));
    }

    #[test]
    fn hatching_stays_inside_a_concave_outline() {
        // An L shape: the 4 x 4 square less its top-right 2 x 2 quarter.
        let l = [(0.0, 0.0), (2.0, 0.0), (2.0, 2.0), (4.0, 2.0), (4.0, 4.0), (0.0, 4.0)];
        let ring: Vec<Point> = l.iter().map(|&(x, y)| Point::mm(x, y)).collect();
        let lines = hatch_lines(&[ring]);
        assert!(lines.len() > 5);
        for (a, b) in lines {
            let mid = Point::new((a.x + b.x) / 2, (a.y + b.y) / 2);
            assert!(!(mid.x > 2_000_000 && mid.y < 2_000_000), "hatch outside the L at {mid:?}");
        }
    }
}
