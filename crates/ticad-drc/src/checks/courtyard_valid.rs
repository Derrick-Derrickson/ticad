//! Missing and malformed courtyard checks (`missing_courtyard`, `malformed_courtyard`,
//! REQ_RUL_052, REQ_RUL_053, REQ_BRD_204, ARCH_DRC_005).
//!
//! Both read the courtyard builder's result ([`Footprint::courtyard`] and the open ends that
//! [`courtyard_gaps`] pairs up):
//!
//! - **Missing:** a footprint with no outline at all on `F.CrtYd` or `B.CrtYd`. Footprints with
//!   the `allow_missing_courtyard` attribute are left out, as in KiCad. A footprint whose outline
//!   is open is malformed, not missing. As in KiCad this is off unless the project sets a
//!   severity for `missing_courtyard`; [`courtyard_issues`] always lists it.
//! - **Malformed:** an outline that does not close, with one marker in the middle of each gap
//!   between two open ends; or a closed ring whose edges cross, with the marker at the crossing.
//!   This is an error by default, as in KiCad.

use ticad_geom::par::Cancelled;
use ticad_geom::{ItemRef, COURTYARD_SIDES};
use ticad_model::footprint::Footprint;
use ticad_model::{Board, GraphicGeom, LayerId, Point, Rect};

use crate::check::{Check, Ctx, Region, Registry, Unit};
use crate::config::parse_severity;
use crate::courtyard::courtyard_gaps;
use crate::{sort_violations_in, Severity, Violation};

/// KiCad's name for the missing courtyard test.
pub const MISSING: &str = "missing_courtyard";

/// KiCad's name for the malformed courtyard test.
pub const MALFORMED: &str = "malformed_courtyard";

/// What is wrong with a footprint's courtyard.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Problem {
    /// No courtyard outline on either side.
    Missing,
    /// The outline on `side` does not close: the open ends `from` and `to` either side of a gap
    /// (equal when an end has no partner).
    Open { side: LayerId, from: Point, to: Point },
    /// A closed ring on `side` crosses itself at `at`.
    SelfIntersecting { side: LayerId, at: Point },
}

/// One courtyard problem of one footprint.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CourtyardIssue {
    /// The footprint's index in `Board::footprints`.
    pub footprint: usize,
    pub problem: Problem,
}

impl CourtyardIssue {
    /// The check identifier this problem is reported under.
    pub fn kind(&self) -> &'static str {
        match self.problem {
            Problem::Missing => MISSING,
            _ => MALFORMED,
        }
    }

    /// Where the marker goes: the footprint's position for a missing courtyard, the middle of
    /// the gap, or the crossing.
    pub fn pos(&self, b: &Board) -> Point {
        match self.problem {
            Problem::Missing => b.footprints[self.footprint].pos,
            Problem::Open { from, to, .. } => Point::new(from.x + (to.x - from.x) / 2, from.y + (to.y - from.y) / 2),
            Problem::SelfIntersecting { at, .. } => at,
        }
    }

    /// The courtyard layer of the problem; none for a missing courtyard.
    pub fn layer(&self) -> Option<LayerId> {
        match self.problem {
            Problem::Missing => None,
            Problem::Open { side, .. } | Problem::SelfIntersecting { side, .. } => Some(side),
        }
    }

    /// A one-line description (`no courtyard`, `courtyard not closed`, `courtyard self-intersecting`).
    pub fn text(&self) -> &'static str {
        match self.problem {
            Problem::Missing => "no courtyard",
            Problem::Open { .. } => "courtyard not closed",
            Problem::SelfIntersecting { .. } => "courtyard self-intersecting",
        }
    }
}

fn has_outline(f: &Footprint, side: LayerId) -> bool {
    f.graphics.iter().any(|g| g.layer == side && !matches!(g.geom, GraphicGeom::Text { .. }))
}

/// The cross product sign of `c` against the line `a`→`b`.
fn orient(a: Point, b: Point, c: Point) -> i128 {
    let v = (b.x - a.x) as i128 * (c.y - a.y) as i128 - (b.y - a.y) as i128 * (c.x - a.x) as i128;
    v.signum()
}

fn on_segment(a: Point, b: Point, p: Point) -> bool {
    p.x >= a.x.min(b.x) && p.x <= a.x.max(b.x) && p.y >= a.y.min(b.y) && p.y <= a.y.max(b.y)
}

/// Where segments `a0`-`a1` and `b0`-`b1` meet, if they do.
fn segments_meet(a0: Point, a1: Point, b0: Point, b1: Point) -> Option<Point> {
    let (d1, d2, d3, d4) = (orient(b0, b1, a0), orient(b0, b1, a1), orient(a0, a1, b0), orient(a0, a1, b1));
    if d1 * d2 < 0 && d3 * d4 < 0 {
        // A proper crossing: the intersection point, rounded to the nanometre.
        let (x1, y1, x2, y2) = (a0.x as f64, a0.y as f64, a1.x as f64, a1.y as f64);
        let (x3, y3, x4, y4) = (b0.x as f64, b0.y as f64, b1.x as f64, b1.y as f64);
        let den = (x1 - x2) * (y3 - y4) - (y1 - y2) * (x3 - x4);
        let t = ((x1 - x3) * (y3 - y4) - (y1 - y3) * (x3 - x4)) / den;
        return Some(Point::new((x1 + t * (x2 - x1)).round() as i64, (y1 + t * (y2 - y1)).round() as i64));
    }
    // Touching or overlapping collinear pieces.
    for (s0, s1, p, d) in [(b0, b1, a0, d1), (b0, b1, a1, d2), (a0, a1, b0, d3), (a0, a1, b1, d4)] {
        if d == 0 && on_segment(s0, s1, p) {
            return Some(p);
        }
    }
    None
}

/// The first point where `ring` crosses or touches itself away from the shared corners of
/// neighbouring edges.
pub fn ring_self_intersection(ring: &[Point]) -> Option<Point> {
    let mut pts: Vec<Point> = ring.to_vec();
    pts.dedup();
    if pts.len() > 1 && pts.first() == pts.last() {
        pts.pop();
    }
    let n = pts.len();
    if n < 4 {
        return None;
    }
    let edge = |i: usize| (pts[i], pts[(i + 1) % n]);
    let boxes: Vec<Rect> = (0..n).map(|i| Rect::from_points(edge(i).0, edge(i).1)).collect();
    for i in 0..n {
        for j in i + 2..n {
            // The last edge and the first share a corner.
            if i == 0 && j == n - 1 {
                continue;
            }
            if !boxes[i].inflate(1).intersects(&boxes[j]) {
                continue;
            }
            let ((a0, a1), (b0, b1)) = (edge(i), edge(j));
            if let Some(p) = segments_meet(a0, a1, b0, b1) {
                return Some(p);
            }
        }
    }
    None
}

/// Every courtyard problem of `b`, in footprint then side order: missing courtyards (except
/// footprints that allow it), open outlines (one entry per gap) and self-intersecting rings
/// (one entry per ring).
pub fn courtyard_issues(b: &Board) -> Vec<CourtyardIssue> {
    let mut out = Vec::new();
    let mut gaps = courtyard_gaps(b).into_iter().peekable();
    for (fi, f) in b.footprints.iter().enumerate() {
        if !f.attrs.allow_missing_courtyard && !COURTYARD_SIDES.iter().any(|&s| has_outline(f, s)) {
            out.push(CourtyardIssue { footprint: fi, problem: Problem::Missing });
        }
        for side in COURTYARD_SIDES {
            while let Some(g) = gaps.next_if(|g| g.footprint == fi && g.side == side) {
                out.push(CourtyardIssue { footprint: fi, problem: Problem::Open { side, from: g.from, to: g.to } });
            }
            let Some(poly) = f.courtyard(side) else { continue };
            for ring in &poly.rings {
                if let Some(at) = ring_self_intersection(ring) {
                    out.push(CourtyardIssue { footprint: fi, problem: Problem::SelfIntersecting { side, at } });
                }
            }
        }
    }
    out
}

/// The severity the project sets for `kind`, if any.
fn project_severity(b: &Board, kind: &str) -> Option<Severity> {
    b.rules.rule_severities.get(kind).and_then(|s| parse_severity(s))
}

fn violations(b: &Board, scope: Region, kind: &'static str, ctx: &dyn ticad_geom::par::TaskCtx) -> Result<Vec<Violation>, Cancelled> {
    let severity = match (kind, project_severity(b, kind)) {
        (_, Some(Severity::Ignore)) => return Ok(Vec::new()),
        (_, Some(s)) => s,
        // KiCad's defaults: a missing courtyard is not reported, a malformed one is an error.
        (MISSING, None) => return Ok(Vec::new()),
        (_, None) => Severity::Error,
    };
    let mut out: Vec<Violation> = courtyard_issues(b)
        .into_iter()
        .filter(|i| i.kind() == kind)
        .filter(|i| {
            let p = i.pos(b);
            scope.is_none_or(|s| s.contains(p) || s.contains(b.footprints[i.footprint].pos))
        })
        .map(|i| {
            let f = &b.footprints[i.footprint];
            let rule = format!("{} {}", f.reference, i.text());
            Violation::new(b, kind, rule, vec![ItemRef::Footprint(i.footprint as u32)], i.pos(b), i.layer(), None, None).with_severity(severity)
        })
        .collect();
    sort_violations_in(b, &mut out, ctx)?;
    Ok(out)
}

/// Flags footprints with no courtyard (off unless the project sets a severity, as in KiCad).
pub struct MissingCourtyardCheck;

/// Flags courtyards that do not close or that cross themselves.
pub struct MalformedCourtyardCheck;

impl Check for MissingCourtyardCheck {
    fn id(&self) -> &'static str {
        MISSING
    }

    fn unit(&self) -> Unit {
        Unit::Board
    }

    fn run(&self, ctx: &Ctx<'_>, scope: Region) -> Vec<Violation> {
        self.run_in(ctx, scope).expect("no cancellation")
    }

    fn run_in(&self, ctx: &Ctx<'_>, scope: Region) -> Result<Vec<Violation>, Cancelled> {
        violations(ctx.board, scope, MISSING, ctx.task)
    }
}

impl Check for MalformedCourtyardCheck {
    fn id(&self) -> &'static str {
        MALFORMED
    }

    fn unit(&self) -> Unit {
        Unit::Board
    }

    fn run(&self, ctx: &Ctx<'_>, scope: Region) -> Vec<Violation> {
        self.run_in(ctx, scope).expect("no cancellation")
    }

    fn run_in(&self, ctx: &Ctx<'_>, scope: Region) -> Result<Vec<Violation>, Cancelled> {
        violations(ctx.board, scope, MALFORMED, ctx.task)
    }
}

/// Registers the missing and malformed courtyard checks.
pub fn register(reg: &mut Registry) {
    reg.register(MissingCourtyardCheck);
    reg.register(MalformedCourtyardCheck);
}
