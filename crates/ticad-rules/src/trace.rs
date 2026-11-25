//! Resolution traces (REQ_UI_142, REQ_UI_143, REQ_RUL_173, REQ_RUL_174, ARCH_RULE_002).
//!
//! A trace is produced by the resolver's own code path with recording switched on: each place
//! that decides a value takes an optional `Recording` and, when it is `Some`, notes the step it
//! took and the rules it looked at. With recording off nothing is allocated and the value is the
//! same, so there is no second resolver.

use crate::model::{MinOptMax, RuleKind};
use crate::precedence::{Level, ORDER};
use ticad_model::*;

/// Why a rule of the kind being resolved did not supply the value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reject {
    /// The rule is disabled (`(enabled no)` or `# ticad: disabled`).
    Disabled,
    /// The rule sets no value on the layer being resolved.
    Layer,
    /// The rule sets no limit or preferred value for the kind.
    NoValue,
    /// The rule's condition does not match the object (or the pair).
    Scope,
    /// The rule matched, but a later rule in priority order supplied the value.
    LowerPriority,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Verdict {
    /// The rule supplied the value (the limit, the preferred value or the clearance).
    Applied,
    Rejected(Reject),
}

/// One custom rule that was looked at, in priority order, with its verdict.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Considered {
    pub rule: String,
    pub verdict: Verdict,
}

/// One precedence level that was consulted: its value when it had one, and whether it supplied
/// the result.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Step {
    pub level: Level,
    pub value: Option<Nm>,
    pub applied: bool,
}

/// What a traced resolution noted. Filled only when a caller passes `Some`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Recording {
    pub steps: Vec<Step>,
    pub considered: Vec<Considered>,
    /// The winning source: a rule name, a pad (`U1.1`), a net class, a zone or the board minimum.
    pub source: String,
}

/// The recording slot threaded through the resolver: `None` costs nothing.
pub(crate) type Rec<'a> = Option<&'a mut Recording>;

pub(crate) fn step(rec: &mut Rec, level: Level, value: Option<Nm>, applied: bool) {
    if let Some(r) = rec.as_deref_mut() {
        r.steps.push(Step { level, value, applied });
    }
}

/// Notes every level below `after` as not applied: the value was decided at `after`, so the
/// lower levels are not consulted. The steps then still list every level in precedence order.
pub(crate) fn skip_below(rec: &mut Rec, after: Level) {
    let Some(r) = rec.as_deref_mut() else { return };
    let from = ORDER.iter().position(|&l| l == after).map_or(0, |p| p + 1);
    for &level in &ORDER[from..] {
        r.steps.push(Step { level, value: None, applied: false });
    }
}

/// The clearance resolved on one layer for a pair of items.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LayerTrace {
    pub layer: LayerId,
    pub value: Nm,
    pub level: Level,
    pub source: String,
    pub steps: Vec<Step>,
    pub considered: Vec<Considered>,
}

/// `Resolver::explain_clearance`: one entry per layer the two items share, in layer order.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Trace {
    pub layers: Vec<LayerTrace>,
}

/// One rule kind that applies to an object, with the resolved value and where it came from.
#[derive(Clone, Debug, PartialEq)]
pub struct Resolved {
    pub kind: RuleKind,
    pub value: MinOptMax,
    /// The source of `value.min` and `value.max`: a rule name, `object override`, a net class
    /// name (`net class X`) or `board default`.
    pub limit_source: String,
    /// The source of `value.opt` (the preferred value).
    pub opt_source: String,
    pub considered: Vec<Considered>,
}

/// Notes the rules of one kind that were looked at, in priority order: `log` gives each rule's
/// index with the reason it was rejected, or `None` when it matched; `applied` are the rules
/// that supplied the value (at most two: the limit and the preferred value).
pub(crate) fn record_considered(rec: &mut Rec, custom: &[crate::model::Rule], log: Vec<(usize, Option<Reject>)>, applied: [Option<usize>; 2]) {
    let Some(r) = rec.as_deref_mut() else { return };
    for (i, reject) in log {
        let verdict = match reject {
            Some(x) => Verdict::Rejected(x),
            None if applied.contains(&Some(i)) => Verdict::Applied,
            None => Verdict::Rejected(Reject::LowerPriority),
        };
        r.considered.push(Considered { rule: custom[i].name.clone(), verdict });
    }
}
