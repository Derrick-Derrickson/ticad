//! Engineering Change Orders (ECO): plan a netlist update against a snapshot, inspect or
//! filter the typed change list, and apply it in one commit.

pub mod plan;
pub mod record;

pub use plan::{plan_update, Change, ChangeId, ChangeKind, Eco, PlanOptions};
