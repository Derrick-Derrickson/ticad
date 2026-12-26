//! Test point rule checks (T3.036, REQ_RUL_145, ARCH_DRC_009).
//!
//! `testpoint_rules` checks every pad marked as a test point (`Pad::test_point`, probed from the
//! mark's side) against the test-point rules, custom rules of these kinds, each looked up for the
//! test point through the resolver (the last matching rule; severity `ignore` lifts it):
//!
//! - `testpoint_side` with `(allowed top bottom)`: the sides a test point may be probed from;
//! - `testpoint_size` (`min`, a length): the smallest probe pad size (the pad's smaller side);
//! - `testpoint_spacing` (`min`, a length): centre-to-centre distance to every other test point
//!   probed from the same side; a pair is held to the larger of the two test points' values;
//! - `testpoint_under_component` with `(allowed forbid)`: the test point must not sit under the
//!   body or courtyard of another component on its side (`(allowed allow)` lifts it);
//! - `testpoint_grid` (`opt`, a length): the probe grid; the pad centre must be on it, counted
//!   from the board's grid origin.
//!
//! Spacing is a pair check: the test points of a side are put in cells of the largest spacing,
//! each pair is measured once (the lower index first) and the result is in index order, so the
//! list does not depend on the scheduling. [`valid_test_points`] is the one definition of a valid
//! test point: one with no violation of these rules. The coverage report and the generator use it.

use std::collections::BTreeMap;

use ticad_geom::index::pad_prims;
use ticad_geom::par::Cancelled;
use ticad_geom::prim::gap;
use ticad_geom::{ItemRef, Prim};
use ticad_model::{Board, Footprint, LayerId, Nm, Pad, Point};
use ticad_rules::resolver::Resolver;
use ticad_rules::scope::Subject;
use ticad_rules::{courtyard_prims, RuleKind, Severity};

use crate::check::{Check, Ctx, Region, Registry, Unit};
use crate::Violation;

const SIDE: &str = "testpoint_side";
const SIZE: &str = "testpoint_size";
const SPACING: &str = "testpoint_spacing";
const UNDER: &str = "testpoint_under_component";
const GRID: &str = "testpoint_grid";
/// Grid tolerance (1 um).
const ON_GRID: Nm = 1_000;

/// Checks test points against the test-point rules.
pub struct TestPointRulesCheck;

impl Check for TestPointRulesCheck {
    fn id(&self) -> &'static str {
        "testpoint_rules"
    }

    fn unit(&self) -> Unit {
        Unit::Board
    }

    fn run(&self, ctx: &Ctx<'_>, scope: Region) -> Vec<Violation> {
        self.run_in(ctx, scope).expect("no cancellation")
    }

    fn run_in(&self, ctx: &Ctx<'_>, scope: Region) -> Result<Vec<Violation>, Cancelled> {
        let (tps, v) = evaluate(ctx.board);
        Ok(match scope {
            None => v,
            Some(r) => v.into_iter().filter(|v| v.items.iter().any(|i| tps.iter().any(|t| t.item == *i && r.contains(t.at)))).collect(),
        })
    }
}

/// Registers the test point rule check.
pub fn register(reg: &mut Registry) {
    reg.register(TestPointRulesCheck);
}

/// A test point: its pad, where it is and the side it is probed from.
#[derive(Clone, Debug, PartialEq)]
pub struct TestPointPad {
    pub item: ItemRef,
    pub at: Point,
    pub side: LayerId,
}

/// The test points of the board that break none of the test-point rules, in board order.
pub fn valid_test_points(b: &Board) -> Vec<TestPointPad> {
    let (tps, v) = evaluate(b);
    tps.into_iter().filter(|t| !v.iter().any(|v| v.items.contains(&t.item))).collect()
}

fn kind(k: &str) -> RuleKind {
    RuleKind::Other(k.to_owned())
}

fn side_word(l: LayerId) -> &'static str {
    if l == LayerId::B_CU { "bottom" } else { "top" }
}

fn mm(n: Nm) -> String {
    let t = format!("{:.3}", n as f64 / 1e6);
    t.trim_end_matches('0').trim_end_matches('.').to_owned()
}

/// The board's test points.
fn test_points(b: &Board) -> Vec<(TestPointPad, &Footprint, &Pad)> {
    let mut out = Vec::new();
    for (fi, f) in b.footprints.iter().enumerate() {
        for (pi, p) in f.pads.iter().enumerate() {
            if let Some(tp) = p.test_point() {
                out.push((TestPointPad { item: ItemRef::Pad { fp: fi as u32, pad: pi as u32 }, at: p.pos, side: tp.layer }, f, p));
            }
        }
    }
    out
}

/// A component's body on `side`: its courtyard there, else the box around its pads when it is on
/// that side.
fn body_on(f: &Footprint, side: LayerId) -> Vec<Prim> {
    let crtyd = if side == LayerId::B_CU { LayerId::B_CRTYD } else { LayerId::F_CRTYD };
    let c = courtyard_prims(f, crtyd);
    if !c.is_empty() || f.layer != side {
        return c;
    }
    let pads: Vec<Prim> = f.pads.iter().flat_map(pad_prims).collect();
    match pads.iter().map(Prim::bbox).reduce(|a, b| a.union(&b)) {
        Some(r) => vec![Prim::Poly {
            pts: [(r.min.x, r.min.y), (r.max.x, r.min.y), (r.max.x, r.max.y), (r.min.x, r.max.y)]
                .into_iter()
                .map(|(x, y)| Point::new(x, y).into())
                .collect(),
        }],
        None => Vec::new(),
    }
}

fn violation(b: &Board, tp: &TestPointPad, items: Vec<ItemRef>, text: String, severity: Severity) -> Violation {
    Violation::new(b, "testpoint_rules", text, items, tp.at, Some(tp.side), None, None).with_severity(severity)
}

/// The test points and every violation of the test-point rules.
fn evaluate(b: &Board) -> (Vec<TestPointPad>, Vec<Violation>) {
    let all = test_points(b);
    let tps: Vec<TestPointPad> = all.iter().map(|t| t.0.clone()).collect();
    if all.is_empty() || !b.custom_rules.contains("testpoint_") {
        return (tps, Vec::new());
    }
    let res = Resolver::new(b);
    let mut out = Vec::new();
    let mut spacing: Vec<Option<(Nm, String, Severity)>> = Vec::with_capacity(all.len());
    for (tp, f, p) in &all {
        let prims = pad_prims(p);
        let s = Subject { item: tp.item, net: p.net, prims: &prims };
        let layer = Some(tp.side);
        let name = format!("test point {}.{}", f.reference, p.number);
        // Side.
        if let Some((allowed, rule, sev)) = res.item_choices_rule(b, &kind(SIDE), s, layer)
            && sev != Severity::Ignore
            && !allowed.iter().any(|w| w == side_word(tp.side))
        {
            let text = format!("{name} is probed from the {} side; rule '{rule}' allows {}", side_word(tp.side), allowed.join(", "));
            out.push(violation(b, tp, vec![tp.item], text, sev));
        }
        // Probe pad size.
        if let (Some(min), _, Some(rule), sev) = res.item_limits_rule(b, &kind(SIZE), s, layer)
            && sev != Severity::Ignore
        {
            let size = p.size.0.min(p.size.1);
            if size < min {
                let text = format!("{name} pad is {} mm; rule '{rule}' requires at least {} mm", mm(size), mm(min));
                let mut v = violation(b, tp, vec![tp.item], text, sev);
                v.required = Some(min);
                v.actual = Some(size);
                out.push(v);
            }
        }
        // Under a component.
        if let Some((allowed, rule, sev)) = res.item_choices_rule(b, &kind(UNDER), s, layer)
            && sev != Severity::Ignore
            && allowed.iter().any(|w| w == "forbid" || w == "no")
        {
            let ItemRef::Pad { fp: own, .. } = tp.item else { unreachable!() };
            for (fj, g) in b.footprints.iter().enumerate() {
                if fj as u32 == own {
                    continue;
                }
                let body = body_on(g, tp.side);
                if body.iter().any(|q| prims.iter().any(|p| gap(p, q) <= 0.0)) {
                    let text = format!("{name} is under component {}; rule '{rule}' forbids it", g.reference);
                    let mut v = violation(b, tp, vec![tp.item], text, sev);
                    v.item_uuids.push(g.uuid.clone());
                    out.push(v);
                }
            }
        }
        // Probe grid.
        if let Some(g) = res.value(b, &kind(GRID), s, layer).opt.filter(|&g| g > 0) {
            let o = b.origins.grid;
            let off = |v: Nm| {
                let r = v.rem_euclid(g);
                r.min(g - r)
            };
            if off(tp.at.x - o.x) > ON_GRID || off(tp.at.y - o.y) > ON_GRID {
                // The rule that set the grid, for its name and severity.
                let rule = res
                    .explain_item(b, s, layer)
                    .into_iter()
                    .find(|r| r.kind == kind(GRID))
                    .and_then(|r| res.custom.iter().rev().find(|c| c.kind == kind(GRID) && c.name == r.opt_source));
                if let Some(rule) = rule.filter(|r| r.severity != Severity::Ignore) {
                    let text = format!("{name} at ({}, {}) mm is off the {} mm probe grid of rule '{}'", mm(tp.at.x - o.x), mm(tp.at.y - o.y), mm(g), rule.name);
                    out.push(violation(b, tp, vec![tp.item], text, rule.severity));
                }
            }
        }
        spacing.push(match res.item_limits_rule(b, &kind(SPACING), s, layer) {
            (Some(min), _, Some(rule), sev) if sev != Severity::Ignore && min > 0 => Some((min, rule.to_owned(), sev)),
            _ => None,
        });
    }
    out.extend(spacing_pairs(b, &all, &spacing));
    (tps, out)
}

/// Centre-to-centre spacing between test points of one side: a pair check over cells of the
/// largest spacing, each pair once, in index order.
fn spacing_pairs(b: &Board, all: &[(TestPointPad, &Footprint, &Pad)], spacing: &[Option<(Nm, String, Severity)>]) -> Vec<Violation> {
    let Some(cell) = spacing.iter().flatten().map(|s| s.0).max() else { return Vec::new() };
    let mut cells: BTreeMap<(LayerId, i64, i64), Vec<usize>> = BTreeMap::new();
    for (i, (tp, _, _)) in all.iter().enumerate() {
        cells.entry((tp.side, tp.at.x.div_euclid(cell), tp.at.y.div_euclid(cell))).or_default().push(i);
    }
    let mut pairs = Vec::new();
    for (i, (tp, _, _)) in all.iter().enumerate() {
        let (cx, cy) = (tp.at.x.div_euclid(cell), tp.at.y.div_euclid(cell));
        for dx in -1..=1 {
            for dy in -1..=1 {
                for &j in cells.get(&(tp.side, cx + dx, cy + dy)).into_iter().flatten() {
                    if j > i {
                        pairs.push((i, j));
                    }
                }
            }
        }
    }
    pairs.sort_unstable();
    let mut out = Vec::new();
    for (i, j) in pairs {
        let need = match (&spacing[i], &spacing[j]) {
            (Some(a), Some(c)) => if c.0 > a.0 { c } else { a },
            (Some(a), None) | (None, Some(a)) => a,
            (None, None) => continue,
        };
        let (a, z) = (&all[i], &all[j]);
        let d = ((a.0.at.x - z.0.at.x) as f64).hypot((a.0.at.y - z.0.at.y) as f64);
        if d.round() < need.0 as f64 {
            let text = format!(
                "test points {}.{} and {}.{} are {} mm apart; rule '{}' requires {} mm",
                a.1.reference,
                a.2.number,
                z.1.reference,
                z.2.number,
                mm(d.round() as Nm),
                need.1,
                mm(need.0)
            );
            let mut v = violation(b, &a.0, vec![a.0.item, z.0.item], text, need.2);
            v.required = Some(need.0);
            v.actual = Some(d.round() as Nm);
            out.push(v);
        }
    }
    out
}
