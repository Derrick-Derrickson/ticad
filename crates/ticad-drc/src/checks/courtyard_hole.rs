//! Holes inside courtyards (`pth_inside_courtyard`, `npth_inside_courtyard`, REQ_RUL_054,
//! ARCH_DRC_005).
//!
//! A plated or non-plated pad hole of one footprint that lies inside, or crosses, the courtyard of
//! another footprint is flagged, as in KiCad. A footprint's own holes are not, and neither are
//! vias, which belong to no footprint.
//!
//! - The holes are the drills of the pads ([`holes`]): a round hole is a circle and a slot a
//!   capsule. The pad's copper is not tested, only the hole, as in KiCad.
//! - A hole goes through the board, so it meets the courtyards on both sides. A hole inside the
//!   front and the back courtyard of the same footprint is reported once, on the first side.
//! - The courtyards are the exact closed outlines, shrunk by [`KICAD_SHRINK`] as KiCad shrinks
//!   them: kicad-cli 10 flags a hole 10 µm into a courtyard but not 3 µm, and not one that only
//!   touches it. Open outlines are left to the malformed courtyard check.
//! - With a scope (the dirty rectangle of an incremental run), a pair is checked when the hole or
//!   the courtyard meets the scope.

use ticad_geom::par::{one_task, Cancelled, TaskCtx};
use ticad_geom::poly::{self, offset, Join, Polys};
use ticad_geom::prim::P;
use ticad_geom::{ItemRef, COURTYARD_SIDES};
use ticad_model::{Board, LayerId, PadKind, Point, Rect};

use crate::check::{Check, Ctx, Region, Registry, Unit};
use crate::checks::holes::holes;
use crate::{sort_violations_in, Violation};

/// KiCad's name for a plated hole inside another footprint's courtyard.
pub const PTH: &str = "pth_inside_courtyard";

/// KiCad's name for a non-plated hole inside another footprint's courtyard.
pub const NPTH: &str = "npth_inside_courtyard";

/// How far KiCad shrinks each courtyard before testing it (its maximum arc error, 5 µm).
pub const KICAD_SHRINK: f64 = 5_000.0;

/// Flags pad holes of one footprint inside the courtyard of another: plated holes with
/// `CourtyardHoleCheck(PTH)`, non-plated ones with `CourtyardHoleCheck(NPTH)`, so that each can
/// be turned off on its own.
pub struct CourtyardHoleCheck(pub &'static str);

impl Check for CourtyardHoleCheck {
    fn id(&self) -> &'static str {
        self.0
    }

    fn unit(&self) -> Unit {
        Unit::Board
    }

    fn run(&self, ctx: &Ctx<'_>, scope: Region) -> Vec<Violation> {
        self.run_in(ctx, scope).expect("no cancellation")
    }

    fn run_in(&self, ctx: &Ctx<'_>, scope: Region) -> Result<Vec<Violation>, Cancelled> {
        let mut out = holes_in_courtyards(ctx.board, scope, ctx.task)?;
        out.retain(|v| v.kind == self.0);
        sort_violations_in(ctx.board, &mut out, ctx.task)?;
        Ok(out)
    }
}

/// Registers the holes inside courtyards check.
pub fn register(reg: &mut Registry) {
    reg.register(CourtyardHoleCheck(PTH));
    reg.register(CourtyardHoleCheck(NPTH));
}

/// One footprint's closed courtyard on one side.
struct Yard {
    fp: usize,
    side: LayerId,
    polys: Polys,
    /// The shrunk outline's edges.
    edges: Vec<(P, P)>,
    rect: Rect,
}

fn yards(b: &Board) -> Vec<Yard> {
    let mut out = Vec::new();
    for (fi, f) in b.footprints.iter().enumerate() {
        for side in COURTYARD_SIDES {
            let Some(poly) = f.courtyard(side) else { continue };
            let mut polys = Polys::new();
            for ring in &poly.rings {
                polys.push_ring(&ring.iter().map(|q| P::new(q.x as f64, q.y as f64)).collect::<Vec<_>>());
            }
            let polys = offset(polys, -KICAD_SHRINK, Join::Miter);
            let rings = polys.rings();
            let mut rect = Rect::EMPTY;
            for q in rings.iter().flatten() {
                rect.add_point(Point::new(q.x.floor() as i64, q.y.floor() as i64));
                rect.add_point(Point::new(q.x.ceil() as i64, q.y.ceil() as i64));
            }
            if rect.is_empty() {
                continue;
            }
            let edges = rings.iter().flat_map(|r| (0..r.len()).map(move |i| (r[i], r[(i + 1) % r.len()]))).collect();
            out.push(Yard { fp: fi, side, polys, edges, rect });
        }
    }
    out
}

fn dist_point_seg(p: P, a: P, c: P) -> f64 {
    let (dx, dy) = (c.x - a.x, c.y - a.y);
    let len2 = dx * dx + dy * dy;
    let t = if len2 == 0.0 { 0.0 } else { (((p.x - a.x) * dx + (p.y - a.y) * dy) / len2).clamp(0.0, 1.0) };
    ((p.x - a.x - t * dx).powi(2) + (p.y - a.y - t * dy).powi(2)).sqrt()
}

fn segs_cross(a0: P, a1: P, b0: P, b1: P) -> bool {
    let o = |p: P, q: P, r: P| (q.x - p.x) * (r.y - p.y) - (q.y - p.y) * (r.x - p.x);
    let (d1, d2, d3, d4) = (o(b0, b1, a0), o(b0, b1, a1), o(a0, a1, b0), o(a0, a1, b1));
    d1 * d2 < 0.0 && d3 * d4 < 0.0
}

/// The distance between segments `a0`-`a1` and `b0`-`b1`.
fn dist_seg_seg(a0: P, a1: P, b0: P, b1: P) -> f64 {
    if segs_cross(a0, a1, b0, b1) {
        return 0.0;
    }
    dist_point_seg(a0, b0, b1).min(dist_point_seg(a1, b0, b1)).min(dist_point_seg(b0, a0, a1)).min(dist_point_seg(b1, a0, a1))
}

/// Whether the capsule `a`-`c` of radius `r` overlaps the courtyard: its axis is inside, or an
/// edge is closer to the axis than `r` (touching does not count).
fn hole_in_yard(y: &Yard, a: P, c: P, r: f64) -> bool {
    poly::contains(&y.polys, a) || poly::contains(&y.polys, c) || y.edges.iter().any(|&(e0, e1)| dist_seg_seg(a, c, e0, e1) < r)
}

/// The violations of pad holes inside the courtyards of other footprints within `scope` (`None`
/// for the whole board).
pub fn holes_in_courtyards(b: &Board, scope: Region, task: &dyn TaskCtx) -> Result<Vec<Violation>, Cancelled> {
    let yards = yards(b);
    if yards.is_empty() {
        return Ok(Vec::new());
    }
    one_task(task, || pairs(b, &yards, scope))
}

fn pairs(b: &Board, yards: &[Yard], scope: Region) -> Vec<Violation> {
    let mut out = Vec::new();
    for (item, a, c, r) in holes(b) {
        let ItemRef::Pad { fp, pad } = item else { continue };
        let kind = match b.footprints[fp as usize].pads[pad as usize].kind {
            PadKind::ThruHole => PTH,
            PadKind::NpThruHole => NPTH,
            _ => continue,
        };
        let ri = r.ceil() as i64;
        let hole_rect = Rect::from_points(Point::new(a.x.min(c.x) as i64 - ri, a.y.min(c.y) as i64 - ri), Point::new(a.x.max(c.x) as i64 + ri, a.y.max(c.y) as i64 + ri));
        let mut hosts: Vec<usize> = Vec::new();
        for y in yards.iter().filter(|y| y.fp != fp as usize && y.rect.intersects(&hole_rect)) {
            if hosts.contains(&y.fp) || !scope.is_none_or(|s| s.intersects(&hole_rect) || s.intersects(&y.rect)) {
                continue;
            }
            if hole_in_yard(y, a, c, r) {
                hosts.push(y.fp);
                let centre = Point::new(((a.x + c.x) / 2.0).round() as i64, ((a.y + c.y) / 2.0).round() as i64);
                let (guest, host) = (&b.footprints[fp as usize], &b.footprints[y.fp]);
                let text = format!("hole of {} pad {} inside the courtyard of {}", guest.reference, guest.pads[pad as usize].number, host.reference);
                out.push(Violation::new(b, kind, text, vec![item, ItemRef::Footprint(y.fp as u32)], centre, Some(y.side), None, None));
            }
        }
    }
    out
}
