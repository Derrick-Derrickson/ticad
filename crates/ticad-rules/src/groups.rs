//! Group resolution: what the rules and the matched tolerance say about a net group (REQ_RUL_038,
//! REQ_RTE_069).
//!
//! The group definitions live on the board (`ticad_model::netgroup`). The length, delay and skew
//! rules that target a group are ordinary rules in the rules file, with a condition such as
//! `A.inNetGroup('BUS')`, so they take part in the same priority, enable and severity handling as
//! every other rule. `Resolver::group_limits` gathers them for one group. Measuring lengths and
//! delays against the limits belongs to the signal stage, so `within_tolerance` only answers for
//! values that are given.

use ticad_model::netgroup::{MatchedGroup, Member, Reference};
use ticad_model::Board;

use crate::model::{MinOptMax, RuleKind, Severity};
use crate::resolver::Resolver;
use crate::scope::{net_group_names, targets_net_group, Expr};

/// The limit a rule sets on a group or pin pair, and the severity of that rule.
#[derive(Clone, Debug, PartialEq)]
pub struct RuleLimit {
    pub rule: String,
    pub values: MinOptMax,
    pub severity: Severity,
}

/// Everything the definitions and rules say about one group. Members are kept as defined, including
/// any that no longer exist (the integrity check reports those).
#[derive(Clone, Debug, PartialEq)]
pub struct GroupLimits {
    pub group: String,
    pub members: Vec<Member>,
    /// The matched group of this name, if one is defined (the first, when there are several).
    pub matched: Option<MatchedGroup>,
    /// The last enabled length rule that targets the group (nanometres).
    pub length: Option<RuleLimit>,
    /// The last enabled delay rule that targets the group (picoseconds).
    pub delay: Option<RuleLimit>,
    /// The last enabled skew rule that targets the group (length skew, nanometres).
    pub skew: Option<RuleLimit>,
}

impl Resolver {
    /// The limits the definitions and rules give `group`, or `None` when the board has no such
    /// group. Rules are read in priority order and the last enabled one that targets the group wins
    /// for its kind, as for every other rule kind.
    pub fn group_limits(&self, b: &Board, group: &str) -> Option<GroupLimits> {
        let g = b.net_groups.group(group)?;
        let targets = |c: &Expr| targets_net_group(c, group);
        Some(GroupLimits {
            group: group.to_owned(),
            members: g.members.clone(),
            matched: b.net_groups.matched.iter().find(|m| m.group == group).cloned(),
            length: self.last_targeting(RuleKind::Length, targets),
            delay: self.last_targeting(RuleKind::Delay, targets),
            skew: self.last_targeting(RuleKind::Skew, targets),
        })
    }

    /// The last enabled rule of `kind` whose condition `targets` accepts, with its values and
    /// severity. Shared by the group and pin-pair targets.
    pub(crate) fn last_targeting(&self, kind: RuleKind, targets: impl Fn(&Expr) -> bool) -> Option<RuleLimit> {
        let mut out = None;
        for r in self.custom.iter().filter(|r| r.enabled && r.kind == kind) {
            let Some(values) = r.constraint(&kind) else { continue };
            if r.condition.as_ref().is_some_and(&targets) {
                out = Some(RuleLimit { rule: r.name.clone(), values: values.clone(), severity: r.severity });
            }
        }
        out
    }
}

/// Group rules (in the rules file) that name a group the board does not define, as `(rule name,
/// group)` pairs. The integrity check cannot see the rules file, so the caller reports these.
pub fn dangling_group_rules(b: &Board) -> Vec<(String, String)> {
    let (rules, _) = crate::file::parse_rules_checked(&b.custom_rules);
    let mut out = Vec::new();
    for r in &rules {
        let Some(c) = &r.condition else { continue };
        let mut names = Vec::new();
        net_group_names(c, &mut names);
        for n in names {
            if !b.net_groups.groups.iter().any(|g| crate::scope::wild_eq(&n, &g.name)) && !out.iter().any(|(rn, g): &(String, String)| rn == &r.name && g == &n) {
                out.push((r.name.clone(), n));
            }
        }
    }
    out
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
