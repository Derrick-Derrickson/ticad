//! Placement limits: the sides and rotations a component may take, read from the rules whose
//! scope selects the component (REQ_BRD_156, REQ_BRD_158). Component classes are the footprint's
//! `component_class` list, selected in scopes with `A.ComponentClass` (REQ_RUL_032).
//!
//! The limits are rules like any other: the last enabled matching rule of a kind wins, and a
//! rule of severity `ignore` lifts the limit. Nothing here moves or rejects a placement; the
//! answer is only given by `Resolver::placement_limits` and `PlacementLimits::allows`.

use crate::model::{RuleKind, Severity};
use crate::resolver::Resolver;
use crate::scope::{Ctx, Subject};
use ticad_geom::ItemRef;
use ticad_model::*;

/// A board side a component can be placed on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Top,
    Bottom,
}

impl Side {
    fn from_word(w: &str) -> Option<Side> {
        match w {
            "top" => Some(Side::Top),
            "bottom" => Some(Side::Bottom),
            _ => None,
        }
    }
}

/// One limit: the allowed values, and the rule that set it (its name and severity).
#[derive(Clone, Debug, PartialEq)]
pub struct Limit<T> {
    pub allowed: Vec<T>,
    pub severity: Severity,
    pub rule: String,
}

/// The placement limits of one component. `None` means the component is not limited on that axis.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PlacementLimits {
    pub side: Option<Limit<Side>>,
    /// Allowed rotations in degrees.
    pub rotation: Option<Limit<f64>>,
}

impl PlacementLimits {
    /// Whether a component may be on `side` at `angle` degrees. A limit whose severity is
    /// `ignore` does not restrict; angles are compared modulo 360.
    pub fn allows(&self, side: Side, angle: f64) -> bool {
        let side_ok = match &self.side {
            Some(l) if l.severity != Severity::Ignore => l.allowed.contains(&side),
            _ => true,
        };
        let rot_ok = match &self.rotation {
            Some(l) if l.severity != Severity::Ignore => l.allowed.iter().any(|&a| same_angle(a, angle)),
            _ => true,
        };
        side_ok && rot_ok
    }
}

fn same_angle(a: f64, b: f64) -> bool {
    let d = (a - b).rem_euclid(360.0);
    d < 1e-6 || 360.0 - d < 1e-6
}

impl Resolver {
    /// The placement limits of footprint `fp` (an index into `b.footprints`). The component is
    /// the subject of the rule scopes through its first pad, so a scope may name its reference,
    /// its net or its classes; a footprint without pads is not limited.
    pub fn placement_limits(&self, b: &Board, fp: u32) -> PlacementLimits {
        let mut out = PlacementLimits::default();
        let Some(pad) = b.footprints.get(fp as usize).and_then(|f| f.pads.first()) else { return out };
        let a = Subject { item: ItemRef::Pad { fp, pad: 0 }, net: pad.net, prims: &[] };
        let ctx = Ctx { b, a, bb: None, layer: None, cache: None, maybe: None };
        for r in self.custom.iter() {
            if !r.enabled || !r.condition.as_ref().is_none_or(|e| ctx.matches(e)) {
                continue;
            }
            match r.kind {
                RuleKind::AllowedSide => {
                    let allowed = r.choices.iter().filter_map(|w| Side::from_word(w)).collect();
                    out.side = Some(Limit { allowed, severity: r.severity, rule: r.name.clone() });
                }
                RuleKind::AllowedRotation => {
                    let allowed = r.choices.iter().filter_map(|w| w.parse::<f64>().ok()).collect();
                    out.rotation = Some(Limit { allowed, severity: r.severity, rule: r.name.clone() });
                }
                _ => {}
            }
        }
        out
    }
}
