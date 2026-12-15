//! Allowed component sides and orientations (T3.032, REQ_BRD_157, REQ_RUL_091, REQ_RUL_092,
//! ARCH_DRC_005).
//!
//! Two checks read the stage 1 placement rule kinds (`allowed_side`, `allowed_rotation`) through
//! `Resolver::placement_limits`, so a rule's scope may select components by reference, class,
//! net or area, the last matching rule wins and severity `ignore` lifts the limit:
//!
//! - `component_side`: a component on a board side its rule forbids, or that its own side
//!   restriction (the footprint field `allowed_side`: `top` or `bottom`) forbids.
//! - `component_rotation`: a component whose rotation is not in the allowed set of its rule.
//!   Angles are compared modulo 360 degrees, with no symmetry assumed (180 is not 0).
//!
//! Each violation names the component, the rule (or the field) and the allowed values. A run
//! limited to a region checks the components whose origin lies in it: the incremental scope of a
//! move is the moved component.

use ticad_geom::par::{Cancelled, TaskCtx};
use ticad_model::{Board, Footprint, LayerId};
use ticad_rules::compclass::{Limit, Side};
use ticad_rules::resolver::Resolver;
use ticad_rules::{RuleKind, Severity};

use crate::check::{Check, Ctx, Region, Registry, Unit};
use crate::{par_chunks, Violation};

const FOOTPRINT_CHUNK: usize = 200;

/// The footprint field that restricts a component to one side.
pub const SIDE_FIELD: &str = "allowed_side";

/// Flags components on a forbidden board side.
pub struct ComponentSideCheck;

/// Flags components whose rotation is not allowed.
pub struct ComponentRotationCheck;

impl Check for ComponentSideCheck {
    fn id(&self) -> &'static str {
        "component_side"
    }

    fn unit(&self) -> Unit {
        Unit::Board
    }

    fn run(&self, ctx: &Ctx<'_>, scope: Region) -> Vec<Violation> {
        self.run_in(ctx, scope).expect("no cancellation")
    }

    fn run_in(&self, ctx: &Ctx<'_>, scope: Region) -> Result<Vec<Violation>, Cancelled> {
        placement_in(ctx.board, scope, ctx.task, Axis::Side)
    }
}

impl Check for ComponentRotationCheck {
    fn id(&self) -> &'static str {
        "component_rotation"
    }

    fn unit(&self) -> Unit {
        Unit::Board
    }

    fn run(&self, ctx: &Ctx<'_>, scope: Region) -> Vec<Violation> {
        self.run_in(ctx, scope).expect("no cancellation")
    }

    fn run_in(&self, ctx: &Ctx<'_>, scope: Region) -> Result<Vec<Violation>, Cancelled> {
        placement_in(ctx.board, scope, ctx.task, Axis::Rotation)
    }
}

/// Registers the placement side and rotation checks.
pub fn register(reg: &mut Registry) {
    reg.register(ComponentSideCheck);
    reg.register(ComponentRotationCheck);
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Axis {
    Side,
    Rotation,
}

fn side_of(f: &Footprint) -> Side {
    if f.layer == LayerId::B_CU { Side::Bottom } else { Side::Top }
}

fn side_word(s: Side) -> &'static str {
    match s {
        Side::Top => "top",
        Side::Bottom => "bottom",
    }
}

/// The footprint's own side restriction (its `allowed_side` field).
fn own_side(f: &Footprint) -> Option<Side> {
    match f.prop(SIDE_FIELD)?.trim().to_ascii_lowercase().as_str() {
        "top" | "front" | "f.cu" => Some(Side::Top),
        "bottom" | "back" | "b.cu" => Some(Side::Bottom),
        _ => None,
    }
}

fn same_angle(a: f64, b: f64) -> bool {
    let d = (a - b).rem_euclid(360.0);
    d < 1e-6 || 360.0 - d < 1e-6
}

/// An angle as the rules write it: without a trailing `.0`.
fn deg(a: f64) -> String {
    let a = a.rem_euclid(360.0);
    let t = format!("{a:.3}");
    t.trim_end_matches('0').trim_end_matches('.').to_owned()
}

fn violation(b: &Board, f: &Footprint, kind: &'static str, text: String, severity: Severity) -> Violation {
    let mut v = Violation::new(b, kind, text, Vec::new(), f.pos, Some(f.layer), None, None).with_severity(severity);
    v.item_uuids = vec![f.uuid.clone()];
    v
}

fn side_violation(b: &Board, f: &Footprint, limit: Option<&Limit<Side>>) -> Option<Violation> {
    let side = side_of(f);
    if let Some(l) = limit.filter(|l| l.severity != Severity::Ignore)
        && !l.allowed.contains(&side)
    {
        let allowed: Vec<&str> = l.allowed.iter().map(|s| side_word(*s)).collect();
        let text = format!("{} is on the {} side; rule '{}' allows {}", f.reference, side_word(side), l.rule, allowed.join(", "));
        return Some(violation(b, f, "component_side", text, l.severity));
    }
    match own_side(f) {
        Some(own) if own != side => {
            let text = format!("{} is on the {} side; its {SIDE_FIELD} field allows {}", f.reference, side_word(side), side_word(own));
            Some(violation(b, f, "component_side", text, Severity::Error))
        }
        _ => None,
    }
}

fn rotation_violation(b: &Board, f: &Footprint, limit: Option<&Limit<f64>>) -> Option<Violation> {
    let l = limit.filter(|l| l.severity != Severity::Ignore)?;
    if l.allowed.iter().any(|&a| same_angle(a, f.angle)) {
        return None;
    }
    let allowed: Vec<String> = l.allowed.iter().map(|a| deg(*a)).collect();
    let text = format!("{} is rotated {} degrees; rule '{}' allows {}", f.reference, deg(f.angle), l.rule, allowed.join(", "));
    Some(violation(b, f, "component_rotation", text, l.severity))
}

fn placement_in(b: &Board, scope: Region, task: &dyn TaskCtx, axis: Axis) -> Result<Vec<Violation>, Cancelled> {
    // The rules are the board's custom rules (see `Resolver::new`): a placement rule names its kind
    // in their text, so a board without the word needs no resolver.
    let (word, kind) = match axis {
        Axis::Side => ("allowed_side", RuleKind::AllowedSide),
        Axis::Rotation => ("allowed_rotation", RuleKind::AllowedRotation),
    };
    let own = axis == Axis::Side && b.footprints.iter().any(|f| f.prop(SIDE_FIELD).is_some());
    if b.footprints.is_empty() || (!own && !b.custom_rules.contains(word)) {
        return Ok(Vec::new());
    }
    let res = Resolver::new(b);
    if !own && !res.custom.iter().any(|r| r.enabled && r.kind == kind) {
        return Ok(Vec::new());
    }
    par_chunks(b.footprints.len(), FOOTPRINT_CHUNK, task, |range| {
        let mut out = Vec::new();
        for i in range {
            let Some(f) = b.footprints.nth(i) else { continue };
            if f.reference.is_empty() || scope.is_some_and(|r| !r.contains(f.pos)) {
                continue;
            }
            let lim = res.placement_limits(b, i as u32);
            let v = match axis {
                Axis::Side => side_violation(b, f, lim.side.as_ref()),
                Axis::Rotation => rotation_violation(b, f, lim.rotation.as_ref()),
            };
            out.extend(v);
        }
        out
    })
}
