//! Group resolution: what a net group's rules and matched tolerance say (REQ_RUL_038, REQ_RTE_069).
//!
//! The definitions live on the board (`ticad_model::netgroup`); `Resolver::group_limits` gathers
//! them for one group. Measuring lengths and delays against the limits belongs to the signal
//! stage, so `within_tolerance` only answers for values that are given.

use ticad_model::netgroup::{GroupRuleKind, MatchedGroup, Member, Reference};
use ticad_model::Board;

use crate::resolver::Resolver;

/// Everything the definitions say about one group. Members are kept as defined, including any
/// that no longer exist (the integrity check reports those).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GroupLimits {
    pub group: String,
    pub members: Vec<Member>,
    /// The matched group of this name, if one is defined.
    pub matched: Option<MatchedGroup>,
    /// The last length rule that targets the group, in nanometres.
    pub length: Option<i64>,
    /// The last delay rule that targets the group, in picoseconds.
    pub delay: Option<i64>,
    /// The last skew rule that targets the group, in picoseconds.
    pub skew: Option<i64>,
}

impl Resolver {
    /// The limits the definitions give `group`, or `None` when the board has no such group.
    pub fn group_limits(&self, b: &Board, group: &str) -> Option<GroupLimits> {
        let g = b.net_groups.group(group)?;
        let mut out = GroupLimits {
            group: group.to_owned(),
            members: g.members.clone(),
            matched: b.net_groups.matched.iter().find(|m| m.group == group).cloned(),
            length: None,
            delay: None,
            skew: None,
        };
        for r in b.net_groups.rules.iter().filter(|r| r.group == group) {
            let slot = match r.kind {
                GroupRuleKind::Length => &mut out.length,
                GroupRuleKind::Delay => &mut out.delay,
                GroupRuleKind::Skew => &mut out.skew,
            };
            *slot = Some(r.value);
        }
        Some(out)
    }
}

/// For each value (one member's length or delay, in the matched group's unit), is it within the
/// group's tolerance? A `Longest` group takes the longest given value as its reference; a
/// `Target` group takes the target. Bounds are inclusive. No values give no answers.
pub fn within_tolerance(m: &MatchedGroup, values: &[i64]) -> Vec<bool> {
    let reference = match m.reference {
        Reference::Longest => match values.iter().copied().max() {
            Some(v) => v,
            None => return Vec::new(),
        },
        Reference::Target(t) => t,
    };
    values.iter().map(|&v| (v - reference).abs() <= m.tolerance).collect()
}
