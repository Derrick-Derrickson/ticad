//! Assembly spacing matrix check and its live query (REQ_RUL_055, ARCH_DRC_005, ARCH_RULE_001).
//!
//! The rule is `assembly_spacing` (see [`ticad_rules::assembly`]): the least gap between two
//! component bodies by package class pair, board side and relative orientation. The body of a
//! component is its closed courtyard (a component with no closed courtyard, or on the other side
//! of the board, is not compared). For each neighbouring pair the check
//!
//! 1. finds each body's long axis, the principal axis of its courtyard area (none when the
//!    courtyard is not elongated: the ratio of the principal second moments is at most
//!    [`ELONGATED`], which is an aspect ratio of about 1.05 for a rectangle),
//! 2. takes the direction between the two body centres (the centroids of the courtyards) and
//!    classifies the pair with [`Orientation::classify`]: an end faces the neighbour when its long
//!    axis is within 45 degrees (exclusive) of that direction, otherwise its side does,
//! 3. looks up the required gap in the matrix and compares it with the measured gap, the distance
//!    between the two courtyard outlines (0 when they overlap).
//!
//! [`assembly_spacing_hits`] is the same computation for one footprint at a trial position (a move
//! in progress): it visits only the courtyards of the item index within the matrix's reach of the
//! trial courtyard, like the courtyard and routing queries, and gives the neighbours that are too
//! close. The batch check calls the same pair function for every neighbouring pair, so the live
//! highlight and the batch report agree.

use ticad_geom::par::{one_task, Cancelled};
use ticad_geom::poly::Polys;
use ticad_geom::prim::{poly_poly, P};
use ticad_geom::{ItemIndex, ItemKind as IndexKind, COURTYARD_SIDES};
use ticad_model::{Board, Nm, Point, Rect};
use ticad_rules::assembly::{side_of, AssemblyMatrix, Orientation};
use ticad_rules::Severity;

use crate::check::{Check, Ctx, Region, Registry, Unit};
use crate::courtyard::{courtyard_shape, Trial};
use crate::variant_filter::alternates;
use crate::{fan_vecs, Violation, DRC_EPSILON};

/// A body is elongated (has a long axis) when its larger principal second moment exceeds its
/// smaller by more than this factor.
pub const ELONGATED: f64 = 1.1;

/// The assembly spacing check (REQ_RUL_055).
pub struct AssemblySpacingCheck;

impl Check for AssemblySpacingCheck {
    fn id(&self) -> &'static str {
        "assembly_spacing"
    }

    fn unit(&self) -> Unit {
        Unit::Board
    }

    fn run(&self, ctx: &Ctx<'_>, scope: Region) -> Vec<Violation> {
        self.run_in(ctx, scope).expect("no cancellation")
    }

    fn run_in(&self, ctx: &Ctx<'_>, scope: Region) -> Result<Vec<Violation>, Cancelled> {
        one_task(ctx.task, || assembly_spacing_violations(ctx.board, &AssemblyMatrix::from_board(ctx.board), scope))
    }
}

/// Registers the assembly spacing check.
pub fn register(reg: &mut Registry) {
    reg.register(AssemblySpacingCheck);
}

/// A footprint's body at a trial transform: its courtyard areas, centre and long axis.
pub struct Body {
    rect: Rect,
    areas: Vec<Polys>,
    centre: P,
    /// Direction of the long axis in degrees, or `None` when the body is not elongated.
    axis: Option<f64>,
}

impl Body {
    /// The body of footprint `f` at `trial`; `None` when it has no closed courtyard to measure.
    pub fn of(f: &ticad_model::Footprint, trial: Trial) -> Option<Body> {
        let shape = courtyard_shape(f, trial);
        let areas = shape.areas?;
        if shape.rect.is_empty() || areas.is_empty() {
            return None;
        }
        let rings: Vec<Vec<P>> = areas.iter().flat_map(Polys::rings).filter(|r| r.len() >= 3).collect();
        let (centre, axis) = principal_axis(&rings)?;
        Some(Body { rect: shape.rect, areas, centre, axis })
    }
}

/// The centroid and long axis of the area of `rings` (each ring counted as solid), from the
/// area moments of the polygons. The axis is `None` when the area is not elongated.
fn principal_axis(rings: &[Vec<P>]) -> Option<(P, Option<f64>)> {
    // Work from the first vertex so that the sums stay small.
    let o = *rings.first()?.first()?;
    let (mut area, mut mx, mut my, mut mxx, mut myy, mut mxy) = (0.0, 0.0, 0.0, 0.0, 0.0, 0.0);
    for ring in rings {
        let (mut a, mut cx, mut cy, mut xx, mut yy, mut xy) = (0.0, 0.0, 0.0, 0.0, 0.0, 0.0);
        for (k, p) in ring.iter().enumerate() {
            let q = ring[(k + 1) % ring.len()];
            let (x0, y0, x1, y1) = (p.x - o.x, p.y - o.y, q.x - o.x, q.y - o.y);
            let cross = x0 * y1 - x1 * y0;
            a += cross;
            cx += (x0 + x1) * cross;
            cy += (y0 + y1) * cross;
            xx += (x0 * x0 + x0 * x1 + x1 * x1) * cross;
            yy += (y0 * y0 + y0 * y1 + y1 * y1) * cross;
            xy += (x0 * y1 + 2.0 * x0 * y0 + 2.0 * x1 * y1 + x1 * y0) * cross;
        }
        // Counted solid whichever way the ring runs.
        let s = if a < 0.0 { -1.0 } else { 1.0 };
        area += s * a / 2.0;
        mx += s * cx / 6.0;
        my += s * cy / 6.0;
        mxx += s * xx / 12.0;
        myy += s * yy / 12.0;
        mxy += s * xy / 24.0;
    }
    if area <= 0.0 {
        return None;
    }
    let (cx, cy) = (mx / area, my / area);
    let centre = P::new(o.x + cx, o.y + cy);
    // Second moments about the centroid: `sxx` of x*x, `syy` of y*y, `sxy` of x*y.
    let (sxx, syy, sxy) = (mxx - area * cx * cx, myy - area * cy * cy, mxy - area * cx * cy);
    let half = (sxx - syy) / 2.0;
    let root = (half * half + sxy * sxy).sqrt();
    let (big, small) = ((sxx + syy) / 2.0 + root, (sxx + syy) / 2.0 - root);
    let axis = (big > ELONGATED * small.max(0.0)).then(|| (0.5 * (2.0 * sxy).atan2(sxx - syy)).to_degrees());
    Some((centre, axis))
}

/// The distance between two bodies' courtyard outlines in nanometres: 0 when they touch or
/// overlap.
fn body_gap(a: &Body, b: &Body) -> f64 {
    let (ra, rb): (Vec<Vec<P>>, Vec<Vec<P>>) =
        (a.areas.iter().flat_map(Polys::rings).collect(), b.areas.iter().flat_map(Polys::rings).collect());
    let mut best = f64::INFINITY;
    for p in &ra {
        for q in &rb {
            best = best.min(poly_poly(p, q));
            if best <= 0.0 {
                return 0.0;
            }
        }
    }
    best
}

/// A lower bound of the gap of two boxes (0 when they meet).
fn rect_gap(a: &Rect, b: &Rect) -> f64 {
    let dx = (a.min.x - b.max.x).max(b.min.x - a.max.x).max(0) as f64;
    let dy = (a.min.y - b.max.y).max(b.min.y - a.max.y).max(0) as f64;
    dx.hypot(dy)
}

/// A neighbour that is too close to the queried footprint.
#[derive(Clone, Debug, PartialEq)]
pub struct AssemblyHit {
    /// Index into `Board::footprints` of the neighbour.
    pub footprint: usize,
    pub uuid: String,
    /// How the pair faces each other.
    pub orientation: Orientation,
    /// The gap the matrix asks for, and the gap measured, in nanometres.
    pub required: Nm,
    pub actual: Nm,
    /// The rule of the matrix that sets the gap, and its severity.
    pub rule: String,
    pub severity: Severity,
    /// The middle of the line between the two body centres.
    pub pos: Point,
}

/// The pair function behind both the live query and the batch check: whether footprints `i` and
/// `j` (bodies `bi` and `bj`, as placed or at a trial) keep the spacing the matrix asks for.
fn pair_hit(board: &Board, matrix: &AssemblyMatrix, (i, bi): (usize, &Body), (j, bj): (usize, &Body)) -> Option<AssemblyHit> {
    let (fi, fj) = (board.footprints.nth(i)?, board.footprints.nth(j)?);
    if i == j || fi.layer != fj.layer {
        return None;
    }
    let reach = matrix.reach() as f64;
    if rect_gap(&bi.rect, &bj.rect) >= reach {
        return None;
    }
    let dir = (bj.centre.y - bi.centre.y).atan2(bj.centre.x - bi.centre.x).to_degrees();
    let orientation = Orientation::classify(bi.axis, bj.axis, dir);
    let req = matrix.required(board, i as u32, j as u32, side_of(fi.layer), orientation)?;
    if req.severity == Severity::Ignore || rect_gap(&bi.rect, &bj.rect) >= req.min as f64 {
        return None;
    }
    let gap = body_gap(bi, bj);
    // Alternates may share a location (REQ_BRD_200).
    if gap + DRC_EPSILON >= req.min as f64 || alternates(board, i, j) {
        return None;
    }
    let pos = Point::new(((bi.centre.x + bj.centre.x) / 2.0).round() as Nm, ((bi.centre.y + bj.centre.y) / 2.0).round() as Nm);
    Some(AssemblyHit {
        footprint: j,
        uuid: fj.uuid.clone(),
        orientation,
        required: req.min,
        actual: gap.round() as Nm,
        rule: req.rule,
        severity: req.severity,
        pos,
    })
}

/// The neighbours of footprint `subject`, placed at `trial`, that are closer than the matrix
/// allows, by footprint index. The board is not changed. Only the courtyards in the item index
/// within the matrix's reach of the trial courtyard are visited (the bound of the routing check).
pub fn assembly_spacing_hits(
    board: &Board,
    index: &ItemIndex,
    matrix: &AssemblyMatrix,
    subject: usize,
    trial: Trial,
) -> Vec<AssemblyHit> {
    let Some(subj) = board.footprints.nth(subject) else { return Vec::new() };
    if matrix.is_empty() {
        return Vec::new();
    }
    let Some(body) = Body::of(subj, trial) else { return Vec::new() };
    let query = body.rect.inflate(matrix.reach() + 2);
    let mut candidates = Vec::new();
    for side in COURTYARD_SIDES {
        for id in index.query(side, &query) {
            if let Some(IndexKind::Courtyard { fp, .. }) = index.kind(id) {
                let j = fp as usize;
                if j != subject && board.footprints.nth(j).is_some_and(|f| f.layer == subj.layer) {
                    candidates.push(j);
                }
            }
        }
    }
    candidates.sort_unstable();
    candidates.dedup();
    candidates
        .into_iter()
        .filter_map(|j| {
            let other = Body::of(board.footprints.nth(j)?, Trial::NONE)?;
            pair_hit(board, matrix, (subject, &body), (j, &other))
        })
        .collect()
}

/// Every pair of footprints that is closer than the matrix allows, as violations of the
/// `assembly_spacing` check, within `scope` (a pair counts when either body meets it).
pub fn assembly_spacing_violations(board: &Board, matrix: &AssemblyMatrix, scope: Region) -> Vec<Violation> {
    if matrix.is_empty() {
        return Vec::new();
    }
    let ids: Vec<usize> = (0..board.footprints.len()).collect();
    let bodies: Vec<Option<Body>> = crate::fan(&ids, |&i| board.footprints.nth(i).and_then(|f| Body::of(f, Trial::NONE)));
    // The bodies in order of their left edge: a body's neighbours follow it until their left edge
    // passes its right edge plus the reach.
    let mut order: Vec<usize> = ids.iter().copied().filter(|&i| bodies[i].is_some()).collect();
    order.sort_by_key(|&i| (bodies[i].as_ref().map_or(0, |b| b.rect.min.x), i));
    let reach = matrix.reach();
    let positions: Vec<usize> = (0..order.len()).collect();
    fan_vecs(&positions, |&p| {
        let i = order[p];
        let Some(bi) = bodies[i].as_ref() else { return Vec::new() };
        let mut out = Vec::new();
        for &j in &order[p + 1..] {
            let Some(bj) = bodies[j].as_ref() else { continue };
            if bj.rect.min.x > bi.rect.max.x + reach {
                break;
            }
            if scope.is_some_and(|r| !bi.rect.intersects(&r) && !bj.rect.intersects(&r)) {
                continue;
            }
            let ((lo, blo), (hi, bhi)) = if i < j { ((i, bi), (j, bj)) } else { ((j, bj), (i, bi)) };
            if let Some(h) = pair_hit(board, matrix, (lo, blo), (hi, bhi)) {
                out.push(Violation::new(
                    board,
                    "assembly_spacing",
                    h.rule.clone(),
                    vec![ticad_geom::ItemRef::Footprint(lo as u32), ticad_geom::ItemRef::Footprint(hi as u32)],
                    h.pos,
                    board.footprints.nth(lo).map(|f| f.layer),
                    Some(h.required),
                    Some(h.actual),
                )
                .with_severity(h.severity));
            }
        }
        out
    })
}
