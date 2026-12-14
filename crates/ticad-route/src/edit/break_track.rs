//! Break a track (REQ_RTE_083): split a segment or an arc at a point into two connected items.
//!
//! The point is snapped onto the track: projected onto a segment, or onto an arc's circle at the
//! nearest angle within its sweep. Both parts keep the original's net, width, layer and lock
//! state. The first part (from the original's start) keeps the original's UUID and position in
//! the track list; the second is added. The parts meet exactly at the snapped point, so
//! connectivity is unchanged. An arc's two parts lie on the original circle.

use ticad_core::{new_uuid, Op};
use ticad_geom::prim::{ArcC, P};
use ticad_model::{Item, Point, Track, TrackGeom};

/// Why a track could not be broken.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BreakError {
    /// The point snaps onto one of the track's ends: there is nothing to split.
    AtEndPoint,
    /// The track has no length (or the arc's points are collinear and coincident).
    Degenerate,
}

impl std::fmt::Display for BreakError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            BreakError::AtEndPoint => write!(f, "the point is at an end of the track: pick a point between its ends"),
            BreakError::Degenerate => write!(f, "the track has no length to break"),
        }
    }
}

impl std::error::Error for BreakError {}

fn p(q: Point) -> P {
    P::new(q.x as f64, q.y as f64)
}

fn round(q: P) -> Point {
    Point::new(q.x.round() as i64, q.y.round() as i64)
}

/// The point of `track` nearest `at`, and the fraction along the track (0 at its start, 1 at its
/// end) where it lies.
pub fn snap(track: &Track, at: Point) -> Result<(Point, f64), BreakError> {
    match track.geom {
        TrackGeom::Segment { a, b } => {
            let (pa, pb, q) = (p(a), p(b), p(at));
            let d = pb.sub(pa);
            let len2 = d.dot(d);
            if len2 == 0.0 {
                return Err(BreakError::Degenerate);
            }
            let t = (q.sub(pa).dot(d) / len2).clamp(0.0, 1.0);
            Ok((round(P::new(pa.x + d.x * t, pa.y + d.y * t)), t))
        }
        TrackGeom::Arc { start, mid, end } => {
            let Some(arc) = ArcC::from_3pts(p(start), p(mid), p(end)) else {
                // Collinear points: the "arc" is a straight track.
                let seg = Track { geom: TrackGeom::Segment { a: start, b: end }, ..track.clone() };
                return snap(&seg, at);
            };
            if arc.sweep == 0.0 {
                return Err(BreakError::Degenerate);
            }
            let ang = (at.y as f64 - arc.c.y).atan2(at.x as f64 - arc.c.x);
            let tau = std::f64::consts::TAU;
            // Fraction of the sweep from the start to the angle, the way the arc turns.
            let along = if arc.sweep > 0.0 { (ang - arc.a0).rem_euclid(tau) } else { (arc.a0 - ang).rem_euclid(tau) };
            let t = along / arc.sweep.abs();
            let t = if t <= 1.0 {
                t
            } else {
                // Outside the sweep: the nearer end.
                let past_end = along - arc.sweep.abs();
                let before_start = tau - along;
                if past_end < before_start { 1.0 } else { 0.0 }
            };
            Ok((round(arc.point(t)), t))
        }
    }
}

/// The middle of `track`: half way along a segment, or half way round an arc (its mid point).
pub fn middle(track: &Track) -> Point {
    match track.geom {
        TrackGeom::Segment { a, b } => Point::new(a.x + (b.x - a.x) / 2, a.y + (b.y - a.y) / 2),
        TrackGeom::Arc { start, mid, end } => match ArcC::from_3pts(p(start), p(mid), p(end)) {
            Some(arc) => round(arc.point(0.5)),
            None => Point::new(start.x + (end.x - start.x) / 2, start.y + (end.y - start.y) / 2),
        },
    }
}

/// The ops that break `track` at the point of it nearest `at`: the original, shortened to end
/// there (same UUID), and a new track from there to the original's end. Refused when that point
/// is one of the track's ends.
pub fn break_at(track: &Track, at: Point) -> Result<Vec<Op>, BreakError> {
    let (q, t) = snap(track, at)?;
    let (start, end) = track.endpoints();
    if q == start || q == end {
        return Err(BreakError::AtEndPoint);
    }
    let (first, second) = match track.geom {
        TrackGeom::Segment { a, b } => (TrackGeom::Segment { a, b: q }, TrackGeom::Segment { a: q, b }),
        TrackGeom::Arc { start, mid, end } => match ArcC::from_3pts(p(start), p(mid), p(end)) {
            Some(arc) => (
                TrackGeom::Arc { start, mid: round(arc.point(t / 2.0)), end: q },
                TrackGeom::Arc { start: q, mid: round(arc.point((1.0 + t) / 2.0)), end },
            ),
            None => (TrackGeom::Segment { a: start, b: q }, TrackGeom::Segment { a: q, b: end }),
        },
    };
    let a = Track { geom: first, ..track.clone() };
    let b = Track { geom: second, uuid: new_uuid(), ..track.clone() };
    Ok(vec![Op::Replace(Item::Track(a)), Op::AddTrack(b)])
}
