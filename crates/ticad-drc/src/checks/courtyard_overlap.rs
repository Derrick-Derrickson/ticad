//! Courtyard overlap and component clearance (`courtyards_overlap`, REQ_RUL_051, REQ_BRD_203,
//! ARCH_DRC_005).
//!
//! A pair check over the footprints' courtyards: two courtyards on one side of the board that
//! overlap, or that are closer than the component clearance, are flagged. The clearance is the
//! last enabled `courtyard_clearance` custom rule whose condition matches the pair (either way
//! round, as KiCad evaluates two-item rules), so it can be scoped by component class
//! (`A.ComponentClass`), board side (`A.Layer`) or rule area (`A.intersectsArea('…')`); with no
//! such rule it is zero and the check is KiCad's courtyard overlap test.
//!
//! - The courtyards are the exact outlines of the `F.CrtYd` and `B.CrtYd` graphics, without their
//!   line width, shrunk by [`KICAD_SHRINK`] as KiCad shrinks them: two courtyards overlap when
//!   the overlap is at least 10 µm deep, and the distance reported is the gap plus 10 µm, as
//!   kicad-cli 10 reports it. An open outline is not checked here (the malformed courtyard check
//!   reports it).
//! - The front and back courtyards are checked separately, each against the courtyards on its
//!   side. A footprint with plated through-hole pads occupies both sides: on a side where it has
//!   no courtyard of its own, its courtyard from the other side stands in for it.
//! - Work is split into tiles of [`DRC_TILE`]: each footprint belongs to the tile of the centre of
//!   its courtyard, and a pair is checked in the tile of its lower-numbered footprint, so each
//!   pair is checked once.
//! - With a scope (the dirty rectangle of an incremental run), only the pairs with a footprint
//!   whose courtyard, grown by the largest component clearance, meets the scope are checked.

use std::collections::BTreeMap;

use ticad_geom::par::{par_items, Cancelled};
use ticad_geom::poly::{intersection, offset, Join, Polys, Rule as PolyRule};
use ticad_geom::prim::{Prim, P};
use ticad_geom::{ItemRef, COURTYARD_SIDES};
use ticad_model::{Board, LayerId, Nm, PadKind, Point, Rect};
use ticad_rules::scope::{Ctx as ScopeCtx, Subject};
use ticad_rules::{RuleKind, Severity as RuleSeverity};

use crate::check::{Check, Ctx, Region, Registry, Unit, DRC_TILE};
use crate::{sort_violations_in, Severity, Violation};

/// The check identifier, KiCad's name for the test.
pub const KIND: &str = "courtyards_overlap";

/// The custom rule kind that sets the component clearance (KiCad's `courtyard_clearance`).
pub const RULE: &str = "courtyard_clearance";

/// How far KiCad shrinks each courtyard before testing it (its maximum arc error, 5 µm); measured
/// with kicad-cli 10, which flags an overlap from 10 µm deep and reports a 0.98 mm gap as 0.99 mm.
pub const KICAD_SHRINK: f64 = 5_000.0;

/// Flags courtyards on the same side that overlap or are closer than the component clearance.
pub struct CourtyardOverlapCheck;

impl Check for CourtyardOverlapCheck {
    fn id(&self) -> &'static str {
        KIND
    }

    fn unit(&self) -> Unit {
        Unit::Tile
    }

    fn run(&self, ctx: &Ctx<'_>, scope: Region) -> Vec<Violation> {
        self.run_in(ctx, scope).expect("no cancellation")
    }

    fn run_in(&self, ctx: &Ctx<'_>, scope: Region) -> Result<Vec<Violation>, Cancelled> {
        let b = ctx.board;
        let mut out = courtyard_overlaps(b, scope, ctx.task)?;
        sort_violations_in(b, &mut out, ctx.task)?;
        Ok(out)
    }
}

/// Registers the courtyard overlap check.
pub fn register(reg: &mut Registry) {
    reg.register(CourtyardOverlapCheck);
}

/// One footprint's courtyard on one side.
struct Yard {
    fp: usize,
    /// The courtyard layer this entry is checked on.
    side: LayerId,
    /// Whether this is a through-hole footprint's courtyard from the other side.
    stand_in: bool,
    /// The outline shrunk by [`KICAD_SHRINK`].
    rings: Vec<Vec<P>>,
    polys: Polys,
    rect: Rect,
    /// The courtyard primitives, for rule conditions that test areas.
    prims: Vec<Prim>,
}

fn has_through_hole(b: &Board, fp: usize) -> bool {
    b.footprints[fp].pads.iter().any(|p| p.kind == PadKind::ThruHole)
}

/// The courtyards to check, per side: each closed outline on its own side, and a through-hole
/// footprint's outline on the other side when it has none there.
fn yards(b: &Board) -> Vec<Yard> {
    let mut out = Vec::new();
    for (fi, f) in b.footprints.iter().enumerate() {
        let closed: Vec<(LayerId, ticad_model::footprint::Polygon)> = COURTYARD_SIDES.iter().filter_map(|&s| f.courtyard(s).map(|p| (s, p))).collect();
        let tht = has_through_hole(b, fi);
        for side in COURTYARD_SIDES {
            let own = closed.iter().find(|(s, _)| *s == side);
            let (src, poly, stand_in) = match own {
                Some((s, p)) => (*s, p, false),
                None if tht && !f.courtyard_open(side) => match closed.first() {
                    Some((s, p)) => (*s, p, true),
                    None => continue,
                },
                None => continue,
            };
            let mut polys = Polys::new();
            let mut rect = Rect::EMPTY;
            for ring in &poly.rings {
                let pts: Vec<P> = ring.iter().map(|q| P::new(q.x as f64, q.y as f64)).collect();
                polys.push_ring(&pts);
                for q in ring {
                    rect.add_point(*q);
                }
            }
            if rect.is_empty() {
                continue;
            }
            let polys = offset(polys, -KICAD_SHRINK, Join::Miter);
            if polys.is_empty() {
                continue;
            }
            out.push(Yard { fp: fi, side, stand_in, rings: polys.rings(), polys, rect, prims: ticad_rules::courtyard_prims(f, src) });
        }
    }
    out
}

/// The copper layer of a courtyard side, the layer KiCad evaluates the rule on.
fn copper_side(side: LayerId) -> LayerId {
    if side == LayerId::B_CRTYD { LayerId::B_CU } else { LayerId::F_CU }
}

/// The component clearance rules, last first.
struct Rules<'a> {
    rules: Vec<&'a ticad_rules::Rule>,
    largest: Nm,
}

fn rules(res: Option<&ticad_rules::Resolver>) -> Rules<'_> {
    let kind = RuleKind::Other(RULE.to_owned());
    let rules: Vec<&ticad_rules::Rule> = res.map(|r| r.custom.iter().filter(|r| r.kind == kind && r.enabled).rev().collect()).unwrap_or_default();
    let largest = rules.iter().flat_map(|r| r.values.0.iter()).filter_map(|(_, v)| v.min).max().unwrap_or(0).max(0);
    Rules { rules, largest }
}

/// The clearance between two courtyards: the first rule (last in the file) whose condition
/// matches the pair either way round, with its name and severity; zero with no rule.
fn clearance_for(b: &Board, rules: &Rules<'_>, a: &Yard, c: &Yard) -> (Nm, Option<String>, RuleSeverity) {
    let layer = Some(copper_side(a.side));
    let sa = Subject { item: ItemRef::Footprint(a.fp as u32), net: ticad_model::NetId::NONE, prims: &a.prims };
    let sc = Subject { item: ItemRef::Footprint(c.fp as u32), net: ticad_model::NetId::NONE, prims: &c.prims };
    let ctx = ScopeCtx { b, a: sa, bb: Some(sc), layer, cache: None, maybe: None };
    for r in &rules.rules {
        let Some(min) = r.value_on(&r.kind, layer, b).and_then(|v| v.min) else { continue };
        if r.condition.as_ref().is_none_or(|e| ctx.matches(e)) {
            return (min.max(0), Some(r.name.clone()), r.severity);
        }
    }
    (0, None, RuleSeverity::Error)
}

fn seg_point_dist(p: P, a: P, c: P) -> f64 {
    let (dx, dy) = (c.x - a.x, c.y - a.y);
    let len2 = dx * dx + dy * dy;
    let t = if len2 == 0.0 { 0.0 } else { (((p.x - a.x) * dx + (p.y - a.y) * dy) / len2).clamp(0.0, 1.0) };
    let (qx, qy) = (a.x + t * dx, a.y + t * dy);
    ((p.x - qx).powi(2) + (p.y - qy).powi(2)).sqrt()
}

/// The distance between the outlines of two courtyards that do not overlap, with the midpoint of
/// the closest points.
fn outline_distance(a: &[Vec<P>], c: &[Vec<P>]) -> (f64, Point) {
    let segs = |rings: &[Vec<P>]| -> Vec<(P, P)> { rings.iter().flat_map(|r| (0..r.len()).map(move |i| (r[i], r[(i + 1) % r.len()]))).collect() };
    let (sa, sc) = (segs(a), segs(c));
    let mut best = (f64::INFINITY, Point::ZERO);
    for &(a0, a1) in &sa {
        for &(c0, c1) in &sc {
            for (q, s0, s1) in [(a0, c0, c1), (a1, c0, c1), (c0, a0, a1), (c1, a0, a1)] {
                let d = seg_point_dist(q, s0, s1);
                if d < best.0 {
                    // The foot of the perpendicular, then the midpoint with `q`.
                    let (dx, dy) = (s1.x - s0.x, s1.y - s0.y);
                    let len2 = dx * dx + dy * dy;
                    let t = if len2 == 0.0 { 0.0 } else { (((q.x - s0.x) * dx + (q.y - s0.y) * dy) / len2).clamp(0.0, 1.0) };
                    let foot = P::new(s0.x + t * dx, s0.y + t * dy);
                    best = (d, Point::new(((q.x + foot.x) / 2.0).round() as i64, ((q.y + foot.y) / 2.0).round() as i64));
                }
            }
        }
    }
    best
}

fn tile_of(r: &Rect) -> (i64, i64) {
    let c = r.center();
    (c.x.div_euclid(DRC_TILE), c.y.div_euclid(DRC_TILE))
}

/// The courtyard overlap and clearance violations of `b` within `scope` (`None` for the board).
pub fn courtyard_overlaps(b: &Board, scope: Region, task: &dyn ticad_geom::par::TaskCtx) -> Result<Vec<Violation>, Cancelled> {
    let yards = yards(b);
    if yards.len() < 2 {
        return Ok(Vec::new());
    }
    // The resolver is built only when a component clearance rule may exist.
    let res = b.custom_rules.contains(RULE).then(|| ticad_rules::Resolver::new(b));
    let rules = rules(res.as_ref());
    let grow = rules.largest;
    let in_scope = |y: &Yard| scope.is_none_or(|s| y.rect.inflate(grow).intersects(&s));

    // Per side, the yards in fixed order (footprint, then side), and the tiles they own.
    let mut tiles: BTreeMap<(LayerId, (i64, i64)), Vec<usize>> = BTreeMap::new();
    for (k, y) in yards.iter().enumerate() {
        tiles.entry((y.side, tile_of(&y.rect))).or_default().push(k);
    }
    let tasks: Vec<Vec<usize>> = tiles.into_values().collect();
    let found = par_items(&tasks, task, |_, owned, _| {
        let mut local = Vec::new();
        for &k in owned {
            let a = &yards[k];
            let reach = a.rect.inflate(grow);
            for c in yards.iter().filter(|c| c.side == a.side && c.fp > a.fp && reach.intersects(&c.rect.inflate(1))) {
                // Two through-hole parts meet on the side their courtyards are drawn on.
                if (a.stand_in && c.stand_in) || !(in_scope(a) || in_scope(c)) {
                    continue;
                }
                let (clearance, rule, severity) = clearance_for(b, &rules, a, c);
                if severity == RuleSeverity::Ignore {
                    continue;
                }
                let common = intersection(a.polys.clone(), c.polys.clone(), PolyRule::NonZero);
                let (actual, pos) = if common.is_empty() {
                    let (d, pos) = outline_distance(&a.rings, &c.rings);
                    if d >= clearance as f64 || clearance == 0 {
                        continue;
                    }
                    (d.round() as Nm, pos)
                } else {
                    let first = common.rings().into_iter().flatten().next().map_or(a.rect.center(), |q| Point::new(q.x.round() as i64, q.y.round() as i64));
                    (0, first)
                };
                let (fa, fc) = (&b.footprints[a.fp], &b.footprints[c.fp]);
                let text = match (&rule, actual) {
                    (Some(r), d) if d > 0 => format!("courtyards of {} and {} closer than the component clearance (rule {r})", fa.reference, fc.reference),
                    (Some(r), _) => format!("courtyards of {} and {} overlap (rule {r})", fa.reference, fc.reference),
                    (None, _) => format!("courtyards of {} and {} overlap", fa.reference, fc.reference),
                };
                let sev = match severity {
                    RuleSeverity::Warning => Severity::Warning,
                    _ => Severity::Error,
                };
                let required = (clearance > 0).then_some(clearance);
                local.push(
                    Violation::new(b, KIND, text, vec![ItemRef::Footprint(a.fp as u32), ItemRef::Footprint(c.fp as u32)], pos, Some(a.side), required, Some(actual))
                        .with_severity(sev),
                );
            }
        }
        local
    })?;
    Ok(found.into_iter().flatten().collect())
}
