//! Engineering Change Orders (ECO): plan a netlist update against a snapshot, inspect or
//! filter the typed change list, and apply it in one commit.

pub mod plan;
pub mod record;
pub mod rules;

pub use plan::{plan_update, Change, ChangeId, ChangeKind, Eco, PlanOptions};
pub use rules::{rule_diff, NetlistLengthGroup, NetlistRules, RuleDiff, RuleDiffEntry, RuleDiffKind};
