//! Signal integrity limits as design rules (REQ_RUL_141, ARCH_RULE_001): overshoot, undershoot,
//! slope (edge rate) and flight time. ticad does not check them and computes no waveform: they
//! are stored with the rules and resolved per net for the simulation export (ARCH_SIG_005).
//!
//! They are constraints of the rules text, with the usual conditions, severity and priority:
//!
//! ```text
//! (rule "clock si"
//!   (condition "A.NetClass == 'clock'")
//!   (constraint overshoot (max 0.5V))
//!   (constraint undershoot (max 0.3V))
//!   (constraint slope (min 1V/ns) (max 4.5V/ns))
//!   (constraint flight_time (max 600ps)))
//! ```
//!
//! A value takes `min`, `opt` and `max`, and may be written without its unit. A value with
//! another unit drops the constraint and is reported. KiCad does not know these constraints.
//!
//! Stored values are integers: microvolts, microvolts per nanosecond, and picoseconds (finer
//! input is rounded).

use crate::model::{MinOptMax, RuleKind};
use crate::resolver::Resolver;
use crate::scope::Subject;
use ticad_geom::ItemRef;
use ticad_model::numeric::parse_quantity;
use ticad_model::*;
use ticad_sexpr::Sexpr;

/// The unit of a signal integrity limit and the number of stored steps in one of it, or `None`
/// for a kind that is not a signal integrity limit.
pub fn unit(kind: &RuleKind) -> Option<(&'static str, i64)> {
    match kind {
        RuleKind::Overshoot | RuleKind::Undershoot => Some(("V", 1_000_000)),
        RuleKind::Slope => Some(("V/ns", 1_000_000)),
        RuleKind::FlightTime => Some(("ps", 1)),
        _ => None,
    }
}

/// The stored value of `text` for a signal integrity kind.
pub fn parse_value(kind: &RuleKind, text: &str) -> Option<i64> {
    let (name, factor) = unit(kind)?;
    parse_quantity(text, name, factor).ok()
}

/// A stored value with its unit, as the rules file writes it (exact), or `None` for a kind that
/// is not a signal integrity limit.
pub fn format_value(kind: &RuleKind, n: i64) -> Option<String> {
    let (name, factor) = unit(kind)?;
    let sign = if n < 0 { "-" } else { "" };
    let (a, factor) = (n.unsigned_abs(), factor.unsigned_abs());
    let (int, frac) = (a / factor, a % factor);
    if frac == 0 {
        return Some(format!("{sign}{int}{name}"));
    }
    let width = factor.ilog10() as usize;
    let frac = format!("{frac:0width$}");
    Some(format!("{sign}{int}.{}{name}", frac.trim_end_matches('0')))
}

/// Why a `constraint` of a signal integrity kind cannot be used: a value that is not a number in
/// the kind's unit.
pub(crate) fn bad_value(kind: &RuleKind, constraint: &Sexpr) -> Option<String> {
    let (name, _) = unit(kind)?;
    ["min", "opt", "value", "max"].into_iter().find_map(|key| {
        let text = constraint.child_str(key)?;
        parse_value(kind, text).is_none().then(|| format!("{} {key} {text:?} is not a value in {name}", kind.as_str()))
    })
}

/// The signal integrity limits of one net, in stored steps (see the module doc). A limit that no
/// rule sets is empty.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SiLimits {
    pub overshoot: MinOptMax,
    pub undershoot: MinOptMax,
    pub slope: MinOptMax,
    pub flight_time: MinOptMax,
}

impl Resolver {
    /// The signal integrity limits of `net`, resolved like every other rule value: the last
    /// matching enabled rule wins, and an extended net takes the tightest limits of its members.
    /// The subject is the net with no item, so conditions on `A.NetName` and `A.NetClass` are the
    /// ones that mean something.
    pub fn si_limits(&self, b: &Board, net: NetId) -> SiLimits {
        // `Track(u32::MAX)` is the board's "a track not on the board" sentinel.
        let subject = Subject { item: ItemRef::Track(u32::MAX), net, prims: &[] };
        let of = |kind| self.value_extended(b, &kind, subject, None);
        SiLimits {
            overshoot: of(RuleKind::Overshoot),
            undershoot: of(RuleKind::Undershoot),
            slope: of(RuleKind::Slope),
            flight_time: of(RuleKind::FlightTime),
        }
    }
}
